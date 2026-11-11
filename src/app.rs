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
    module_router!()
        .discover()
        .with(service)
        .with(manager)
        .with(download_events)
        .with(request_timeout)
        .with(shutdown)
        .assets(AssetBundle::load().expect("加载 Topcoat 资源包失败"))
        .layer(RuntimeLayer::new())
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
    layout::render(cx, slot).await
}

#[page(with(Metadata::new().title("搜索 · Tune Box")))]
async fn home(cx: &Cx) -> Result<impl View> {
    search::render(cx).await
}

topcoat::router::not_found!();
