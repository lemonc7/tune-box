// Browser geometry triggers the Topcoat handler; the shard owns the list data.
customElements.define("tune-pagination", class extends HTMLElement {
  static observedAttributes = ["data-page"];
  connectedCallback() {
    this.addEventListener("click", this.load, { capture: true });
    this.schedule();
  }
  attributeChangedCallback() { this.schedule(); }
  schedule() {
    clearTimeout(this.timeout);
    queueMicrotask(() => {
      if (!this.isConnected) return;
      this.observer?.disconnect();
      this.button = this.querySelector("button");
      this.loading = false;
      this.button.disabled = false;
      this.button.textContent = "加载更多";
      this.button.removeAttribute("aria-busy");
      this.observer = new IntersectionObserver(entries => {
        if (entries.some(entry => entry.isIntersecting) && !this.loading) this.button.click();
      }, { root: this.closest("[data-scroll-region]"), rootMargin: "0px 0px 160px 0px" });
      this.observer.observe(this);
    });
  }
  load = event => {
    if (!event.target.closest("button")) return;
    if (this.loading) { event.preventDefault(); event.stopImmediatePropagation(); return; }
    this.loading = true;
    this.button.disabled = true;
    this.button.textContent = "正在加载…";
    this.button.setAttribute("aria-busy", "true");
    this.timeout = setTimeout(() => {
      this.loading = false;
      this.button.disabled = false;
      this.button.textContent = "加载失败，点击重试";
      this.button.removeAttribute("aria-busy");
      this.observer.disconnect();
    }, Number(document.body.dataset.requestTimeoutMs) || 35000);
  };
  disconnectedCallback() {
    clearTimeout(this.timeout);
    this.observer?.disconnect();
    this.removeEventListener("click", this.load, { capture: true });
  }
});
