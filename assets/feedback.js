// These adapters only bridge browser lifecycle/errors to Topcoat event handlers.
// Loading flags, labels and messages remain Topcoat signals.
customElements.define("tune-results", class extends HTMLElement {
  static observedAttributes = ["data-request"];
  connectedCallback() { this.notify(); }
  attributeChangedCallback() { this.notify(); }
  notify() {
    clearTimeout(this.readyTimer);
    if (this.queued) return;
    this.queued = true;
    queueMicrotask(() => {
      this.queued = false;
      if (!this.isConnected) return;
      const operation = this.closest("tune-operation");
      const remaining = operation?.feedbackRemaining() || 0;
      const deliver = () => {
        if (!this.isConnected) return;
        this.dispatchEvent(new CustomEvent(
          this.dataset.error ? "tune-results-failed" : "tune-results-ready",
          { bubbles: true },
        ));
      };
      // Keep brief operations visible without delaying data fetching/rendering.
      if (remaining > 0) this.readyTimer = setTimeout(deliver, remaining);
      else deliver();
    });
  }
  disconnectedCallback() { clearTimeout(this.readyTimer); }
});

customElements.define("tune-operation", class extends HTMLElement {
  static observedAttributes = ["aria-busy"];
  constructor() {
    super();
    this.addEventListener("submit", event => {
      if (this.getAttribute("aria-busy") !== "true") return;
      event.preventDefault();
      event.stopImmediatePropagation();
    }, true);
  }
  feedbackRemaining() {
    return Math.max(0, 250 - (performance.now() - (this.busySince ?? -Infinity)));
  }
  async run(action, failed, settled) {
    // Disable bindings may suppress a button's native close command during its click.
    this.querySelector("dialog[open]")?.close();
    this.querySelector("[popover]:popover-open")?.hidePopover();
    try { await action(); }
    catch { failed(); }
    finally {
      const remaining = this.feedbackRemaining();
      if (remaining > 0) await new Promise(resolve => setTimeout(resolve, remaining));
      settled();
    }
  }
  attributeChangedCallback(_name, before, after) {
    if (before === after) return;
    clearTimeout(this.timeout);
    this.busySince = after === "true" ? performance.now() : undefined;
    if (after !== "true") return;
    // A failed shard transport has no result markup to acknowledge completion.
    this.timeout = setTimeout(() => {
      this.dispatchEvent(new CustomEvent("tune-operation-timeout"));
    }, Number(document.body.dataset.requestTimeoutMs) || 35000);
  }
  disconnectedCallback() { clearTimeout(this.timeout); }
});
