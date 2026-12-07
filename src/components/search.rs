mod track;

use crate::{
    components::{
        pagination::{MAX_ITEMS, MAX_PAGES, PAGE_SIZE, pagination_trigger, visible_items},
        shared::{empty_state, end_of_list, error_card, page_error},
    },
    domain::{
        Service,
        error::ServiceError,
        music::{MusicResult, SearchRequest, Track},
    },
    web::state,
};
use std::collections::HashSet;
use topcoat::{
    Result,
    context::Cx,
    runtime::{Signal, shard, signal},
    view::{BoxView, View, ViewExt, component, view},
};
use track::track_item;

type TrackKey = (String, String);

#[shard]
pub(crate) async fn search_results(
    cx: &Cx,
    provider: Signal<String>,
    query: Signal<String>,
    revision: Signal<usize>,
) -> Result<impl View> {
    let _ = cx;
    let request_revision = revision.get();
    let provider_value = provider.get();
    let query_value = query.get().trim().to_owned();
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

    Ok(view! {
        search_result_content(
            provider: provider_value,
            query: query_value,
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
    request_revision: usize,
) -> Result<impl View> {
    let result = fetch_search_page(&state(cx).service, &provider, &query, 1)
        .await
        .map_err(page_error);
    let (result, error) = match result {
        Ok(mut result) => {
            retain_new_tracks(&mut result.tracks, &mut HashSet::new());
            (Some(result), None)
        }
        Err(error) => (None, Some(error)),
    };
    Ok(view! {
        <tune-results
            class="flex min-h-0 flex-1 flex-col"
            data-request=(format!("{request_revision}:{provider}:{query}"))
            data-error=(error.clone().unwrap_or_default())
        >
            if let Some(error) = error {
                error_card(title: "搜索失败".to_owned(), description: error)
            }
            if let Some(result) = result {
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
                        let seen = result.tracks.iter().map(track_key).collect();
                        search_rows(tracks: result.tracks)
                        <div
                            id=(format!("search-tail-{request_revision}"))
                            class="contents"
                        >
                            search_tail(
                                provider: provider,
                                query: query,
                                page: 1,
                                total: result.total,
                                seen: seen
                            )
                        </div>
                    </div>
                }
            }
        </tune-results>
    }
    .boxed())
}

#[component]
async fn search_rows(cx: &Cx, tracks: Vec<Track>) -> Result<impl View> {
    Ok(view! {
        <div class="divide-y divide-border">
            #[key(track_key(&track))]
            for track in tracks {
                track_item(track: track)
            }
        </div>
    })
}

#[component]
async fn search_tail(
    cx: &Cx,
    provider: String,
    query: String,
    page: usize,
    total: usize,
    seen: Vec<TrackKey>,
) -> Result<BoxView<'_>> {
    Ok(view! {
        if seen.len() >= total {
            end_of_list()
        } else if page >= MAX_PAGES {
            <p
                class="border-t border-border py-4 text-center text-xs text-muted-foreground"
            >
                "已显示前 "
                (MAX_ITEMS)
                " 首结果"
            </p>
        } else {
            search_page(
                provider: provider,
                query: query,
                page: page + 1,
                total: total,
                seen: seen
            )
        }
    }
    .boxed())
}

// Each request owns only the tail after the already rendered rows.
#[shard]
async fn search_page(
    cx: &Cx,
    provider: String,
    query: String,
    page: usize,
    total: usize,
    seen: Vec<TrackKey>,
) -> Result<BoxView<'_>> {
    let retry = signal(cx, || 0usize);
    let attempt = retry.get();
    if !(2..=MAX_PAGES).contains(&page) || seen.len() > visible_items(page - 1) {
        return Ok(view! { end_of_list() }.boxed());
    }
    if attempt == 0 {
        return Ok(view! {
            pagination_trigger(
                request: format!("{page}:{attempt}"),
                counter: retry,
                failed: false
            )
        }
        .boxed());
    }

    let Ok(next) = fetch_search_page(&state(cx).service, &provider, &query, page).await else {
        return Ok(view! {
            pagination_trigger(
                request: format!("{page}:{attempt}"),
                counter: retry,
                failed: true
            )
        }
        .boxed());
    };

    let mut keys: HashSet<_> = seen.iter().cloned().collect();
    let mut tracks = next.tracks;
    retain_new_tracks(&mut tracks, &mut keys);
    if tracks.is_empty() {
        return Ok(view! { end_of_list() }.boxed());
    }
    let mut seen = seen;
    seen.extend(tracks.iter().map(track_key));

    Ok(view! {
        <div class="border-t border-border">search_rows(tracks: tracks)</div>
        search_tail(
            provider: provider,
            query: query,
            page: page,
            total: total,
            seen: seen
        )
    }
    .boxed())
}

fn track_key(track: &Track) -> TrackKey {
    (track.provider.clone(), track.id.clone())
}

fn retain_new_tracks(tracks: &mut Vec<Track>, seen: &mut HashSet<TrackKey>) {
    tracks.retain(|track| seen.insert(track_key(track)));
}

async fn fetch_search_page(
    service: &Service,
    provider: &str,
    query: &str,
    page: usize,
) -> std::result::Result<MusicResult, ServiceError> {
    let mut result = service
        .search(SearchRequest {
            provider: provider.to_owned(),
            query: query.to_owned(),
            page: page as i64,
            limit: PAGE_SIZE,
        })
        .await?;
    result.tracks.truncate(PAGE_SIZE as usize);
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn search_pages_are_fetched_and_cached_individually() {
        let (service, calls, _) = crate::domain::music::service::tests::fixture().await;
        let first = fetch_search_page(&service, "test", "song", 1)
            .await
            .unwrap();
        let second = fetch_search_page(&service, "test", "song", 2)
            .await
            .unwrap();
        assert_ne!(first.tracks, second.tracks);
        assert_eq!(second.tracks.len(), 20);
        assert_eq!(second.page, 2);
        assert_eq!(
            second,
            fetch_search_page(&service, "test", "song", 2)
                .await
                .unwrap()
        );
        assert_eq!(calls.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn empty_or_duplicate_pages_have_no_new_tracks() {
        let (service, calls, _) = crate::domain::music::service::tests::fixture().await;
        for query in ["empty", "duplicate"] {
            let first = fetch_search_page(&service, "test", query, 1).await.unwrap();
            let mut seen = first.tracks.iter().map(track_key).collect();
            let mut next = fetch_search_page(&service, "test", query, 2)
                .await
                .unwrap()
                .tracks;
            retain_new_tracks(&mut next, &mut seen);
            assert!(next.is_empty());
        }
        assert_eq!(calls.lock().unwrap().len(), 4);
    }
}
