use crate::{
    components::{
        library::library_list,
        shared::{action_button, action_status},
        ui::{
            button::{ButtonSize, ButtonVariant},
            icons::AppIcon,
            input::input,
            label::label as form_label,
        },
    },
    domain::library::procedure::sync_library,
};
use serde::Serialize;
use topcoat::{
    Result,
    context::Cx,
    metadata::Metadata,
    router::{href, page, query_params},
    runtime::{Event, signal},
    view::{View, attributes, view},
};

#[topcoat::router::query_params(error = bad_request)]
#[derive(Serialize)]
struct LibraryPageQuery {
    #[serde(rename = "q")]
    query: Option<String>,
}

#[page(with(Metadata::new().title("曲库 · Tune Box")))]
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
