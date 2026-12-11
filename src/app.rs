pub(crate) mod api;
pub(crate) mod downloads;
mod layout;
pub(crate) mod library;
mod search;
mod workspace;

use crate::domain::{
    Service,
    download::{events::DownloadEvents, manager::ManagerHandle},
};
use std::{sync::Arc, time::Duration};
use tokio_util::sync::CancellationToken;
use topcoat::{
    Result,
    asset::{AssetBundle, RouterBuilderAssetExt},
    context::{Cx, context},
    metadata::Metadata,
    router::{RouterBuilder, RouterBuilderDiscoverExt, Slot, layout, module_router, page},
    runtime::RuntimeLayer,
    view::View,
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

pub(crate) fn router_builder(state: AppState) -> RouterBuilder {
    let mcp = api::mcp::router(
        Arc::clone(&state.service),
        state.manager.clone(),
        state.shutdown.clone(),
    );
    routes()
        .route(topcoat::router::tower::TowerRoute::any("/mcp", mcp.clone()))
        .route(topcoat::router::tower::TowerRoute::any("/mcp/{*path}", mcp))
        .with(state)
        .assets(AssetBundle::load().expect("加载 Topcoat 资源包失败"))
        .layer(RuntimeLayer::new())
}

fn routes() -> RouterBuilder {
    module_router!().discover()
}

#[layout(with(Metadata::new().title("Tune Box")))]
async fn app_layout(cx: &Cx, slot: Slot<'_>) -> Result<impl View> {
    layout::render(cx, slot).await
}

#[page(with(Metadata::new().title("搜索 · Tune Box")))]
pub(crate) async fn home(cx: &Cx) -> Result<impl View> {
    workspace::render(cx).await
}

topcoat::router::not_found!();

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::{Method, Request, header};
    use futures_util::StreamExt;
    use topcoat::router::{Body, Route, StatusCode, to_bytes};

    use super::{
        downloads::create_download,
        library::{delete_song, sync_library},
    };
    use crate::{
        components::{library::library_list, search::search_results},
        domain::{download::manager::Manager, music::MusicResult},
    };

    #[tokio::test]
    async fn download_events_keep_legacy_progress_and_offer_detail() {
        let (service, _, repository) = crate::domain::music::service::tests::fixture().await;
        let service = Arc::new(service);
        let download_events = repository.download_events();
        let (_manager, manager) = Manager::new(repository, Arc::clone(&service), 1);
        let router = routes()
            .with(AppState {
                service,
                manager,
                download_events: download_events.clone(),
                request_timeout: Duration::from_secs(1),
                shutdown: CancellationToken::new(),
            })
            .build();

        for (query, data) in [
            ("", serde_json::json!(7)),
            (
                "?detail=true",
                serde_json::json!({
                    "id": 7, "version": 3, "downloaded_bytes": 512, "total_bytes": 1024,
                }),
            ),
        ] {
            let request = Request::builder()
                .uri(format!("/api/downloads/events{query}"))
                .body(Body::empty())
                .unwrap();
            let response = router.handle(request).await;
            assert_eq!(response.status(), StatusCode::OK);
            let mut stream = response.into_body().into_data_stream();
            tokio::time::timeout(Duration::from_secs(1), async {
                let ready = stream.next().await.unwrap().unwrap();
                assert!(
                    std::str::from_utf8(&ready)
                        .unwrap()
                        .contains("event: ready")
                );
                download_events.progress(7, 3, 512, Some(1024));
                let progress = stream.next().await.unwrap().unwrap();
                let frame = std::str::from_utf8(&progress).unwrap();
                assert!(frame.contains("event: progress"));
                let json = frame
                    .lines()
                    .find_map(|line| line.strip_prefix("data: "))
                    .unwrap();
                assert_eq!(
                    serde_json::from_str::<serde_json::Value>(json).unwrap(),
                    data
                );
            })
            .await
            .unwrap();
        }
    }

    #[tokio::test]
    async fn discovers_page_api_and_runtime_routes() {
        let (service, _, repository) = crate::domain::music::service::tests::fixture().await;
        let service = Arc::new(service);
        let download_events = repository.download_events();
        let (_manager, manager) = Manager::new(repository, Arc::clone(&service), 1);
        let router = routes()
            .with(AppState {
                service,
                manager,
                download_events,
                request_timeout: Duration::from_secs(1),
                shutdown: CancellationToken::new(),
            })
            .build();
        let paths: Vec<_> = router.routes().map(|route| route.path().as_str()).collect();
        // Topcoat represents the root module's route with an empty path.
        for path in [
            "",
            "/downloads",
            "/library",
            "/api/preview",
            "/api/providers",
            "/api/search",
            "/api/downloads",
            "/api/downloads/events",
            "/api/downloads/actions",
            library_list.path().as_str(),
            search_results.path().as_str(),
            create_download.path().as_str(),
            delete_song.path().as_str(),
            sync_library.path().as_str(),
        ] {
            assert!(paths.contains(&path), "missing {path} in {paths:?}");
        }

        let request = Request::builder()
            .uri("/api/providers")
            .body(Body::empty())
            .unwrap();
        let response = router.handle(request).await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), 1024).await.unwrap();
        assert_eq!(
            serde_json::from_slice::<Vec<String>>(&body).unwrap(),
            ["test"]
        );

        let request = Request::builder()
            .uri("/api/search?provider=test&q=hello+world&page=2&limit=20")
            .body(Body::empty())
            .unwrap();
        let response = router.handle(request).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
        let body = to_bytes(response.into_body(), 8192).await.unwrap();
        let result: MusicResult = serde_json::from_slice(&body).unwrap();
        assert_eq!(result.query, "hello world");
        assert_eq!((result.page, result.limit, result.total), (2, 20, 65));
        assert_eq!(result.tracks.len(), 20);
        assert_eq!(result.tracks[0].id, "20");

        for (uri, status) in [
            (
                "/api/search?provider=test&q=hello&page=no&limit=20",
                StatusCode::BAD_REQUEST,
            ),
            (
                "/api/search?provider=test&q=hello&page=1&limit=0",
                StatusCode::BAD_REQUEST,
            ),
            (
                "/api/search?provider=unknown&q=hello&page=1&limit=20",
                StatusCode::BAD_REQUEST,
            ),
            (
                "/api/search?provider=test&q=failure&page=1&limit=20",
                StatusCode::BAD_GATEWAY,
            ),
        ] {
            let request = Request::builder().uri(uri).body(Body::empty()).unwrap();
            let response = router.handle(request).await;
            assert_eq!(response.status(), status);
            assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
            let body = to_bytes(response.into_body(), 1024).await.unwrap();
            let error: serde_json::Value = serde_json::from_slice(&body).unwrap();
            assert!(
                error["error"]
                    .as_str()
                    .is_some_and(|message| !message.is_empty())
            );
        }

        let request = Request::builder()
            .uri("/api/preview?provider=unknown&track_id=1")
            .body(Body::empty())
            .unwrap();
        let response = router.handle(request).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            response.headers().get("content-type").unwrap(),
            "application/json"
        );

        for uri in [
            "/api/downloads?category=history",
            "/api/downloads?category=queue",
            "/api/downloads?category=queue&before_id=2&before_time=1",
        ] {
            let request = Request::builder().uri(uri).body(Body::empty()).unwrap();
            let response = router.handle(request).await;
            assert_eq!(response.status(), StatusCode::OK);
            let body = to_bytes(response.into_body(), 1024).await.unwrap();
            let snapshot: serde_json::Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(
                snapshot,
                serde_json::json!({
                    "tasks": [], "next_cursor": null, "attention_count": 0
                })
            );
        }

        let request = Request::builder()
            .method(Method::POST)
            .uri("/api/downloads/actions")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"id":1,"action":"unsupported"}"#))
            .unwrap();
        let response = router.handle(request).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }
}
