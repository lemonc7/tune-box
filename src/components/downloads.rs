mod item;

use crate::{
    components::{
        pagination::{MAX_ITEMS, more_trigger, visible_items},
        shared::{empty_state, end_of_list, error_card, page_error},
    },
    domain::download::{DownloadCategory, DownloadEvent, DownloadPage},
    web::state,
};
use item::download_item;
use tokio::sync::broadcast::{Receiver, error::RecvError};
use tokio_util::sync::CancellationToken;
use topcoat::{
    Result,
    context::Cx,
    runtime::{Signal, connected, shard},
    view::{View, ViewExt, component, emit, live, view},
};

#[shard]
pub(crate) async fn download_attention_badge(cx: &Cx, active: bool) -> Result<impl View> {
    if !active {
        return Ok(view! {}.boxed());
    }
    Ok(live! {
        let state = state(cx);
        let mut changed = state.download_events.subscribe();
        loop {
            let count = state.service.count_attention_downloads().await.unwrap_or(0);
            let token = emit! {
                <span class=(attention_badge_class(count))>
                    (attention_badge(count))
                </span>
            }?;
            if !connected(cx)
                || !wait_for_download_change(&mut changed, &state.shutdown).await {
                break Ok(token);
            }
        }
    }
    .boxed())
}

#[shard]
pub(crate) async fn download_list(
    cx: &Cx,
    active: bool,
    category: String,
    visible_pages: Signal<usize>,
    revision: Signal<usize>,
) -> Result<impl View> {
    if !active {
        return Ok(view! {}.boxed());
    }
    let request_revision = revision.get();
    let category = match category.as_str() {
        "attention" => DownloadCategory::Attention,
        "history" => DownloadCategory::History,
        _ => DownloadCategory::Active,
    };
    let visible_items = visible_items(visible_pages.get());

    Ok(live! {
        let state = state(cx);
        let mut changed = state.download_events.subscribe();
        loop {
            let result = state
                .service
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
            if !connected(cx)
                || !wait_for_download_change(&mut changed, &state.shutdown).await {
                break Ok(token);
            }
        }
    }
    .boxed())
}

async fn wait_for_download_change(
    events: &mut Receiver<DownloadEvent>,
    shutdown: &CancellationToken,
) -> bool {
    loop {
        match tokio::select! {
            _ = shutdown.cancelled() => return false,
            event = events.recv() => event,
        } {
            Ok(DownloadEvent::Changed { .. }) | Err(RecvError::Lagged(_)) => return true,
            Ok(DownloadEvent::Progress { .. }) => {}
            Err(RecvError::Closed) => return false,
        }
    }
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
