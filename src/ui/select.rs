use topcoat::{
    Result,
    view::{Attributes, Child, StaticClass, View, class, component, view},
};

const SELECT: StaticClass = class!(
    "h-10 w-full min-w-32 appearance-none rounded-md border border-input",
    "bg-background pr-9 pl-3 text-sm text-foreground shadow-xs",
    "transition-colors outline-none",
    "focus-visible:ring-2 focus-visible:ring-ring/50",
    "disabled:pointer-events-none disabled:opacity-50",
);

/// A consistently styled native select without the experimental
/// `appearance: base-select` picker API.
#[component]
pub async fn select(
    #[default] mut attrs: Attributes,
    #[default] child: Child<'_>,
) -> Result<impl View> {
    Ok(view! {
        <span class=(class!("relative block", attrs.remove("class")))>
            <select class=(SELECT) (attrs)>(child)</select>
            <svg
                class="pointer-events-none absolute top-1/2 right-3 size-4 -translate-y-1/2 text-muted-foreground"
                viewBox="0 0 24 24"
                fill="none"
                stroke="currentColor"
                stroke-width="2"
                stroke-linecap="round"
                stroke-linejoin="round"
                aria-hidden="true"
            >
                <path d="m6 9 6 6 6-6"></path>
            </svg>
        </span>
    })
}
