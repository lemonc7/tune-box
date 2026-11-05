use crate::{
    api_error::ApiError,
    app::{
        components::{artists, cover_image},
        manager, service,
    },
    music::Track,
    request::CreateDownloadRequest,
    ui::{
        button::{ButtonSize, ButtonVariant, button},
        icons::{AppIcon, app_icon},
        spinner::spinner,
    },
};
use topcoat::{
    Result,
    context::Cx,
    runtime::{Event, procedure, signal},
    view::{View, attributes, component, view},
};
#[component]
pub(super) async fn track_item(cx: &Cx, track: Track) -> Result<impl View> {
    let message = signal(cx, String::new);
    let downloading = signal(cx, || false);
    let artists = artists(&track.artists);
    let details = [artists.clone(), track.album.clone(), track.date.clone()]
        .into_iter()
        .filter(|value| !value.is_empty())
        .collect::<Vec<_>>()
        .join(" • ");
    let download_request = CreateDownloadRequest {
        provider: track.provider.clone(),
        track_id: track.id.clone(),
        name: track.name.clone(),
        artists: track.artists.clone(),
        album: track.album.clone(),
        album_artist: track.album_artist.clone(),
        date: track.date.clone(),
        cover_url: track.cover_url.clone(),
        track_number: track.track_number.clone(),
        disc_number: track.disc_number.clone(),
    };
    let play_provider = track.provider.clone();
    let play_track_id = track.id.clone();
    let play_name = track.name.clone();
    let play_artists = artists.clone();
    let cover = track.cover_url.clone();
    let play_cover = cover.clone();
    let play_source = format!(
        "/api/preview?{}",
        url::form_urlencoded::Serializer::new(String::new())
            .append_pair("provider", &play_provider)
            .append_pair("track_id", &play_track_id)
            .finish()
    );

    Ok(view! {
        <article
            id=(format!("track-{}-{}", track.provider, track.id))
            class="flex flex-col gap-4 py-4 sm:flex-row sm:items-center"
        >
            cover_image(source: cover, placeholder: AppIcon::Music)
            <div class="min-w-0 flex-1">
                <h3 class="truncate text-sm font-medium text-foreground">
                    (track.name)
                </h3>
                if !details.is_empty() {
                    <p class="mt-1 truncate text-xs text-muted-foreground">(details)</p>
                }
                <div class="mt-3 flex flex-wrap items-center gap-2">
                    button(
                        variant: ButtonVariant::Outline,
                        size: ButtonSize::Sm,
                        attrs: attributes! {
                            type="button"
                            @click=$(|_event: Event| {
                                raw!(
                                    r#"(() => {
                                    globalThis.__tunePlayer = {
                                        source: ${play_source},
                                        name: ${play_name},
                                        artists: ${play_artists},
                                        cover: ${play_cover},
                                    };
                                    document.body.dispatchEvent(
                                        new CustomEvent("tune-play", { bubbles: true }),
                                    );
                                })();"#,
                                    (),
                                )
                            })
                        },
                        app_icon(name: AppIcon::Play, size: 14)
                        "试听"
                    )
                    button(
                        size: ButtonSize::Sm,
                        attrs: attributes! {
                            type="button"
                            :disabled=$(downloading.get())
                            @click=$(async |_e: Event| {
                                downloading.set(true);
                                let response = create_download(download_request).await;
                                message.set(response);
                                downloading.set(false);
                            })
                        },
                        <span
                            :class=$(if downloading.get() {
                                "inline-flex"
                            } else {
                                "hidden"
                            })
                        >
                            spinner(size: 14, label: "正在添加下载")
                        </span>
                        <span
                            :class=$(if downloading.get() {
                                "hidden"
                            } else {
                                "inline-flex"
                            })
                        >
                            app_icon(name: AppIcon::Download, size: 14)
                        </span>
                        $(if downloading.get() { "处理中…" } else { "下载" })
                    )
                </div>
                <p class="mt-3 text-xs text-muted-foreground" role="status">
                    $(message.get())
                </p>
            </div>
        </article>
    })
}

#[procedure]
pub(crate) async fn create_download(cx: &Cx, request: CreateDownloadRequest) -> Result<String> {
    let created = match service(cx).create_download(request).await {
        Ok(created) => created,
        Err(error) => return Ok(ApiError::from(error).message().to_owned()),
    };

    if let Some(id) = created {
        if let Err(error) = manager(cx).wake().await {
            return Ok(ApiError::from(error).message().to_owned());
        }
        tracing::info!(task_id = id, "下载任务已加入队列");
        Ok("已加入下载队列".to_owned())
    } else {
        Ok("下载任务已存在".to_owned())
    }
}
