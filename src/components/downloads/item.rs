use crate::{
    app::downloads::change_download,
    components::{
        presentation::download_progress,
        shared::{artists, cover_image},
        ui::{
            alert_dialog::alert_dialog,
            badge::{BadgeVariant, badge},
            button::{ButtonSize, ButtonVariant, button, button_variants},
            dialog::{
                dialog_content, dialog_description, dialog_footer, dialog_header, dialog_title,
            },
            dropdown_menu::{
                dropdown_menu, dropdown_menu_content, dropdown_menu_item, dropdown_menu_trigger,
            },
            floating::FloatingAlign,
            icons::{AppIcon, app_icon},
            progress::progress as progress_bar,
            spinner::spinner,
        },
    },
    domain::download::{Download, DownloadEvent, Status},
    web::state,
};
use tokio::sync::broadcast::error::RecvError;
use topcoat::{
    Result,
    context::Cx,
    runtime::{Event, Signal, connected, signal},
    view::{Attributes, View, attributes, component, element_id, emit, live, view},
};
#[component]
pub(super) async fn download_item(cx: &Cx, download: Download) -> Result<impl View> {
    let action_message = signal(cx, String::new);
    let id = download.id;
    let status = download.status;
    let (status_label, status_variant, status_class) = status_presentation(status);
    let artists = artists(&download.metadata.artists);
    let details = [
        download.metadata.album.clone(),
        download.metadata.date.clone(),
        download.provider.clone(),
    ]
    .into_iter()
    .filter(|value| !value.is_empty())
    .collect::<Vec<_>>()
    .join(" • ");
    let cover = download.metadata.cover_url.clone();
    let failed = status == Status::Failed;
    let completed = status == Status::Completed;
    let active = matches!(status, Status::Resolving | Status::Downloading);
    let actions = download_actions(status);
    let error = download.error_message.clone();

    Ok(view! {
        <article class="py-5">
            <div class="flex items-start gap-4">
                cover_image(source: cover, placeholder: AppIcon::Music)
                <div class="min-w-0 flex-1">
                    <div class="flex min-w-0 flex-wrap items-center gap-2">
                        <h2
                            class="min-w-0 truncate text-sm font-medium text-foreground"
                        >
                            (download.metadata.name)
                        </h2>
                        badge(
                            variant: status_variant,
                            attrs: attributes! { class=(format!("shrink-0 rounded-full {status_class}")) },
                            (status_label)
                        )
                    </div>
                    <p class="mt-1 truncate text-sm text-muted-foreground">(artists)</p>
                    if !details.is_empty() {
                        <p class="mt-1 truncate text-xs text-muted-foreground">
                            (details)
                        </p>
                    }
                </div>
                if !actions.is_empty() {
                    download_action_menu(
                        download_id: id,
                        actions: actions,
                        message: action_message.clone()
                    )
                }
            </div>
            if active {
                download_progress_region(
                    download_id: id,
                    downloaded_bytes: download.downloaded_bytes,
                    total_bytes: download.total_bytes
                )
            } else {
                download_progress_content(
                    downloaded_bytes: download.downloaded_bytes,
                    total_bytes: download.total_bytes,
                    completed: completed,
                    active: false
                )
            }
            if let Some(error) = error {
                <p
                    class=(if failed {
                        "mt-3 rounded-md bg-destructive/10 px-3 py-2 text-sm text-destructive"
                    } else {
                        "mt-3 rounded-md bg-muted px-3 py-2 text-sm text-muted-foreground"
                    })
                    role=(if failed { "alert" } else { "status" })
                >
                    (error)
                </p>
            }
            <p class="mt-3 text-xs text-muted-foreground" role="status">
                $(action_message.get())
            </p>
        </article>
    })
}

#[component]
async fn download_progress_region(
    cx: &Cx,
    download_id: i64,
    downloaded_bytes: i64,
    total_bytes: Option<i64>,
) -> Result<impl View> {
    Ok(live! {
        let state = state(cx);
        let mut changed = state.download_events.subscribe();
        let mut downloaded_bytes = downloaded_bytes;
        let mut total_bytes = total_bytes;
        'updates: loop {
            let token = emit! {
                download_progress_content(
                    downloaded_bytes: downloaded_bytes,
                    total_bytes: total_bytes,
                    completed: false,
                    active: true
                )
            }?;
            if !connected(cx) {
                break Ok(token);
            }
            loop {
                match tokio::select! {
                    _ = state.shutdown.cancelled() => break 'updates Ok(token),
                    event = changed.recv() => event,
                } {
                    Ok(
                        DownloadEvent::Progress {
                            id,
                            downloaded_bytes: next_downloaded_bytes,
                            total_bytes: next_total_bytes,
                        },
                    ) if id == download_id => {
                        downloaded_bytes = next_downloaded_bytes;
                        total_bytes = next_total_bytes;
                        break;
                    }
                    Ok(_) => {}
                    Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => break 'updates Ok(token),
                }
            }
        }
    })
}

#[component]
async fn download_progress_content(
    cx: &Cx,
    downloaded_bytes: i64,
    total_bytes: Option<i64>,
    completed: bool,
    active: bool,
) -> Result<impl View> {
    let progress = download_progress(downloaded_bytes, total_bytes, completed, active);

    Ok(view! {
        <div class="mt-4">
            progress_bar(
                value: progress.percent as f32,
                attrs: attributes! {
                    class="block h-1.5"
                    aria-label=(format!("下载进度 {:.0}%", progress.percent))
                }
            )
            <div
                class="mt-2 flex items-center justify-between gap-4 text-xs text-muted-foreground"
            >
                <span class="truncate">(progress.downloaded_text)</span>
                <span class="shrink-0">(progress.percent_text)</span>
            </div>
        </div>
    })
}

#[component]
async fn download_action_menu(
    cx: &Cx,
    download_id: i64,
    actions: Vec<DownloadActionPresentation>,
    message: Signal<String>,
) -> Result<impl View> {
    let menu_id = element_id(cx);
    let pending = signal(cx, || false);
    let operation_id = format!("download-{download_id}-operation");
    let confirmations = actions.clone();

    Ok(view! {
        <tune-operation
            id=(operation_id)
            class="shrink-0"
            :aria-busy=$(if pending.get() { "true" } else { "false" })
            @tune-operation-timeout=$(|_event: Event| {
                pending.set(false);
                message.set("请求超时，请重试".to_owned());
            })
        >
            dropdown_menu(
                dropdown_menu_trigger(
                    target: &menu_id,
                    attrs: attributes! {
                        class=(button_variants(ButtonVariant::Outline, ButtonSize::Icon))
                        aria-label="任务操作"
                        :disabled=$(pending.get())
                    },
                    <span
                        :class=$(if pending.get() { "inline-flex" } else { "hidden" })
                    >
                        spinner(size: 17, label: "正在处理任务")
                    </span>
                    <span
                        :class=$(if pending.get() { "hidden" } else { "inline-flex" })
                    >
                        app_icon(name: AppIcon::EllipsisVertical, size: 17)
                    </span>
                )
                dropdown_menu_content(
                    id: &menu_id,
                    align: FloatingAlign::End,
                    attrs: attributes! { aria-label="任务操作" },
                    #[key(action.action)]
                    for action in actions {
                        download_action_button(
                            download_id: download_id,
                            menu_id: menu_id.clone(),
                            action: action,
                            message: message.clone(),
                            pending: pending.clone()
                        )
                    }
                )
            )
            // Modal dialogs must be outside the popover that their trigger closes.
            for action in confirmations {
                if let Some(confirmation) = action.confirmation {
                    download_confirmation(
                        download_id: download_id,
                        action_name: action.action.to_owned(),
                        confirmation: confirmation,
                        message: message.clone(),
                        pending: pending.clone()
                    )
                }
            }
        </tune-operation>
    })
}

#[component]
async fn download_action_button(
    cx: &Cx,
    download_id: i64,
    menu_id: String,
    action: DownloadActionPresentation,
    message: Signal<String>,
    pending: Signal<bool>,
) -> Result<impl View> {
    let attrs = if action.confirmation.is_some() {
        attributes! {
            commandfor=(format!("download-{download_id}-{}-dialog", action.action))
            command="show-modal"
            class="text-destructive hover:bg-destructive/10"
            :disabled=$(pending.get())
        }
    } else {
        download_action_attrs(cx, download_id, action.action.to_owned(), message, pending)
    };
    Ok(view! {
        dropdown_menu_item(
            close: action.confirmation.is_none().then_some(menu_id.as_str()),
            attrs: attrs,
            (action.label)
        )
    })
}

fn download_action_attrs(
    cx: &Cx,
    download_id: i64,
    action_name: String,
    message: Signal<String>,
    pending: Signal<bool>,
) -> Attributes {
    let operation_id = format!("download-{download_id}-operation");
    let failed_message = message.clone();
    attributes! {
        :disabled=$(pending.get())
        @click=$(|_e: Event| {
            pending.set(true);
            let _action = async || {
                message.set(change_download(download_id, action_name).await);
            };
            let _failed = || failed_message.set("操作失败，请重试".to_owned());
            let _settled = || pending.set(false);
            raw!(
                r#"document.getElementById(${operation_id}).run(${_action}, ${_failed}, ${_settled});"#,
                (),
            )
        })
    }
}

#[component]
async fn download_confirmation(
    cx: &Cx,
    download_id: i64,
    action_name: String,
    confirmation: Confirmation,
    message: Signal<String>,
    pending: Signal<bool>,
) -> Result<impl View> {
    let dialog_id = format!("download-{download_id}-{action_name}-dialog");
    let title_id = format!("{dialog_id}-title");
    let description_id = format!("{dialog_id}-description");
    let execute = download_action_attrs(cx, download_id, action_name, message, pending);
    Ok(view! {
        alert_dialog(
            open: false,
            attrs: attributes! {
                id=(dialog_id.clone())
                aria-labelledby=(title_id.clone())
                aria-describedby=(description_id.clone())
            },
            dialog_content(
                dialog_header(
                    dialog_title(
                        attrs: attributes! { id=(title_id) },
                        (confirmation.title)
                    )
                    dialog_description(
                        attrs: attributes! { id=(description_id) },
                        (confirmation.description)
                    )
                )
                dialog_footer(
                    button(
                        variant: ButtonVariant::Outline,
                        attrs: attributes! {
                            type="button"
                            commandfor=(dialog_id.clone())
                            command="close"
                        },
                        "返回"
                    )
                    button(
                        variant: ButtonVariant::Destructive,
                        attrs: attributes! {
                            type="button"
                            commandfor=(dialog_id)
                            command="close"
                            (execute)
                        },
                        (confirmation.label)
                    )
                )
            )
        )
    })
}

#[derive(Clone, Copy)]
struct Confirmation {
    title: &'static str,
    description: &'static str,
    label: &'static str,
}

#[derive(Clone, Copy)]
struct DownloadActionPresentation {
    action: &'static str,
    label: &'static str,
    confirmation: Option<Confirmation>,
}

fn download_actions(status: Status) -> Vec<DownloadActionPresentation> {
    let mut actions = Vec::new();
    if matches!(
        status,
        Status::Pending | Status::Resolving | Status::Downloading
    ) {
        actions.push(DownloadActionPresentation {
            action: "pause",
            label: "暂停",
            confirmation: None,
        });
    }
    if status == Status::Paused {
        actions.push(DownloadActionPresentation {
            action: "resume",
            label: "继续",
            confirmation: None,
        });
    }
    if !matches!(
        status,
        Status::Completed | Status::Failed | Status::Cancelled
    ) {
        actions.push(DownloadActionPresentation {
            action: "cancel",
            label: "取消",
            confirmation: Some(Confirmation {
                title: "确认取消任务？",
                description: "当前下载会停止，之后仍然可以重新下载。",
                label: "确认取消",
            }),
        });
    }
    if matches!(status, Status::Failed | Status::Cancelled) {
        actions.push(DownloadActionPresentation {
            action: "retry",
            label: "重新下载",
            confirmation: None,
        });
    }
    if matches!(
        status,
        Status::Completed | Status::Failed | Status::Cancelled
    ) {
        actions.push(DownloadActionPresentation {
            action: "delete",
            label: "删除记录",
            confirmation: Some(Confirmation {
                title: "确认删除记录？",
                description: "这条下载记录将从任务列表中移除。",
                label: "确认删除",
            }),
        });
    }
    actions
}

fn status_presentation(status: Status) -> (&'static str, BadgeVariant, &'static str) {
    match status {
        Status::Pending => ("等待中", BadgeVariant::Secondary, ""),
        Status::Resolving => (
            "解析资源",
            BadgeVariant::Secondary,
            "[&]:bg-info/10 [&]:text-info",
        ),
        Status::Downloading => ("下载中", BadgeVariant::Primary, ""),
        Status::Downloaded => (
            "等待标签",
            BadgeVariant::Secondary,
            "[&]:bg-processing/10 [&]:text-processing",
        ),
        Status::Tagging => (
            "写入标签",
            BadgeVariant::Secondary,
            "[&]:bg-processing/10 [&]:text-processing",
        ),
        Status::Paused => (
            "已暂停",
            BadgeVariant::Secondary,
            "[&]:bg-warning/10 [&]:text-warning",
        ),
        Status::Completed => (
            "已完成",
            BadgeVariant::Secondary,
            "[&]:bg-success/10 [&]:text-success",
        ),
        Status::Failed => ("失败", BadgeVariant::Destructive, ""),
        Status::Cancelled => ("已取消", BadgeVariant::Outline, ""),
    }
}
