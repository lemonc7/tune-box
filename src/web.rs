use std::{sync::Arc, time::Duration};

use serde::Serialize;
use tokio_util::sync::CancellationToken;
use topcoat::{
    Result,
    context::{Cx, context},
    router::{
        StatusCode,
        content::Json,
        response::{IntoResponse, Response},
    },
};

use crate::domain::{
    Service,
    download::{events::DownloadEvents, manager::ManagerHandle},
    error::{ManagerError, ProviderError, ServiceError},
};

pub(crate) struct AppState {
    pub(crate) service: Arc<Service>,
    pub(crate) manager: ManagerHandle,
    pub(crate) download_events: DownloadEvents,
    pub(crate) request_timeout: Duration,
    pub(crate) shutdown: CancellationToken,
}

pub(crate) fn state(cx: &Cx) -> &AppState {
    context(cx)
}

#[derive(Debug)]
pub(crate) struct ApiError {
    status: StatusCode,
    message: String,
}

#[derive(Serialize)]
struct ErrorBody {
    error: String,
}

impl ApiError {
    pub(crate) fn message(&self) -> &str {
        &self.message
    }
}

impl IntoResponse for ApiError {
    fn into_response(self, cx: &Cx) -> Result<Response> {
        (
            self.status,
            Json(ErrorBody {
                error: self.message,
            }),
        )
            .into_response(cx)
    }
}

impl From<ServiceError> for ApiError {
    fn from(error: ServiceError) -> Self {
        let (status, message) = match &error {
            ServiceError::InvalidRequest(_)
            | ServiceError::InvalidProvider
            | ServiceError::Provider(ProviderError::InvalidArgument(_)) => {
                (StatusCode::BAD_REQUEST, error.to_string())
            }
            ServiceError::InvalidState { .. } | ServiceError::Interrupted => {
                (StatusCode::CONFLICT, error.to_string())
            }
            ServiceError::Provider(
                ProviderError::Network(_)
                | ProviderError::Parse(_)
                | ProviderError::InvalidResponse(_),
            ) => (
                StatusCode::BAD_GATEWAY,
                "上游音乐服务调用暂时不可用".to_owned(),
            ),
            _ => (
                StatusCode::INTERNAL_SERVER_ERROR,
                "服务器内部错误".to_owned(),
            ),
        };

        if status == StatusCode::BAD_GATEWAY {
            tracing::warn!(?error, response_code = status.as_u16(), "上游服务请求失败");
        } else if status.is_server_error() {
            tracing::error!(?error, response_code = status.as_u16(), "API 执行失败");
        } else {
            tracing::debug!(%error, response_code = status.as_u16(), "API 拒绝请求");
        }

        Self { status, message }
    }
}

impl From<ManagerError> for ApiError {
    fn from(error: ManagerError) -> Self {
        tracing::error!(?error, "下载管理器请求失败");
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            message: match error {
                ManagerError::DeleteDownload(_) => error.to_string(),
                _ => "下载管理器错误".to_owned(),
            },
        }
    }
}
