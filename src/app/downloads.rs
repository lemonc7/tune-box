use crate::{
    components::{
        downloads::{download_attention_badge, download_list},
        shared::{action_button, action_status},
        ui::{
            button::ButtonVariant,
            icons::AppIcon,
            tabs::{tabs_list, tabs_trigger},
        },
    },
    domain::download::DownloadCategory,
};
use serde::Serialize;
use topcoat::{
    Result,
    context::Cx,
    metadata::Metadata,
    router::{href, page, query_params},
    runtime::{Event, link_attrs, prefetch_mode, signal},
    view::{View, attributes, component, view},
};

#[topcoat::router::query_params(error = bad_request)]
#[derive(Serialize)]
struct DownloadPageQuery {
    category: Option<DownloadCategory>,
}

#[page(with(Metadata::new().title("下载 · Tune Box")))]
pub(crate) async fn downloads(cx: &Cx) -> Result<impl View> {
    let query = query_params::<DownloadPageQuery>(cx)?;
    let category = query.category.unwrap_or(DownloadCategory::Active);
    let visible_pages = signal(cx, || 1usize);
    let revision = signal(cx, || 0usize);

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
