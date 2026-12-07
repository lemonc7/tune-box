use topcoat::{Result, context::Cx, runtime::procedure};

use crate::web::{error::ApiError, manager, service};

use super::{CreateDownloadRequest, DownloadAction};

#[procedure]
pub(crate) async fn create_download(cx: &Cx, request: CreateDownloadRequest) -> Result<String> {
    let created = match service(cx).create_download(request).await {
        Ok(created) => created,
        Err(error) => return Ok(ApiError::from(error).message().to_owned()),
    };

    if let Some(id) = created {
        if let Err(error) = manager(cx).wake().await {
            return Ok(ApiError::from(error).message().to_owned());
        }
        tracing::info!(task_id = id, "下载任务已加入队列");
        Ok("已加入下载队列".to_owned())
    } else {
        Ok("下载任务已存在".to_owned())
    }
}

#[procedure]
pub(crate) async fn change_download(cx: &Cx, id: i64, action: String) -> Result<String> {
    let action = match action.as_str() {
        "pause" => DownloadAction::Pause,
        "resume" => DownloadAction::Resume,
        "cancel" => DownloadAction::Cancel,
        "retry" => DownloadAction::Retry,
        "delete" => DownloadAction::Delete,
        _ => return Ok("不支持的下载任务操作".to_owned()),
    };

    let changed = match action {
        DownloadAction::Pause => manager(cx).pause(id).await.map_err(ApiError::from),
        DownloadAction::Resume => manager(cx).resume(id).await.map_err(ApiError::from),
        DownloadAction::Cancel => manager(cx).cancel(id).await.map_err(ApiError::from),
        DownloadAction::Retry => manager(cx).retry(id).await.map_err(ApiError::from),
        DownloadAction::Delete => service(cx)
            .delete_download(id)
            .await
            .map_err(ApiError::from),
    };
    let changed = match changed {
        Ok(changed) => changed,
        Err(error) => return Ok(error.message().to_owned()),
    };

    if !changed {
        return Ok("任务不存在或当前状态不允许该操作".to_owned());
    }
    tracing::info!(task_id = id, ?action, "下载任务操作已完成");
    Ok("操作已完成".to_owned())
}
