(() => {
  const URL_KEY = "tune-box:search:url";
  const STATE_KEY = "tune-box:search:state";
  // Storage may be unavailable in private/embedded browser contexts.
  const read = (key) => {
    try { return sessionStorage.getItem(key); } catch { return null; }
  };
  const write = (key, value) => {
    try { sessionStorage.setItem(key, value); } catch { /* optional persistence */ }
  };
  const savedUrl = () => {
    try {
      const url = new URL(read(URL_KEY), location.origin);
      return url.origin === location.origin && url.pathname === "/" ? url.pathname + url.search : "/";
    } catch { return "/"; }
  };
  let state;
  try { state = JSON.parse(read(STATE_KEY)) || {}; } catch { state = {}; }
  let frame = 0;
  let scroller = null;
  let resetScroll = false;
  let pendingSearch = null;
  let resultIdentity = "";
  let lastPage = "";

  const persist = () => write(STATE_KEY, JSON.stringify(state));
  function saveScroll() {
    if (!scroller?.isConnected || resetScroll) return;
    state.top = scroller.scrollTop;
    persist();
  }
  // Topcoat handles submission first; keep persistence separate from business state.
  document.addEventListener("submit", event => {
    if (event.target.id !== "search-form" || !event.defaultPrevented) return;
    const data = new FormData(event.target);
    pendingSearch = JSON.stringify([data.get("provider"), String(data.get("q") || "").trim()]);
    resetScroll = true;
    if (scroller) scroller.scrollTop = 0;
    state.top = 0;
    persist();
    schedule();
  });

  function sync() {
    const url = savedUrl();
    // Set the destination before Topcoat's hover/focus prefetch runs.
    for (const link of document.querySelectorAll('[data-search-navigation]')) {
      if (link.getAttribute("href") !== url) link.setAttribute("href", url);
    }
    const result = document.querySelector('[data-search-results][data-search-ready="true"]');
    if (location.pathname !== "/" || !result) {
      if (location.pathname !== "/") { pendingSearch = null; resetScroll = false; }
      return;
    }
    const { searchProvider: provider, searchQuery: query, searchPages: pages } = result.dataset;
    const identity = JSON.stringify([provider, query]);
    if (pendingSearch && (identity !== pendingSearch || pages !== "1")) return;
    const nextScroller = document.getElementById("search-results-scroll");
    const entered = scroller !== nextScroller;
    const changed = identity !== resultIdentity || pages !== lastPage;
    if (changed || entered || resetScroll) {
      if (scroller !== nextScroller) {
        scroller = nextScroller;
        scroller?.addEventListener("scroll", saveScroll, { passive: true });
      }
      if (entered && state.draftIdentity === identity && typeof state.draft === "string") {
        const input = document.getElementById("search-query");
        if (input && input.value !== state.draft) {
          input.value = state.draft;
          input.dispatchEvent(new Event("input", { bubbles: true }));
        }
      }
      const top = !resetScroll && state.identity === identity ? Number(state.top) || 0 : 0;
      if (scroller && (entered || resetScroll || identity !== resultIdentity)) scroller.scrollTop = top;
      const params = new URLSearchParams({ provider, q: query, pages });
      const resultUrl = "/?" + params.toString();
      state = { ...state, identity, top: scroller?.scrollTop || 0 };
      write(URL_KEY, resultUrl);
      persist();
      if (location.search !== "?" + params.toString()) history.replaceState(history.state, "", resultUrl);
      resultIdentity = identity;
      lastPage = pages;
      resetScroll = false;
      pendingSearch = null;
      for (const link of document.querySelectorAll('[data-search-navigation]')) link.setAttribute("href", resultUrl);
    }
  }
  function schedule() {
    cancelAnimationFrame(frame);
    frame = requestAnimationFrame(sync);
  }
  document.addEventListener("input", (event) => {
    if (event.target.id !== "search-query") return;
    state.draft = event.target.value;
    state.draftIdentity = resultIdentity;
    persist();
  });
  window.addEventListener("pagehide", saveScroll);
  window.addEventListener("popstate", schedule);
  new MutationObserver(schedule).observe(document.documentElement, { childList: true, subtree: true });
  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", schedule, { once: true });
  else schedule();
})();
