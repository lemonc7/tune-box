mod song;

use crate::{
    app::state,
    components::{
        pagination::{MAX_ITEMS, MAX_PAGES, PAGE_SIZE, pagination_trigger, visible_items},
        shared::{empty_state, end_of_list, error_card, page_error},
    },
    domain::library::Song,
};
use song::song_item;
use topcoat::{
    Result,
    context::Cx,
    runtime::{Event, Signal, shard, signal},
    view::{BoxView, View, ViewExt, component, view},
};

#[shard]
pub(crate) async fn library_list(
    cx: &Cx,
    active: bool,
    filter: Signal<String>,
    revision: Signal<usize>,
    visible_pages: Signal<usize>,
) -> Result<impl View> {
    let _ = cx;
    if !active {
        return Ok(view! {}.boxed());
    }
    let query = filter.get().trim().to_owned();
    let request_revision = revision.get();
    let loaded_pages = visible_pages.get_untracked().clamp(1, MAX_PAGES);
    Ok(view! {
        library_list_content(
            query: query,
            revision: revision,
            loaded_pages: loaded_pages,
            visible_pages: visible_pages,
            request_revision: request_revision
        )
    }
    .boxed())
}

#[component]
async fn library_list_content(
    cx: &Cx,
    query: String,
    revision: Signal<usize>,
    loaded_pages: usize,
    visible_pages: Signal<usize>,
    request_revision: usize,
) -> Result<impl View> {
    let limit = visible_items(loaded_pages);
    let result = if query.len() > 128 {
        Err("搜索关键词不能超过 128 字节".to_owned())
    } else {
        state(cx)
            .service
            .library_snapshot(&query, None, limit as i64)
            .await
            .map_err(page_error)
    };
    let (snapshot, error) = match result {
        Ok(snapshot) => (Some(snapshot), None),
        Err(error) => (None, Some(error)),
    };
    Ok(view! {
        <tune-results
            class="flex min-h-0 flex-1 flex-col"
            data-request=(format!("{request_revision}:{query}"))
            data-error=(error.clone().unwrap_or_default())
        >
            if let Some(error) = error {
                error_card(title: "曲库加载失败".to_owned(), description: error)
            }
            if let Some(snapshot) = snapshot {
                <p
                    id="library-song-count"
                    class="shrink-0 pb-3 text-xs text-muted-foreground"
                >
                    "共 "
                    (snapshot.count)
                    " 首歌曲"
                </p>
                if snapshot.page.songs.is_empty() {
                    if query.is_empty() {
                        empty_state(
                            title: "曲库为空".to_owned(),
                            description: "点击“扫描曲库”读取下载目录中的音频文件。".to_owned(

                            )
                        )
                    } else {
                        empty_state(
                            title: "没有找到歌曲".to_owned(),
                            description: "可以尝试更换关键词或清空搜索条件。".to_owned(

                            )
                        )
                    }
                } else {
                    <div
                        id="library-results-scroll"
                        data-scroll-region="true"
                        class="min-h-0 flex-1 overflow-y-auto overscroll-contain pr-1"
                    >
                        <div class="divide-y divide-border">
                            library_rows(
                                songs: snapshot.page.songs,
                                revision: revision.clone()
                            )
                            <div
                                id=(format!("library-tail-{request_revision}"))
                                class="contents"
                            >
                                library_tail(
                                    query: query,
                                    before_id: snapshot.page.next_before_id,
                                    loaded_pages: loaded_pages,
                                    revision: revision,
                                    visible_pages: visible_pages,
                                    request_revision: request_revision
                                )
                            </div>
                        </div>
                    </div>
                }
            }
        </tune-results>
    })
}

#[component]
async fn library_rows(cx: &Cx, songs: Vec<Song>, revision: Signal<usize>) -> Result<impl View> {
    Ok(view! {
        <div class="divide-y divide-border">
            #[key(song.id)]
            for song in songs {
                song_item(song: song, refresh: revision.clone())
            }
        </div>
    })
}

#[component]
async fn library_tail(
    cx: &Cx,
    query: String,
    before_id: Option<i64>,
    loaded_pages: usize,
    revision: Signal<usize>,
    visible_pages: Signal<usize>,
    request_revision: usize,
) -> Result<BoxView<'_>> {
    Ok(view! {
        if let Some(before_id) = before_id {
            if loaded_pages < MAX_PAGES {
                library_page(
                    query: query,
                    before_id: before_id,
                    page: loaded_pages + 1,
                    revision: revision,
                    visible_pages: visible_pages,
                    request_revision: request_revision
                )
            } else {
                <p
                    class="border-t border-border py-4 text-center text-xs text-muted-foreground"
                >
                    "已显示前 "
                    (MAX_ITEMS)
                    " 首歌曲"
                </p>
            }
        } else {
            end_of_list()
        }
    }
    .boxed())
}

#[shard]
async fn library_page(
    cx: &Cx,
    query: String,
    before_id: i64,
    page: usize,
    revision: Signal<usize>,
    visible_pages: Signal<usize>,
    request_revision: usize,
) -> Result<BoxView<'_>> {
    let retry = signal(&cx.keyed((request_revision, page)), || 0usize);
    let attempt = retry.get();
    if !(2..=MAX_PAGES).contains(&page) || before_id <= 0 || query.len() > 128 {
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

    let Ok(next) = state(cx)
        .service
        .list_songs(&query, Some(before_id), PAGE_SIZE)
        .await
    else {
        return Ok(view! {
            pagination_trigger(
                request: format!("{page}:{attempt}"),
                counter: retry,
                failed: true
            )
        }
        .boxed());
    };
    if next.songs.is_empty() {
        return Ok(view! { end_of_list() }.boxed());
    }

    let active_revision = revision.clone();
    let loaded_pages = visible_pages.clone();
    Ok(view! {
        <tune-results
            class="contents"
            data-request=(format!("{request_revision}:{page}"))
            @tune-results-rendered=$(|event: Event| {
                event.stop_propagation();
                if active_revision.get() == request_revision {
                    if loaded_pages.get() < page {
                        loaded_pages.set(page);
                    }
                }
            })
            @tune-results-ready=$(|event: Event| event.stop_propagation())
        >
            library_rows(songs: next.songs, revision: revision.clone())
            library_tail(
                query: query,
                before_id: next.next_before_id,
                loaded_pages: page,
                revision: revision,
                visible_pages: visible_pages,
                request_revision: request_revision
            )
        </tune-results>
    }
    .boxed())
}
