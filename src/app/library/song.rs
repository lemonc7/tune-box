use crate::{
    app::error::ApiError,
    app::{
        _shared::components::{artists, cover_image},
        service,
    },
    domain::library::Song,
    presentation::format_bytes,
    ui::{
        alert_dialog::alert_dialog,
        button::{ButtonSize, ButtonVariant, button},
        dialog::{dialog_content, dialog_description, dialog_footer, dialog_header, dialog_title},
        icons::{AppIcon, app_icon},
    },
};
use topcoat::{
    Result,
    context::Cx,
    runtime::{Event, Signal, procedure, signal},
    view::{View, ViewExt, attributes, component, view},
};
#[component]
pub(super) async fn song_item(cx: &Cx, song: Song, refresh: Signal<usize>) -> Result<impl View> {
    let id = song.id;
    let song_artists = song
        .metadata
        .as_ref()
        .map(|metadata| metadata.artists.as_slice())
        .filter(|artists| !artists.is_empty())
        .unwrap_or(&song.artists);
    let artists = artists(song_artists);
    let cover = song
        .metadata
        .as_ref()
        .map(|metadata| metadata.cover_url.clone())
        .unwrap_or_default();
    let extension = if song.extension.is_empty() {
        "音频".to_owned()
    } else {
        song.extension.to_ascii_uppercase()
    };
    let details = song
        .metadata
        .as_ref()
        .into_iter()
        .flat_map(|metadata| [metadata.album.clone(), metadata.date.clone()])
        .filter(|value| !value.is_empty())
        .chain(std::iter::once(extension))
        .chain(std::iter::once(format_bytes(song.size)))
        .collect::<Vec<_>>()
        .join(" • ");
    let name = song.name.clone();

    Ok(view! {
        <article class="py-5">
            <div class="flex items-center gap-4">
                cover_image(source: cover, placeholder: AppIcon::FileMusic)
                <div class="min-w-0 flex-1">
                    <h2 class="truncate text-sm font-medium text-foreground">
                        (song.name)
                    </h2>
                    <p class="mt-1 truncate text-sm text-muted-foreground">(artists)</p>
                    <p class="mt-1 text-xs text-muted-foreground">(details)</p>
                </div>
                song_delete_action(song_id: id, name: name, refresh: refresh)
            </div>
        </article>
    })
}

#[component]
async fn song_delete_action(
    cx: &Cx,
    song_id: i64,
    name: String,
    refresh: Signal<usize>,
) -> Result<impl View> {
    let message = signal(cx, String::new);
    let pending = signal(cx, || false);
    let failed_message = message.clone();
    let operation_id = format!("song-{song_id}-operation");
    let dialog_id = format!("song-{song_id}-delete-dialog");
    let title_id = format!("{dialog_id}-title");
    let description_id = format!("{dialog_id}-description");

    Ok(view! {
        <tune-operation
            id=(operation_id.clone())
            class="contents"
            :aria-busy=$(if pending.get() { "true" } else { "false" })
            @tune-operation-timeout=$(|_event: Event| {
                pending.set(false);
                message.set("请求超时，请重试".to_owned());
            })
        >
            button(
                variant: ButtonVariant::Outline,
                size: ButtonSize::Icon,
                attrs: attributes! {
                    type="button"
                    aria-label=(format!("删除 {name}"))
                    :disabled=$(pending.get())
                    class="[&]:border-destructive/30 [&]:text-destructive hover:[&]:bg-destructive/10"
                    commandfor=(dialog_id.clone())
                    command="show-modal"
                },
                app_icon(name: AppIcon::Trash, size: 16)
            )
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
                            "确认删除歌曲？"
                        )
                        dialog_description(
                            attrs: attributes! { id=(description_id) },
                            (format!(
                                "“{name}”及对应的本地文件会被永久删除，此操作无法撤销。",
                            ))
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
                                :disabled=$(pending.get())
                                @click=$(|_e: Event| {
                                    pending.set(true);
                                    let _action = async || {
                                        message.set(delete_song(song_id).await);
                                        refresh.increment();
                                    };
                                    let _failed = || failed_message.set(
                                            "删除失败，请重试".to_owned(),
                                        );
                                    let _settled = || pending.set(false);
                                    raw!(
                                        r#"document.getElementById(${operation_id}).run(${_action}, ${_failed}, ${_settled});"#,
                                        (),
                                    )
                                })
                            },
                            "确认删除"
                        )
                    )
                )
            )
            <span class="text-xs text-destructive" role="status">$(message.get())</span>
        </tune-operation>
    }
    .boxed())
}

#[procedure]
pub(crate) async fn delete_song(cx: &Cx, id: i64) -> Result<String> {
    match service(cx).delete_song(id).await {
        Ok(true) => {
            tracing::info!(song_id = id, "曲库歌曲已删除");
            Ok("歌曲已删除".to_owned())
        }
        Ok(false) => Ok("歌曲不存在".to_owned()),
        Err(error) => Ok(ApiError::from(error).message().to_owned()),
    }
}
