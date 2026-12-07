mod _shared;
mod api;
mod downloads;
mod error;
mod library;
mod mcp;
mod search;

use crate::{
    domain::Service, domain::download::events::DownloadEvents,
    domain::download::manager::ManagerHandle,
};
use std::sync::Arc;
use topcoat::{
    Result,
    asset::{AssetBundle, RouterBuilderAssetExt},
    context::{Cx, context},
    metadata::Metadata,
    router::{RouterBuilder, RouterBuilderDiscoverExt, Slot, layout, module_router, page},
    runtime::RuntimeLayer,
    view::View,
};
pub(crate) fn router_builder(
    service: Arc<Service>,
    manager: ManagerHandle,
    download_events: DownloadEvents,
    request_timeout: std::time::Duration,
    shutdown: tokio_util::sync::CancellationToken,
) -> RouterBuilder {
    let mcp = mcp::router(Arc::clone(&service), manager.clone(), shutdown.clone());
    routes()
        .route(topcoat::router::tower::TowerRoute::any("/mcp", mcp.clone()))
        .route(topcoat::router::tower::TowerRoute::any("/mcp/{*path}", mcp))
        .with(service)
        .with(manager)
        .with(download_events)
        .with(request_timeout)
        .with(shutdown)
        .assets(AssetBundle::load().expect("加载 Topcoat 资源包失败"))
        .layer(RuntimeLayer::new())
}

fn routes() -> RouterBuilder {
    module_router!().discover()
}

pub(crate) fn service(cx: &Cx) -> &Service {
    context::<Arc<Service>>(cx).as_ref()
}

pub(crate) fn manager(cx: &Cx) -> &ManagerHandle {
    context::<ManagerHandle>(cx)
}

pub(crate) fn download_events(cx: &Cx) -> &DownloadEvents {
    context::<DownloadEvents>(cx)
}

pub(crate) fn shutdown(cx: &Cx) -> &tokio_util::sync::CancellationToken {
    context::<tokio_util::sync::CancellationToken>(cx)
}

#[layout(with(Metadata::new().title("Tune Box")))]
async fn app_layout(cx: &Cx, slot: Slot<'_>) -> Result<impl View> {
    _shared::layout::render(cx, slot).await
}

#[page(with(Metadata::new().title("搜索 · Tune Box")))]
async fn home(cx: &Cx) -> Result<impl View> {
    search::render(cx).await
}

topcoat::router::not_found!();

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::Request;
    use topcoat::router::{Body, StatusCode};

    #[tokio::test]
    async fn discovers_page_and_api_routes_from_the_app_modules() {
        let (service, _) = crate::domain::music::service::tests::fixture().await;
        let router = routes().with(Arc::new(service)).build();
        let paths: Vec<_> = router.routes().map(|route| route.path().as_str()).collect();
        // Topcoat represents the root module's route with an empty path.
        for path in ["", "/downloads", "/library", "/api/preview"] {
            assert!(paths.contains(&path), "missing {path} in {paths:?}");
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
    }
}
