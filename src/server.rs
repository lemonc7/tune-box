use std::{collections::HashMap, net::SocketAddr, sync::Arc, time::Duration};

use crate::{
    app::AppState,
    config::{Config, load_config},
    db::{self, Repository},
    domain::{
        Service,
        download::{manager::Manager, tagging::Embedder, transfer::Downloader},
        error::{DatabaseError, ProviderError, ServiceError},
        music::provider::{Provider, kuwo::KuwoProvider, netease::NeteaseProvider},
        net::public_redirect_policy,
    },
};
use axum::http::{HeaderMap, Request, StatusCode, header};
use sqlx::SqlitePool;
use subtle::ConstantTimeEq;
use tokio::{net::TcpListener, signal};
use tokio_util::sync::CancellationToken;
use topcoat::router::{LayerFn, RouterService, tower::TowerLayer};
use tower::{ServiceBuilder, limit::ConcurrencyLimitLayer};
use tower_http::{
    catch_panic::CatchPanicLayer,
    request_id::{MakeRequestUuid, PropagateRequestIdLayer, RequestId, SetRequestIdLayer},
    timeout::TimeoutLayer,
    trace::{DefaultOnRequest, DefaultOnResponse, TraceLayer},
};

const MANAGER_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone)]
struct McpAuthToken(Arc<str>);

pub async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let config = load_config("./config/config.toml")?;
    let (pool, manager, state) = initialize(&config).await?;
    let result = serve(&config, manager, state).await;

    tracing::info!("正在关闭数据库连接池");
    pool.close().await;
    tracing::info!("数据库连接池已关闭");

    result?;
    tracing::info!("服务器已关闭");
    Ok(())
}

#[derive(Debug, thiserror::Error)]
enum InitializeError {
    #[error(transparent)]
    Database(#[from] DatabaseError),
    #[error("创建 HTTP 客户端失败: {0}")]
    HttpClient(#[from] reqwest::Error),
    #[error(transparent)]
    Provider(#[from] ProviderError),
}

async fn initialize(config: &Config) -> Result<(SqlitePool, Manager, AppState), InitializeError> {
    let http_timeout = Duration::from_secs(config.server.http_timeout);
    let api_client = reqwest::Client::builder().timeout(http_timeout).build()?;

    // 下载和试听逐跳校验重定向，并使用读取超时，允许正常传输大文件。
    let download_client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(config.server.download_read_timeout))
        .redirect(public_redirect_policy())
        .build()?;

    let kuwo = KuwoProvider::new(
        api_client.clone(),
        &config.providers.kuwo.search_url,
        &config.providers.kuwo.resolve_url,
        &config.providers.kuwo.lyric_url,
    )?;
    let netease = NeteaseProvider::new(
        api_client,
        &config.providers.netease.base_url,
        &config.providers.netease.extended_resolve_url,
    )?;
    let mut providers = HashMap::<String, Box<dyn Provider>>::new();
    providers.insert(kuwo.id().to_owned(), Box::new(kuwo));
    providers.insert(netease.id().to_owned(), Box::new(netease));

    // 先初始化可能失败的网络组件，再打开需要显式关闭的连接池。
    let embedder = Embedder::new(http_timeout)?;
    let pool = db::connect("sqlite://data/tune.db").await?;
    let repository = Repository::new(pool.clone());
    let download_events = repository.download_events();
    let service = Arc::new(Service::new(
        repository.clone(),
        providers,
        Downloader::new(
            download_client.clone(),
            "downloads",
            config.server.max_bytes,
        ),
        download_client,
        embedder,
    ));
    let (manager, manager_handle) = Manager::new(
        repository,
        Arc::clone(&service),
        config.server.max_download_concurrent,
    );
    let state = AppState {
        service,
        manager: manager_handle,
        download_events,
        request_timeout: Duration::from_secs(config.server.request_timeout),
        shutdown: CancellationToken::new(),
    };
    Ok((pool, manager, state))
}

async fn serve(
    config: &Config,
    manager: Manager,
    state: AppState,
) -> Result<(), Box<dyn std::error::Error>> {
    let shutdown = state.shutdown.clone();
    let manager_handle = state.manager.clone();
    let request_timeout = state.request_timeout;

    let http_layers = ServiceBuilder::new()
        .layer(SetRequestIdLayer::x_request_id(MakeRequestUuid))
        .layer(
            TraceLayer::new_for_http()
                .make_span_with(|request: &Request<topcoat::router::Body>| {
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
                // Topcoat uses errors internally for rewrites; HTTP status is logged below.
                .on_failure(())
                .on_request(DefaultOnRequest::new().level(tracing::Level::INFO))
                .on_response(DefaultOnResponse::new().level(tracing::Level::INFO)),
        )
        .layer(PropagateRequestIdLayer::x_request_id())
        .layer(ConcurrencyLimitLayer::new(
            config.server.max_http_concurrent,
        ))
        .layer(CatchPanicLayer::new());

    let router = crate::app::router_builder(state)
        .layer(TowerLayer::new(TimeoutLayer::with_status_code(
            StatusCode::GATEWAY_TIMEOUT,
            request_timeout,
        )))
        .layer(mcp_auth_layer(&config.server.mcp_token))
        .layer(TowerLayer::new(http_layers))
        .build();

    let address = server_address(config.server.port)?;
    let listener = TcpListener::bind(address).await?;
    tracing::info!(%address, "服务器已启动");

    let server_shutdown = shutdown.clone();
    let mut server_task = tokio::spawn(serve_http(listener, router, server_shutdown));
    let mut manager_task = tokio::spawn(manager.run());

    tokio::select! {
        _ = shutdown_signal() => {
            tracing::info!("收到关闭信号");
            shutdown.cancel();
            manager_handle.shutdown();

            let (server_result, manager_result) = tokio::join!(
                &mut server_task,
                wait_for_manager(&mut manager_task),
            );
            server_result??;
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
            server_task.await??;
            manager_result??;
            return Err("下载管理器意外终止".into());
        }
    }

    Ok(())
}

async fn serve_http(
    listener: TcpListener,
    router: topcoat::router::Router,
    shutdown: CancellationToken,
) -> std::io::Result<()> {
    // Stop playback and other HTTP connections immediately. The download manager
    // has its own shutdown sequence to persist unfinished work.
    let service = RouterService::new(router).shutdown_timeout(Duration::ZERO);
    topcoat::serve_until(listener, service, shutdown.cancelled_owned()).await
}

fn mcp_auth_layer(token: &str) -> LayerFn {
    LayerFn::new(None::<&str>, |cx, body, next| {
        Box::pin(require_mcp_token(cx, body, next))
    })
    .with(McpAuthToken(Arc::from(token)))
}

async fn require_mcp_token(
    cx: &topcoat::context::Cx,
    body: topcoat::router::Body,
    next: topcoat::router::Next<'_>,
) -> topcoat::Result<topcoat::router::response::Response> {
    use topcoat::{context::context, router::request};

    let path = request::uri(cx).path();
    let is_mcp = path == "/mcp" || path.starts_with("/mcp/");
    if !is_mcp || has_valid_mcp_token(request::headers(cx), &context::<McpAuthToken>(cx).0) {
        return next.run(cx, body).await;
    }

    tracing::warn!("MCP 请求鉴权失败");
    let mut response = axum::http::Response::new(topcoat::router::Body::from("MCP token 无效"));
    *response.status_mut() = StatusCode::UNAUTHORIZED;
    response.headers_mut().insert(
        header::WWW_AUTHENTICATE,
        header::HeaderValue::from_static("Bearer realm=\"tune-box-mcp\""),
    );
    Ok(response)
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
    use topcoat::router::tower::TowerRoute;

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
    async fn mcp_auth_protects_upgrades_and_leaves_other_paths_public() {
        use axum::{
            Router,
            http::{Request, StatusCode},
            routing::get,
        };
        use topcoat::{router::Body, runtime::RuntimeLayer};

        let api = Router::new()
            .route("/mcp", get(|| async { "mcp" }))
            .route("/mcp-other", get(|| async { "public" }));
        let router = topcoat::router::Router::builder()
            .route(TowerRoute::any("/{*path}", api))
            .layer(RuntimeLayer::new())
            .layer(super::mcp_auth_layer("secret-token"))
            .build();
        for (path, token, status) in [
            ("/mcp", None, StatusCode::UNAUTHORIZED),
            ("/mcp/child", None, StatusCode::UNAUTHORIZED),
            ("/mcp", Some("Bearer secret-token"), StatusCode::OK),
            ("/mcp-other", None, StatusCode::OK),
        ] {
            let mut request = Request::builder().uri(path);
            if let Some(token) = token {
                request = request.header(header::AUTHORIZATION, token);
            }
            assert_eq!(
                router
                    .handle(request.body(Body::empty()).unwrap())
                    .await
                    .status(),
                status
            );
        }
        let upgrade = Request::builder()
            .uri("/mcp")
            .header(header::CONNECTION, "upgrade")
            .header(header::UPGRADE, "websocket")
            .header(header::SEC_WEBSOCKET_PROTOCOL, "topcoat-runtime")
            .header(header::SEC_WEBSOCKET_VERSION, "13")
            .header(header::SEC_WEBSOCKET_KEY, "dGhlIHNhbXBsZSBub25jZQ==")
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            router.handle(upgrade).await.status(),
            StatusCode::UNAUTHORIZED
        );
    }

    #[tokio::test]
    async fn shutdown_does_not_wait_for_a_slow_audio_listener() {
        use axum::{
            Router,
            body::{Body, Bytes},
            routing::get,
        };
        use futures_util::stream;
        use std::{sync::Arc, time::Duration};
        use tokio::{
            io::AsyncWriteExt,
            net::{TcpListener, TcpStream},
            sync::Notify,
        };
        use tokio_util::sync::CancellationToken;

        let shutdown = CancellationToken::new();
        let streaming = Arc::new(Notify::new());
        let started = streaming.clone();
        let router = Router::new().route(
            "/audio",
            get(move || {
                let started = started.clone();
                async move {
                    Body::from_stream(stream::repeat_with(move || {
                        started.notify_one();
                        Ok::<_, std::convert::Infallible>(Bytes::from_static(&[0; 64 * 1024]))
                    }))
                }
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(super::serve_http(
            listener,
            topcoat::router::Router::builder()
                .route(TowerRoute::any("/audio", router))
                .build(),
            shutdown.clone(),
        ));
        let mut audio = TcpStream::connect(address).await.unwrap();
        audio
            .write_all(b"GET /audio HTTP/1.1\r\nHost: localhost\r\n\r\n")
            .await
            .unwrap();
        streaming.notified().await;
        // Let the server fill its send buffer while the media client is not reading.
        tokio::time::sleep(Duration::from_millis(100)).await;
        shutdown.cancel();
        tokio::time::timeout(Duration::from_secs(1), server)
            .await
            .expect("shutdown must not wait for the audio client to read")
            .unwrap()
            .unwrap();
        assert_eq!(
            Arc::strong_count(&streaming),
            1,
            "the audio source must be released"
        );
    }

    #[tokio::test]
    async fn shutdown_closes_an_incomplete_http_request() {
        use std::time::Duration;
        use tokio::{
            io::{AsyncReadExt, AsyncWriteExt},
            net::{TcpListener, TcpStream},
        };
        use tokio_util::sync::CancellationToken;

        let shutdown = CancellationToken::new();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(super::serve_http(
            listener,
            topcoat::router::Router::builder().build(),
            shutdown.clone(),
        ));
        let mut client = TcpStream::connect(address).await.unwrap();
        client
            .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\n")
            .await
            .unwrap();
        shutdown.cancel();
        tokio::time::timeout(Duration::from_secs(1), server)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let mut buffer = [0; 1];
        let read = tokio::time::timeout(Duration::from_secs(1), client.read(&mut buffer))
            .await
            .unwrap();
        match read {
            Ok(count) => assert_eq!(count, 0),
            Err(error) => assert!(matches!(
                error.kind(),
                std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted
            )),
        }
    }
}
