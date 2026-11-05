use crate::ui::{
    button::{ButtonSize, ButtonVariant, button},
    icons::{AppIcon, app_icon},
};
use topcoat::{
    Result,
    runtime::{Event, Signal},
    view::{View, attributes, component, view},
};
#[component]
pub(super) async fn player_bar(
    name: Signal<String>,
    artists: Signal<String>,
    cover: Signal<String>,
    visible: Signal<bool>,
    error: Signal<String>,
) -> Result<impl View> {
    Ok(view! {
        <aside
            id="player"
            :class=$(if visible.get() {
                "fixed inset-x-0 bottom-0 z-50 border-t border-border bg-background/95 shadow-[0_-4px_20px_rgba(0,0,0,0.06)] backdrop-blur-xl"
            } else {
                "fixed inset-x-0 bottom-0 z-50 hidden border-t border-border bg-background/95 shadow-[0_-4px_20px_rgba(0,0,0,0.06)] backdrop-blur-xl"
            })
            aria-label="音乐播放器"
        >
            <div
                class="mx-auto flex min-h-20 w-full max-w-7xl items-center gap-4 px-4 py-3 sm:px-6 lg:px-8"
            >
                <div
                    id="player-cover-placeholder"
                    :class=$(if cover.get().is_empty() {
                        "flex size-12 shrink-0 items-center justify-center rounded-lg bg-muted text-muted-foreground"
                    } else {
                        "hidden"
                    })
                    aria-hidden="true"
                >
                    app_icon(name: AppIcon::Music, size: 20)
                </div>
                <img
                    id="player-cover"
                    :class=$(if cover.get().is_empty() {
                        "hidden"
                    } else {
                        "size-12 shrink-0 rounded-lg object-cover"
                    })
                    :src=$(cover.get())
                    alt=""
                >
                <div class="hidden min-w-0 w-48 shrink-0 sm:block">
                    <div
                        id="player-title"
                        class="truncate text-sm font-medium text-foreground"
                    >
                        $(name.get())
                    </div>
                    <div
                        id="player-artists"
                        class="truncate text-xs text-muted-foreground"
                    >
                        $(artists.get())
                    </div>
                </div>
                <div class="min-w-0 flex-1">
                    <tune-audio
                        id="player-audio"
                        class="block h-10 w-full"
                        @tune-audio-error=$(|_event: Event| {
                            error.set("试听资源加载失败".to_owned());
                        })
                    ></tune-audio>
                    <p
                        id="player-error"
                        :class=$(if error.get().is_empty() {
                            "hidden"
                        } else {
                            "mt-1 text-xs text-destructive"
                        })
                        role="alert"
                    >
                        $(error.get())
                    </p>
                </div>
                button(
                    variant: ButtonVariant::Ghost,
                    size: ButtonSize::Icon,
                    attrs: attributes! {
                        id="player-close"
                        class="size-8 rounded-md bg-muted text-muted-foreground hover:text-foreground"
                        type="button"
                        aria-label="关闭播放器"
                        @click=$(|_event: Event| {
                            raw!(
                                r#"document.getElementById("player-audio").stop();"#,
                                (),
                            );
                            visible.set(false);
                            error.set("".to_owned());
                        })
                    },
                    app_icon(name: AppIcon::X, size: 18)
                )
            </div>
        </aside>
    })
}
