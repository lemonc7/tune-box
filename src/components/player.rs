use crate::components::ui::{
    button::{ButtonSize, ButtonVariant, button},
    icons::{AppIcon, app_icon},
};
use topcoat::{
    Result,
    context::Cx,
    tailwind,
    view::{View, attributes, component, view},
};

#[component]
pub(crate) async fn player_bar(cx: &Cx) -> Result<impl View> {
    // The browser owns this template's shadow DOM so page updates cannot restart audio.
    Ok(view! {
        <tune-player id="player" class="shrink-0">
            <template>
                <link rel="stylesheet" href=(tailwind::stylesheet!())>
                <style>
                    ":host { display: block; } [hidden] { display: none !important; }"
                </style>
                <aside
                    class="border-t border-border bg-background text-foreground"
                    aria-label="音乐播放器"
                    hidden=(true)
                >
                    <div
                        class="mx-auto flex min-h-20 w-full max-w-7xl items-center gap-4 px-4 py-3 sm:px-6 lg:px-8"
                    >
                        <div
                            data-cover-placeholder="true"
                            class="flex size-12 shrink-0 items-center justify-center rounded-lg bg-muted text-muted-foreground"
                            aria-hidden="true"
                        >
                            app_icon(name: AppIcon::Music, size: 20)
                        </div>
                        <img
                            data-cover="true"
                            class="size-12 shrink-0 rounded-lg object-cover"
                            alt=""
                            hidden=(true)
                        >
                        <div class="hidden min-w-0 w-48 shrink-0 sm:block">
                            <div
                                data-title="true"
                                class="truncate text-sm font-medium text-foreground"
                            ></div>
                            <div
                                data-artists="true"
                                class="truncate text-xs text-muted-foreground"
                            ></div>
                        </div>
                        <div class="min-w-0 flex-1">
                            <audio
                                class="block h-10 w-full"
                                controls=(true)
                                preload="metadata"
                                aria-label="音乐播放器"
                            ></audio>
                            <p
                                data-error="true"
                                class="mt-1 text-xs text-destructive"
                                role="alert"
                                hidden=(true)
                            >
                                "试听资源加载失败"
                            </p>
                        </div>
                        button(
                            variant: ButtonVariant::Ghost,
                            size: ButtonSize::Icon,
                            attrs: attributes! {
                                data-close="true"
                                type="button"
                                aria-label="关闭播放器"
                            },
                            app_icon(name: AppIcon::X, size: 18)
                        )
                    </div>
                </aside>
            </template>
        </tune-player>
    })
}
