use crate::components::ui::{
    badge::{BadgeVariant, badge},
    button::{ButtonSize, ButtonVariant, button, button_variants},
    dropdown_menu::{
        dropdown_menu, dropdown_menu_content, dropdown_menu_item, dropdown_menu_trigger,
    },
    floating::FloatingAlign,
    icons::{AppIcon, app_icon},
};
use topcoat::{
    Result,
    context::Cx,
    view::{View, attributes, component, view},
};

#[component]
pub(crate) async fn download_results(cx: &Cx) -> Result<impl View> {
    Ok(view! {
        <div
            id="downloads-results-scroll"
            data-scroll-region="true"
            class="min-h-0 flex-1 overflow-y-auto overscroll-contain pr-1 pt-4"
        >
            <p
                data-download-list-status=""
                role="status"
                class="rounded-xl border border-dashed border-border p-6 text-center text-sm text-muted-foreground"
            >
                "正在加载下载任务…"
            </p>
            <div data-download-rows="" class="divide-y divide-border"></div>
            <div
                data-download-pagination=""
                class="border-t border-border py-3 text-center"
                hidden=(true)
            >
                button(
                    variant: ButtonVariant::Ghost,
                    attrs: attributes! { type="button" data-download-more="" },
                    "加载更多"
                )
            </div>
            <p
                data-download-end=""
                class="border-t border-border py-4 text-center text-xs text-muted-foreground"
                hidden=(true)
            ></p>
        </div>
        <template data-download-template="">
            <article class="py-5">
                <div class="flex items-start gap-4">
                    <div
                        class="relative flex size-12 shrink-0 items-center justify-center overflow-hidden rounded-lg bg-muted text-muted-foreground"
                    >
                        app_icon(name: AppIcon::Music, size: 20)
                        <img
                            data-cover=""
                            alt=""
                            loading="lazy"
                            class="absolute inset-0 size-full object-cover"
                            hidden=(true)
                        >
                    </div>
                    <div class="min-w-0 flex-1">
                        <div class="flex min-w-0 flex-wrap items-center gap-2">
                            <h2
                                class="min-w-0 truncate text-sm font-medium text-foreground"
                            ></h2>
                            badge(
                                variant: BadgeVariant::Secondary,
                                attrs: attributes! {
                                    data-status=""
                                    class="shrink-0 rounded-full data-[tone=info]:bg-info/10 data-[tone=info]:text-info data-[tone=primary]:bg-primary data-[tone=primary]:text-primary-foreground data-[tone=processing]:bg-processing/10 data-[tone=processing]:text-processing data-[tone=warning]:bg-warning/10 data-[tone=warning]:text-warning data-[tone=failed]:bg-destructive/10 data-[tone=failed]:text-destructive"
                                }
                            )
                        </div>
                        <p
                            data-artists=""
                            class="mt-1 truncate text-sm text-muted-foreground"
                        ></p>
                        <p
                            data-details=""
                            class="mt-1 truncate text-xs text-muted-foreground"
                        ></p>
                    </div>
                    dropdown_menu(
                        attrs: attributes! { data-actions-menu="" hidden=(true) },
                        dropdown_menu_trigger(
                            target: "",
                            attrs: attributes! {
                                data-actions-trigger=""
                                aria-label="任务操作"
                                class=(button_variants(ButtonVariant::Outline, ButtonSize::Icon))
                            },
                            app_icon(name: AppIcon::EllipsisVertical, size: 17)
                        )
                        dropdown_menu_content(
                            id: "",
                            align: FloatingAlign::End,
                            attrs: attributes! { data-actions="" class="[&>button]:min-h-9" },
                            dropdown_menu_item(
                                attrs: attributes! { data-download-action="pause" },
                                "暂停"
                            )
                            dropdown_menu_item(
                                attrs: attributes! { data-download-action="resume" },
                                "继续"
                            )
                            dropdown_menu_item(
                                attrs: attributes! {
                                    data-download-action="cancel" class="text-destructive"
                                },
                                "取消任务"
                            )
                            dropdown_menu_item(
                                attrs: attributes! { data-download-action="retry" },
                                "重新下载"
                            )
                            dropdown_menu_item(
                                attrs: attributes! {
                                    data-download-action="delete" class="text-destructive"
                                },
                                "删除记录"
                            )
                        )
                    )
                </div>
                <div data-progress-container="" class="mt-4" hidden=(true)>
                    <progress
                        class="block h-1.5 w-full accent-primary"
                        aria-label="下载进度"
                        max="100"
                    ></progress>
                    <div
                        class="mt-2 flex items-center justify-between gap-4 text-xs text-muted-foreground"
                    >
                        <span data-bytes="" class="truncate"></span>
                        <span data-percent="" class="shrink-0"></span>
                    </div>
                </div>
                <p
                    data-error=""
                    class="mt-3 rounded-md bg-muted px-3 py-2 text-sm text-muted-foreground"
                    hidden=(true)
                ></p>
            </article>
        </template>
        <dialog
            data-download-confirm=""
            aria-labelledby="download-confirm-title"
            aria-describedby="download-confirm-description"
            class="m-auto w-[min(24rem,calc(100%-2rem))] rounded-xl border border-border bg-background p-5 text-foreground shadow-xl backdrop:bg-black/50"
        >
            <h2 id="download-confirm-title" class="font-semibold"></h2>
            <p
                id="download-confirm-description"
                class="mt-2 text-sm text-muted-foreground"
            ></p>
            <form method="dialog" class="mt-5 flex justify-end gap-2">
                button(
                    variant: ButtonVariant::Outline,
                    attrs: attributes! { value="dismiss" autofocus=(true) },
                    "返回"
                )
                button(
                    variant: ButtonVariant::Destructive,
                    attrs: attributes! { value="confirm" data-confirm-action="" },
                    "确认"
                )
            </form>
        </dialog>
    })
}
