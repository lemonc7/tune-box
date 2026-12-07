// The shadow DOM keeps playback and its presentation outside server DOM updates.
customElements.define("tune-player", class extends HTMLElement {
  connectedCallback() {
    if (this.shadowRoot) return;
    const root = this.attachShadow({ mode: "open" });
    root.append(this.querySelector("template").content.cloneNode(true));
    this.panel = root.querySelector("aside");
    this.audio = root.querySelector("audio");
    this.error = root.querySelector("[data-error]");
    this.audio.addEventListener("error", () => { this.error.hidden = false; });
    root.querySelector("[data-close]").addEventListener("click", () => {
      this.audio.pause();
      this.audio.removeAttribute("src");
      this.audio.load();
      this.panel.hidden = true;
      this.error.hidden = true;
    });
  }
  play({ playSource: source, playName: name, playArtists: artists, playCover: cover }) {
    this.shadowRoot.querySelector("[data-title]").textContent = name;
    this.shadowRoot.querySelector("[data-artists]").textContent = artists;
    const image = this.shadowRoot.querySelector("[data-cover]");
    image.hidden = !cover;
    if (cover) image.src = cover;
    else image.removeAttribute("src");
    this.shadowRoot.querySelector("[data-cover-placeholder]").hidden = !!cover;
    this.panel.hidden = false;
    this.error.hidden = true;
    const url = new URL(source, location.origin);
    url.searchParams.set("revision", Date.now());
    this.audio.src = url.href;
    this.audio.play().catch(error => {
      // Native controls can resume playback when autoplay is blocked.
      if (error.name !== "NotAllowedError" && error.name !== "AbortError") this.error.hidden = false;
    });
  }
});

document.addEventListener("click", event => {
  const button = event.target.closest?.("[data-play-source]");
  if (button) document.getElementById("player")?.play(button.dataset);
});
