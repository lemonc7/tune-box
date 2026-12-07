mod song;

use crate::{
    components::{
        pagination::{MAX_ITEMS, more_trigger, visible_items},
        shared::{empty_state, end_of_list, error_card, page_error},
    },
    web::state,
};
use song::song_item;
use topcoat::{
    Result,
    context::Cx,
    runtime::{Signal, shard},
    view::{View, ViewExt, component, view},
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
    let visible_items = visible_items(visible_pages.get());
    Ok(view! {
        library_list_content(
            query: query,
            revision: revision,
            visible_items: visible_items,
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
    visible_items: usize,
    visible_pages: Signal<usize>,
    request_revision: usize,
) -> Result<impl View> {
    let result = if query.len() > 128 {
        Err("搜索关键词不能超过 128 字节".to_owned())
    } else {
        state(cx)
            .service
            .library_snapshot(&query, None, visible_items as i64)
            .await
            .map_err(page_error)
    };
    let (snapshot, error) = match result {
        Ok(snapshot) => (Some(snapshot), None),
        Err(error) => (None, Some(error)),
    };
    let next_before_id = snapshot
        .as_ref()
        .and_then(|snapshot| snapshot.page.next_before_id);

    Ok(view! {
        <tune-results
            class="flex min-h-0 flex-1 flex-col"
            data-request=(format!("{request_revision}:{visible_items}:{query}"))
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
                            #[key(song.id)]
                            for song in snapshot.page.songs {
                                song_item(song: song, refresh: revision.clone())
                            }
                            if next_before_id.is_some() && visible_items < MAX_ITEMS {
                                more_trigger(visible_pages: visible_pages)
                            } else if next_before_id.is_some() {
                                <p
                                    class="border-t border-border py-4 text-center text-xs text-muted-foreground"
                                >
                                    "已显示前 "
                                    (MAX_ITEMS)
                                    " 首歌曲"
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
