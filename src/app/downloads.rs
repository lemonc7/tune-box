use super::{api::ApiError, state};
use crate::{
    components::{
        downloads::download_results,
        ui::{
            button::{ButtonVariant, button},
            icons::{AppIcon, app_icon},
        },
    },
    domain::download::CreateDownloadRequest,
};
use topcoat::{
    Result,
    context::Cx,
    metadata::Metadata,
    router::page,
    runtime::procedure,
    view::{View, attributes, component, view},
};

#[page(with(Metadata::new().title("下载 · Tune Box")))]
pub(crate) async fn downloads(cx: &Cx) -> Result<impl View> {
    super::workspace::render(cx).await
}

#[component]
pub(super) async fn panel(cx: &Cx) -> Result<impl View> {
    Ok(view! {
        <tune-downloads class="flex h-full min-h-0 flex-1 flex-col">
            <header class="shrink-0 border-b border-border pb-4">
                <div class="flex items-start justify-between gap-4">
                    <h1 class="text-2xl font-semibold tracking-tight text-foreground">
                        "下载任务"
                    </h1>
                    button(
                        variant: ButtonVariant::Outline,
                        attrs: attributes! { id="downloads-refresh" type="button" },
                        app_icon(name: AppIcon::Refresh, size: 16)
                        "刷新"
                    )
                </div>
                <p
                    data-download-connection=""
                    role="status"
                    class="mt-2 text-xs text-muted-foreground"
                    hidden=(true)
                ></p>
                <p
                    data-download-feedback=""
                    role="status"
                    class="mt-2 text-sm text-muted-foreground"
                    hidden=(true)
                ></p>
                <p
                    data-download-refresh-error=""
                    role="status"
                    class="mt-2 text-sm text-muted-foreground"
                    hidden=(true)
                ></p>
            </header>
            download_results()
        </tune-downloads>
    })
}

#[procedure]
pub(crate) async fn create_download(cx: &Cx, request: CreateDownloadRequest) -> Result<String> {
    let created = match state(cx).manager.enqueue_download(request).await {
        Ok(created) => created,
        Err(error) => return Ok(ApiError::from(error).message().to_owned()),
    };
    if let Some(id) = created {
        tracing::info!(task_id = id, "下载任务已加入队列");
        Ok("已加入下载队列".to_owned())
    } else {
        Ok("歌曲已入库或下载任务已存在".to_owned())
    }
}
