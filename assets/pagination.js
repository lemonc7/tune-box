// Browser geometry triggers the Topcoat handler; the shard owns the list data.
customElements.define("tune-pagination", class extends HTMLElement {
  static observedAttributes = ["data-request"];
  constructor() {
    super();
    this.addEventListener("click", this.load, true);
  }
  connectedCallback() { this.reset(); }
  attributeChangedCallback() { this.reset(); }
  reset() {
    this.stop();
    if (!this.isConnected || this.queued) return;
    this.queued = true;
    queueMicrotask(() => {
      this.queued = false;
      if (!this.isConnected) return;
      this.button = this.querySelector("button");
      const failed = this.hasAttribute("data-failed");
      this.showButton(failed ? "加载失败，点击重试" : "加载更多");
      if (failed) return;
      this.observer = new IntersectionObserver((entries, observer) => {
        if (observer === this.observer && entries.some(entry => entry.isIntersecting)) this.button.click();
      }, { root: this.closest("[data-scroll-region]"), rootMargin: "0px 0px 160px 0px" });
      this.observer.observe(this);
    });
  }
  load = event => {
    if (event.target.closest("button") !== this.button) return;
    if (this.button.disabled) { event.stopImmediatePropagation(); return; }
    this.stop();
    this.showButton("正在加载…", true);
    this.timeout = setTimeout(() => {
      this.showButton("加载失败，点击重试");
    }, Number(document.body.dataset.requestTimeoutMs) || 35000);
  };
  showButton(label, busy = false) {
    this.button.disabled = busy;
    this.button.textContent = label;
    if (busy) this.button.setAttribute("aria-busy", "true");
    else this.button.removeAttribute("aria-busy");
  }
  stop() {
    clearTimeout(this.timeout);
    this.observer?.disconnect();
    this.observer = null;
  }
  disconnectedCallback() { this.stop(); }
});
