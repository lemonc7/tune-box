use crate::components::ui::button::{ButtonSize, ButtonVariant, button};
use topcoat::{
    Result,
    context::Cx,
    runtime::{Event, Signal},
    view::{View, attributes, component, view},
};

// All page lists use the same bounded, accumulated pagination.
pub(crate) const PAGE_SIZE: i64 = 20;
pub(crate) const MAX_ITEMS: usize = 500;
pub(crate) const MAX_PAGES: usize = MAX_ITEMS / PAGE_SIZE as usize;

pub(crate) fn visible_items(pages: usize) -> usize {
    pages.clamp(1, MAX_PAGES) * PAGE_SIZE as usize
}

#[component]
pub(crate) async fn more_trigger(cx: &Cx, visible_pages: Signal<usize>) -> Result<impl View> {
    let page = visible_pages.get_untracked();
    Ok(view! {
        pagination_trigger(
            request: page.to_string(),
            counter: visible_pages,
            failed: false
        )
    })
}

#[component]
pub(crate) async fn pagination_trigger(
    cx: &Cx,
    request: String,
    counter: Signal<usize>,
    failed: bool,
) -> Result<impl View> {
    Ok(view! {
        <tune-pagination
            class="flex items-center justify-center border-t border-border py-4"
            data-request=(request)
            data-failed=(failed.then_some("true"))
        >
            button(
                variant: ButtonVariant::Ghost,
                size: ButtonSize::Sm,
                attrs: attributes! {
                    type="button"
                    class="text-xs text-muted-foreground"
                    @click=$(|_event: Event| counter.increment())
                },
                (if failed { "加载失败，点击重试" } else { "加载更多" })
            )
        </tune-pagination>
    })
}
