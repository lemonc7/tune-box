// Browser geometry triggers Topcoat handlers; the shard owns fetching/rendering.
(() => {
  const observed = new Map();
  let frame = 0;
  function finish(state) {
    clearTimeout(state.timeout);
    state.loading = false;
    if (state.button?.isConnected) {
      state.button.disabled = false;
      state.button.textContent = state.label;
      state.button.removeAttribute("aria-busy");
    }
  }
  function sync() {
    for (const [trigger, state] of observed) {
      if (trigger.isConnected) continue;
      finish(state);
      state.observer.disconnect();
      observed.delete(trigger);
    }
    for (const trigger of document.querySelectorAll("[data-infinite-trigger]")) {
      const page = trigger.dataset.infinitePage;
      let state = observed.get(trigger);
      if (state?.page === page) continue;
      if (state) { finish(state); state.observer.disconnect(); }
      const root = trigger.closest("[data-scroll-region]");
      state = { page, loading: false };
      state.observer = new IntersectionObserver((entries) => {
        if (entries.some(entry => entry.isIntersecting) && !state.loading) {
          trigger.querySelector("button")?.click();
        }
      }, { root, rootMargin: "0px 0px 160px 0px" });
      observed.set(trigger, state);
      state.observer.observe(trigger);
    }
  }
  function schedule() {
    cancelAnimationFrame(frame);
    frame = requestAnimationFrame(sync);
  }
  document.addEventListener("click", event => {
    const button = event.target.closest?.("[data-infinite-trigger] button");
    if (!button) return;
    const trigger = button.closest("[data-infinite-trigger]");
    const state = observed.get(trigger);
    if (!state) return;
    if (state.loading) { event.preventDefault(); event.stopImmediatePropagation(); return; }
    state.loading = true;
    state.button = button;
    state.label = button.textContent;
    button.disabled = true;
    button.textContent = "正在加载…";
    button.setAttribute("aria-busy", "true");
    state.timeout = setTimeout(() => {
      finish(state);
      // Transport failure: allow a deliberate retry without an automatic loop.
      state.observer.disconnect();
      button.textContent = "加载失败，点击重试";
    }, Number(document.body.dataset.requestTimeoutMs) || 35000);
  }, true);
  new MutationObserver(schedule).observe(document.documentElement, { childList: true, subtree: true });
  schedule();
})();
