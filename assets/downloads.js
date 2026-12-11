const downloadStatuses = {
  pending: ["等待中", "muted"],
  resolving: ["解析资源", "info"],
  downloading: ["下载中", "primary"],
  downloaded: ["等待标签", "processing"],
  tagging: ["写入标签", "processing"],
  paused: ["已暂停", "warning"],
  failed: ["失败", "failed"],
};
const downloadConfirmations = {
  cancel: ["确认取消任务？", "当前任务会停止并从列表移除，之后可以在搜索页重新下载。"],
  delete: ["确认删除记录？", "这条失败记录将从列表中移除。"],
};
const retryTime = new Intl.DateTimeFormat("zh-CN", { month: "numeric", day: "numeric", hour: "2-digit", minute: "2-digit", second: "2-digit" });
const pageSize = 20;
const maxItems = 500;

function downloadBytes(bytes) {
  for (const [unit, size] of [["GiB", 1024 ** 3], ["MiB", 1024 ** 2], ["KiB", 1024]]) {
    if (bytes >= size) return `${(bytes / size).toFixed(2)} ${unit}`;
  }
  return `${bytes} B`;
}

function setDownloadText(element, text) {
  if (element.textContent !== text) element.textContent = text;
}

function setDownloadMessage(element, text) {
  setDownloadText(element, text);
  element.hidden = !text;
}

function mergeDownloadProgress(task, progress) {
  if (!progress || task.status !== "downloading" || task.version !== progress.version) return false;
  task.downloaded_bytes = progress.downloaded_bytes;
  task.total_bytes = progress.total_bytes ?? task.total_bytes;
  return true;
}

function coverSource(source) {
  try {
    const url = new URL(source);
    if (url.protocol === "http:" || url.protocol === "https:") return url.href;
  } catch { /* Keep the placeholder for missing or invalid covers. */ }
  return "";
}

async function downloadRequest(url, options = {}) {
  const timeout = AbortSignal.timeout(Number(document.body.dataset.requestTimeoutMs) || 35000);
  const signal = options.signal ? AbortSignal.any([timeout, options.signal]) : timeout;
  const response = await fetch(url, { ...options, signal, cache: "no-store" });
  if (response.ok) return response;
  const body = await response.json().catch(() => null);
  throw new Error(body?.error || (response.status === 504 ? "请求超时，请重试" : "请求失败，请重试"));
}

customElements.define("tune-downloads", class extends HTMLElement {
  connectedCallback() {
    this.lifecycle = new AbortController();
    const { signal } = this.lifecycle;
    this.active = false;
    this.refreshTimer = null;
    this.rows = new Map();
    this.pending = new Set();
    this.scroller = this.querySelector("#downloads-results-scroll");
    this.list = this.querySelector("[data-download-rows]");
    this.template = this.querySelector("[data-download-template]");
    this.listStatus = this.querySelector("[data-download-list-status]");
    this.feedback = this.querySelector("[data-download-feedback]");
    this.refreshError = this.querySelector("[data-download-refresh-error]");
    this.connectionStatus = this.querySelector("[data-download-connection]");
    this.refreshButton = this.querySelector("#downloads-refresh");
    this.moreButton = this.querySelector("[data-download-more]");
    this.pagination = this.querySelector("[data-download-pagination]");
    this.end = this.querySelector("[data-download-end]");
    this.dialog = this.querySelector("[data-download-confirm]");
    this.observer = new IntersectionObserver(entries => {
      if (entries.some(entry => entry.isIntersecting) && !this.moreButton.disabled && !this.moreFailed) {
        this.load({ append: true });
      }
    }, { root: this.scroller, rootMargin: "0px 0px 160px 0px" });

    document.getElementById("workspace-location")?.addEventListener("change", () => this.syncLocation(), { signal });
    this.refreshButton.addEventListener("click", () => this.load({ manual: true }), { signal });
    this.moreButton.addEventListener("click", () => this.load({ append: true }), { signal });
    this.list.addEventListener("click", event => this.onAction(event), { signal });
    this.dialog.addEventListener("close", () => {
      const selection = this.confirmSelection;
      this.confirmSelection = null;
      if (this.dialog.returnValue === "confirm" && selection && this.rows.get(selection.id) === selection.row) {
        this.runAction(selection.row, selection.action);
      }
    }, { signal });
    window.addEventListener("pagehide", () => this.stop(), { signal });
    window.addEventListener("pageshow", () => this.syncLocation(), { signal });
    this.syncLocation();
  }

  disconnectedCallback() {
    this.stop();
    this.lifecycle.abort();
    this.observer.disconnect();
  }

  syncLocation() {
    if (location.pathname !== "/downloads") {
      this.stop();
      return;
    }
    if (this.active) return;
    this.active = true;
    this.cursor = null;
    this.moreFailed = false;
    this.rows.clear();
    this.list.replaceChildren();
    this.scroller.scrollTop = 0;
    this.pagination.hidden = true;
    this.end.hidden = true;
    setDownloadMessage(this.listStatus, "正在加载下载任务…");
    setDownloadMessage(this.feedback, "");
    setDownloadMessage(this.refreshError, "");
    this.load();
    this.connectFeed();
  }

  abortSnapshot() {
    clearTimeout(this.refreshTimer);
    this.refreshTimer = null;
    this.refreshQueued = false;
    this.pendingSnapshot?.controller.abort();
    this.pendingSnapshot = null;
    this.refreshButton.disabled = false;
    this.refreshButton.removeAttribute("aria-busy");
    this.list.removeAttribute("aria-busy");
  }

  stop() {
    this.active = false;
    this.feed?.close();
    this.feed = null;
    clearTimeout(this.reconnectTimer);
    this.abortSnapshot();
    this.observer.disconnect();
    this.list.querySelector("[data-actions]:popover-open")?.hidePopover();
    if (this.dialog.open) this.dialog.close("dismiss");
    setDownloadMessage(this.connectionStatus, "");
  }

  connectFeed() {
    const feed = new EventSource("/api/downloads/events?detail=true");
    this.feed = feed;
    feed.addEventListener("ready", () => {
      if (this.feed !== feed) return;
      setDownloadMessage(this.connectionStatus, "");
      this.scheduleRefresh();
    });
    for (const name of ["tasks_changed", "resync"]) {
      feed.addEventListener(name, () => {
        if (this.feed === feed) this.scheduleRefresh();
      });
    }
    feed.addEventListener("progress", event => {
      if (this.feed !== feed) return;
      const progress = JSON.parse(event.data);
      const { id, version } = progress;
      const inFlight = this.pendingSnapshot?.progress;
      if (inFlight) {
        const previous = inFlight.get(id);
        if (previous?.version === version) progress.total_bytes ??= previous.total_bytes;
        inFlight.set(id, progress);
      }
      const row = this.rows.get(id);
      if (row && mergeDownloadProgress(row.task, progress)) this.updateProgress(row);
    });
    feed.addEventListener("error", () => {
      if (this.feed !== feed) return;
      this.pendingSnapshot?.progress.clear();
      setDownloadMessage(this.connectionStatus, "实时更新已断开，正在重连…");
      if (feed.readyState === EventSource.CLOSED) {
        this.reconnectTimer = setTimeout(() => {
          if (this.feed === feed) this.connectFeed();
        }, 3000);
      }
    });
  }

  scheduleRefresh() {
    if (!this.active) return;
    if (this.pendingSnapshot) {
      this.refreshQueued = true;
      return;
    }
    if (this.refreshTimer !== null) return;
    this.refreshTimer = setTimeout(() => {
      this.refreshTimer = null;
      this.load();
    }, 120);
  }

  async load({ append = false, manual = false } = {}) {
    if (!this.active) return;
    if (this.pendingSnapshot) {
      if (!append) this.refreshQueued = true;
      return;
    }
    if (append && (!this.cursor || this.rows.size >= maxItems)) return;
    clearTimeout(this.refreshTimer);
    this.refreshTimer = null;
    const request = { controller: new AbortController(), progress: new Map() };
    this.pendingSnapshot = request;
    const limit = append ? Math.min(pageSize, maxItems - this.rows.size) : Math.max(pageSize, this.rows.size);
    const query = new URLSearchParams({ category: "queue", limit: String(limit) });
    if (append) {
      this.moreButton.disabled = true;
      this.moreButton.textContent = "正在加载…";
      query.set("before_id", String(this.cursor.id));
      query.set("before_time", this.cursor.sort_time);
    }
    if (manual) {
      this.refreshButton.disabled = true;
      this.refreshButton.setAttribute("aria-busy", "true");
    }
    if (append || manual || !this.rows.size) this.list.setAttribute("aria-busy", "true");

    try {
      const response = await downloadRequest(`/api/downloads?${query}`, { signal: request.controller.signal });
      const snapshot = await response.json();
      if (this.pendingSnapshot !== request) return;
      this.applySnapshot(snapshot, append, request.progress);
      if (!append) setDownloadMessage(this.refreshError, "");
      if (append || manual) this.moreFailed = false;
    } catch (error) {
      if (this.pendingSnapshot !== request) return;
      if (append) this.moreFailed = true;
      else if (!this.rows.size) setDownloadMessage(this.listStatus, "下载任务加载失败，请点击刷新重试。");
      else setDownloadMessage(this.refreshError, error.message);
    } finally {
      if (this.pendingSnapshot === request) {
        this.pendingSnapshot = null;
        this.refreshButton.disabled = false;
        this.refreshButton.removeAttribute("aria-busy");
        this.list.removeAttribute("aria-busy");
        this.syncPagination();
        if (this.refreshQueued) {
          this.refreshQueued = false;
          this.scheduleRefresh();
        }
      }
    }
  }

  applySnapshot(snapshot, append, progress) {
    this.cursor = snapshot.next_cursor;
    if (!append) {
      const visibleIds = new Set(snapshot.tasks.map(task => task.id));
      for (const [id, row] of this.rows) {
        if (!visibleIds.has(id)) {
          row.node.remove();
          this.rows.delete(id);
        }
      }
    }
    let nextNode = append ? null : this.list.firstElementChild;
    for (const task of snapshot.tasks) {
      let row = this.rows.get(task.id);
      if (!row) {
        row = this.createRow(task.id);
        this.rows.set(task.id, row);
      } else if (append) {
        continue;
      }
      mergeDownloadProgress(task, progress.get(task.id));
      this.updateRow(row, task);
      if (row.node !== nextNode) this.list.insertBefore(row.node, nextNode);
      nextNode = row.node.nextElementSibling;
    }
    setDownloadMessage(this.listStatus, this.rows.size ? "" : "暂无下载任务");
  }

  syncPagination() {
    const hasMore = this.cursor && this.rows.size < maxItems;
    this.pagination.hidden = !hasMore;
    this.moreButton.disabled = !hasMore;
    this.moreButton.textContent = this.moreFailed ? "加载失败，点击重试" : "加载更多";
    this.observer.disconnect();
    if (hasMore && !this.moreFailed) this.observer.observe(this.pagination);
    setDownloadMessage(this.end, this.rows.size && this.cursor && !hasMore ? `已显示前 ${maxItems} 条任务` : "");
  }

  createRow(id) {
    const node = this.template.content.firstElementChild.cloneNode(true);
    node.dataset.downloadId = id;
    const find = selector => node.querySelector(selector);
    const cover = find("[data-cover]");
    cover.referrerPolicy = "no-referrer";
    cover.addEventListener("error", () => { cover.hidden = true; });
    const actions = find("[data-actions]");
    actions.id = `download-actions-${id}`;
    find("[data-actions-trigger]").setAttribute("popovertarget", actions.id);
    return {
      node, cover, title: find("h2"), status: find("[data-status]"), artists: find("[data-artists]"),
      details: find("[data-details]"), menu: find("[data-actions-menu]"), actions,
      progressContainer: find("[data-progress-container]"), progress: find("progress"),
      bytes: find("[data-bytes]"), percent: find("[data-percent]"), error: find("[data-error]"),
    };
  }

  updateRow(row, task) {
    row.task = task;
    const { metadata } = task;
    setDownloadText(row.title, metadata.name);
    setDownloadMessage(row.artists, metadata.artists.join(", "));
    setDownloadMessage(row.details, [metadata.album, metadata.date, task.provider].filter(Boolean).join(" • "));
    const source = coverSource(metadata.cover_url);
    if (source !== row.coverSource) {
      row.coverSource = source;
      row.cover.hidden = !source;
      if (source) row.cover.src = source;
      else row.cover.removeAttribute("src");
    }
    let [label, tone] = downloadStatuses[task.status];
    if (task.next_retry_at !== null && (task.status === "pending" || task.status === "downloaded")) {
      const stage = task.status === "downloaded" ? "处理" : "下载";
      label = `等待重试${stage} · ${retryTime.format(task.next_retry_at * 1000)}`;
      tone = "warning";
    }
    setDownloadText(row.status, label);
    row.status.dataset.tone = tone;
    setDownloadMessage(row.error, task.error_message || "");
    if (task.status === "failed") row.error.setAttribute("role", "alert");
    else row.error.removeAttribute("role");
    this.updateProgress(row);
    this.updateActions(row);
  }

  updateProgress(row) {
    const { task } = row;
    row.progressContainer.hidden = task.status !== "downloading";
    if (task.status === "downloading") {
      const total = task.total_bytes;
      if (total > 0) {
        const percent = Math.min(100, task.downloaded_bytes / total * 100);
        row.progress.value = percent;
        setDownloadText(row.percent, `${Math.floor(percent)}%`);
      } else {
        row.progress.removeAttribute("value");
        setDownloadText(row.percent, "");
      }
      const bytes = downloadBytes(task.downloaded_bytes);
      setDownloadText(row.bytes, total > 0 ? `${bytes} / ${downloadBytes(total)}` : bytes);
    }
  }

  updateActions(row) {
    const { actions, reuse_audio: reuseAudio, id } = row.task;
    row.menu.hidden = actions.length === 0;
    if (row.menu.hidden && row.actions.matches(":popover-open")) row.actions.hidePopover();
    const pending = this.pending.has(id);
    for (const button of row.actions.children) {
      const action = button.dataset.downloadAction;
      button.hidden = !actions.includes(action);
      button.disabled = pending;
      if (action === "retry") setDownloadText(button, reuseAudio ? "重试处理" : "重新下载");
    }
  }

  onAction(event) {
    const button = event.target.closest("[data-download-action]");
    if (!button) return;
    const id = Number(button.closest("article").dataset.downloadId);
    const row = this.rows.get(id);
    const action = button.dataset.downloadAction;
    if (!row || this.pending.has(id)) return;
    row.actions.hidePopover();
    const confirmation = downloadConfirmations[action];
    if (!confirmation) {
      this.runAction(row, action);
      return;
    }
    this.confirmSelection = { id, row, action };
    this.dialog.querySelector("h2").textContent = confirmation[0];
    this.dialog.querySelector("p").textContent = confirmation[1];
    this.dialog.querySelector("[data-confirm-action]").textContent = button.textContent;
    this.dialog.returnValue = "";
    this.dialog.showModal();
  }

  async runAction(row, action) {
    const { id, actions } = row.task;
    if (!this.active || this.pending.has(id) || !actions.includes(action)) return;
    this.pending.add(id);
    this.updateActions(row);
    setDownloadMessage(this.feedback, "");
    try {
      await downloadRequest("/api/downloads/actions", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ id, action }),
        signal: this.lifecycle.signal,
      });
    } catch (error) {
      if (this.active) setDownloadMessage(this.feedback, error.message);
    } finally {
      this.pending.delete(id);
      const current = this.rows.get(id);
      if (current) this.updateActions(current);
      this.scheduleRefresh();
    }
  }
});
