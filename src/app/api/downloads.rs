use std::time::Duration;

use futures_util::{StreamExt, stream};
use serde::Deserialize;
use tokio::sync::broadcast::error::RecvError;
use topcoat::{
    Result,
    context::Cx,
    router::{
        StatusCode,
        content::{
            Json,
            sse::{Event, KeepAlive, Sse},
        },
        header, parse_query_params,
        response::{IntoResponse, Response},
        route,
    },
};

use super::{ApiError, state};
use crate::domain::{
    download::{DownloadAction, DownloadCategory, DownloadCursor, DownloadEvent},
    error::ServiceError,
};

const DEFAULT_LIST_LIMIT: i64 = 20;

#[derive(Deserialize)]
struct ListQuery {
    category: Option<DownloadCategory>,
    limit: Option<i64>,
    before_id: Option<i64>,
    before_time: Option<String>,
}

#[route(GET)]
pub(super) async fn list(cx: &Cx) -> Result<Response> {
    let query: ListQuery = match parse_query_params(cx) {
        Ok(query) => query,
        Err(error) => {
            return ApiError::from(ServiceError::InvalidRequest(error.to_string()))
                .into_response(cx);
        }
    };
    let category = query.category.unwrap_or(DownloadCategory::Active);
    let before = match (query.before_id, query.before_time) {
        (Some(id), Some(sort_time))
            if id > 0
                && sort_time.len() <= 32
                && (category != DownloadCategory::Queue
                    || matches!(sort_time.as_str(), "0" | "1")) =>
        {
            Some(DownloadCursor { id, sort_time })
        }
        (None, None) => None,
        _ => {
            return ApiError::from(ServiceError::InvalidRequest(
                "无效的下载列表游标".to_owned(),
            ))
            .into_response(cx);
        }
    };
    let snapshot = state(cx)
        .service
        .download_snapshot(category, before, query.limit.unwrap_or(DEFAULT_LIST_LIMIT))
        .await;
    match snapshot {
        Ok(snapshot) => ([(header::CACHE_CONTROL, "no-store")], Json(snapshot)).into_response(cx),
        Err(error) => ApiError::from(error).into_response(cx),
    }
}

#[derive(Deserialize)]
struct EventsQuery {
    #[serde(default)]
    detail: bool,
}

#[route(GET "./events")]
pub(super) async fn events(cx: &Cx) -> Result<Response> {
    let EventsQuery { detail } = match parse_query_params(cx) {
        Ok(query) => query,
        Err(error) => {
            return ApiError::from(ServiceError::InvalidRequest(error.to_string()))
                .into_response(cx);
        }
    };
    let state = state(cx);
    let subscription = (state.download_events.subscribe(), state.shutdown.clone());
    let updates = stream::unfold(subscription, move |(mut events, shutdown)| async move {
        let next = tokio::select! {
            _ = shutdown.cancelled() => return None,
            event = events.recv() => event,
        };
        let frame = match next {
            Ok(DownloadEvent::Progress {
                id,
                version,
                downloaded_bytes,
                total_bytes,
            }) if detail => Event::new()
                .event("progress")
                .json_data(&serde_json::json!({
                    "id": id,
                    "version": version,
                    "downloaded_bytes": downloaded_bytes,
                    "total_bytes": total_bytes,
                })),
            Ok(DownloadEvent::Progress { id, .. }) => Event::new().event("progress").json_data(&id),
            Ok(DownloadEvent::Changed { .. }) => Ok(Event::new().event("tasks_changed").data("{}")),
            Err(RecvError::Lagged(_)) => Ok(Event::new().event("resync").data("{}")),
            Err(RecvError::Closed) => return None,
        };
        Some((frame, (events, shutdown)))
    });
    let ready = stream::once(async { Ok(Event::new().event("ready").data("{}")) });
    let mut response = Sse::new(ready.chain(updates))
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
        .into_response(cx)?;
    response
        .headers_mut()
        .insert("x-accel-buffering", header::HeaderValue::from_static("no"));
    Ok(response)
}

#[derive(Deserialize)]
pub(super) struct ActionRequest {
    id: i64,
    action: DownloadAction,
}

#[route(POST "./actions")]
pub(super) async fn action(cx: &Cx, Json(request): Json<ActionRequest>) -> Result<Response> {
    let state = state(cx);
    let id = request.id;
    let changed = match request.action {
        DownloadAction::Pause => state.manager.pause(id).await.map_err(ApiError::from),
        DownloadAction::Resume => state.manager.resume(id).await.map_err(ApiError::from),
        DownloadAction::Cancel => state.manager.cancel(id).await.map_err(ApiError::from),
        DownloadAction::Retry => state.manager.retry(id).await.map_err(ApiError::from),
        DownloadAction::Delete => state.manager.delete(id).await.map_err(ApiError::from),
    };
    match changed {
        Ok(true) => StatusCode::NO_CONTENT.into_response(cx),
        Ok(false) => {
            let (status, message) = match state.service.get_download(id).await {
                Ok(Some(_)) => (StatusCode::CONFLICT, "任务状态已变化，请查看最新状态"),
                Ok(None) => (StatusCode::NOT_FOUND, "任务不存在或已删除"),
                Err(error) => return ApiError::from(error).into_response(cx),
            };
            (status, Json(serde_json::json!({ "error": message }))).into_response(cx)
        }
        Err(error) => error.into_response(cx),
    }
}
