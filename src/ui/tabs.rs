use topcoat::{
    Result,
    context::Cx,
    runtime::Expr,
    view::{Attributes, Child, StaticClass, View, class, component, view},
};

/// A row of controls for selecting a panel.
#[component]
pub async fn tabs_list(
    cx: &Cx,
    #[default] mut attrs: Attributes,
    #[default] child: Child<'_>,
) -> Result<impl View> {
    Ok(view! {
        <div
            class=(class!(
                "inline-flex w-fit items-center gap-1 rounded-lg border border-border p-1",
                attrs.remove("class"),
            ))
            (attrs)
        >
            (child)
        </div>
    })
}

/// Classes for a tab trigger's active and hover states.
const TRIGGER: StaticClass = class!(
    "inline-flex shrink-0 cursor-pointer items-center justify-center gap-2",
    "rounded-md px-3 py-1.5 text-sm font-medium whitespace-nowrap transition-colors outline-none",
    "focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2",
    "focus-visible:ring-offset-background text-muted-foreground",
    "hover:bg-foreground/5 hover:text-foreground",
    "aria-[current=page]:bg-foreground/10 aria-[current=page]:text-foreground",
    "aria-[current=page]:hover:bg-foreground/10",
);

/// A link that selects a panel.
///
/// `active` accepts a boolean or runtime expression and controls the selected styling
/// and `aria-current="page"`. Pass the destination as `href` in `attrs`. To select a
/// panel locally, handle the click, prevent navigation, and update the selected-tab
/// signal.
#[component]
pub async fn tabs_trigger(
    cx: &Cx,
    /// Whether this trigger selects the visible panel.
    #[into]
    #[default(false.into())]
    active: Expr<bool>,
    /// Extra attributes for the `<a>` element.
    #[default]
    mut attrs: Attributes,
    /// The trigger's label.
    #[default]
    child: Child<'_>,
) -> Result<impl View> {
    Ok(view! {
        <a
            :aria-current=$(active.then_some("page"))
            class=(class!(TRIGGER, attrs.remove("class")))
            (attrs)
        >
            (child)
        </a>
    })
}
