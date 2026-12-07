use super::{downloads, library, search};
use topcoat::{
    Result,
    context::Cx,
    router::request,
    runtime::{Event, signal},
    view::{View, view},
};

pub(super) async fn render(cx: &Cx) -> Result<impl View> {
    let path = request::uri(cx).path();
    let initial_downloads = path == "/downloads";
    let initial_library = path == "/library";
    let section = signal(cx, || path.to_owned());

    Ok(view! {
        <input
            id="workspace-location"
            type="hidden"
            @change=$(|event: Event| section.set(event.target.value))
        >
        <div
            id="workspace-search"
            class="flex min-h-0 flex-1 flex-col"
            :hidden=$(section.get() != "/")
        >
            search::panel()
        </div>
        <div
            id="workspace-downloads"
            class="flex min-h-0 flex-1 flex-col"
            :hidden=$(section.get() != "/downloads")
        >
            downloads::panel(
                initial_downloads: initial_downloads,
                active: $(section.get() == "/downloads")
            )
        </div>
        <div
            id="workspace-library"
            class="flex min-h-0 flex-1 flex-col"
            :hidden=$(section.get() != "/library")
        >
            library::panel(
                initial_library: initial_library,
                active: $(section.get() == "/library")
            )
        </div>
    })
}
