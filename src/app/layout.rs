use crate::app::{downloads, home, library};
use crate::components::{
    player::player_bar,
    shared::error_page,
    ui::icons::{AppIcon, app_icon},
};
use topcoat::{
    Result,
    asset::asset,
    context::{Cx, context},
    router::{Slot, StatusCode, error::NotFoundError, href},
    runtime::{link_attrs, prefetch_mode},
    tailwind,
    view::{ViewExt, error_boundary, view},
};
pub(in crate::app) async fn render<'a>(
    cx: &'a Cx,
    slot: Slot<'a>,
) -> Result<topcoat::view::BoxView<'a>> {
    let request_timeout_ms = context::<std::time::Duration>(cx).as_millis() + 5000;
    let search_current = href!(home).is_current(cx);
    let downloads_current = href!(downloads::downloads).is_current(cx);
    let library_current = href!(library::library).is_current(cx);
    let search_class = navigation_class(search_current);
    let downloads_class = navigation_class(downloads_current);
    let library_class = navigation_class(library_current);
    let home_logo_attrs = link_attrs(cx, href!(home), prefetch_mode(cx));
    let search_nav_attrs = link_attrs(cx, href!(home), prefetch_mode(cx));
    let downloads_nav_attrs = link_attrs(cx, href!(downloads::downloads), prefetch_mode(cx));
    let library_nav_attrs = link_attrs(cx, href!(library::library), prefetch_mode(cx));
    Ok(view! {
        <!DOCTYPE html>
        <html lang="zh-CN">
            <head>
                topcoat::metadata::tags()
                <meta name="color-scheme" content="light dark">
                <link rel="icon" href=(asset!("assets/favicon.ico"))>
                <link rel="stylesheet" href=(tailwind::stylesheet!())>
                <script src=(asset!("assets/player.js")) defer=(true)></script>
                <script src=(asset!("assets/search.js")) defer=(true)></script>
                <script src=(asset!("assets/feedback.js")) defer=(true)></script>
                <script src=(asset!("assets/pagination.js")) defer=(true)></script>
                topcoat::runtime::script()
            </head>
            <body data-request-timeout-ms=(request_timeout_ms)>
                <div
                    class="flex h-dvh min-h-0 flex-col overflow-hidden bg-background text-foreground"
                >
                    <header
                        class="z-30 shrink-0 border-b border-border bg-background/80 shadow-sm backdrop-blur-xl"
                    >
                        <nav
                            class="mx-auto flex h-14 w-full max-w-7xl items-center px-4 sm:px-6 lg:px-8"
                            aria-label="主导航"
                        >
                            <a
                                class="mr-3 flex items-center gap-2.5 font-semibold tracking-tight text-foreground no-underline sm:mr-8"
                                aria-label="Tune Box 首页"
                                data-search-navigation="true"
                                (home_logo_attrs)
                            >
                                <span
                                    class="flex size-8 items-center justify-center rounded-lg bg-primary text-primary-foreground shadow-sm"
                                    aria-hidden="true"
                                >
                                    app_icon(name: AppIcon::Music, size: 17)
                                </span>
                                <span class="hidden sm:block">"Tune Box"</span>
                            </a>
                            <div
                                id="primary-navigation"
                                class="flex items-center gap-1 rounded-xl bg-muted/80 p-1"
                            >
                                <a
                                    id="search-navigation"
                                    data-search-navigation="true"
                                    class=(search_class)
                                    aria-current=(search_current.then_some("page"))
                                    (search_nav_attrs)
                                >
                                    app_icon(name: AppIcon::Search, size: 16)
                                    <span class="hidden sm:inline">"搜索"</span>
                                </a>
                                <a
                                    class=(downloads_class)
                                    aria-current=(downloads_current.then_some("page"))
                                    (downloads_nav_attrs)
                                >
                                    app_icon(name: AppIcon::Download, size: 16)
                                    <span class="hidden sm:inline">"下载"</span>
                                </a>
                                <a
                                    class=(library_class)
                                    aria-current=(library_current.then_some("page"))
                                    (library_nav_attrs)
                                >
                                    app_icon(name: AppIcon::Library, size: 16)
                                    <span class="hidden sm:inline">"曲库"</span>
                                </a>
                            </div>
                        </nav>
                    </header>
                    <main
                        id="app-main"
                        class="mx-auto flex min-h-0 w-full max-w-7xl flex-1 flex-col overflow-hidden px-4 py-4 sm:px-6 sm:py-5 lg:px-8"
                        tabindex="-1"
                    >
                        <div class="flex min-h-0 flex-1 flex-col">
                            error_boundary(
                                fallback: |error| {
                                    if error.downcast_ref::<NotFoundError>().is_none() {
                                        return Err(error);
                                    }

                                    Ok(
                                        view! {
                                            (StatusCode::NOT_FOUND)
                                            error_page(
                                                code: 404,
                                                title: "页面不存在".to_owned(),
                                                message: "你访问的页面可能已被移动或删除。".to_owned(

                                                )
                                            )
                                        },
                                    )
                                },
                                (slot)
                            )
                        </div>
                    </main>
                    player_bar()
                </div>
            </body>
        </html>
    }
    .boxed())
}

fn navigation_class(current: bool) -> &'static str {
    if current {
        "flex h-8 items-center gap-2 rounded-lg bg-background px-3 text-sm font-medium text-primary no-underline shadow-sm transition-colors hover:bg-background hover:text-primary"
    } else {
        "flex h-8 items-center gap-2 rounded-lg px-3 text-sm font-medium text-muted-foreground no-underline transition-colors hover:bg-background hover:text-foreground"
    }
}
