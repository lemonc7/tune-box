//! Application icon names rendered by Topcoat's official Iconify integration.

use topcoat::{
    Result,
    context::Cx,
    icon::{icon, iconify::iconify_icon},
    view::{Attributes, Length, View, component, view},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppIcon {
    CircleAlert,
    Download,
    EllipsisVertical,
    FileMusic,
    House,
    Inbox,
    Library,
    Music,
    Play,
    Refresh,
    Search,
    Trash,
    TriangleAlert,
    X,
}

/// A decorative icon. Accessible names belong on the surrounding control.
#[component]
pub async fn app_icon(
    cx: &Cx,
    name: AppIcon,
    #[into]
    #[default(Length::em(1.0))]
    size: Length,
    #[default] attrs: Attributes,
) -> Result<impl View> {
    let data = match name {
        AppIcon::CircleAlert => iconify_icon!("lucide:circle-alert"),
        AppIcon::Download => iconify_icon!("lucide:download"),
        AppIcon::EllipsisVertical => iconify_icon!("lucide:ellipsis-vertical"),
        AppIcon::FileMusic => iconify_icon!("lucide:file-music"),
        AppIcon::House => iconify_icon!("lucide:house"),
        AppIcon::Inbox => iconify_icon!("lucide:inbox"),
        AppIcon::Library => iconify_icon!("lucide:library"),
        AppIcon::Music => iconify_icon!("lucide:music"),
        AppIcon::Play => iconify_icon!("lucide:play"),
        AppIcon::Refresh => iconify_icon!("lucide:refresh-cw"),
        AppIcon::Search => iconify_icon!("lucide:search"),
        AppIcon::Trash => iconify_icon!("lucide:trash-2"),
        AppIcon::TriangleAlert => iconify_icon!("lucide:triangle-alert"),
        AppIcon::X => iconify_icon!("lucide:x"),
    };
    Ok(view! { icon(data: data, size: size, attrs: attrs) })
}
