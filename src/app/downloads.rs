use crate::{
    components::{
        downloads::download_results,
        ui::{
            button::{ButtonVariant, button},
            icons::{AppIcon, app_icon},
            tabs::{tabs_list, tabs_trigger},
        },
    },
    domain::download::{CreateDownloadRequest, DownloadCategory},
    web::{ApiError, state},
};
use serde::Serialize;
use topcoat::{
    Result,
    context::Cx,
    metadata::Metadata,
    router::{href, page, query_params},
    runtime::procedure,
    view::{View, attributes, component, view},
};

#[topcoat::router::query_params(error = bad_request)]
#[derive(Serialize)]
struct DownloadPageQuery {
    category: Option<DownloadCategory>,
}

#[page(with(Metadata::new().title("下载 · Tune Box")))]
pub(crate) async fn downloads(cx: &Cx) -> Result<impl View> {
    query_params::<DownloadPageQuery>(cx)?;
    super::workspace::render(cx).await
}

#[component]
pub(super) async fn panel(cx: &Cx, initial_downloads: bool) -> Result<impl View> {
    let category = if initial_downloads {
        query_params::<DownloadPageQuery>(cx)?
            .category
            .unwrap_or(DownloadCategory::Active)
    } else {
        DownloadCategory::Active
    };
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
                tabs_list(
                    attrs: attributes! {
                        class="mt-5 bg-muted"
                        role="navigation"
                        aria-label="下载任务分类"
                    },
                    download_tab(
                        category: DownloadCategory::Active,
                        current: category,
                        label: "进行中"
                    )
                    download_tab(
                        category: DownloadCategory::Attention,
                        current: category,
                        label: "待处理"
                    )
                    download_tab(
                        category: DownloadCategory::History,
                        current: category,
                        label: "历史记录"
                    )
                )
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

#[component]
async fn download_tab(
    cx: &Cx,
    category: DownloadCategory,
    current: DownloadCategory,
    label: &'static str,
) -> Result<impl View> {
    let url = href!(downloads)
        .query(DownloadPageQuery {
            category: Some(category),
        })
        .resolve(cx);
    let value = match category {
        DownloadCategory::Active => "active",
        DownloadCategory::Attention => "attention",
        DownloadCategory::History => "history",
    };
    Ok(view! {
        tabs_trigger(
            active: current == category,
            attrs: attributes! {
                href=(url)
                data-workspace-link="true"
                data-download-tab=(value)
            },
            (label)
            if category == DownloadCategory::Attention {
                <span
                    data-download-count=""
                    hidden=(true)
                    class="inline-flex h-5 min-w-5 items-center justify-center rounded-full bg-destructive px-1.5 text-[11px] font-semibold text-white"
                ></span>
            }
        )
    })
}

#[procedure]
pub(crate) async fn create_download(cx: &Cx, request: CreateDownloadRequest) -> Result<String> {
    let state = state(cx);
    let created = match state.service.create_download(request).await {
        Ok(created) => created,
        Err(error) => return Ok(ApiError::from(error).message().to_owned()),
    };
    if let Some(id) = created {
        state.manager.wake();
        tracing::info!(task_id = id, "下载任务已加入队列");
        Ok("已加入下载队列".to_owned())
    } else {
        Ok("下载任务已存在".to_owned())
    }
}
