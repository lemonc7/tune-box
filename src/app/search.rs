use super::home;
use crate::{
    components::{
        search::search_results,
        shared::{action_button, action_status},
        ui::{
            button::ButtonSize, icons::AppIcon, input::input, label::label as form_label,
            select::select,
        },
    },
    web::state,
};
use topcoat::{
    Result,
    context::Cx,
    router::href,
    runtime::{Event, signal},
    view::{View, attributes, component, view},
};

#[component]
pub(super) async fn panel(cx: &Cx) -> Result<impl View> {
    let providers = state(cx).service.providers();
    let selected_provider = providers
        .iter()
        .find(|provider| provider.as_str() == "netease")
        .or_else(|| providers.first())
        .cloned();
    let provider = signal(cx, || selected_provider.clone().unwrap_or_default());
    let draft = signal(cx, String::new);
    let submitted = signal(cx, String::new);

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
                            class="w-full sm:w-auto sm:min-w-32 sm:shrink-0"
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
                    revision: revision
                )
            </div>
        </tune-operation>
    })
}
