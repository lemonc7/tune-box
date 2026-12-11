use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
};

use time::OffsetDateTime;
use tokio::fs;

use crate::{
    domain::Service,
    domain::download::tagging::Embedder,
    domain::download::{Status, repository::DownloadRecord},
    domain::error::{DownloadError, ServiceError},
};

use super::{LibrarySnapshot, SongPage, repository::ScannedSong};

impl Service {
    pub(crate) async fn library_snapshot(
        &self,
        query: &str,
        before_id: Option<i64>,
        limit: i64,
    ) -> Result<LibrarySnapshot, ServiceError> {
        let page = self.list_songs(query, before_id, limit).await?;
        let count = self.count_songs().await?;
        Ok(LibrarySnapshot { page, count })
    }

    pub async fn list_songs(
        &self,
        keyword: &str,
        before_id: Option<i64>,
        limit: i64,
    ) -> Result<SongPage, ServiceError> {
        let limit = limit.clamp(1, 500);
        let fetch_limit = limit + 1;
        let before_id = before_id.unwrap_or(i64::MAX);
        let keywords: Vec<&str> = keyword.split_whitespace().collect();
        let mut rows = self
            .repository
            .list_songs(&keywords, before_id, fetch_limit)
            .await?;

        let has_more = rows.len() > limit as usize;
        if has_more {
            rows.truncate(limit as usize);
        }

        let next_before_id = if has_more {
            rows.last().map(|row| row.id)
        } else {
            None
        };

        Ok(SongPage {
            songs: rows,
            next_before_id,
        })
    }

    pub async fn count_songs(&self) -> Result<i64, ServiceError> {
        Ok(self.repository.count_songs().await?)
    }

    // 手动扫描曲库；请求会等待扫描完成后返回结果。
    pub async fn sync_library(&self) -> Result<i64, ServiceError> {
        // 获取锁，防止 扫描曲库/发布刚下载完成的歌曲/删除曲库歌 同时进行
        // Mutex实现了Drop trait，离开作用域自动释放
        let _library_guard = self.library_lock.lock().await;
        let directory = self.downloader.directory();
        // 确保下载目录存在
        fs::create_dir_all(directory)
            .await
            .map_err(ServiceError::LibraryIo)?;
        let mut songs = Vec::new();
        let mut directories = vec![directory.to_path_buf()];

        // 递归扫描歌手目录，同时兼容下载根目录下已有的平铺文件。
        while let Some(current_directory) = directories.pop() {
            let mut entries = fs::read_dir(&current_directory)
                .await
                .map_err(ServiceError::LibraryIo)?;

            while let Some(entry) = entries
                .next_entry()
                .await
                .map_err(ServiceError::LibraryIo)?
            {
                let file_name = entry.file_name();
                let Some(file_name) = file_name.to_str() else {
                    continue;
                };
                // 跳过隐藏文件和隐藏目录。
                if file_name.starts_with('.') {
                    continue;
                }

                let file_type = entry.file_type().await.map_err(ServiceError::LibraryIo)?;
                if file_type.is_dir() {
                    directories.push(entry.path());
                    continue;
                }
                if !file_type.is_file() {
                    continue;
                }

                // 过滤支持的音频格式
                let path = entry.path();
                let Some(extension) = path
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .map(str::to_ascii_lowercase)
                else {
                    continue;
                };
                if !matches!(
                    extension.as_str(),
                    "flac" | "mp3" | "wav" | "m4a" | "aac" | "ape" | "ogg" | "opus"
                ) {
                    continue;
                }

                // 默认使用文件名作为歌名
                let mut name = path
                    .file_stem()
                    .and_then(|value| value.to_str())
                    .unwrap_or("未知歌曲")
                    .to_owned();
                let mut artists = Vec::new();
                // 读取flac标签
                if extension == "flac" {
                    match Embedder::read_flac_metadata(&path).await {
                        Ok(info) => {
                            if !info.title.trim().is_empty() {
                                // 使用flac中的歌曲名
                                name = info.title;
                            }
                            artists = info.artists;
                        }
                        Err(error) => {
                            tracing::warn!(path = ?path, %error, "读取 FLAC 元数据失败，使用文件名");
                        }
                    }
                }

                let size = i64::try_from(
                    entry
                        .metadata()
                        .await
                        .map_err(ServiceError::LibraryIo)?
                        .len(),
                )
                .map_err(|_| ServiceError::SizeOverflow)?;
                let path = path
                    .to_str()
                    .ok_or(ServiceError::UnsafeLibraryPath)?
                    .to_owned();
                songs.push(ScannedSong {
                    path,
                    name,
                    size,
                    artists,
                });
            }
        }

        // 生成本轮扫描标记
        let scan_token = OffsetDateTime::now_utc().unix_timestamp_nanos().to_string();
        self.repository.sync_library(&songs, &scan_token).await?;
        self.count_songs().await
    }

    // 删除曲库记录和本地歌曲。
    pub async fn delete_song(&self, id: i64) -> Result<bool, ServiceError> {
        // 获取锁
        let _library_guard = self.library_lock.lock().await;
        let Some(song_path) = self.repository.get_song_path(id).await? else {
            return Ok(false);
        };

        // 确保目录存在
        fs::create_dir_all(self.downloader.directory())
            .await
            .map_err(ServiceError::LibraryIo)?;
        // 获取规范路径
        let root = fs::canonicalize(self.downloader.directory())
            .await
            .map_err(ServiceError::LibraryIo)?;
        let path = PathBuf::from(&song_path);

        // 检查文件是否存在，并暂存文件
        let staged = match fs::canonicalize(&path).await {
            Ok(canonical) => {
                // 安全检查，确保文件在曲库目录，防止操作其他文件
                if !canonical.starts_with(&root) {
                    return Err(ServiceError::UnsafeLibraryPath);
                }
                // 创建暂存路径
                let staged = root.join(format!(".delete-song-{id}.tmp"));
                // 使用重命名暂替删除
                fs::rename(&canonical, &staged)
                    .await
                    .map_err(ServiceError::LibraryIo)?;
                // 返回原始路径和临时路径
                Some((canonical, staged))
            }
            // 本地文件已经不存在，进行后续清理动作
            Err(error) if error.kind() == ErrorKind::NotFound => None,
            // 操作错误，直接返回
            Err(error) => return Err(ServiceError::LibraryIo(error)),
        };

        // 删除数据库记录
        let deleted = match self.repository.delete_song(id).await {
            Ok(deleted) => deleted,
            Err(error) => {
                // 删除失败时，恢复文件
                if let Some((original, staged)) = &staged
                    && let Err(restore_error) = fs::rename(staged, original).await
                {
                    tracing::error!(?original, ?staged, %restore_error, "恢复待删除音乐文件失败");
                }
                // 返回数据库错误
                return Err(error.into());
            }
        };

        // 数据库删除歌曲时，歌曲不存在
        if !deleted {
            // 恢复文件
            if let Some((original, staged)) = &staged {
                fs::rename(staged, original)
                    .await
                    .map_err(ServiceError::LibraryIo)?;
            }
            // 返回false，告诉调用方删除没成功
            return Ok(false);
        }

        // 数据库删除成功，真正删除文件
        if let Some((_, staged)) = staged
            && let Err(error) = fs::remove_file(&staged).await
        {
            tracing::error!(path = ?staged, %error, "清理已从曲库删除的音乐文件失败");
        }
        Ok(true)
    }

    pub(in crate::domain) async fn publish_and_complete(
        &self,
        task: &DownloadRecord,
        tagged: &Path,
        target: &Path,
    ) -> Result<(), ServiceError> {
        let _library_guard = self.library_lock.lock().await;
        if self
            .repository
            .get_download(task.id)
            .await?
            .is_none_or(|current| {
                current.status != Status::Tagging || current.version != task.version
            })
        {
            return Ok(());
        }
        let file_metadata = fs::metadata(tagged).await.map_err(DownloadError::Io)?;
        let size = i64::try_from(file_metadata.len()).map_err(|_| ServiceError::SizeOverflow)?;
        let final_path = target.to_str().ok_or(DownloadError::InvalidFileName)?;
        let parent = target.parent().ok_or(DownloadError::InvalidFileName)?;
        fs::create_dir_all(parent)
            .await
            .map_err(DownloadError::Io)?;

        let created = match fs::hard_link(tagged, target).await {
            Ok(()) => true,
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                if !files_are_same(tagged, target).await? {
                    return Err(DownloadError::TargetExists.into());
                }
                false
            }
            Err(error) => return Err(DownloadError::Io(error).into()),
        };
        let result = self
            .repository
            .complete_with_song(task.id, task.version, final_path, size, &task.metadata.0)
            .await;
        if matches!(result, Ok(true)) {
            if let Err(error) = fs::remove_file(tagged).await {
                tracing::warn!(path = ?tagged, %error, "清理已入库的标签文件失败");
            }
        } else if created && let Err(error) = fs::remove_file(target).await {
            tracing::warn!(path = ?target, %error, "清理未提交的最终文件失败");
        }

        result?;
        Ok(())
    }
}

pub(in crate::domain) fn song_path_for_download(
    task: &DownloadRecord,
    ready_path: &Path,
) -> Result<PathBuf, DownloadError> {
    let parent = ready_path.parent().ok_or(DownloadError::InvalidFileName)?;
    let extension = ready_path
        .extension()
        .and_then(|value| value.to_str())
        .ok_or(DownloadError::InvalidFileName)?;
    Ok(published_target_path(
        parent,
        extension,
        &task.metadata.name,
        &task.metadata.artists,
    ))
}

fn sanitize_filename_component(value: &str, fallback: &str) -> String {
    let value: String = value
        .chars()
        .map(|character| {
            if character.is_control()
                || matches!(
                    character,
                    '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'
                )
            {
                '_'
            } else {
                character
            }
        })
        .take(100)
        .collect();
    let value = value.trim().trim_matches('.');

    if value.is_empty() {
        fallback.to_string()
    } else {
        value.to_string()
    }
}

pub(in crate::domain) async fn files_are_same(
    left: &Path,
    right: &Path,
) -> Result<bool, ServiceError> {
    let (left, right) = (left.to_owned(), right.to_owned());
    match tokio::task::spawn_blocking(move || same_file::is_same_file(left, right))
        .await
        .map_err(|error| DownloadError::Io(std::io::Error::other(error)))?
    {
        Ok(same) => Ok(same),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(DownloadError::Io(error).into()),
    }
}

fn primary_artist_directory(artists: &[String]) -> String {
    let primary_artist = artists.first().map(String::as_str).unwrap_or_default();
    sanitize_filename_component(primary_artist, "未知歌手")
}

fn published_target_path(
    parent: &Path,
    extension: &str,
    title: &str,
    artists: &[String],
) -> PathBuf {
    let artist_directory = primary_artist_directory(artists);
    let title = sanitize_filename_component(title, "未知歌曲");
    parent
        .join(artist_directory)
        .join(format!("{title}.{extension}"))
}

#[cfg(test)]
mod tests {
    use std::{collections::HashMap, path::Path, time::Duration};

    use tokio_util::sync::CancellationToken;

    use super::{
        Service, fs, primary_artist_directory, published_target_path, sanitize_filename_component,
        song_path_for_download,
    };
    use crate::{
        db::{self, Repository},
        domain::{
            download::{
                Status,
                tagging::Embedder,
                transfer::{Downloader, tagged_path},
            },
            error::ServiceError,
            music::Metadata,
        },
    };

    async fn fixture() -> (tempfile::TempDir, sqlx::SqlitePool, Service) {
        let directory = tempfile::tempdir().unwrap();
        let pool = db::connect_memory().await.unwrap();
        let client = reqwest::Client::new();
        let service = Service::new(
            Repository::new(pool.clone()),
            HashMap::new(),
            Downloader::new(client.clone(), directory.path(), 1024),
            client,
            Embedder::new(Duration::from_secs(1)).unwrap(),
        );
        (directory, pool, service)
    }

    #[tokio::test]
    async fn library_pages_keep_the_cursor_above_the_old_sql_limit() {
        let (_directory, pool, service) = fixture().await;
        sqlx::query(
            "WITH RECURSIVE ids(id) AS (SELECT 1 UNION ALL SELECT id + 1 FROM ids WHERE id < 200)
             INSERT INTO songs (id, path, name, size)
             SELECT id, 'song-' || id || '.flac', 'song ' || id, 1 FROM ids",
        )
        .execute(&pool)
        .await
        .unwrap();

        let first = service.list_songs("", None, 120).await.unwrap();
        assert_eq!(first.songs.len(), 120);
        assert_eq!(first.next_before_id, Some(81));
        let second = service
            .list_songs("", first.next_before_id, 120)
            .await
            .unwrap();
        assert_eq!(second.songs.first().unwrap().id, 80);
        assert_eq!(second.songs.len(), 80);
        assert_eq!(second.next_before_id, None);
    }

    #[tokio::test]
    async fn publication_retries_reuse_tagged_audio_after_database_failure() {
        let (directory, pool, service) = fixture().await;
        let repository = &service.repository;
        let metadata = Metadata {
            name: "track".into(),
            artists: vec!["artist".into()],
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
        let ready = directory.path().join(format!(".download-{id}.ready.flac"));
        let tagged = tagged_path(&ready);
        let claimed = repository.claim_next(&[]).await.unwrap().unwrap();
        assert!(
            repository
                .mark_downloading(id, claimed.version)
                .await
                .unwrap()
        );
        assert!(
            repository
                .mark_downloaded(id, claimed.version, ready.to_str().unwrap(), 5)
                .await
                .unwrap()
        );
        let task = repository.claim_next(&[]).await.unwrap().unwrap();
        let target = song_path_for_download(&task, &ready).unwrap();

        // 模拟旧版本在建立曲库硬链接之后中断，先确认能够接续发布。
        fs::write(&ready, b"audio").await.unwrap();
        fs::create_dir_all(target.parent().unwrap()).await.unwrap();
        fs::hard_link(&ready, &target).await.unwrap();
        sqlx::query("CREATE TRIGGER reject_song BEFORE INSERT ON songs BEGIN SELECT RAISE(ABORT, 'test'); END")
            .execute(&pool).await.unwrap();
        let error = service
            .execute_claimed(task, CancellationToken::new())
            .await
            .unwrap_err();
        assert!(matches!(error, ServiceError::Database(_)));
        assert!(!fs::try_exists(&ready).await.unwrap());
        assert_eq!(fs::read(&tagged).await.unwrap(), b"audio");
        let failed = repository.get_download(id).await.unwrap().unwrap();
        assert_eq!(failed.status, Status::Downloaded);
        assert_eq!(failed.retry_count, 1);

        // 模拟提交失败时由本次创建硬链接，确认它会被回滚。
        fs::remove_file(&target).await.unwrap();
        let reset_retry = "UPDATE downloads SET next_retry_at = NULL WHERE id = ?";
        sqlx::query(reset_retry)
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
        let task = repository.claim_next(&[]).await.unwrap().unwrap();
        let error = service
            .execute_claimed(task, CancellationToken::new())
            .await
            .unwrap_err();
        assert!(matches!(error, ServiceError::Database(_)));
        assert!(!fs::try_exists(&target).await.unwrap());
        assert_eq!(fs::read(&tagged).await.unwrap(), b"audio");

        sqlx::query("DROP TRIGGER reject_song")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(reset_retry)
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
        let task = repository.claim_next(&[]).await.unwrap().unwrap();
        service
            .execute_claimed(task, CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(fs::read(&target).await.unwrap(), b"audio");
        assert!(!fs::try_exists(&tagged).await.unwrap());
        assert!(repository.get_download(id).await.unwrap().is_none());
        let page = service.list_songs("", None, 10).await.unwrap();
        assert_eq!(page.songs[0].provider.as_deref(), Some("test"));
        assert_eq!(page.songs[0].track_id.as_deref(), Some("track"));
        assert_eq!(page.songs[0].metadata.as_ref(), Some(&metadata));
        assert_eq!(
            repository
                .add_download("test", "track", &metadata)
                .await
                .unwrap(),
            None
        );
        assert_eq!(service.count_songs().await.unwrap(), 1);
    }

    #[test]
    fn only_uses_primary_artist_for_directory() {
        let artists = vec!["主歌手".to_string(), "合作歌手".to_string()];
        assert_eq!(primary_artist_directory(&artists), "主歌手");
        assert_eq!(
            published_target_path(Path::new("downloads"), "flac", "歌曲名", &artists),
            Path::new("downloads").join("主歌手").join("歌曲名.flac")
        );
    }

    #[tokio::test]
    async fn publication_keeps_existing_local_file_and_fails_the_task() {
        let (directory, pool, service) = fixture().await;
        let metadata = Metadata {
            name: "track".into(),
            artists: vec!["artist".into()],
            album: String::new(),
            album_artist: String::new(),
            date: String::new(),
            cover_url: String::new(),
            track_number: String::new(),
            disc_number: String::new(),
        };
        let repository = &service.repository;
        let id = repository
            .add_download("test", "track", &metadata)
            .await
            .unwrap()
            .unwrap();
        let ready = directory.path().join(format!(".download-{id}.ready.flac"));
        let tagged = tagged_path(&ready);
        fs::write(&tagged, b"downloaded audio").await.unwrap();
        sqlx::query("UPDATE downloads SET status = 'tagging', path = ? WHERE id = ?")
            .bind(ready.to_str().unwrap())
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
        let task = repository.get_download(id).await.unwrap().unwrap();
        let target = song_path_for_download(&task, &ready).unwrap();
        fs::create_dir_all(target.parent().unwrap()).await.unwrap();
        fs::write(&target, b"existing local audio").await.unwrap();

        let result = service
            .execute_claimed(task, CancellationToken::new())
            .await;
        assert!(matches!(
            result,
            Err(ServiceError::Download(
                crate::domain::error::DownloadError::TargetExists
            ))
        ));
        assert_eq!(fs::read(&target).await.unwrap(), b"existing local audio");
        assert_eq!(fs::read(&tagged).await.unwrap(), b"downloaded audio");
        assert_eq!(
            repository.get_download(id).await.unwrap().unwrap().status,
            Status::Failed
        );
    }

    #[test]
    fn sanitizes_artist_directory_and_song_file_components() {
        assert_eq!(sanitize_filename_component("歌手/A", "未知歌手"), "歌手_A");
        assert_eq!(
            sanitize_filename_component("歌曲:名称", "未知歌曲"),
            "歌曲_名称"
        );
    }

    #[test]
    fn uses_fallback_for_empty_components() {
        assert_eq!(sanitize_filename_component("...", "未知歌曲"), "未知歌曲");
        assert_eq!(sanitize_filename_component("", "未知歌手"), "未知歌手");
    }
}
