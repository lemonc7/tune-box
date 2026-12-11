use std::{path::Path, time::Duration};

use crate::{
    domain::download::CreateDownloadRequest,
    domain::download::{Download, DownloadCursor, DownloadPage, DownloadSnapshot},
    domain::music::Metadata,
};
use ::time::{Duration as TimeDuration, OffsetDateTime};
use garde::Validate;
use tokio::{fs, sync::watch, time};
use tokio_util::sync::CancellationToken;

use crate::{
    db::Repository,
    domain::Service,
    domain::error::{DownloadError, ProviderError, ServiceError, TagError},
    domain::music::provider::{ResolvePurpose, ResolvedResource},
};

use super::{
    Status,
    repository::DownloadRecord,
    transfer::{DownloadOptions, DownloadProgress, DownloadResult, tagged_path},
};
use crate::domain::library::service::{files_are_same, song_path_for_download};

const MAX_RETRIES: i64 = 5;
const BASE_RETRY_DELAY_SECS: u64 = 2;
const MAX_RETRY_DELAY_SECS: u64 = 5 * 60;

impl Service {
    pub async fn get_download(&self, id: i64) -> Result<Option<Download>, ServiceError> {
        Ok(self.repository.get_download(id).await?.map(Into::into))
    }

    pub(super) async fn create_download(
        &self,
        request: CreateDownloadRequest,
    ) -> Result<Option<i64>, ServiceError> {
        request
            .validate()
            .map_err(|error| ServiceError::InvalidRequest(error.to_string()))?;
        self.provider(&request.provider)?;
        let id = self
            .repository
            .add_download(
                &request.provider,
                &request.track_id,
                &Metadata {
                    name: request.name,
                    artists: request.artists,
                    album: request.album,
                    album_artist: request.album_artist,
                    date: request.date,
                    cover_url: request.cover_url,
                    track_number: request.track_number,
                    disc_number: request.disc_number,
                },
            )
            .await?;
        Ok(id)
    }

    pub async fn list_downloads(
        &self,
        before_id: Option<i64>,
        limit: i64,
    ) -> Result<DownloadPage, ServiceError> {
        let limit = limit.clamp(1, 500);
        let fetch_limit = limit + 1;
        let cursor = before_id.unwrap_or(i64::MAX);
        let rows = self.repository.list_downloads(cursor, fetch_limit).await?;
        let attention_count = self.repository.count_attention_downloads().await?;
        Ok(build_download_page(rows, limit, attention_count))
    }

    pub(crate) async fn download_snapshot(
        &self,
        before: Option<DownloadCursor>,
        limit: i64,
    ) -> Result<DownloadSnapshot, ServiceError> {
        Ok(self
            .repository
            .download_snapshot(before, limit.clamp(1, 500))
            .await?)
    }

    pub async fn cleanup_download_files(&self, id: i64) -> Result<(), ServiceError> {
        self.downloader.remove_task_files(id).await?;
        Ok(())
    }

    pub(super) async fn cancel_download(&self, id: i64) -> Result<bool, sqlx::Error> {
        // Serialize cancellation with publication of the final file.
        let _library_guard = self.library_lock.lock().await;
        self.repository.cancel_download(id).await
    }

    pub(super) async fn finish_cancellation(&self, id: i64) -> Result<(), ServiceError> {
        self.cleanup_download_files(id).await?;
        self.repository.remove_cancelling_download(id).await?;
        Ok(())
    }

    pub(super) async fn delete_download(&self, id: i64) -> Result<bool, ServiceError> {
        let mut transaction = self.repository.pool.begin().await?;
        if !Repository::delete_download_row(&mut transaction, id).await? {
            transaction.rollback().await?;
            return Ok(false);
        }
        // Keep the ID reserved until its temporary files have been cleaned.
        self.cleanup_download_files(id).await?;
        transaction.commit().await?;
        self.repository.notify_download_changed(id);
        Ok(true)
    }

    // 执行原子领取的任务
    pub async fn execute_claimed(
        &self,
        task: DownloadRecord,
        cancellation: CancellationToken,
    ) -> Result<(), ServiceError> {
        match task.status {
            Status::Resolving => self.execute_download(task, cancellation).await,
            Status::Tagging => self.execute_tagging(task, cancellation).await,
            actual => Err(ServiceError::InvalidState {
                expected: Status::Resolving,
                actual,
            }),
        }
    }

    async fn execute_download(
        &self,
        task: DownloadRecord,
        cancellation: CancellationToken,
    ) -> Result<(), ServiceError> {
        let provider = match self.provider(&task.provider) {
            Ok(provider) => provider,
            Err(error) => {
                self.handle_task_failure(&task, Status::Resolving, &error)
                    .await?;
                return Err(error);
            }
        };

        let resolved = tokio::select! {
            _ = cancellation.cancelled() => Err(ServiceError::Interrupted),
            result = provider.resolve(&task.track_id, ResolvePurpose::Download) => result.map_err(Into::into),
        };
        let resource = match resolved {
            Ok(resource) => resource,
            Err(error) => {
                self.handle_task_failure(&task, Status::Resolving, &error)
                    .await?;
                if is_interrupted(&error) {
                    return Ok(());
                }
                return Err(error);
            }
        };

        let transitioned = self
            .repository
            .mark_downloading(task.id, task.version)
            .await?;
        if !transitioned {
            return Ok(());
        }

        let result = match self
            .download_resource(task.id, task.version, resource, cancellation)
            .await
        {
            Ok(result) => result,
            Err(error) => {
                self.handle_task_failure(&task, Status::Downloading, &error)
                    .await?;
                if is_interrupted(&error) {
                    return Ok(());
                }
                return Err(error);
            }
        };

        let size = i64::try_from(result.size).map_err(|_| ServiceError::SizeOverflow)?;
        let path = result
            .path
            .to_str()
            .map(str::to_owned)
            .ok_or(ServiceError::MissingDownloadPath)?;
        let transitioned = self
            .repository
            .mark_downloaded(task.id, task.version, &path, size)
            .await?;
        if !transitioned {
            tracing::warn!(task_id = task.id, path, "任务状态已变化，未提交下载结果");
        }
        Ok(())
    }

    async fn execute_tagging(
        &self,
        task: DownloadRecord,
        cancellation: CancellationToken,
    ) -> Result<(), ServiceError> {
        if let Err(error) = self.tag_and_publish(&task, &cancellation).await {
            self.handle_task_failure(&task, Status::Tagging, &error)
                .await?;
            if !is_interrupted(&error) {
                return Err(error);
            }
        }
        Ok(())
    }

    async fn tag_and_publish(
        &self,
        task: &DownloadRecord,
        cancellation: &CancellationToken,
    ) -> Result<(), ServiceError> {
        let ready = Path::new(
            task.path
                .as_deref()
                .ok_or(ServiceError::MissingDownloadPath)?,
        );
        let tagged = tagged_path(ready);
        let target = song_path_for_download(task, ready)?;

        if cancellation.is_cancelled() {
            return Err(ServiceError::Interrupted);
        }
        if !fs::try_exists(&tagged).await.map_err(DownloadError::Io)? {
            // 旧版本可能已创建硬链接但未完成入库。保留同一文件，避免重新打标签断开链接。
            if !files_are_same(ready, &target).await? {
                self.tag_download(task, ready, cancellation).await?;
            }
            // 保存打标签的结果，之后入库失败只重试发布。
            fs::rename(ready, &tagged)
                .await
                .map_err(DownloadError::Io)?;
        }
        self.publish_and_complete(task, &tagged, &target).await
    }

    async fn tag_download(
        &self,
        task: &DownloadRecord,
        ready: &Path,
        cancellation: &CancellationToken,
    ) -> Result<(), ServiceError> {
        let provider = self.provider(&task.provider)?;
        let lyrics = tokio::select! {
            _ = cancellation.cancelled() => Err(ServiceError::Interrupted),
            result = provider.lyrics(&task.track_id) => result.map_err(Into::into),
        };
        let lyrics = match lyrics {
            Ok(lyrics) => lyrics,
            Err(error) if is_interrupted(&error) => return Err(error),
            Err(error) => {
                // 歌词属于可选增强信息，不应阻止已经下载完成的音频进入曲库。
                tracing::warn!(task_id = task.id, %error, "获取歌词失败，使用空歌词继续写标签");
                String::new()
            }
        };

        if cancellation.is_cancelled() {
            return Err(ServiceError::Interrupted);
        }

        self.embedder
            .embed_flac(ready, task.metadata.0.clone(), lyrics)
            .await?;
        Ok(())
    }

    async fn download_resource(
        &self,
        id: i64,
        version: i64,
        resource: ResolvedResource,
        cancellation: CancellationToken,
    ) -> Result<DownloadResult, ServiceError> {
        // 进度是快照而不是事件，只保留最新值，避免网络较快时消息无限积压。
        let (progress_tx, progress_rx) = watch::channel(None::<DownloadProgress>);

        let repository = self.repository.clone();
        let progress_task = tokio::spawn(persist_progress(repository, id, version, progress_rx));
        let result = self
            .downloader
            .download(
                resource,
                DownloadOptions {
                    task_id: id,
                    cancellation,
                    progress: Some(move |progress| {
                        progress_tx.send_replace(Some(progress));
                    }),
                },
            )
            .await;

        // 不提前返回下载错误，先等待最后一批进度写入数据库。
        progress_task.await??;
        Ok(result?)
    }

    async fn handle_task_failure(
        &self,
        task: &DownloadRecord,
        stage: Status,
        error: &ServiceError,
    ) -> Result<(), ServiceError> {
        let message = error.to_string();
        let tagging = stage == Status::Tagging;

        if is_interrupted(error) {
            if tagging {
                self.repository
                    .requeue_interrupted_tagging(task.id, task.version, &message)
                    .await?;
            } else {
                self.repository
                    .requeue_interrupted_download(task.id, task.version, &message)
                    .await?;
            }
            return Ok(());
        }

        if task.retry_count >= MAX_RETRIES || !is_retryable(error) {
            self.repository
                .mark_failed(task.id, task.version, &message)
                .await?;
            return Ok(());
        }

        let next_retry_count = task.retry_count + 1;
        let delay = retry_delay(next_retry_count);
        let next_retry_at = next_retry_at(delay);
        if tagging {
            self.repository
                .requeue_tagging(task.id, task.version, next_retry_at, &message)
                .await?;
        } else {
            self.repository
                .requeue_download(task.id, task.version, next_retry_at, &message)
                .await?;
        }

        tracing::warn!(
            task_id = task.id,
            version = task.version,
            retry_count = next_retry_count,
            delay_seconds = delay.as_secs(),
            ?stage,
            error = %error,
            "任务等待重试"
        );
        Ok(())
    }
}

fn build_download_page(
    mut rows: Vec<DownloadRecord>,
    limit: i64,
    attention_count: i64,
) -> DownloadPage {
    let has_more = rows.len() > limit as usize;
    if has_more {
        rows.truncate(limit as usize);
    }

    DownloadPage {
        next_before_id: if has_more {
            rows.last().map(|download| download.id)
        } else {
            None
        },
        attention_count,
        downloads: rows.into_iter().map(Into::into).collect(),
    }
}

async fn persist_progress(
    repository: Repository,
    id: i64,
    version: i64,
    mut receiver: watch::Receiver<Option<DownloadProgress>>,
) -> Result<(), ServiceError> {
    let mut ticker = time::interval(Duration::from_secs(1));
    let mut latest = None;

    loop {
        tokio::select! {
            changed = receiver.changed() => {
                match changed {
                    Ok(()) => {
                        latest = *receiver.borrow_and_update();
                    }
                    Err(_) => {
                        if let Some(progress) = latest {
                            write_progress(&repository, id, version, progress).await?;
                        }
                        return Ok(());
                    }
                }
            }
            _ = ticker.tick() => {
                if let Some(progress) = latest.take() {
                    write_progress(&repository, id, version, progress).await?;
                }
            }
        }
    }
}

async fn write_progress(
    repository: &Repository,
    id: i64,
    version: i64,
    progress: DownloadProgress,
) -> Result<(), ServiceError> {
    let downloaded = i64::try_from(progress.downloaded).map_err(|_| ServiceError::SizeOverflow)?;
    let total = progress
        .total
        .map(i64::try_from)
        .transpose()
        .map_err(|_| ServiceError::SizeOverflow)?;
    repository
        .update_progress(id, version, downloaded, total)
        .await?;
    Ok(())
}

fn is_retryable(error: &ServiceError) -> bool {
    !matches!(
        error,
        ServiceError::InvalidProvider
            | ServiceError::MissingDownloadPath
            | ServiceError::Provider(ProviderError::InvalidArgument(_),)
            | ServiceError::Download(
                DownloadError::InvalidUrl
                    | DownloadError::InvalidFileName
                    | DownloadError::TargetExists
                    | DownloadError::TooLarge,
            )
            | ServiceError::Tag(TagError::InvalidCoverUrl | TagError::UnsupportedCoverFormat)
    )
}

fn is_interrupted(error: &ServiceError) -> bool {
    matches!(
        error,
        ServiceError::Interrupted | ServiceError::Download(DownloadError::Cancelled)
    )
}

fn retry_delay(retry_count: i64) -> Duration {
    let exponent = retry_count.saturating_sub(1).clamp(0, 8) as u32;
    let seconds = BASE_RETRY_DELAY_SECS
        .saturating_mul(2_u64.saturating_pow(exponent))
        .min(MAX_RETRY_DELAY_SECS);

    Duration::from_secs(seconds)
}

fn next_retry_at(delay: Duration) -> OffsetDateTime {
    OffsetDateTime::now_utc() + TimeDuration::seconds(delay.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::connect_memory;

    #[tokio::test]
    async fn progress_flushes_the_last_value_when_the_sender_closes() {
        let repository = Repository::new(connect_memory().await.unwrap());
        let metadata = Metadata {
            name: "song".to_owned(),
            artists: Vec::new(),
            album: String::new(),
            album_artist: String::new(),
            date: String::new(),
            cover_url: String::new(),
            track_number: String::new(),
            disc_number: String::new(),
        };
        let id = repository
            .add_download("test", "track", &metadata)
            .await
            .unwrap()
            .unwrap();
        let task = repository.claim_next(&[]).await.unwrap().unwrap();
        assert!(repository.mark_downloading(id, task.version).await.unwrap());

        let (sender, receiver) = watch::channel(None);
        sender.send_replace(Some(DownloadProgress {
            downloaded: 20,
            total: None,
        }));
        sender.send_replace(Some(DownloadProgress {
            downloaded: 100,
            total: Some(100),
        }));
        drop(sender);
        persist_progress(repository.clone(), id, task.version, receiver)
            .await
            .unwrap();

        let task = repository.get_download(id).await.unwrap().unwrap();
        assert_eq!((task.downloaded_bytes, task.total_bytes), (100, Some(100)));
    }
}
