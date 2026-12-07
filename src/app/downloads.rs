use crate::{
    components::{
        downloads::{download_attention_badge, download_list},
        shared::{action_button, action_status, loading_state},
        ui::{
            button::ButtonVariant,
            icons::AppIcon,
            tabs::{tabs_list, tabs_trigger},
        },
    },
    domain::download::{CreateDownloadRequest, DownloadAction, DownloadCategory},
    web::{ApiError, state},
};
use serde::Serialize;
use topcoat::{
    Result,
    context::Cx,
    metadata::Metadata,
    router::{href, page, query_params},
    runtime::{Event, Expr, Signal, procedure, signal},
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
pub(super) async fn panel(
    cx: &Cx,
    initial_downloads: bool,
    active: Expr<bool>,
) -> Result<impl View> {
    let initial_category = if initial_downloads {
        query_params::<DownloadPageQuery>(cx)?.category
    } else {
        None
    };
    let category = signal(cx, || {
        category_value(initial_category.unwrap_or(DownloadCategory::Active)).to_owned()
    });
    let visible_pages = signal(cx, || 1usize);
    let revision = signal(cx, || 0usize);

    let loading = signal(cx, || false);
    let busy = signal(cx, || false);
    let message = signal(cx, String::new);
    let badge_active = active.clone();
    let waiting = topcoat::runtime::expr!(if loading.get() {
        message.get().is_empty()
    } else {
        false
    });
    Ok(view! {
        <tune-operation
            class="flex h-full min-h-0 flex-1 flex-col"
            :aria-busy=$(if waiting {
                "true"
            } else {
                if busy.get() { "true" } else { "false" }
            })
            @tune-results-rendered=$(|_event: Event| loading.set(false))
            @tune-results-ready=$(|_event: Event| busy.set(false))
            @tune-results-failed=$(|_event: Event| {
                busy.set(false);
                message.set("下载列表加载失败，请重试".to_owned());
            })
            @tune-operation-timeout=$(|_event: Event| {
                busy.set(false);
                message.set("请求超时，请重试".to_owned());
            })
        >
            <input
                id="workspace-download-category"
                type="hidden"
                @change=$(|event: Event| {
                    category.set(event.target.value);
                    visible_pages.set(1);
                    message.set("".to_owned());
                    loading.set(true);
                    revision.increment();
                })
            >
            <header class="shrink-0 border-b border-border pb-4">
                <div class="flex items-start justify-between gap-4">
                    <div>
                        <h1
                            class="text-2xl font-semibold tracking-tight text-foreground"
                        >
                            "下载任务"
                        </h1>
                        <p class="mt-1 text-sm text-muted-foreground">
                            "查看下载进度并管理任务"
                        </p>
                    </div>
                    action_button(
                        busy: busy.clone(),
                        label: "刷新".to_owned(),
                        pending_label: "刷新中…".to_owned(),
                        icon: AppIcon::Refresh,
                        variant: ButtonVariant::Outline,
                        attrs: attributes! {
                            id="downloads-refresh"
                            type="button"
                            @click=$(|_event: Event| {
                                if busy.get() {
                                    return;
                                }
                                busy.set(true);
                                message.set("".to_owned());
                                revision.increment();
                            })
                        }
                    )
                </div>
                tabs_list(
                    attrs: attributes! {
                        class="mt-5 bg-muted"
                        role="navigation"
                        aria-label="下载任务分类"
                    },
                    download_tab(
                        current: category.clone(),
                        category: DownloadCategory::Active,
                        label: "进行中".to_owned(),
                        enabled: badge_active.clone()
                    )
                    download_tab(
                        current: category.clone(),
                        category: DownloadCategory::Attention,
                        label: "待处理".to_owned(),
                        enabled: badge_active.clone()
                    )
                    download_tab(
                        current: category.clone(),
                        category: DownloadCategory::History,
                        label: "历史记录".to_owned(),
                        enabled: badge_active.clone()
                    )
                )
                action_status(message: message)
            </header>
            <div class="flex min-h-0 flex-1 flex-col pt-4">
                loading_state(visible: waiting)
                <div class="flex min-h-0 flex-1 flex-col" :hidden=$(loading.get())>
                    download_list(
                        active: active,
                        category: $(category.get()),
                        visible_pages: visible_pages,
                        revision: revision
                    )
                </div>
            </div>
        </tune-operation>
    })
}

#[component]
async fn download_tab(
    cx: &Cx,
    current: Signal<String>,
    category: DownloadCategory,
    label: String,
    enabled: Expr<bool>,
) -> Result<impl View> {
    let url = href!(downloads)
        .query(DownloadPageQuery {
            category: Some(category),
        })
        .resolve(cx);
    let value = category_value(category);
    Ok(view! {
        tabs_trigger(
            active: $(current.get() == value),
            attrs: attributes! { href=(url) data-workspace-link="true" },
            (label)
            if category == DownloadCategory::Attention {
                download_attention_badge(active: enabled)
            }
        )
    })
}

fn category_value(category: DownloadCategory) -> &'static str {
    match category {
        DownloadCategory::Active => "active",
        DownloadCategory::Attention => "attention",
        DownloadCategory::History => "history",
    }
}

#[procedure]
pub(crate) async fn create_download(cx: &Cx, request: CreateDownloadRequest) -> Result<String> {
    let state = state(cx);
    let created = match state.service.create_download(request).await {
        Ok(created) => created,
        Err(error) => return Ok(ApiError::from(error).message().to_owned()),
    };

    if let Some(id) = created {
        if let Err(error) = state.manager.wake().await {
            return Ok(ApiError::from(error).message().to_owned());
        }
        tracing::info!(task_id = id, "下载任务已加入队列");
        Ok("已加入下载队列".to_owned())
    } else {
        Ok("下载任务已存在".to_owned())
    }
}

#[procedure]
pub(crate) async fn change_download(cx: &Cx, id: i64, action: String) -> Result<String> {
    let action = match action.as_str() {
        "pause" => DownloadAction::Pause,
        "resume" => DownloadAction::Resume,
        "cancel" => DownloadAction::Cancel,
        "retry" => DownloadAction::Retry,
        "delete" => DownloadAction::Delete,
        _ => return Ok("不支持的下载任务操作".to_owned()),
    };

    let state = state(cx);
    let changed = match action {
        DownloadAction::Pause => state.manager.pause(id).await.map_err(ApiError::from),
        DownloadAction::Resume => state.manager.resume(id).await.map_err(ApiError::from),
        DownloadAction::Cancel => state.manager.cancel(id).await.map_err(ApiError::from),
        DownloadAction::Retry => state.manager.retry(id).await.map_err(ApiError::from),
        DownloadAction::Delete => state
            .service
            .delete_download(id)
            .await
            .map_err(ApiError::from),
    };
    let changed = match changed {
        Ok(changed) => changed,
        Err(error) => return Ok(error.message().to_owned()),
    };

    if !changed {
        return Ok("任务不存在或当前状态不允许该操作".to_owned());
    }
    tracing::info!(task_id = id, ?action, "下载任务操作已完成");
    Ok("操作已完成".to_owned())
}
