//! Lucide-style inline SVG icons rendered by Topcoat views.
//!
//! Topcoat 0.11's Iconify companion crate is not available from the registry mirror
//! used by this project, so the small application icon set lives here. The icons stay
//! server-rendered, inherit `currentColor`, and require no browser dependency.

use topcoat::{
    Result,
    view::{Attributes, Length, View, class, component, view},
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
    LoaderCircle,
    Music,
    Play,
    Refresh,
    Search,
    Trash,
    TriangleAlert,
    X,
}

/// A decorative application icon. Accessible names belong on the surrounding control.
#[component]
pub async fn app_icon(
    name: AppIcon,
    #[into]
    #[default(Length::em(1.0))]
    size: Length,
    #[default] mut attrs: Attributes,
) -> Result<impl View> {
    Ok(view! {
        <svg
            width=(size)
            height=(size)
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="2"
            stroke-linecap="round"
            stroke-linejoin="round"
            aria-hidden="true"
            focusable="false"
            class=(class!("shrink-0", attrs.remove("class")))
            (attrs)
        >
            match name {
                AppIcon::CircleAlert => {
                    <circle cx="12" cy="12" r="10"></circle>
                    <line x1="12" x2="12" y1="8" y2="12"></line>
                    <line x1="12" x2="12.01" y1="16" y2="16"></line>
                }
                AppIcon::Download => {
                    <path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"></path>
                    <polyline points="7 10 12 15 17 10"></polyline>
                    <line x1="12" x2="12" y1="15" y2="3"></line>
                }
                AppIcon::EllipsisVertical => {
                    <circle cx="12" cy="12" r="1"></circle>
                    <circle cx="12" cy="5" r="1"></circle>
                    <circle cx="12" cy="19" r="1"></circle>
                }
                AppIcon::FileMusic => {
                    <path
                        d="M14.5 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7.5L14.5 2z"
                    ></path>
                    <polyline points="14 2 14 8 20 8"></polyline>
                    <circle cx="10" cy="16" r="2"></circle>
                    <path d="M12 16v-5l4-1v4"></path>
                }
                AppIcon::Inbox => {
                    <polyline points="22 12 16 12 14 15 10 15 8 12 2 12"></polyline>
                    <path
                        d="M5.45 5.11 2 12v6a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-6l-3.45-6.89A2 2 0 0 0 16.76 4H7.24a2 2 0 0 0-1.79 1.11z"
                    ></path>
                }
                AppIcon::House => {
                    <path d="M15 21v-8a1 1 0 0 0-1-1h-4a1 1 0 0 0-1 1v8"></path>
                    <path
                        d="M3 10a2 2 0 0 1 .71-1.53l7-5.84a2 2 0 0 1 2.58 0l7 5.84A2 2 0 0 1 21 10v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"
                    ></path>
                }
                AppIcon::Library => {
                    <path d="m16 6 4 14"></path>
                    <path d="M12 6v14"></path>
                    <path d="M8 8v12"></path>
                    <path d="M4 4v16"></path>
                }
                AppIcon::LoaderCircle => {
                    <path d="M21 12a9 9 0 1 1-6.22-8.56"></path>
                }
                AppIcon::Music => {
                    <circle cx="8" cy="18" r="4"></circle>
                    <path d="M12 18V2l7 4"></path>
                }
                AppIcon::Play => {
                    <polygon points="6 3 20 12 6 21 6 3"></polygon>
                }
                AppIcon::Refresh => {
                    <path d="M21 12a9 9 0 0 0-15-6.7L3 8"></path>
                    <path d="M3 3v5h5"></path>
                    <path d="M3 12a9 9 0 0 0 15 6.7l3-2.7"></path>
                    <path d="M21 21v-5h-5"></path>
                }
                AppIcon::Search => {
                    <circle cx="11" cy="11" r="8"></circle>
                    <path d="m21 21-4.3-4.3"></path>
                }
                AppIcon::Trash => {
                    <path d="M3 6h18"></path>
                    <path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6"></path>
                    <path d="M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"></path>
                    <line x1="10" x2="10" y1="11" y2="17"></line>
                    <line x1="14" x2="14" y1="11" y2="17"></line>
                }
                AppIcon::TriangleAlert => {
                    <path
                        d="m21.73 18-8-14a2 2 0 0 0-3.46 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3"
                    ></path>
                    <path d="M12 9v4"></path>
                    <path d="M12 17h.01"></path>
                }
                AppIcon::X => {
                    <path d="M18 6 6 18"></path>
                    <path d="m6 6 12 12"></path>
                }
            }
        </svg>
    })
}
