pub(crate) mod error;

use std::sync::Arc;

use tokio_util::sync::CancellationToken;
use topcoat::context::{Cx, context};

use crate::domain::{
    Service,
    download::{events::DownloadEvents, manager::ManagerHandle},
};

pub(crate) fn service(cx: &Cx) -> &Service {
    context::<Arc<Service>>(cx).as_ref()
}

pub(crate) fn manager(cx: &Cx) -> &ManagerHandle {
    context::<ManagerHandle>(cx)
}

pub(crate) fn download_events(cx: &Cx) -> &DownloadEvents {
    context::<DownloadEvents>(cx)
}

pub(crate) fn shutdown(cx: &Cx) -> &CancellationToken {
    context::<CancellationToken>(cx)
}
