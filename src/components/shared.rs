use crate::app::{api::ApiError, home};
use crate::components::ui::{
    alert::{AlertVariant, alert, alert_description, alert_title},
    icons::{AppIcon, app_icon},
    spinner::spinner,
};
use topcoat::{
    Result,
    context::Cx,
    router::href,
    runtime::{Expr, link_attrs, prefetch_mode},
    view::{Attributes, View, attributes, component, view},
};
pub(crate) fn page_error(error: crate::domain::error::ServiceError) -> String {
    ApiError::from(error).message().to_owned()
}
pub(crate) fn artists(values: &[String]) -> String {
    if values.is_empty() {
        "未知歌手".to_owned()
    } else {
        values.join(" / ")
    }
}

#[component]
pub(crate) async fn empty_state(cx: &Cx, title: String, description: String) -> Result<impl View> {
    Ok(view! { list_state(title: title, description: Some(description)) })
}

#[component]
pub(crate) async fn loading_state(cx: &Cx, visible: Expr<bool>) -> Result<impl View> {
    Ok(view! {
        list_state(
            title: "正在加载…".to_owned(),
            loading: true,
            attrs: attributes! { :hidden=$(!visible) }
        )
    })
}

#[component]
async fn list_state(
    cx: &Cx,
    title: String,
    #[default] description: Option<String>,
    #[default] loading: bool,
    #[default] attrs: Attributes,
) -> Result<impl View> {
    Ok(view! {
        <div
            class="flex min-h-40 w-full min-w-0 flex-col items-center justify-center gap-4 rounded-xl border border-dashed border-border p-6 text-center"
            role="status"
            (attrs)
        >
            <div
                class="flex size-10 shrink-0 items-center justify-center rounded-lg bg-muted text-muted-foreground"
                aria-hidden="true"
            >
                if loading {
                    spinner(size: 20, label: "正在加载".to_owned())
                } else {
                    app_icon(name: AppIcon::Inbox, size: 20)
                }
            </div>
            <div class="flex max-w-sm flex-col items-center gap-2">
                <h2 class="text-lg font-medium tracking-tight text-foreground">
                    (title)
                </h2>
                if let Some(description) = description {
                    <p class="text-balance text-sm text-muted-foreground">
                        (description)
                    </p>
                }
            </div>
        </div>
    })
}

#[component]
pub(crate) async fn error_card(cx: &Cx, title: String, description: String) -> Result<impl View> {
    Ok(view! {
        alert(
            variant: AlertVariant::Destructive,
            attrs: attributes! {
                class="border-destructive/30 bg-destructive/5 p-4"
                role="alert"
            },
            app_icon(name: AppIcon::TriangleAlert, size: 18)
            alert_title((title))
            alert_description((description))
        )
    })
}

#[component]
pub(crate) async fn error_page(
    cx: &Cx,
    code: u16,
    title: String,
    message: String,
) -> Result<impl View> {
    let home_attrs = link_attrs(cx, href!(home), prefetch_mode(cx));
    Ok(view! {
        <section
            class="flex min-h-64 w-full flex-1 flex-col items-center justify-center px-6 py-12 text-center"
            aria-labelledby="error-page-title"
        >
            <div
                class="flex size-12 items-center justify-center rounded-xl bg-destructive/10 text-destructive"
                aria-hidden="true"
            >
                app_icon(name: AppIcon::CircleAlert, size: 24)
            </div>
            <div class="mt-6 text-sm font-medium text-destructive">
                "错误 "
                (code)
            </div>
            <h1
                id="error-page-title"
                class="mt-2 text-2xl font-semibold tracking-tight text-foreground sm:text-3xl"
            >
                (title)
            </h1>
            <p
                class="mt-3 max-w-md text-balance text-sm text-muted-foreground sm:text-base"
            >
                (message)
            </p>
            <a
                class="mt-6 inline-flex h-9 items-center justify-center gap-2 rounded-md bg-primary px-4 text-sm font-medium text-primary-foreground no-underline transition-colors hover:bg-primary/80"
                (home_attrs)
            >
                app_icon(name: AppIcon::House, size: 16)
                "返回首页"
            </a>
        </section>
    })
}

#[component]
pub(crate) async fn end_of_list(cx: &Cx) -> Result<impl View> {
    Ok(view! {
        <p class="py-5 text-center text-xs text-muted-foreground">"已经到底了"</p>
    })
}

/// Shared appearance only; event handlers and state belong to the page.
#[component]
pub(crate) async fn action_button(
    cx: &Cx,
    busy: topcoat::runtime::Signal<bool>,
    label: String,
    pending_label: String,
    icon: AppIcon,
    #[default] disabled: bool,
    #[default] variant: crate::components::ui::button::ButtonVariant,
    #[default] size: crate::components::ui::button::ButtonSize,
    #[default] attrs: topcoat::view::Attributes,
) -> Result<impl View> {
    use crate::components::ui::button::button;
    Ok(view! {
        button(
            variant: variant,
            size: size,
            attrs: attributes! {
                (attrs)
                :disabled=$(if busy.get() { true } else { disabled })
                :aria-busy=$(if busy.get() { "true" } else { "false" })
                :aria-label=$(if busy.get() {
                    pending_label.clone()
                } else {
                    label.clone()
                })
            },
            <span class="relative inline-block size-4 shrink-0" aria-hidden="true">
                <span
                    data-loading-icon="true"
                    :class=$(if busy.get() {
                        "absolute inset-0 inline-flex"
                    } else {
                        "hidden"
                    })
                >
                    spinner(size: 16, label: pending_label.clone())
                </span>
                <span
                    :class=$(if busy.get() {
                        "hidden"
                    } else {
                        "absolute inset-0 inline-flex"
                    })
                >
                    app_icon(name: icon, size: 16)
                </span>
            </span>
            <span data-action-label="true">
                $(if busy.get() { pending_label.clone() } else { label.clone() })
            </span>
        )
    })
}

#[component]
pub(crate) async fn action_status(
    cx: &Cx,
    message: topcoat::runtime::Signal<String>,
) -> Result<impl View> {
    Ok(view! {
        <p
            class="mt-2 text-xs text-destructive"
            :hidden=$(message.get().is_empty())
            role="status"
            aria-live="polite"
            aria-atomic="true"
        >
            $(message.get())
        </p>
    })
}

#[component]
pub(crate) async fn cover_image(
    cx: &Cx,
    source: String,
    placeholder: AppIcon,
) -> Result<impl View> {
    Ok(view! {
        if source.is_empty() {
            <div
                class="flex size-14 shrink-0 items-center justify-center rounded-lg bg-muted text-muted-foreground"
                aria-hidden="true"
            >
                app_icon(name: placeholder, size: 20)
            </div>
        } else {
            <img
                class="size-14 shrink-0 rounded-lg bg-muted object-cover"
                src=(source)
                alt=""
                loading="lazy"
            >
        }
    })
}
