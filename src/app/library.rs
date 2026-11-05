mod song;
use super::pagination::{MAX_ITEMS, more_trigger, visible_items};
use super::{
    components::{action_button, action_status, empty_state, end_of_list, error_card, page_error},
    service,
};
use crate::{
    api_error::ApiError,
    error::ServiceError,
    library::LibrarySnapshot,
    service::Service,
    ui::{
        button::{ButtonSize, ButtonVariant},
        icons::AppIcon,
        input::input,
        label::label as form_label,
    },
};
use serde::Serialize;
use song::song_item;
use topcoat::{
    Result,
    context::Cx,
    router::{href, page, query_params},
    runtime::{Event, Signal, procedure, shard, signal},
    view::{View, attributes, component, view},
};
#[topcoat::router::query_params(error = bad_request)]
#[derive(Serialize)]
struct LibraryPageQuery {
    #[serde(rename = "q")]
    query: Option<String>,
}

#[page]
pub(crate) async fn library(cx: &Cx) -> Result<impl View> {
    let page_query = query_params::<LibraryPageQuery>(cx)?;
    let query = page_query
        .query
        .as_deref()
        .unwrap_or_default()
        .trim()
        .to_owned();
    let draft = signal(cx, || query.clone());
    let filter = signal(cx, || query);
    let revision = signal(cx, || 0usize);
    let visible_pages = signal(cx, || 1usize);

    Ok(view! {
        library_content(
            draft: draft,
            filter: filter,
            revision: revision,
            visible_pages: visible_pages
        )
    })
}

pub(crate) async fn load_library_snapshot(
    service: &Service,
    query: &str,
    before_id: Option<i64>,
    limit: i64,
) -> std::result::Result<LibrarySnapshot, ServiceError> {
    let page = service.list_songs(query, before_id, limit).await?;
    let count = service.count_songs().await?;
    Ok(LibrarySnapshot { page, count })
}

#[component]
async fn library_content(
    cx: &Cx,
    draft: Signal<String>,
    filter: Signal<String>,
    revision: Signal<usize>,
    visible_pages: Signal<usize>,
) -> Result<impl View> {
    let message = signal(cx, String::new);
    let syncing = signal(cx, || false);
    let busy = signal(cx, || false);
    let scan_message = message.clone();
    let scan_failed = message.clone();

    Ok(view! {
        <tune-operation
            id="library-operation"
            class="flex h-full min-h-0 flex-1 flex-col"
            :aria-busy=$(if busy.get() {
                "true"
            } else {
                if syncing.get() { "true" } else { "false" }
            })
            @tune-results-ready=$(|_event: Event| busy.set(false))
            @tune-results-failed=$(|_event: Event| {
                busy.set(false);
                message.set("曲库加载失败，请重试".to_owned());
            })
            @tune-operation-timeout=$(|_event: Event| {
                busy.set(false);
                syncing.set(false);
                message.set("请求超时，请重试".to_owned());
            })
        >
            <header class="shrink-0 border-b border-border pb-4">
                <div
                    class="flex flex-col gap-4 sm:flex-row sm:items-start sm:justify-between"
                >
                    <div>
                        <h1
                            class="text-2xl font-semibold tracking-tight text-foreground"
                        >
                            "本地曲库"
                        </h1>
                        <p class="mt-1 text-sm text-muted-foreground">
                            "管理已下载的本地音乐文件"
                        </p>
                    </div>
                    <div class="flex flex-wrap items-center gap-2">
                        action_button(
                            busy: busy.clone(),
                            label: "刷新列表".to_owned(),
                            pending_label: "刷新中…".to_owned(),
                            icon: AppIcon::Refresh,
                            variant: ButtonVariant::Outline,
                            attrs: attributes! {
                                id="library-refresh"
                                type="button"
                                @click=$(|_event: Event| {
                                    if busy.get() {
                                        return;
                                    }
                                    if syncing.get() {
                                        return;
                                    }
                                    busy.set(true);
                                    message.set("".to_owned());
                                    revision.increment();
                                })
                            }
                        )
                        action_button(
                            busy: syncing.clone(),
                            label: "扫描曲库".to_owned(),
                            pending_label: "扫描中…".to_owned(),
                            icon: AppIcon::Refresh,
                            attrs: attributes! {
                                id="library-scan"
                                type="button"
                                @click=$(|_event: Event| {
                                    if syncing.get() {
                                        return;
                                    }
                                    syncing.set(true);
                                    message.set("".to_owned());
                                    // The expression vocabulary has no try/finally; the browser
                                    // adapter clears loading even if the procedure transport fails.
                                    let _action = async || {
                                        let response = sync_library().await;
                                        if response.is_err() {
                                            scan_message.set(response.unwrap_err());
                                        }
                                        revision.increment();
                                    };
                                    let _failed = || scan_failed.set(
                                            "扫描失败，请检查网络后重试".to_owned(),
                                        );
                                    let _settled = || syncing.set(false);
                                    raw!(
                                        r#"document.getElementById("library-operation").run(${_action}, ${_failed}, ${_settled});"#,
                                        (),
                                    );
                                })
                            }
                        )
                    </div>
                </div>
                <form
                    id="library-form"
                    class="mt-4 flex gap-2"
                    action=(href!(library))
                    method="get"
                    @submit=$(|event: Event| {
                        event.prevent_default();
                        if busy.get() {
                            return;
                        }
                        busy.set(true);
                        message.set("".to_owned());
                        raw!(
                            r#"(() => {
                            const query = new URLSearchParams(
                                new FormData(document.getElementById("library-form")),
                            );
                            if (!query.get("q")) query.delete("q");
                            const value = query.toString();
                            history.replaceState(
                                history.state,
                                "",
                                value ? "/library?" + value : "/library",
                            );
                        })();"#,
                            (),
                        );
                        visible_pages.set(1);
                        filter.set(draft.get().trim().to_owned());
                        revision.increment();
                    })
                >
                    form_label(
                        attrs: attributes! { class="sr-only" for="library-query" },
                        "搜索曲库"
                    )
                    input(
                        attrs: attributes! {
                            id="library-query"
                            class="flex-1"
                            type="search"
                            name="q"
                            placeholder="搜索歌曲或歌手"
                            autocomplete="off"
                            :value=$(draft.get())
                            @input=$(|event: Event| draft.set(event.target.value))
                        }
                    )
                    action_button(
                        busy: busy.clone(),
                        label: "搜索".to_owned(),
                        pending_label: "搜索中…".to_owned(),
                        icon: AppIcon::Search,
                        size: ButtonSize::Lg,
                        attrs: attributes! { id="library-search" type="submit" }
                    )
                </form>
                action_status(message: message)
            </header>
            <div class="flex min-h-0 flex-1 flex-col pt-4">
                library_list(
                    filter: filter,
                    revision: revision,
                    visible_pages: visible_pages
                )
            </div>
        </tune-operation>
    })
}

#[shard]
async fn library_list(
    cx: &Cx,
    filter: Signal<String>,
    revision: Signal<usize>,
    visible_pages: Signal<usize>,
) -> Result<impl View> {
    let _ = cx;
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
    })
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
        load_library_snapshot(service(cx), &query, None, visible_items as i64)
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

#[procedure]
pub(crate) async fn sync_library(cx: &Cx) -> Result<std::result::Result<i64, String>> {
    match service(cx).sync_library().await {
        Ok(count) => {
            tracing::info!(song_count = count, "曲库扫描完成");
            Ok(Ok(count))
        }
        Err(error) => Ok(Err(ApiError::from(error).message().to_owned())),
    }
}
