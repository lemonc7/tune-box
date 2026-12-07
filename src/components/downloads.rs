mod item;

use crate::{
    components::{
        pagination::{MAX_ITEMS, more_trigger, visible_items},
        shared::{empty_state, end_of_list, error_card, page_error},
    },
    domain::download::{DownloadCategory, DownloadEvent, DownloadPage},
    web::{download_events, service, shutdown},
};
use item::download_item;
use tokio::sync::broadcast::error::RecvError;
use topcoat::{
    Result,
    context::Cx,
    runtime::{Signal, connected, shard},
    view::{View, component, emit, live, view},
};

#[component]
pub(crate) async fn download_attention_badge(cx: &Cx) -> Result<impl View> {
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
                    _ = shutdown(cx).cancelled() => break 'updates Ok(token),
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

#[shard]
pub(crate) async fn download_list(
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
                    _ = shutdown(cx).cancelled() => break 'updates Ok(token),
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
    cx: &Cx,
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
