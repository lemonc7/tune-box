// Keep the media element outside Topcoat's DOM morph and binding lifecycle.
// Reassigning even an unchanged audio src restarts resource selection in browsers.
if (!customElements.get("tune-audio")) {
  customElements.define("tune-audio", class extends HTMLElement {
    constructor() {
      super();
      const root = this.attachShadow({ mode: "open" });
      const style = document.createElement("style");
      style.textContent = ":host { display: block; } audio { display: block; width: 100%; height: 100%; color-scheme: inherit; }";
      this.audio = document.createElement("audio");
      this.audio.controls = true;
      this.audio.preload = "metadata";
      this.audio.setAttribute("aria-label", "音乐播放器");
      this.audio.addEventListener("error", () => this.reportError());
      root.append(style, this.audio);
    }
    reportError() {
      this.dispatchEvent(new CustomEvent("tune-audio-error", { bubbles: true }));
    }
    playSource(source) {
      this.audio.src = source;
      this.audio.play().catch((error) => {
        // A blocked autoplay can be resumed through the native audio controls.
        if (error.name !== "NotAllowedError" && error.name !== "AbortError") this.reportError();
      });
    }
    stop() {
      this.audio.pause();
      this.audio.removeAttribute("src");
      this.audio.load();
    }
  });
}

