use crate::ui::button::{ButtonSize, ButtonVariant, button};
use topcoat::{
    Result,
    context::Cx,
    runtime::{Event, Signal},
    view::{View, attributes, component, view},
};

// All page lists use the same bounded, accumulated pagination.
pub(in crate::app) const PAGE_SIZE: i64 = 20;
pub(in crate::app) const MAX_ITEMS: usize = 500;
pub(in crate::app) const MAX_PAGES: usize = MAX_ITEMS / PAGE_SIZE as usize;

pub(in crate::app) fn visible_items(pages: usize) -> usize {
    pages.clamp(1, MAX_PAGES) * PAGE_SIZE as usize
}

#[component]
pub(in crate::app) async fn more_trigger(
    cx: &Cx,
    visible_pages: Signal<usize>,
) -> Result<impl View> {
    let page = visible_pages.get_untracked();
    Ok(view! {
        <tune-pagination
            class="flex items-center justify-center border-t border-border py-4"
            data-page=(page)
        >
            button(
                variant: ButtonVariant::Ghost,
                size: ButtonSize::Sm,
                attrs: attributes! {
                    type="button"
                    class="text-xs text-muted-foreground"
                    @click=$(|_event: Event| visible_pages.increment())
                },
                "加载更多"
            )
        </tune-pagination>
    })
}
