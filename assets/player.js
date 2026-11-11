// The shadow DOM keeps playback and its presentation outside server DOM updates.
customElements.define("tune-player", class extends HTMLElement {
  constructor() {
    super();
    this.attachShadow({ mode: "open" });
    this.addEventListener("tune-play", event => this.play(event.detail));
  }
  connectedCallback() {
    if (this.audio) return;
    this.shadowRoot.append(this.querySelector("template").content.cloneNode(true));
    this.panel = this.shadowRoot.querySelector("aside");
    this.audio = this.shadowRoot.querySelector("audio");
    this.error = this.shadowRoot.querySelector("[data-error]");
    this.audio.addEventListener("error", () => { this.error.hidden = false; });
    this.shadowRoot.querySelector("[data-close]").addEventListener("click", () => {
      this.audio.pause();
      this.audio.removeAttribute("src");
      this.audio.load();
      this.panel.hidden = true;
      this.error.hidden = true;
    });
  }
  play({ source, name, artists, cover }) {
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
  if (!button) return;
  const { playSource: source, playName: name, playArtists: artists, playCover: cover } = button.dataset;
  document.getElementById("player").dispatchEvent(new CustomEvent("tune-play", {
    detail: { source, name, artists, cover },
  }));
});
