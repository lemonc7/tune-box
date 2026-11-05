mod components;
mod downloads;
mod layout;
mod library;
mod pagination;
mod player;
mod search;

use crate::{events::DownloadEvents, manager::ManagerHandle, service::Service};
use std::sync::Arc;
use topcoat::{
    Result,
    asset::{AssetBundle, RouterBuilderAssetExt},
    context::{Cx, app_context},
    router::{Router, RouterBuilderDiscoverExt, Slot, layout, module_router, page},
    runtime::RouterBuilderRuntimeExt,
    view::View,
};
pub(crate) fn router(
    service: Arc<Service>,
    manager: ManagerHandle,
    download_events: DownloadEvents,
    request_timeout: std::time::Duration,
    shutdown: tokio_util::sync::CancellationToken,
) -> Router {
    module_router!()
        .discover()
        .app_context(service)
        .app_context(manager)
        .app_context(download_events)
        .app_context(request_timeout)
        .app_context(shutdown)
        .assets(AssetBundle::load().expect("加载 Topcoat 资源包失败"))
        .runtime()
        .build()
}

pub(crate) fn service(cx: &Cx) -> &Service {
    app_context::<Arc<Service>>(cx).as_ref()
}

pub(crate) fn manager(cx: &Cx) -> &ManagerHandle {
    app_context::<ManagerHandle>(cx)
}

pub(crate) fn download_events(cx: &Cx) -> &DownloadEvents {
    app_context::<DownloadEvents>(cx)
}

pub(crate) fn shutdown(cx: &Cx) -> &tokio_util::sync::CancellationToken {
    app_context::<tokio_util::sync::CancellationToken>(cx)
}

#[layout]
async fn app_layout(cx: &Cx, slot: Slot<'_>) -> Result<impl View> {
    layout::render(cx, slot).await
}

#[page]
async fn home(cx: &Cx) -> Result<impl View> {
    search::render(cx).await
}

topcoat::router::not_found!();
