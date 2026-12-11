use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Duration,
};

use tokio::{
    sync::{mpsc, oneshot},
    task::{Id, JoinSet},
    time,
};
use tokio_util::sync::CancellationToken;

use crate::{
    db::Repository,
    domain::Service,
    domain::download::CreateDownloadRequest,
    domain::error::{ManagerError, ServiceError},
};

type CommandReply = oneshot::Sender<Result<bool, ManagerError>>;

enum ManagerCommand {
    Wake,
    Pause { id: i64, reply: CommandReply },
    Resume { id: i64, reply: CommandReply },
    Retry { id: i64, reply: CommandReply },
    Cancel { id: i64, reply: CommandReply },
    Delete { id: i64, reply: CommandReply },
}

pub struct Manager {
    repository: Repository,
    service: Arc<Service>,
    // 接受命令的通道
    command_rx: mpsc::Receiver<ManagerCommand>,
    shutdown: CancellationToken,
    // 最多同时运行的任务数量
    max_concurrent: usize,
    // 定期扫描数据库
    poll_interval: Duration,
}

#[derive(Clone)]
pub struct ManagerHandle {
    service: Arc<Service>,
    // 发送命令的通道
    command_tx: mpsc::Sender<ManagerCommand>,
    shutdown: CancellationToken,
}

impl Manager {
    pub fn new(
        repository: Repository,
        service: Arc<Service>,
        max_concurrent: usize,
    ) -> (Self, ManagerHandle) {
        let (command_tx, command_rx) = mpsc::channel(64);
        let shutdown = CancellationToken::new();
        let manager = Self {
            repository,
            service: Arc::clone(&service),
            command_rx,
            shutdown: shutdown.clone(),
            max_concurrent: max_concurrent.max(1),
            poll_interval: Duration::from_secs(5),
        };
        let handle = ManagerHandle {
            service,
            command_tx,
            shutdown,
        };

        (manager, handle)
    }

    /// 数据库保存任务的最终状态，命令通道只负责及时唤醒调度器和停止当前进程中的worker
    pub async fn run(mut self) -> Result<(), ServiceError> {
        // 恢复意外中断的任务
        self.repository.recover_interrupted().await?;

        // 创建workers
        let mut workers = JoinSet::new();
        // 取消令牌，对应任务id
        let mut running_tokens = HashMap::<i64, CancellationToken>::new();
        // worker任务表，如果worker正常返回，可以返回任务id+version；否则只能拿到task id
        let mut worker_tasks = HashMap::<Id, (i64, i64)>::new();
        let mut cleanup_after_exit = HashSet::new();
        // 定时器，如果遗漏了，直接忽略
        let mut ticker = time::interval(self.poll_interval);
        ticker.set_missed_tick_behavior(time::MissedTickBehavior::Skip);

        // 是否已经开始关闭
        let mut shutting_down = false;
        // 是否发生了导致整个manager不能继续工作的错误
        let mut fatal_error = None;

        loop {
            if !shutting_down && self.shutdown.is_cancelled() {
                shutting_down = true;
                cancel_running(&running_tokens);
            }
            // 如果没有进入关闭状态，调用fill_workers出现失败
            if !shutting_down
                && let Err(error) = self
                    .fill_workers(&mut workers, &mut running_tokens, &mut worker_tasks)
                    .await
            {
                fatal_error = Some(error);
                shutting_down = true;
                // 通知所有运行任务取消
                cancel_running(&running_tokens);
            }
            // 只有已经准备关闭和所有worker已经退出，才退出循环
            if shutting_down && workers.is_empty() {
                break;
            }

            tokio::select! {
                _ = self.shutdown.cancelled(), if !shutting_down => {
                    shutting_down = true;
                    cancel_running(&running_tokens);
                }
                // 等待命令；如果进入关闭状态，不再接受命令
                command = self.command_rx.recv(), if !shutting_down => {
                    match command {
                        Some(ManagerCommand::Wake) => {
                          // 自身不需要执行任务，只是让等待的select立即返回，然后进行下一轮fill_workers
                        }
                        Some(ManagerCommand::Pause { id, reply }) => {
                            // 先修改数据库状态
                            let result = self.repository.pause_download(id).await;
                            // 如果数据库修改成功，获取对应令牌，通知当前worker退出
                            if matches!(result, Ok(true))
                                && let Some(token) = running_tokens.get(&id)
                            {
                                token.cancel();
                            }
                            // 把数据库处理结果返回调用方，忽略错误，因为调用方可能已经断开
                            let _ = reply.send(result.map_err(ManagerError::from));
                        }
                        Some(ManagerCommand::Resume { id, reply }) => {
                            // 恢复下载，不用做其它动作，下一轮循环会处理
                            let result = self.repository.resume_download(id).await;
                            let _ = reply.send(result.map_err(ManagerError::from));
                        }
                        Some(ManagerCommand::Retry { id, reply }) => {
                            let result = self.repository.retry_download(id).await;
                            let _ = reply.send(result.map_err(ManagerError::from));
                        }
                        Some(ManagerCommand::Cancel { id, reply }) => {
                            let result = self.service.cancel_download(id).await;
                            if matches!(result, Ok(true)) {
                                if let Some(token) = running_tokens.get(&id) {
                                    // 等待文件句柄关闭，并处理写标签期间生成的文件。
                                    cleanup_after_exit.insert(id);
                                    token.cancel();
                                } else {
                                    self.finish_cancellation(id).await;
                                }
                            }
                            let _ = reply.send(result.map_err(ManagerError::from));
                        }
                        Some(ManagerCommand::Delete { id, reply }) => {
                            let result = if running_tokens.contains_key(&id) {
                                Ok(false)
                            } else {
                                self.service.delete_download(id).await.map_err(|error| match error {
                                    ServiceError::Database(error) => ManagerError::Database(error),
                                    error => ManagerError::DeleteDownload(error),
                                })
                            };
                            let _ = reply.send(result);
                        }
                        None => {
                            // 所有 handle 都被销毁，导致通道关闭。
                            // 进入关闭状态，通知任务取消
                            shutting_down = true;
                            cancel_running(&running_tokens);
                        }
                    }
                }
                // worker；只有当前worker存在，才启用这个分支
                joined = workers.join_next_with_id(), if !workers.is_empty() => {
                    if let Some(outcome) = &joined {
                        let worker_id = match outcome {
                            Ok((worker_id, _)) => *worker_id,
                            Err(error) => error.id(),
                        };
                        if let Some(&(id, _)) = worker_tasks.get(&worker_id)
                            && cleanup_after_exit.remove(&id)
                        {
                            self.finish_cancellation(id).await;
                        }
                    }
                    // Option<Result<(tokio_task_id, returned_value), JoinError>>
                    match joined {
                        // worker成功完成
                        Some(Ok((task_id, (id, Ok(()))))) => {
                            // 清理两张内存表: 任务表和取消令牌表
                            worker_tasks.remove(&task_id);
                            running_tokens.remove(&id);
                        }
                        // worker正常返回，但是service返回错误
                        Some(Ok((task_id, (id, Err(error))))) => {
                            // 移除取消令牌
                            running_tokens.remove(&id);
                            tracing::error!(
                                task_id = id,
                                error = %error,
                                "任务执行失败"
                            );
                            // 移除当前任务，然后重试任务
                            if let Some((_, version)) = worker_tasks.remove(&task_id)
                                && let Err(database_error) = self.repository
                                    .recover_worker(id, version, &error.to_string())
                                    .await
                            {
                                // 重试任务失败，记录错误，进入关闭状态
                                fatal_error = Some(database_error.into());
                                shutting_down = true;
                                cancel_running(&running_tokens);
                            }
                        }
                        // worker异常终止
                        Some(Err(error)) => {
                            let task_id = error.id();
                            // 移除任务，并通过task_id查对应的download_id+version
                            if let Some((id, version)) = worker_tasks.remove(&task_id) {
                                // 移除取消令牌
                                running_tokens.remove(&id);
                                tracing::error!(task_id = id, error = %error, "Worker 异常退出");
                                // 重试任务
                                if let Err(database_error) = self.repository
                                    .recover_worker(id, version, &format!("Worker 异常退出: {error}"))
                                    .await
                                {
                                    fatal_error = Some(database_error.into());
                                    shutting_down = true;
                                    cancel_running(&running_tokens);
                                }
                            } else {
                                // 查不到，记录错误
                                tracing::error!(error = %error, "未知 Worker 异常退出");
                            }
                        }
                        None => {}
                    }
                }
                // 定时器
                _ = ticker.tick(), if !shutting_down => {
                    // 重启后继续清理中断的取消操作，也重试之前失败的清理。
                    match self.repository.cancelling_downloads().await {
                        Ok(ids) => {
                            for id in ids {
                                if !running_tokens.contains_key(&id) {
                                    self.finish_cancellation(id).await;
                                }
                            }
                        }
                        Err(error) => tracing::warn!(%error, "查询待清理的下载任务失败"),
                    }
                }
            }
        }

        // 如果是致命错误导致错误关闭，返回错误
        if let Some(error) = fatal_error {
            return Err(error);
        }

        // 正常取消路径会由service回退状态；这里兜底恢复异常遗留的中间状态
        self.repository.recover_interrupted().await?;
        Ok(())
    }

    async fn finish_cancellation(&self, id: i64) {
        if let Err(error) = self.service.finish_cancellation(id).await {
            tracing::warn!(task_id = id, %error, "清理取消任务失败");
        }
    }

    // 给workers分配任务，控制并发数量
    async fn fill_workers(
        &self,
        workers: &mut JoinSet<(i64, Result<(), ServiceError>)>,
        running_tokens: &mut HashMap<i64, CancellationToken>,
        worker_tasks: &mut HashMap<Id, (i64, i64)>,
    ) -> Result<(), ServiceError> {
        // 检查并发槽位
        while workers.len() < self.max_concurrent && !self.shutdown.is_cancelled() {
            // 从数据库领取任务
            let running_ids = running_tokens.keys().copied().collect::<Vec<_>>();
            let Some(task) = self.repository.claim_next(&running_ids).await? else {
                break;
            };

            let id = task.id;
            let version = task.version;
            let service = Arc::clone(&self.service);
            // 创建取消令牌
            let cancellation = CancellationToken::new();
            running_tokens.insert(id, cancellation.clone());

            // 启动worker
            let abort_handle = workers.spawn(async move {
                let result = service.execute_claimed(task, cancellation).await;
                (id, result)
            });
            worker_tasks.insert(abort_handle.id(), (id, version));
        }

        Ok(())
    }
}

fn cancel_running(running_tokens: &HashMap<i64, CancellationToken>) {
    for token in running_tokens.values() {
        token.cancel();
    }
}

impl ManagerHandle {
    pub async fn enqueue_download(
        &self,
        request: CreateDownloadRequest,
    ) -> Result<Option<i64>, ServiceError> {
        let id = self.service.create_download(request).await?;
        if id.is_some()
            && let Err(mpsc::error::TrySendError::Closed(_)) =
                self.command_tx.try_send(ManagerCommand::Wake)
        {
            tracing::warn!("任务已入队，下载管理器已停止");
        }
        Ok(id)
    }

    pub async fn pause(&self, id: i64) -> Result<bool, ManagerError> {
        self.request(|reply| ManagerCommand::Pause { id, reply })
            .await
    }

    pub async fn resume(&self, id: i64) -> Result<bool, ManagerError> {
        self.request(|reply| ManagerCommand::Resume { id, reply })
            .await
    }

    pub async fn cancel(&self, id: i64) -> Result<bool, ManagerError> {
        self.request(|reply| ManagerCommand::Cancel { id, reply })
            .await
    }

    pub async fn retry(&self, id: i64) -> Result<bool, ManagerError> {
        self.request(|reply| ManagerCommand::Retry { id, reply })
            .await
    }

    pub async fn delete(&self, id: i64) -> Result<bool, ManagerError> {
        self.request(|reply| ManagerCommand::Delete { id, reply })
            .await
    }

    async fn request(
        &self,
        command: impl FnOnce(CommandReply) -> ManagerCommand,
    ) -> Result<bool, ManagerError> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.command_tx
            .send(command(reply_tx))
            .await
            .map_err(|_| ManagerError::ManagerStopped)?;
        reply_rx.await.map_err(|_| ManagerError::ManagerStopped)?
    }

    // Shutdown must bypass the bounded command queue, even if it is full.
    pub fn shutdown(&self) {
        self.shutdown.cancel();
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::HashMap, sync::Arc, time::Duration};

    use crate::domain::music::Metadata;
    use tokio::task::JoinSet;
    use tokio_util::sync::CancellationToken;

    use super::{Manager, ManagerCommand, ManagerHandle};
    use crate::{
        db,
        domain::Service,
        domain::download::transfer::Downloader,
        domain::download::{CreateDownloadRequest, tagging::Embedder},
        domain::error::ServiceError,
    };

    async fn fixture(
        directory: impl Into<std::path::PathBuf>,
    ) -> (Manager, ManagerHandle, db::Repository) {
        let pool = db::connect_memory().await.unwrap();
        let repository = db::Repository::new(pool);
        let client = reqwest::Client::new();
        let service = Arc::new(Service::new(
            repository.clone(),
            HashMap::new(),
            Downloader::new(client, directory, 1024),
            reqwest::Client::new(),
            Embedder::new(Duration::from_secs(30)).unwrap(),
        ));
        let (manager, handle) = Manager::new(repository.clone(), service, 2);
        (manager, handle, repository)
    }

    fn metadata() -> Metadata {
        Metadata {
            name: "song".to_owned(),
            artists: vec!["artist".to_owned()],
            album: String::new(),
            album_artist: String::new(),
            date: String::new(),
            cover_url: String::new(),
            track_number: String::new(),
            disc_number: String::new(),
        }
    }

    #[tokio::test]
    async fn enqueue_wakes_the_manager_only_when_a_task_enters_the_queue() {
        let (service, _, repository) = crate::domain::music::service::tests::fixture().await;
        let (mut manager, handle) = Manager::new(repository.clone(), Arc::new(service), 1);
        let request = CreateDownloadRequest {
            provider: "test".to_owned(),
            track_id: "1".to_owned(),
            name: "song".to_owned(),
            artists: vec!["artist".to_owned()],
            album: String::new(),
            album_artist: String::new(),
            date: String::new(),
            cover_url: String::new(),
            track_number: String::new(),
            disc_number: String::new(),
        };

        let id = handle
            .enqueue_download(request.clone())
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(
            manager.command_rx.try_recv(),
            Ok(ManagerCommand::Wake)
        ));
        assert!(repository.get_download(id).await.unwrap().is_some());

        assert_eq!(
            handle.enqueue_download(request.clone()).await.unwrap(),
            None
        );
        assert!(manager.command_rx.is_empty());

        assert!(repository.cancel_download(id).await.unwrap());
        assert_eq!(
            handle.enqueue_download(request.clone()).await.unwrap(),
            None
        );
        assert!(manager.command_rx.is_empty());
        manager.service.finish_cancellation(id).await.unwrap();
        let new_id = handle.enqueue_download(request).await.unwrap().unwrap();
        assert!(new_id > id);
        assert!(matches!(
            manager.command_rx.try_recv(),
            Ok(ManagerCommand::Wake)
        ));
    }

    #[tokio::test]
    async fn resume_and_retry_schedule_workers_without_an_extra_wake() {
        use crate::domain::download::Status;

        let directory = tempfile::tempdir().unwrap();
        let (mut manager, handle, repository) = fixture(directory.path()).await;
        manager.poll_interval = Duration::from_secs(3600);
        let resumed = repository
            .add_download("missing", "1", &metadata())
            .await
            .unwrap()
            .unwrap();
        let retried = repository
            .add_download("missing", "2", &metadata())
            .await
            .unwrap()
            .unwrap();
        repository.pause_download(resumed).await.unwrap();
        let worker = repository.claim_next(&[]).await.unwrap().unwrap();
        assert_eq!(worker.id, retried);
        assert!(
            repository
                .mark_failed(retried, worker.version, "failure")
                .await
                .unwrap()
        );
        let mut changed = repository.download_events().subscribe();
        let task = tokio::spawn(manager.run());

        assert!(handle.resume(resumed).await.unwrap());
        assert!(handle.retry(retried).await.unwrap());
        // The missing provider makes a claimed worker fail without any network or file IO.
        tokio::time::timeout(Duration::from_secs(1), async {
            loop {
                if repository
                    .get_download(resumed)
                    .await
                    .unwrap()
                    .unwrap()
                    .status
                    == Status::Failed
                    && repository
                        .get_download(retried)
                        .await
                        .unwrap()
                        .unwrap()
                        .status
                        == Status::Failed
                {
                    break;
                }
                changed.recv().await.unwrap();
            }
        })
        .await
        .expect("commands should immediately schedule both workers");
        handle.shutdown();
        task.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn cancellation_removes_task_and_temporary_files_after_restart() {
        let directory = tempfile::tempdir().unwrap();
        let (manager, handle, repository) = fixture(directory.path()).await;
        let id = repository
            .add_download("missing", "1", &metadata())
            .await
            .unwrap()
            .unwrap();
        let temporary = directory.path().join(format!(".download-{id}.part"));
        tokio::fs::write(&temporary, b"partial").await.unwrap();
        repository.cancel_download(id).await.unwrap();
        let mut events = repository.download_events().subscribe();
        let task = tokio::spawn(manager.run());
        tokio::time::timeout(Duration::from_secs(1), events.recv())
            .await
            .unwrap()
            .unwrap();
        assert!(repository.get_download(id).await.unwrap().is_none());
        assert!(!temporary.exists());
        handle.shutdown();
        task.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn shutdown_bypasses_a_full_command_queue() {
        let (manager, handle, _) = fixture(std::env::temp_dir()).await;
        for _ in 0..handle.command_tx.max_capacity() {
            handle.command_tx.try_send(ManagerCommand::Wake).unwrap();
        }
        assert_eq!(handle.command_tx.capacity(), 0);
        handle.shutdown();
        tokio::time::timeout(Duration::from_secs(1), manager.run())
            .await
            .expect("shutdown must not wait for command queue capacity")
            .unwrap();
    }

    #[tokio::test]
    async fn delete_keeps_the_record_when_temporary_file_cleanup_fails() {
        let directory = tempfile::tempdir().unwrap();
        let (manager, handle, repository) = fixture(directory.path()).await;
        let id = repository
            .add_download("missing", "1", &metadata())
            .await
            .unwrap()
            .unwrap();
        let worker = repository.claim_next(&[]).await.unwrap().unwrap();
        assert!(
            repository
                .mark_failed(id, worker.version, "failure")
                .await
                .unwrap()
        );
        let temporary = directory.path().join(format!(".download-{id}.part"));
        tokio::fs::create_dir(&temporary).await.unwrap();
        let task = tokio::spawn(manager.run());

        assert!(matches!(
            handle.delete(id).await,
            Err(crate::domain::error::ManagerError::DeleteDownload(_))
        ));
        assert!(repository.get_download(id).await.unwrap().is_some());
        tokio::fs::remove_dir(&temporary).await.unwrap();
        tokio::fs::write(&temporary, b"partial").await.unwrap();
        assert!(handle.delete(id).await.unwrap());
        assert!(repository.get_download(id).await.unwrap().is_none());
        assert!(!temporary.exists());

        handle.shutdown();
        task.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn fill_workers_does_not_spawn_a_second_worker_for_the_same_task() {
        let (manager, _handle, repository) = fixture(std::env::temp_dir()).await;
        let metadata = metadata();
        let running_id = repository
            .add_download("kuwo", "1", &metadata)
            .await
            .unwrap()
            .unwrap();
        let next_id = repository
            .add_download("kuwo", "2", &metadata)
            .await
            .unwrap()
            .unwrap();

        let mut workers = JoinSet::<(i64, Result<(), ServiceError>)>::new();
        let old_worker = workers.spawn(async move { std::future::pending().await });
        let mut running_tokens = HashMap::from([(running_id, CancellationToken::new())]);
        let mut worker_tasks = HashMap::from([(old_worker.id(), (running_id, 0))]);

        manager
            .fill_workers(&mut workers, &mut running_tokens, &mut worker_tasks)
            .await
            .unwrap();

        assert!(running_tokens.contains_key(&running_id));
        assert!(running_tokens.contains_key(&next_id));

        workers.abort_all();
        while workers.join_next().await.is_some() {}
    }
}
