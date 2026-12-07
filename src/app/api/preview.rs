use garde::Validate;
use serde::Serialize;
use topcoat::{
    Result,
    context::Cx,
    router::{
        Body, StatusCode, header, query_params,
        request::headers,
        response::{IntoResponse, Response},
        route,
    },
};

use crate::{
    domain::{error::ServiceError, validation::non_blank},
    web::{ApiError, state},
};

#[topcoat::router::query_params(error = bad_request)]
#[derive(Debug, Clone, Serialize, Validate, PartialEq, Eq)]
pub(crate) struct PreviewRequest {
    #[garde(custom(non_blank))]
    pub provider: String,
    // track_id 会拼进上游解析地址，限制长度避免构造出超长请求。
    #[garde(custom(non_blank), length(max = 64))]
    pub track_id: String,
}

#[route(GET)]
pub(crate) async fn stream_preview(cx: &Cx) -> Result<Response> {
    let request = query_params::<PreviewRequest>(cx)?;
    if let Err(error) = request.validate() {
        return ApiError::from(ServiceError::InvalidRequest(error.to_string())).into_response(cx);
    }

    let range = headers(cx)
        .get(header::RANGE)
        .and_then(|value| value.to_str().ok());
    let upstream = match state(cx)
        .service
        .preview(&request.provider, &request.track_id, range)
        .await
    {
        Ok(response) => response,
        Err(error) => return ApiError::from(error).into_response(cx),
    };

    let status = upstream.status();
    if status != StatusCode::OK && status != StatusCode::PARTIAL_CONTENT {
        tracing::warn!(%status, "试听资源服务器返回错误状态");
        return (StatusCode::BAD_GATEWAY, "试听资源暂时不可用").into_response(cx);
    }

    Ok(forward_audio(upstream))
}

fn forward_audio(mut upstream: reqwest::Response) -> Response {
    let status = upstream.status();
    let mut headers = std::mem::take(upstream.headers_mut());
    let body = reqwest::Body::wrap_stream(upstream.bytes_stream());
    let mut response = Response::new(Body::new(body));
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
        if let Some(value) = headers.remove(&name) {
            response.headers_mut().insert(name, value);
        }
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use topcoat::router::to_bytes;

    #[tokio::test]
    async fn forwards_partial_audio_with_only_supported_headers() {
        let upstream = Response::builder()
            .status(StatusCode::PARTIAL_CONTENT)
            .header(header::CONTENT_TYPE, "audio/mpeg")
            .header(header::CONTENT_RANGE, "bytes 0-2/9")
            .header(header::SET_COOKIE, "upstream=1")
            .body("mp3")
            .unwrap();
        let response = forward_audio(upstream.into());

        assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(response.headers()[header::CONTENT_TYPE], "audio/mpeg");
        assert_eq!(response.headers()[header::CONTENT_RANGE], "bytes 0-2/9");
        assert!(!response.headers().contains_key(header::SET_COOKIE));
        assert_eq!(to_bytes(response.into_body(), 16).await.unwrap(), "mp3");
    }
}
