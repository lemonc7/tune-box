use axum::{
    body::Body as AxumBody,
    http::{StatusCode, header},
    response::{IntoResponse, Response as AxumResponse},
};
use garde::Validate;
use serde::Serialize;
use topcoat::{
    Result,
    context::Cx,
    router::{Body, query_params, request::headers, response::Response, route},
};

use crate::{
    app::{error::ApiError, service},
    domain::{error::ServiceError, validation::non_blank},
};

#[topcoat::router::query_params(error = bad_request)]
#[derive(Debug, Clone, Serialize, Validate, PartialEq, Eq)]
pub(in crate::app) struct PreviewRequest {
    #[garde(custom(non_blank))]
    pub provider: String,
    // track_id 会拼进上游解析地址，限制长度避免构造出超长请求。
    #[garde(custom(non_blank), length(max = 64))]
    pub track_id: String,
}

#[route(GET)]
pub(in crate::app) async fn stream_preview(cx: &Cx) -> Result<Response> {
    let request = query_params::<PreviewRequest>(cx)?;
    Ok(preview_response(cx, request).await.map(Body::new))
}

async fn preview_response(cx: &Cx, request: &PreviewRequest) -> AxumResponse {
    if let Err(error) = request.validate() {
        return ApiError::from(ServiceError::InvalidRequest(error.to_string())).into_response();
    }

    let range = headers(cx)
        .get(header::RANGE)
        .and_then(|value| value.to_str().ok());
    let upstream = match service(cx)
        .preview(&request.provider, &request.track_id, range)
        .await
    {
        Ok(response) => response,
        Err(error) => return ApiError::from(error).into_response(),
    };

    let status = upstream.status();
    if status != StatusCode::OK && status != StatusCode::PARTIAL_CONTENT {
        tracing::warn!(%status, "试听资源服务器返回错误状态");
        return (StatusCode::BAD_GATEWAY, "试听资源暂时不可用").into_response();
    }

    let upstream_headers = upstream.headers().clone();
    let mut response = AxumResponse::new(AxumBody::from_stream(upstream.bytes_stream()));
    *response.status_mut() = status;
    for name in [
        header::CONTENT_TYPE,
        header::CONTENT_LENGTH,
        header::CONTENT_RANGE,
        header::ACCEPT_RANGES,
        header::ETAG,
        header::LAST_MODIFIED,
        header::CACHE_CONTROL,
    ] {
        if let Some(value) = upstream_headers.get(&name) {
            response.headers_mut().insert(name, value.clone());
        }
    }
    response
}
