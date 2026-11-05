mod item;
use super::pagination::{MAX_ITEMS, more_trigger, visible_items};
use super::{
    components::{action_button, action_status, empty_state, end_of_list, error_card, page_error},
    download_events, manager, service,
};
use crate::{
    api_error::ApiError,
    download::{DownloadAction, DownloadCategory, DownloadEvent, DownloadPage},
    ui::{
        button::ButtonVariant,
        icons::AppIcon,
        tabs::{tabs_list, tabs_trigger},
    },
};
use item::download_item;
use serde::Serialize;
use tokio::sync::broadcast::error::RecvError;
use topcoat::{
    Result,
    context::Cx,
    router::{href, page, query_params},
    runtime::{Event, Signal, connected, link_attrs, prefetch_mode, procedure, signal},
    view::{View, attributes, component, emit, live, view},
};
#[topcoat::router::query_params(error = bad_request)]
#[derive(Serialize)]
struct DownloadPageQuery {
    category: Option<DownloadCategory>,
}

#[page]
pub(crate) async fn downloads(cx: &Cx) -> Result<impl View> {
    let query = query_params::<DownloadPageQuery>(cx)?;
    let category = query.category.unwrap_or(DownloadCategory::Active);
    let visible_pages = signal(cx, || 1usize);
    let revision = signal(cx, || 0usize);

    Ok(view! {
        downloads_content(
            category: category,
            visible_pages: visible_pages,
            revision: revision
        )
    })
}

#[component]
async fn downloads_content(
    cx: &Cx,
    category: DownloadCategory,
    visible_pages: Signal<usize>,
    revision: Signal<usize>,
) -> Result<impl View> {
    let busy = signal(cx, || false);
    let message = signal(cx, String::new);
    let category_value = match category {
        DownloadCategory::Active => "active",
        DownloadCategory::Attention => "attention",
        DownloadCategory::History => "history",
    };
    Ok(view! {
        <tune-operation
            class="flex h-full min-h-0 flex-1 flex-col"
            :aria-busy=$(if busy.get() { "true" } else { "false" })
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
                        current: category,
                        category: DownloadCategory::Active,
                        label: "进行中".to_owned()
                    )
                    download_tab(
                        current: category,
                        category: DownloadCategory::Attention,
                        label: "待处理".to_owned()
                    )
                    download_tab(
                        current: category,
                        category: DownloadCategory::History,
                        label: "历史记录".to_owned()
                    )
                )
                action_status(message: message)
            </header>
            <div class="flex min-h-0 flex-1 flex-col pt-4">
                download_list(
                    category: category_value.to_owned(),
                    visible_pages: visible_pages,
                    revision: revision
                )
            </div>
        </tune-operation>
    })
}

#[component]
async fn download_tab(
    cx: &Cx,
    current: DownloadCategory,
    category: DownloadCategory,
    label: String,
) -> Result<impl View> {
    let url = href!(downloads)
        .query(DownloadPageQuery {
            category: Some(category),
        })
        .resolve(cx);
    let link = link_attrs(cx, url, prefetch_mode(cx));
    Ok(view! {
        tabs_trigger(
            active: current == category,
            attrs: attributes! { (link) },
            (label)
            if category == DownloadCategory::Attention {
                download_attention_badge()
            }
        )
    })
}

#[component]
async fn download_attention_badge(cx: &Cx) -> Result<impl View> {
    Ok(live! {
        let mut changed = download_events(cx).subscribe();
        'updates: loop {
            let count = service(cx).count_attention_downloads().await.unwrap_or(0);
            let token = emit! {
                <span class=(attention_badge_class(count))>
                    (attention_badge(count))
                </span>
            }?;
            if !connected(cx) {
                break Ok(token);
            }
            loop {
                match tokio::select! {
                    _ = crate::app::shutdown(cx).cancelled() => break 'updates Ok(token),
                    event = changed.recv() => event,
                } {
                    Ok(DownloadEvent::Changed { .. }) | Err(RecvError::Lagged(_)) => break,
                    Ok(DownloadEvent::Progress { .. }) => {}
                    Err(RecvError::Closed) => break 'updates Ok(token),
                }
            }
        }
    })
}

#[topcoat::runtime::shard]
async fn download_list(
    cx: &Cx,
    category: String,
    visible_pages: Signal<usize>,
    revision: Signal<usize>,
) -> Result<impl View> {
    let request_revision = revision.get();
    let category = match category.as_str() {
        "attention" => DownloadCategory::Attention,
        "history" => DownloadCategory::History,
        _ => DownloadCategory::Active,
    };
    let visible_items = visible_items(visible_pages.get());

    Ok(live! {
        let mut changed = download_events(cx).subscribe();
        'updates: loop {
            let result = service(cx)
                .list_downloads_by_category(category, None, visible_items as i64)
                .await
                .map_err(page_error);
            let token = emit! {
                download_list_content(
                    result: result,
                    category: category,
                    visible_items: visible_items,
                    visible_pages: visible_pages.clone(),
                    request_revision: request_revision
                )
            }?;
            if !connected(cx) {
                break Ok(token);
            }
            loop {
                match tokio::select! {
                    _ = crate::app::shutdown(cx).cancelled() => break 'updates Ok(token),
                    event = changed.recv() => event,
                } {
                    Ok(DownloadEvent::Changed { .. }) | Err(RecvError::Lagged(_)) => break,
                    Ok(DownloadEvent::Progress { .. }) => {}
                    Err(RecvError::Closed) => break 'updates Ok(token),
                }
            }
        }
    })
}

#[component]
async fn download_list_content(
    result: std::result::Result<DownloadPage, String>,
    category: DownloadCategory,
    visible_items: usize,
    visible_pages: Signal<usize>,
    request_revision: usize,
) -> Result<impl View> {
    let (page, error) = match result {
        Ok(page) => (Some(page), None),
        Err(error) => (None, Some(error)),
    };
    let next_before_id = page.as_ref().and_then(|page| page.next_before_id);

    Ok(view! {
        <tune-results
            class="flex min-h-0 flex-1 flex-col"
            data-request=(format!("{request_revision}:{visible_items}"))
            data-error=(error.clone().unwrap_or_default())
        >
            if let Some(error) = error {
                error_card(
                    title: "下载任务加载失败".to_owned(),
                    description: error
                )
            }
            if let Some(page) = page {
                if page.downloads.is_empty() {
                    empty_state(
                        title: download_empty_title(category).to_owned(),
                        description: download_empty_description(category).to_owned()
                    )
                } else {
                    <div
                        id="downloads-results-scroll"
                        data-scroll-region="true"
                        class="min-h-0 flex-1 overflow-y-auto overscroll-contain pr-1"
                    >
                        <div class="divide-y divide-border">
                            #[key(download.id)]
                            for download in page.downloads {
                                download_item(download: download)
                            }
                            if next_before_id.is_some() && visible_items < MAX_ITEMS {
                                more_trigger(visible_pages: visible_pages)
                            } else if next_before_id.is_some() {
                                <p
                                    class="border-t border-border py-4 text-center text-xs text-muted-foreground"
                                >
                                    "已显示前 "
                                    (MAX_ITEMS)
                                    " 条任务"
                                </p>
                            } else {
                                end_of_list()
                            }
                        </div>
                    </div>
                }
            }
        </tune-results>
    })
}

fn download_empty_title(category: DownloadCategory) -> &'static str {
    match category {
        DownloadCategory::Active => "暂无进行中的任务",
        DownloadCategory::Attention => "暂无待处理任务",
        DownloadCategory::History => "暂无历史记录",
    }
}

fn download_empty_description(category: DownloadCategory) -> &'static str {
    match category {
        DownloadCategory::Active => "从搜索页面添加歌曲后，任务会显示在这里。",
        DownloadCategory::Attention => "失败或暂停的任务会显示在这里。",
        DownloadCategory::History => "已完成或已取消的任务会显示在这里。",
    }
}

fn attention_badge(count: i64) -> String {
    if count > 99 {
        "99+".to_owned()
    } else {
        count.to_string()
    }
}

fn attention_badge_class(count: i64) -> &'static str {
    if count > 0 {
        "inline-flex h-5 min-w-5 items-center justify-center rounded-full bg-destructive px-1.5 text-[11px] font-semibold leading-none text-white"
    } else {
        "hidden h-5 min-w-5 items-center justify-center rounded-full bg-destructive px-1.5 text-[11px] font-semibold leading-none text-white"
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

    let changed = match action {
        DownloadAction::Pause => manager(cx).pause(id).await.map_err(ApiError::from),
        DownloadAction::Resume => manager(cx).resume(id).await.map_err(ApiError::from),
        DownloadAction::Cancel => manager(cx).cancel(id).await.map_err(ApiError::from),
        DownloadAction::Retry => manager(cx).retry(id).await.map_err(ApiError::from),
        DownloadAction::Delete => service(cx)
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
