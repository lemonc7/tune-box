use crate::ui::button::{ButtonSize, ButtonVariant, button};
use topcoat::{
    Result,
    runtime::{Event, Signal},
    view::{View, attributes, component, view},
};

// All page lists use the same bounded, accumulated pagination.
pub(super) const PAGE_SIZE: i64 = 20;
pub(super) const MAX_ITEMS: usize = 500;
pub(super) const MAX_PAGES: usize = MAX_ITEMS / PAGE_SIZE as usize;

pub(super) fn visible_items(pages: usize) -> usize {
    pages.clamp(1, MAX_PAGES) * PAGE_SIZE as usize
}

#[component]
pub(super) async fn more_trigger(visible_pages: Signal<usize>) -> Result<impl View> {
    let page = visible_pages.get_untracked();
    Ok(view! {
        <div
            class="flex items-center justify-center border-t border-border py-4"
            data-infinite-trigger="true"
            data-infinite-page=(page)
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
        </div>
    })
}
