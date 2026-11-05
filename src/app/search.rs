mod track;
use super::pagination::{MAX_ITEMS, MAX_PAGES, PAGE_SIZE, more_trigger, visible_items};
use super::{
    components::{action_button, action_status, empty_state, end_of_list, error_card, page_error},
    home, service,
};
use crate::{
    error::ServiceError,
    request::SearchRequest,
    service::Service,
    ui::{
        button::ButtonSize, icons::AppIcon, input::input, label::label as form_label,
        select::select,
    },
};
use serde::Serialize;
use std::collections::HashSet;
use topcoat::{
    Result,
    context::Cx,
    router::{href, query_params},
    runtime::{Event, Signal, shard, signal},
    view::{View, ViewExt, attributes, component, view},
};
use track::track_item;
#[topcoat::router::query_params(error = bad_request)]
#[derive(Serialize)]
struct SearchPageQuery {
    provider: Option<String>,
    #[serde(rename = "q")]
    query: Option<String>,
    pages: Option<usize>,
}

pub(super) async fn render(cx: &Cx) -> Result<impl View> {
    let providers = service(cx).providers();
    let page_query = query_params::<SearchPageQuery>(cx)?;
    let query = page_query
        .query
        .as_deref()
        .unwrap_or_default()
        .trim()
        .to_owned();
    let selected_provider = select_provider(&providers, page_query.provider.as_deref());
    let provider = signal(cx, || selected_provider.clone().unwrap_or_default());
    let draft = signal(cx, || query.clone());
    let submitted = signal(cx, || query);
    let visible_pages = signal(cx, || page_query.pages.unwrap_or(1).clamp(1, MAX_PAGES));

    Ok(view! {
        cx =>
        search_content(
            providers: providers,
            selected_provider: selected_provider,
            provider: provider,
            draft: draft,
            submitted: submitted,
            visible_pages: visible_pages
        )
    })
}

#[component]
async fn search_content(
    cx: &Cx,
    providers: Vec<String>,
    selected_provider: Option<String>,
    provider: Signal<String>,
    draft: Signal<String>,
    submitted: Signal<String>,
    visible_pages: Signal<usize>,
) -> Result<impl View> {
    let busy = signal(cx, || false);
    let message = signal(cx, String::new);
    let revision = signal(cx, || 0usize);
    let submitted_provider = signal(cx, || provider.get_untracked());
    let providers = providers
        .into_iter()
        .map(|provider| {
            let is_selected = selected_provider.as_ref() == Some(&provider);
            (provider, is_selected)
        })
        .collect::<Vec<_>>();
    let disabled = providers.is_empty();

    Ok(view! {
        <tune-operation
            class="flex h-full min-h-0 flex-1 flex-col"
            :aria-busy=$(if busy.get() { "true" } else { "false" })
            @tune-results-ready=$(|_event: Event| busy.set(false))
            @tune-results-failed=$(|_event: Event| {
                busy.set(false);
                message.set("搜索失败，请重试".to_owned());
            })
            @tune-operation-timeout=$(|_event: Event| {
                busy.set(false);
                message.set("请求超时，请重试".to_owned());
            })
        >
            <header class="shrink-0 border-b border-border pb-4">
                <h1 class="text-2xl font-semibold tracking-tight text-foreground">
                    "搜索音乐"
                </h1>
                <p class="mt-1 text-sm text-muted-foreground">
                    "搜索歌曲并添加到下载队列。"
                </p>
                <form
                    id="search-form"
                    class="mt-4 flex flex-col gap-3 sm:flex-row"
                    action=(href!(home))
                    method="get"
                    @submit=$(|event: Event| {
                        event.prevent_default();
                        if busy.get() {
                            return;
                        }
                        busy.set(true);
                        message.set("".to_owned());
                        visible_pages.set(1);
                        submitted_provider.set(provider.get());
                        submitted.set(draft.get().trim().to_owned());
                        revision.increment();
                    })
                >
                    form_label(
                        attrs: attributes! { class="sr-only" for="search-provider" },
                        "音乐来源"
                    )
                    select(
                        attrs: attributes! {
                            id="search-provider"
                            class="w-full sm:w-auto"
                            name="provider"
                            required=(true)
                            disabled=(disabled)
                            aria-label="音乐来源"
                            :value=$(provider.get())
                            @change=$(|event: Event| provider.set(event.target.value))
                        },
                        for (provider, is_selected) in providers {
                            <option value=(provider.clone()) selected=(is_selected)>
                                (provider)
                            </option>
                        }
                    )
                    form_label(
                        attrs: attributes! { class="sr-only" for="search-query" },
                        "搜索歌曲"
                    )
                    input(
                        attrs: attributes! {
                            id="search-query"
                            class="w-full sm:flex-1"
                            type="search"
                            name="q"
                            :value=$(draft.get())
                            @input=$(|event: Event| draft.set(event.target.value))
                            placeholder="输入歌曲名、歌手或专辑"
                            autocomplete="off"
                            required=(true)
                        }
                    )
                    action_button(
                        busy: busy.clone(),
                        label: "搜索".to_owned(),
                        pending_label: "搜索中…".to_owned(),
                        icon: AppIcon::Search,
                        size: ButtonSize::Lg,
                        disabled: disabled,
                        attrs: attributes! { id="search-submit" type="submit" }
                    )
                </form>
                action_status(message: message)
            </header>
            <div class="flex min-h-0 flex-1 flex-col pt-4">
                search_results(
                    provider: submitted_provider,
                    query: submitted,
                    visible_pages: visible_pages,
                    revision: revision
                )
            </div>
        </tune-operation>
    })
}

#[shard]
pub(crate) async fn search_results(
    cx: &Cx,
    provider: Signal<String>,
    query: Signal<String>,
    visible_pages: Signal<usize>,
    revision: Signal<usize>,
) -> Result<impl View> {
    let _ = cx;
    let request_revision = revision.get();
    let provider_value = provider.get();
    let query_value = query.get().trim().to_owned();
    let visible_items = visible_items(visible_pages.get());
    if query_value.is_empty() {
        return Ok(view! {
            <tune-results
                class="flex min-h-0 flex-1 flex-col"
                data-request=(request_revision)
            >
                empty_state(
                    title: "开始搜索".to_owned(),
                    description: "输入歌曲名、歌手或专辑，搜索结果会显示在这里。".to_owned(

                    )
                )
            </tune-results>
        }
        .boxed());
    }

    // Keep the existing results mounted while the next shard response is pending.
    // A suspense fallback here removes the scroll container on every appended page.
    Ok(view! {
        search_result_content(
            provider: provider_value,
            query: query_value,
            visible_items: visible_items,
            visible_pages: visible_pages,
            request_revision: request_revision
        )
    }
    .boxed())
}

#[component]
async fn search_result_content(
    cx: &Cx,
    provider: String,
    query: String,
    visible_items: usize,
    visible_pages: Signal<usize>,
    request_revision: usize,
) -> Result<impl View> {
    let result = load_search_results(service(cx), &provider, &query, visible_items)
        .await
        .map_err(page_error);
    let (result, error) = match result {
        Ok(result) => (Some(result), None),
        Err(error) => (None, Some(error)),
    };

    Ok(view! {
        <tune-results
            class="flex min-h-0 flex-1 flex-col"
            data-request=(format!(
                "{request_revision}:{visible_items}:{provider}:{query}",
            ))
            data-error=(error.clone().unwrap_or_default())
            data-search-results="true"
            data-search-provider=(provider)
            data-search-query=(query)
            data-search-pages=(visible_items / PAGE_SIZE as usize)
            data-search-ready=(if result.is_some() { "true" } else { "false" })
        >
            if let Some(error) = error {
                error_card(title: "搜索失败".to_owned(), description: error)
            }
            if let Some(result) = result {
                let loaded_count = result.tracks.len();
                if result.tracks.is_empty() {
                    empty_state(
                        title: "没有找到结果".to_owned(),
                        description: "可以尝试更换关键词或音乐来源。".to_owned(

                        )
                    )
                } else {
                    <div class="flex shrink-0 items-center justify-between gap-4 pb-2">
                        <h2 class="text-sm font-medium text-foreground">
                            "搜索结果"
                        </h2>
                        <p class="text-xs text-muted-foreground">
                            "共 "
                            (result.total)
                            " 首"
                        </p>
                    </div>
                    <div
                        id="search-results-scroll"
                        data-scroll-region="true"
                        class="min-h-0 flex-1 overflow-y-auto overscroll-contain pr-1"
                    >
                        <div class="divide-y divide-border">
                            #[key(format!("{}:{}", track.provider, track.id))]
                            for track in result.tracks {
                                track_item(track: track)
                            }
                            if loaded_count < result.total && visible_items < MAX_ITEMS {
                                more_trigger(visible_pages: visible_pages)
                            } else if loaded_count < result.total {
                                <p
                                    class="border-t border-border py-4 text-center text-xs text-muted-foreground"
                                >
                                    "已显示前 "
                                    (MAX_ITEMS)
                                    " 首结果"
                                </p>
                            } else {
                                end_of_list()
                            }
                        </div>
                    </div>
                }
            }
        </tune-results>
    }
    .boxed())
}

async fn load_search_results(
    service: &Service,
    provider: &str,
    query: &str,
    visible_items: usize,
) -> std::result::Result<crate::music::MusicResult, ServiceError> {
    let visible_items = visible_items.clamp(PAGE_SIZE as usize, MAX_ITEMS);
    let page_count = visible_items.div_ceil(PAGE_SIZE as usize);
    let mut combined = service
        .search(SearchRequest {
            provider: provider.to_owned(),
            query: query.to_owned(),
            page: 1,
            limit: PAGE_SIZE,
        })
        .await?;
    let mut seen = combined
        .tracks
        .iter()
        .map(|track| (track.provider.clone(), track.id.clone()))
        .collect::<HashSet<_>>();
    for page in 2..=page_count {
        if combined.tracks.len() >= combined.total {
            break;
        }
        let next = service
            .search(SearchRequest {
                provider: provider.to_owned(),
                query: query.to_owned(),
                page: page as i64,
                limit: PAGE_SIZE,
            })
            .await?;
        if next.tracks.is_empty() {
            combined.total = combined.tracks.len();
            break;
        }
        let before = combined.tracks.len();
        combined.tracks.extend(
            next.tracks
                .into_iter()
                .filter(|track| seen.insert((track.provider.clone(), track.id.clone()))),
        );
        if combined.tracks.len() == before {
            combined.total = combined.tracks.len();
            break;
        }
    }
    combined.tracks.truncate(visible_items);
    combined.limit = visible_items as i64;
    Ok(combined)
}

fn select_provider(providers: &[String], requested: Option<&str>) -> Option<String> {
    requested
        .and_then(|requested| {
            providers
                .iter()
                .find(|provider| provider.as_str() == requested)
        })
        .or_else(|| {
            providers
                .iter()
                .find(|provider| provider.as_str() == "netease")
        })
        .or_else(|| providers.first())
        .cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn growing_and_restoring_search_only_fetches_missing_pages() {
        let (service, calls) = crate::service::music::tests::fixture().await;
        let first = load_search_results(&service, "test", "song", 20)
            .await
            .unwrap();
        let second = load_search_results(&service, "test", "song", 40)
            .await
            .unwrap();
        assert_eq!(first.tracks, second.tracks[..20]);
        assert_eq!(second.tracks.len(), 40);
        assert_eq!(
            second,
            load_search_results(&service, "test", "song", 40)
                .await
                .unwrap()
        );
        assert_eq!(calls.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn stops_when_upstream_returns_empty_or_duplicate_pages() {
        let (service, calls) = crate::service::music::tests::fixture().await;
        for query in ["empty", "duplicate"] {
            let result = load_search_results(&service, "test", query, 500)
                .await
                .unwrap();
            assert_eq!(result.tracks.len(), 20);
            assert_eq!(result.total, 20);
        }
        assert_eq!(calls.lock().unwrap().len(), 4);
    }
}
