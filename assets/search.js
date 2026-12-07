(() => {
  const sections = new Map([
    ["/", "搜索"],
    ["/downloads", "下载"],
    ["/library", "曲库"],
  ]);
  const workspaceLocation = () => document.getElementById("workspace-location");

  document.addEventListener("submit", event => {
    if (event.target.id !== "search-form" || !event.defaultPrevented) return;
    const scroller = document.getElementById("search-results-scroll");
    if (scroller) scroller.scrollTop = 0;
  });

  function showSection(url) {
    const input = workspaceLocation();
    if (!input || !sections.has(url.pathname)) return;

    if (url.pathname !== "/") {
      const [id, value] = url.pathname === "/downloads"
        ? ["workspace-download-category", url.searchParams.get("category") ?? "active"]
        : ["workspace-library-query", url.searchParams.get("q") ?? ""];
      const target = document.getElementById(id);
      target.value = value;
      target.dispatchEvent(new Event("change"));
    }
    input.value = url.pathname;
    input.dispatchEvent(new Event("change"));
    document.title = sections.get(url.pathname) + " · Tune Box";
    for (const link of document.querySelectorAll("#primary-navigation [data-workspace-link]")) {
      if (new URL(link.href).pathname === url.pathname) link.setAttribute("aria-current", "page");
      else link.removeAttribute("aria-current");
    }
  }

  document.addEventListener("click", event => {
    if (event.defaultPrevented || event.button !== 0 ||
        event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    const link = event.target.closest?.("a[data-workspace-link]");
    if (!link || link.target || !workspaceLocation()) return;
    const url = new URL(link.href);
    if (url.origin !== location.origin || !sections.has(url.pathname)) return;

    event.preventDefault();
    if (url.href === location.href) return;
    history.pushState({ tuneBoxWorkspace: true }, "", url);
    showSection(url);
  });

  if (workspaceLocation()) {
    history.replaceState({ tuneBoxWorkspace: true }, "");
    history.scrollRestoration = "manual";
  }
  window.addEventListener("popstate", event => {
    if (event.state?.tuneBoxWorkspace) showSection(new URL(location.href));
  });

  const address = new URL(location.href);
  if (address.pathname !== "/") return;
  const legacyProvider = address.searchParams.get("provider");
  const legacyQuery = address.searchParams.get("q")?.trim();
  for (const name of ["provider", "q", "pages"]) address.searchParams.delete(name);
  if (address.href !== location.href) history.replaceState(history.state, "", address);

  const form = document.getElementById("search-form");
  if (!form || (!legacyProvider && !legacyQuery)) return;
  let edited = false;
  form.addEventListener("input", () => { edited = true; }, { once: true });
  function submitLegacySearch() {
    if (edited || location.href !== address.href) return;
    const provider = form.elements.provider;
    if (Array.from(provider.options).some(option => option.value === legacyProvider)) {
      provider.value = legacyProvider;
      provider.dispatchEvent(new Event("change", { bubbles: true }));
    }
    if (legacyQuery && !provider.disabled) {
      const draft = form.elements.q;
      draft.value = legacyQuery;
      draft.dispatchEvent(new Event("input", { bubbles: true }));
      form.requestSubmit();
    }
  }
  if (document.readyState === "complete") submitLegacySearch();
  else window.addEventListener("load", submitLegacySearch, { once: true });
})();
