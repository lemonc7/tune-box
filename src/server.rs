mod transport;

use std::{net::SocketAddr, sync::Arc, time::Duration};

use crate::{
    backend::Backend,
    config::{Config, load_config},
    error::ServiceError,
    events::DownloadEvents,
    manager::{Manager, ManagerHandle},
    mcp::MusicMcp,
    request::PreviewRequest,
    service::Service,
};
use axum::{
    Router,
    body::Body,
    extract::{Query, State},
    http::{HeaderMap, Request, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
};
use futures_util::StreamExt;
use garde::Validate;
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
};
use subtle::ConstantTimeEq;
use tokio::{net::TcpListener, signal};
use tokio_util::sync::CancellationToken;
use topcoat::router::tower::TowerService;
use tower::{ServiceBuilder, limit::ConcurrencyLimitLayer};
use tower_http::{
    catch_panic::CatchPanicLayer,
    request_id::{MakeRequestUuid, PropagateRequestIdLayer, RequestId, SetRequestIdLayer},
    timeout::TimeoutLayer,
    trace::{DefaultOnRequest, DefaultOnResponse, TraceLayer},
};

use crate::api_error::ApiError;

const HTTP_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(10);
const MANAGER_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone)]
struct McpAuthToken(Arc<str>);

pub async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let config = load_config("./config/config.toml")?;
    let Backend {
        pool,
        service,
        manager,
        manager_handle,
        download_events,
    } = Backend::new(&config).await?;

    let result = serve(&config, service, manager, manager_handle, download_events).await;

    tracing::info!("正在关闭数据库连接池");
    pool.close().await;
    tracing::info!("数据库连接池已关闭");

    result?;
    tracing::info!("服务器已关闭");
    Ok(())
}

async fn serve(
    config: &Config,
    service: Arc<Service>,
    manager: Manager,
    manager_handle: ManagerHandle,
    download_events: DownloadEvents,
) -> Result<(), Box<dyn std::error::Error>> {
    let shutdown = CancellationToken::new();

    let mcp_config = StreamableHttpServerConfig::default()
        .disable_allowed_hosts()
        .with_json_response(true)
        .with_cancellation_token(shutdown.clone());
    let mcp_service = Arc::clone(&service);
    let mcp_manager = manager_handle.clone();
    let mcp: StreamableHttpService<MusicMcp, LocalSessionManager> = StreamableHttpService::new(
        move || Ok(MusicMcp::new(Arc::clone(&mcp_service), mcp_manager.clone())),
        Default::default(),
        mcp_config,
    );
    let authenticated_mcp = ServiceBuilder::new()
        .layer(middleware::from_fn_with_state(
            McpAuthToken(Arc::from(config.server.mcp_token.as_str())),
            require_mcp_token,
        ))
        .service(mcp);

    let request_timeout = Duration::from_secs(config.server.request_timeout);
    let http_layers = ServiceBuilder::new()
        .layer(SetRequestIdLayer::x_request_id(MakeRequestUuid))
        .layer(
            TraceLayer::new_for_http()
                .make_span_with(|request: &Request<Body>| {
                    let request_id = request
                        .extensions()
                        .get::<RequestId>()
                        .and_then(|id| id.header_value().to_str().ok())
                        .unwrap_or("unknown");
                    tracing::info_span!(
                        "http_request",
                        request_id,
                        method = %request.method(),
                        uri = %request.uri(),
                    )
                })
                .on_request(DefaultOnRequest::new().level(tracing::Level::INFO))
                .on_response(DefaultOnResponse::new().level(tracing::Level::INFO)),
        )
        .layer(PropagateRequestIdLayer::x_request_id())
        .layer(ConcurrencyLimitLayer::new(
            config.server.max_http_concurrent,
        ))
        .layer(CatchPanicLayer::new());

    let topcoat = crate::app::router(
        Arc::clone(&service),
        manager_handle.clone(),
        download_events,
        request_timeout,
        shutdown.clone(),
    );
    let timed_router = Router::new()
        .route("/api/preview", get(stream_preview))
        .nest_service("/mcp", authenticated_mcp)
        .fallback_service(TowerService::new(topcoat))
        .layer(TimeoutLayer::with_status_code(
            StatusCode::GATEWAY_TIMEOUT,
            request_timeout,
        ));
    let router = Router::new()
        .merge(timed_router)
        .with_state(service)
        .layer(http_layers)
        .layer(middleware::from_fn_with_state(
            shutdown.clone(),
            cancel_on_shutdown,
        ));

    let address = server_address(config.server.port)?;
    let listener =
        transport::ShutdownListener::new(TcpListener::bind(address).await?, shutdown.clone());
    tracing::info!(%address, "服务器已启动");

    let server_shutdown = shutdown.clone();
    let mut server_task = tokio::spawn(async move {
        axum::serve(listener, router)
            .with_graceful_shutdown(server_shutdown.cancelled_owned())
            .await
    });
    let mut manager_task = tokio::spawn(manager.run());

    tokio::select! {
        _ = shutdown_signal() => {
            tracing::info!("收到关闭信号");
            shutdown.cancel();
            manager_handle.shutdown();

            let (server_result, manager_result) = tokio::join!(
                wait_for_http_server(&mut server_task),
                wait_for_manager(&mut manager_task),
            );
            server_result?;
            manager_result?;
        }
        server_result = &mut server_task => {
            tracing::warn!("HTTP 服务已经停止");
            shutdown.cancel();
            manager_handle.shutdown();
            // Always join the manager before propagating a server error.
            let manager_result = wait_for_manager(&mut manager_task).await;
            server_result??;
            manager_result?;
        }
        manager_result = &mut manager_task => {
            tracing::error!("下载管理器意外终止");
            shutdown.cancel();
            wait_for_http_server(&mut server_task).await?;
            manager_result??;
            return Err("下载管理器意外终止".into());
        }
    }

    Ok(())
}

/// Graceful shutdown must also end pending handlers and streaming response bodies.
async fn cancel_on_shutdown(
    State(shutdown): State<CancellationToken>,
    request: Request<Body>,
    next: Next,
) -> Response {
    let response = tokio::select! {
        biased;
        _ = shutdown.cancelled() => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        response = next.run(request) => response,
    };
    response.map(|body| {
        Body::from_stream(
            body.into_data_stream()
                .take_until(shutdown.cancelled_owned()),
        )
    })
}

async fn stream_preview(
    State(service): State<Arc<Service>>,
    headers: HeaderMap,
    Query(request): Query<PreviewRequest>,
) -> Response {
    if let Err(error) = request.validate() {
        return ApiError::from(ServiceError::InvalidRequest(error.to_string())).into_response();
    }

    let range = headers
        .get(header::RANGE)
        .and_then(|value| value.to_str().ok());
    let upstream = match service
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
    let mut response = Response::new(Body::from_stream(upstream.bytes_stream()));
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

async fn require_mcp_token(
    State(expected): State<McpAuthToken>,
    request: Request<Body>,
    next: Next,
) -> Response {
    if has_valid_mcp_token(request.headers(), &expected.0) {
        return next.run(request).await;
    }

    tracing::warn!("MCP 请求鉴权失败");
    let mut response = (StatusCode::UNAUTHORIZED, "MCP token 无效").into_response();
    response.headers_mut().insert(
        header::WWW_AUTHENTICATE,
        header::HeaderValue::from_static("Bearer realm=\"tune-box-mcp\""),
    );
    response
}

fn has_valid_mcp_token(headers: &HeaderMap, expected: &str) -> bool {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split_once(' '))
        .is_some_and(|(scheme, token)| {
            scheme.eq_ignore_ascii_case("Bearer")
                && constant_time_eq(token.as_bytes(), expected.as_bytes())
        })
}

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    left.len() == right.len() && bool::from(left.ct_eq(right))
}

fn server_address(port: u32) -> Result<SocketAddr, std::num::TryFromIntError> {
    Ok(SocketAddr::from(([0, 0, 0, 0], u16::try_from(port)?)))
}

async fn wait_for_http_server(
    task: &mut tokio::task::JoinHandle<std::io::Result<()>>,
) -> Result<(), Box<dyn std::error::Error>> {
    match tokio::time::timeout(HTTP_SHUTDOWN_TIMEOUT, &mut *task).await {
        Ok(result) => result??,
        Err(_) => {
            tracing::warn!(
                timeout_seconds = HTTP_SHUTDOWN_TIMEOUT.as_secs(),
                "HTTP 连接未在期限内结束，强制停止服务"
            );
            task.abort();
            if let Err(error) = task.await
                && !error.is_cancelled()
            {
                return Err(error.into());
            }
        }
    }
    Ok(())
}

async fn wait_for_manager(
    task: &mut tokio::task::JoinHandle<Result<(), ServiceError>>,
) -> Result<(), Box<dyn std::error::Error>> {
    match tokio::time::timeout(MANAGER_SHUTDOWN_TIMEOUT, &mut *task).await {
        Ok(result) => result??,
        Err(_) => {
            tracing::warn!(
                timeout_seconds = MANAGER_SHUTDOWN_TIMEOUT.as_secs(),
                "下载管理器未在期限内结束，强制停止任务"
            );
            task.abort();
            if let Err(error) = task.await
                && !error.is_cancelled()
            {
                return Err(error.into());
            }
        }
    }
    Ok(())
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal as unix_signal};

        let mut terminate = unix_signal(SignalKind::terminate()).expect("注册 SIGTERM 处理器失败");
        tokio::select! {
            result = signal::ctrl_c() => {
                if let Err(error) = result {
                    tracing::error!(%error, "监听 Ctrl+C 失败");
                }
            }
            _ = terminate.recv() => {}
        }
    }

    #[cfg(not(unix))]
    if let Err(error) = signal::ctrl_c().await {
        tracing::error!(%error, "监听 Ctrl+C 失败");
    }
}

#[cfg(test)]
mod tests {
    use axum::http::{HeaderMap, HeaderValue, header};

    use super::{constant_time_eq, has_valid_mcp_token};

    #[test]
    fn compares_mcp_tokens_without_early_byte_exit() {
        assert!(constant_time_eq(b"correct-token", b"correct-token"));
        assert!(!constant_time_eq(b"correct-token", b"wrong---token"));
        assert!(!constant_time_eq(b"short", b"longer"));
    }

    #[test]
    fn accepts_only_the_configured_mcp_bearer_token() {
        let mut headers = HeaderMap::new();
        assert!(!has_valid_mcp_token(&headers, "secret-token"));

        headers.insert(
            header::AUTHORIZATION,
            HeaderValue::from_static("Basic secret-token"),
        );
        assert!(!has_valid_mcp_token(&headers, "secret-token"));

        headers.insert(
            header::AUTHORIZATION,
            HeaderValue::from_static("Bearer wrong-token"),
        );
        assert!(!has_valid_mcp_token(&headers, "secret-token"));

        headers.insert(
            header::AUTHORIZATION,
            HeaderValue::from_static("Bearer secret-token"),
        );
        assert!(has_valid_mcp_token(&headers, "secret-token"));
    }

    #[tokio::test]
    async fn shutdown_ends_a_pending_response_stream() {
        use axum::{
            Router,
            body::{Body, Bytes},
            middleware,
            routing::get,
        };
        use futures_util::{StreamExt, stream};
        use tokio_util::sync::CancellationToken;
        use tower::ServiceExt;
        let shutdown = CancellationToken::new();
        let router = Router::new()
            .route(
                "/stream",
                get(|| async {
                    Body::from_stream(
                        stream::once(async {
                            Ok::<_, std::convert::Infallible>(Bytes::from_static(b"ready"))
                        })
                        .chain(stream::pending()),
                    )
                }),
            )
            .layer(middleware::from_fn_with_state(
                shutdown.clone(),
                super::cancel_on_shutdown,
            ));
        let response = router
            .oneshot(
                axum::http::Request::builder()
                    .uri("/stream")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let mut body = response.into_body().into_data_stream();
        assert_eq!(body.next().await.unwrap().unwrap(), "ready");
        shutdown.cancel();
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(500), body.next())
                .await
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn shutdown_cancels_a_handler_that_has_not_responded() {
        use axum::{Router, body::Body, http::StatusCode, middleware, routing::get};
        use std::sync::Arc;
        use tokio::sync::Notify;
        use tokio_util::sync::CancellationToken;
        use tower::ServiceExt;
        let shutdown = CancellationToken::new();
        let started = Arc::new(Notify::new());
        let notify = started.clone();
        let router = Router::new()
            .route(
                "/pending",
                get(move || {
                    let notify = notify.clone();
                    async move {
                        notify.notify_one();
                        std::future::pending::<StatusCode>().await
                    }
                }),
            )
            .layer(middleware::from_fn_with_state(
                shutdown.clone(),
                super::cancel_on_shutdown,
            ));
        let response = tokio::spawn(
            router.oneshot(
                axum::http::Request::builder()
                    .uri("/pending")
                    .body(Body::empty())
                    .unwrap(),
            ),
        );
        started.notified().await;
        shutdown.cancel();
        let response = tokio::time::timeout(std::time::Duration::from_millis(500), response)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    }
}
