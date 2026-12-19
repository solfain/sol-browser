/* ============================================================
   SOL Browser — shell controller
   Talks to the sol-app IPC edge: /rpc (JSON-RPC), /events (WS),
   /frame/:tabId (JPEG), /input (page input forwarding).
   ============================================================ */
"use strict";

const $ = (id) => document.getElementById(id);
const token = new URLSearchParams(location.search).get("token") || "";
const rpcUrl = `/rpc?token=${encodeURIComponent(token)}`;
const eventsUrl = `/events?token=${encodeURIComponent(token)}`;

const SEARCH_TEMPLATES = {
  duckduckgo: "https://duckduckgo.com/?q=%s",
  google: "https://www.google.com/search?q=%s",
  bing: "https://www.bing.com/search?q=%s",
};

const state = {
  tabs: [],
  activeTabId: null,
  nav: { url: "", isLoading: false, canGoBack: false, canGoForward: false },
  theme: "light",
  searchEngine: "duckduckgo",
  searchTemplate: "https://duckduckgo.com/?q={query}",
  history: [],
  bookmarks: [],
  engineStatus: "checking…",
  version: "SOL",
  closedStack: [],
  frameTimer: null,
  frameSeq: 0,
  suggestIndex: -1,
};

/* ---------------- RPC ---------------- */

async function rpc(method, params = {}) {
  const res = await fetch(rpcUrl, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ jsonrpc: "2.0", id: Date.now(), method, params }),
  });
  const body = await res.json();
  if (body.error) throw new Error(`${method}: ${body.error.message || body.error}`);
  return body.result;
}

function logError(err) { console.error("[sol]", err); }

/* ---------------- events stream ---------------- */

let refreshTimer = null;
function scheduleRefresh() {
  if (refreshTimer) return;
  refreshTimer = setTimeout(() => {
    refreshTimer = null;
    refresh().catch(logError);
  }, 150);
}

function connectEvents() {
  const ws = new WebSocket(eventsUrl);
  ws.onmessage = () => { scheduleRefresh(); };
  ws.onclose = () => setTimeout(connectEvents, 1500);
  ws.onerror = () => ws.close();
}

/* ---------------- state sync ---------------- */

async function refresh() {
  try {
    const [tabs, status, history, bookmarks] = await Promise.all([
      rpc("tabs.list"),
      rpc("app.status"),
      rpc("history.recent", { limit: 12 }),
      rpc("bookmarks.list"),
    ]);
    state.tabs = tabs;
    state.engineStatus = status.engine_status || status.engineStatus || state.engineStatus;
    state.version = status.version || state.version;
    state.history = history || [];
    state.bookmarks = bookmarks || [];
    const active = await rpc("tabs.active_id");
    state.activeTabId = active;
    await syncNav();
  } catch (err) { logError(err); }
  render();
}

async function syncNav() {
  if (state.activeTabId == null) {
    state.nav = { url: "", is_loading: false, can_go_back: false, can_go_forward: false };
    return;
  }
  try {
    state.nav = await rpc("nav.state", { tab_id: state.activeTabId });
  } catch (err) {
    logError(err);
    const tab = state.tabs.find((t) => t.tab_id === state.activeTabId);
    state.nav = { url: tab ? tab.url : "", is_loading: tab ? tab.is_loading : false, can_go_back: false, can_go_forward: false };
  }
}

/* ---------------- rendering ---------------- */

function render() {
  renderTabs();
  renderToolbar();
  renderContent();
  renderNtpExtras();
}

function renderTabs() {
  const strip = $("tabstrip");
  strip.textContent = "";
  for (const tab of state.tabs) {
    const el = document.createElement("div");
    el.className = "tab" + (tab.tab_id === state.activeTabId ? " active" : "") + (tab.is_loading ? " loading" : "");
    el.setAttribute("role", "tab");
    el.setAttribute("aria-selected", tab.tab_id === state.activeTabId ? "true" : "false");
    el.title = tab.title || tab.url || "New tab";

    const fav = document.createElement("div");
    fav.className = "tab-favicon";
    if (tab.is_loading) {
      fav.innerHTML = '<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="8" fill="none" stroke="currentColor" stroke-width="3" stroke-dasharray="14 36" stroke-linecap="round"/></svg>';
    } else {
      fav.textContent = (tab.title || tab.url || "N").trim().charAt(0).toUpperCase() || "N";
    }

    const title = document.createElement("div");
    title.className = "tab-title";
    title.textContent = tab.title || (tab.url ? tab.url : "New tab");

    const close = document.createElement("button");
    close.className = "tab-close";
    close.title = "Close tab";
    close.innerHTML = '<svg viewBox="0 0 24 24"><path d="M6 6l12 12M18 6L6 18" stroke="currentColor" stroke-width="2.2" stroke-linecap="round"/></svg>';
    close.addEventListener("click", (e) => { e.stopPropagation(); closeTab(tab.tab_id); });

    el.append(fav, title, close);
    el.addEventListener("click", () => activateTab(tab.tab_id));
    el.addEventListener("auxclick", (e) => { if (e.button === 1) closeTab(tab.tab_id); });
    attachTabDrag(el, tab);
    strip.appendChild(el);
  }
}

function renderToolbar() {
  const url = state.nav.url || "";
  $("back-btn").disabled = !state.nav.can_go_back;
  $("fwd-btn").disabled = !state.nav.can_go_forward;

  const loading = state.nav.is_loading;
  $("toolbar").classList.toggle("loading", loading);
  $("reload-icon").classList.toggle("hidden", loading);
  $("stop-icon").classList.toggle("hidden", !loading);
  $("reload-btn").title = loading ? "Stop" : "Reload (Ctrl+R)";

  const input = $("omnibox-input");
  if (document.activeElement !== input) input.value = url;

  const secure = url.startsWith("https://");
  $("omni-icon").classList.toggle("secure", secure);
  const bookmarked = state.bookmarks.some((b) => b.url === url && url);
  $("bookmark-btn").classList.toggle("bookmarked", bookmarked);
  $("bookmark-btn").disabled = !url;

}

function renderContent() {
  const tab = state.tabs.find((t) => t.tab_id === state.activeTabId);
  const hasPage = !!(tab && tab.url && tab.url !== "about:blank");
  $("page-area").classList.toggle("hidden", !hasPage);
  $("ntp").classList.toggle("hidden", hasPage);
  if (hasPage) {
    startFrameLoop();
  } else {
    stopFrameLoop();
  }
}

function renderNtpExtras() {
  $("ntp-status").textContent = `Engine: ${state.engineStatus}`;
  $("ntp-version").textContent = `SOL · ${state.version}`;
  $("about-version").textContent = state.version;
  $("about-engine").textContent = `Engine: ${state.engineStatus}`;
  $("reopen-item").disabled = state.closedStack.length === 0;

  const row = $("links-row");
  row.textContent = "";
  const recent = state.history.slice(0, 6);
  if (recent.length === 0) {
    const empty = document.createElement("div");
    empty.className = "links-empty";
    empty.textContent = "Pages you visit will show up here.";
    row.appendChild(empty);
    return;
  }
  for (const item of recent) {
    const chip = document.createElement("button");
    chip.className = "link-chip";
    chip.title = item.url;
    const fav = document.createElement("span");
    fav.className = "chip-fav";
    fav.textContent = (item.title || item.url).charAt(0).toUpperCase();
    const label = document.createElement("span");
    label.className = "chip-label";
    label.textContent = item.title || item.url;
    chip.append(fav, label);
    chip.addEventListener("click", () => gotoInActiveTab(item.url));
    row.appendChild(chip);
  }
}

/* ---------------- frame streaming ---------------- */

function stopFrameLoop() {
  if (state.frameTimer) { clearInterval(state.frameTimer); state.frameTimer = null; }
}

function startFrameLoop() {
  if (state.frameTimer) return;
  state.frameTimer = setInterval(fetchFrame, 1200);
  fetchFrame();
}

async function fetchFrame() {
  const tabId = state.activeTabId;
  if (tabId == null) return;
  try {
    const res = await fetch(`/frame/${tabId}?token=${encodeURIComponent(token)}&t=${++state.frameSeq}`);
    if (!res.ok) return;
    const blob = await res.blob();
    const img = $("page-frame");
    const url = URL.createObjectURL(blob);
    const old = img.src;
    img.src = url;
    if (old && old.startsWith("blob:")) URL.revokeObjectURL(old);
  } catch (err) { logError(err); }
}

/* ---------------- input forwarding ---------------- */

async function postInput(event) {
  if (state.activeTabId == null) return;
  try {
    await fetch(`/input?token=${encodeURIComponent(token)}`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(event),
    });
  } catch (err) { logError(err); }
}

function frameScale() {
  const img = $("page-frame");
  const rect = img.getBoundingClientRect();
  const w = img.naturalWidth || rect.width || 1;
  const h = img.naturalHeight || rect.height || 1;
  return { rect, sx: w / (rect.width || 1), sy: h / (rect.height || 1) };
}

function wireInput() {
  const area = $("page-input");

  area.addEventListener("mousedown", (e) => {
    const { rect, sx, sy } = frameScale();
    const x = (e.clientX - rect.left) * sx;
    const y = (e.clientY - rect.top) * sy;
    const button = e.button === 1 ? "middle" : e.button === 2 ? "right" : "left";
    postInput({ kind: "mouse", tab_id: state.activeTabId, event_type: "mousePressed", x, y, button, buttons: e.buttons || 1, click_count: 1 });
  });
  area.addEventListener("mouseup", (e) => {
    const { rect, sx, sy } = frameScale();
    const x = (e.clientX - rect.left) * sx;
    const y = (e.clientY - rect.top) * sy;
    const button = e.button === 1 ? "middle" : e.button === 2 ? "right" : "left";
    postInput({ kind: "mouse", tab_id: state.activeTabId, event_type: "mouseReleased", x, y, button, buttons: e.buttons || 0, click_count: 1 });
  });
  area.addEventListener("contextmenu", (e) => e.preventDefault());

  let movePending = false;
  area.addEventListener("mousemove", (e) => {
    if (movePending) return;
    movePending = true;
    const { rect, sx, sy } = frameScale();
    const x = (e.clientX - rect.left) * sx;
    const y = (e.clientY - rect.top) * sy;
    setTimeout(() => {
      movePending = false;
      postInput({ kind: "mouse", tab_id: state.activeTabId, event_type: "mouseMoved", x, y, button: "none", buttons: 0, click_count: 0 });
    }, 60);
  });

  area.addEventListener("wheel", (e) => {
    e.preventDefault();
    const { rect, sx, sy } = frameScale();
    const x = (e.clientX - rect.left) * sx;
    const y = (e.clientY - rect.top) * sy;
    postInput({ kind: "wheel", tab_id: state.activeTabId, x, y, delta_x: e.deltaX, delta_y: e.deltaY });
  }, { passive: false });

  area.addEventListener("keydown", (e) => {
    e.preventDefault();
    postInput({ kind: "key", tab_id: state.activeTabId, event_type: "keyDown", key: e.key, code: e.code, text: e.key.length === 1 ? e.key : "" });
  });
  area.addEventListener("keyup", (e) => {
    e.preventDefault();
    postInput({ kind: "key", tab_id: state.activeTabId, event_type: "keyUp", key: e.key, code: e.code, text: "" });
  });

  let viewportPending = false;
  const observer = new ResizeObserver(() => {
    if (viewportPending) return;
    viewportPending = true;
    setTimeout(() => {
      viewportPending = false;
      const el = $("content");
      postInput({ kind: "viewport", width: Math.round(el.clientWidth), height: Math.round(el.clientHeight) });
    }, 180);
  });
  observer.observe($("content"));
}

/* ---------------- tab + nav actions ---------------- */

async function createTab(url = "") {
  try {
    const tab = await rpc("tabs.create", { url, activate: true });
    await refresh();
    return tab;
  } catch (err) { logError(err); }
}

async function closeTab(id) {
  const tab = state.tabs.find((t) => t.tab_id === id);
  if (tab && (tab.url || tab.title)) state.closedStack.push({ url: tab.url, title: tab.title });
  try {
    await rpc("tabs.close", { id });
    await refresh();
  } catch (err) { logError(err); }
}

async function activateTab(id) {
  if (id === state.activeTabId) return;
  try {
    await rpc("tabs.activate", { id });
    await refresh();
    fetchFrame();
  } catch (err) { logError(err); }
}

async function gotoInActiveTab(url) {
  if (state.activeTabId == null) return createTab(url);
  try {
    await rpc("nav.goto", { tab_id: state.activeTabId, url });
    await refresh();
    fetchFrame();
  } catch (err) { logError(err); }
}

function resolveAddress(raw) {
  const text = raw.trim();
  if (!text) return "";
  if (/^[a-zA-Z][a-zA-Z0-9+.-]*:\/\//.test(text)) return text;
  if (/^localhost(:\d+)?(\/|$)/.test(text) || /^\d{1,3}(\.\d{1,3}){3}(:\d+)?(\/|$)/.test(text)) return `http://${text}`;
  if (!/\s/.test(text) && /\.[a-z]{2,}/i.test(text)) return `https://${text}`;
  const template = state.searchTemplate || SEARCH_TEMPLATES[state.searchEngine] || SEARCH_TEMPLATES.duckduckgo;
  return template.replace("{query}", encodeURIComponent(text)).replace("%s", encodeURIComponent(text));
}

/* ---------------- tab drag reorder ---------------- */

function attachTabDrag(el, tab) {
  let startX = 0, dragging = false;
  el.addEventListener("pointerdown", (e) => {
    if (e.target.closest(".tab-close")) return;
    startX = e.clientX;
    dragging = false;
    const move = (ev) => {
      if (!dragging && Math.abs(ev.clientX - startX) > 7) {
        dragging = true;
        el.classList.add("dragging");
      }
      if (!dragging) return;
      const siblings = [...el.parentElement.children].filter((n) => n.classList.contains("tab"));
      for (const s of siblings) s.classList.remove("drop-before", "drop-after");
      const target = siblings.find((s) => {
        const r = s.getBoundingClientRect();
        return ev.clientX >= r.left && ev.clientX <= r.right;
      });
      if (target && target !== el) {
        const r = target.getBoundingClientRect();
        target.classList.add(ev.clientX < r.left + r.width / 2 ? "drop-before" : "drop-after");
      }
    };
    const up = async (ev) => {
      document.removeEventListener("pointermove", move);
      document.removeEventListener("pointerup", up);
      el.classList.remove("dragging");
      const siblings = [...el.parentElement.children].filter((n) => n.classList.contains("tab"));
      let newIndex = siblings.indexOf(el);
      for (const s of siblings) {
        if (s === el) continue;
        const before = s.classList.contains("drop-before");
        const after = s.classList.contains("drop-after");
        s.classList.remove("drop-before", "drop-after");
        if (before || after) {
          const r = s.getBoundingClientRect();
          if (ev.clientX >= r.left && ev.clientX <= r.right) {
            newIndex = siblings.indexOf(s) + (after ? 1 : 0);
          }
        }
      }
      if (dragging) {
        try {
          await rpc("tabs.move", { tab_id: tab.tab_id, index: newIndex });
          await refresh();
        } catch (err) { logError(err); }
      }
    };
    document.addEventListener("pointermove", move);
    document.addEventListener("pointerup", up);
  });
}

/* ---------------- omnibox ---------------- */

function wireOmnibox() {
  const input = $("omnibox-input");

  input.addEventListener("focus", () => input.select());
  input.addEventListener("input", () => renderSuggestions(input.value));
  input.addEventListener("blur", () => setTimeout(() => hideSuggestions(), 150));
  input.addEventListener("keydown", (e) => {
    const items = [...document.querySelectorAll(".suggestion")];
    if (e.key === "ArrowDown" && items.length) {
      e.preventDefault();
      state.suggestIndex = Math.min(state.suggestIndex + 1, items.length - 1);
      items.forEach((n, i) => n.classList.toggle("sel", i === state.suggestIndex));
    } else if (e.key === "ArrowUp" && items.length) {
      e.preventDefault();
      state.suggestIndex = Math.max(state.suggestIndex - 1, -1);
      items.forEach((n, i) => n.classList.toggle("sel", i === state.suggestIndex));
    } else if (e.key === "Escape") {
      input.value = state.nav.url || "";
      hideSuggestions();
      input.blur();
    }
  });

  $("omnibox-form").addEventListener("submit", (e) => {
    e.preventDefault();
    const items = [...document.querySelectorAll(".suggestion")];
    if (state.suggestIndex >= 0 && items[state.suggestIndex]) {
      items[state.suggestIndex].querySelector("button, .s-url")?.click?.();
      items[state.suggestIndex].click();
      return;
    }
    const url = resolveAddress(input.value);
    if (!url) return;
    hideSuggestions();
    input.blur();
    gotoInActiveTab(url);
  });
}

function renderSuggestions(query) {
  const box = $("omni-suggestions");
  box.textContent = "";
  state.suggestIndex = -1;
  const q = query.trim().toLowerCase();
  if (!q) return hideSuggestions();
  const seen = new Set();
  const matches = state.history
    .filter((h) => (h.title || "").toLowerCase().includes(q) || (h.url || "").toLowerCase().includes(q))
    .filter((h) => !seen.has(h.url) && seen.add(h.url))
    .slice(0, 5);
  for (const item of matches) {
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "suggestion";
    btn.innerHTML = '<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="8" fill="none" stroke="currentColor" stroke-width="1.6"/><path d="M12 8v4.5l2.6 1.6" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/></svg>';
    const urlEl = document.createElement("span");
    urlEl.className = "s-url";
    urlEl.textContent = item.url;
    const titleEl = document.createElement("span");
    titleEl.className = "s-title";
    titleEl.textContent = item.title || "";
    btn.append(urlEl, titleEl);
    btn.addEventListener("click", () => {
      hideSuggestions();
      gotoInActiveTab(item.url);
    });
    box.appendChild(btn);
  }
  const direct = document.createElement("button");
  direct.type = "button";
  direct.className = "suggestion";
  direct.innerHTML = '<svg viewBox="0 0 24 24"><circle cx="11" cy="11" r="6.2" fill="none" stroke="currentColor" stroke-width="1.8"/><path d="M15.6 15.6L20 20" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"/></svg>';
  const dUrl = document.createElement("span");
  dUrl.className = "s-url";
  dUrl.textContent = `Go to “${query.trim()}”`;
  direct.appendChild(dUrl);
  direct.addEventListener("click", () => {
    hideSuggestions();
    gotoInActiveTab(resolveAddress(query));
  });
  box.appendChild(direct);
  box.classList.remove("hidden");
}

function hideSuggestions() {
  $("omni-suggestions").classList.add("hidden");
  state.suggestIndex = -1;
}

/* ---------------- menu ---------------- */

function showMenuPage(pageId) {
  document.querySelectorAll(".menu-page").forEach((p) => p.classList.add("hidden"));
  $(pageId).classList.remove("hidden");
  $("menu").classList.remove("hidden");
  $("menu-btn").setAttribute("aria-expanded", "true");
}

function closeMenu() {
  $("menu").classList.add("hidden");
  $("menu-btn").setAttribute("aria-expanded", "false");
  showMenuPage("menu-main");
  $("menu").classList.add("hidden");
}

function wireMenu() {
  $("menu-btn").addEventListener("click", (e) => {
    e.stopPropagation();
    if ($("menu").classList.contains("hidden")) {
      renderMenuLists();
      showMenuPage("menu-main");
    } else closeMenu();
  });
  document.addEventListener("click", (e) => {
    if (!e.target.closest("#menu") && !e.target.closest("#menu-btn")) closeMenu();
  });
  document.querySelectorAll("[data-back]").forEach((b) => b.addEventListener("click", () => showMenuPage("menu-main")));

  document.querySelectorAll(".menu-item").forEach((item) => {
    item.addEventListener("click", async () => {
      const action = item.dataset.action;
      if (action === "new-tab") { closeMenu(); createTab(""); }
      else if (action === "new-window") {
        closeMenu();
        try { await rpc("windows.create", { activate: true }); } catch (err) { logError(err); }
      }
      else if (action === "reopen") {
        closeMenu();
        const last = state.closedStack.pop();
        if (last && last.url) createTab(last.url);
      }
      else if (action === "history") { renderMenuLists(); showMenuPage("menu-history"); }
      else if (action === "bookmarks") { renderMenuLists(); showMenuPage("menu-bookmarks"); }
      else if (action === "theme") {
        document.querySelectorAll(".theme-choice").forEach((c) =>
          c.classList.toggle("selected", c.dataset.themeChoice === state.theme));
        showMenuPage("menu-theme");
      }
      else if (action === "settings") {
        $("search-engine-select").value = state.searchEngine;
        showMenuPage("menu-settings");
      }
      else if (action === "about") showMenuPage("menu-about");
    });
  });

  document.querySelectorAll(".theme-choice").forEach((choice) => {
    choice.addEventListener("click", async () => {
      await setTheme(choice.dataset.themeChoice);
      closeMenu();
    });
  });

  $("search-engine-select").addEventListener("change", async (e) => {
    state.searchEngine = e.target.value;
    if (SEARCH_TEMPLATES[state.searchEngine]) state.searchTemplate = SEARCH_TEMPLATES[state.searchEngine];
    try { await rpc("settings.set", { key: "searchEngine", value: state.searchEngine }); } catch (err) { logError(err); }
  });
}

function renderMenuLists() {
  const hist = $("history-list");
  hist.textContent = "";
  if (!state.history.length) {
    hist.innerHTML = '<div class="menu-empty">No history yet.</div>';
  }
  for (const item of state.history) {
    const row = document.createElement("button");
    row.className = "menu-row";
    row.innerHTML = `<span class="mr-main"><span class="mr-title"></span><span class="mr-url"></span></span>`;
    row.querySelector(".mr-title").textContent = item.title || item.url;
    row.querySelector(".mr-url").textContent = item.url;
    const del = document.createElement("span");
    del.className = "mr-del";
    del.title = "Remove from history";
    del.innerHTML = '<svg viewBox="0 0 24 24" width="10" height="10"><path d="M6 6l12 12M18 6L6 18" stroke="currentColor" stroke-width="2.2" stroke-linecap="round"/></svg>';
    del.addEventListener("click", async (e) => {
      e.stopPropagation();
      try {
        await rpc("history.delete_url", { url: item.url });
        await refresh();
        renderMenuLists();
      } catch (err) { logError(err); }
    });
    row.appendChild(del);
    row.addEventListener("click", () => { closeMenu(); gotoInActiveTab(item.url); });
    hist.appendChild(row);
  }

  const marks = $("bookmarks-list");
  marks.textContent = "";
  if (!state.bookmarks.length) {
    marks.innerHTML = '<div class="menu-empty">No bookmarks yet.</div>';
  }
  for (const item of state.bookmarks) {
    const row = document.createElement("button");
    row.className = "menu-row";
    row.innerHTML = `<span class="mr-main"><span class="mr-title"></span><span class="mr-url"></span></span>`;
    row.querySelector(".mr-title").textContent = item.title || item.url;
    row.querySelector(".mr-url").textContent = item.url;
    row.addEventListener("click", () => { closeMenu(); gotoInActiveTab(item.url); });
    marks.appendChild(row);
  }
}

/* ---------------- theme ---------------- */

async function setTheme(mode) {
  state.theme = mode;
  applyTheme();
  try { await rpc("settings.set", { key: "theme", value: mode }); } catch (err) { logError(err); }
}

function applyTheme() {
  const mode = state.theme === "system"
    ? (matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light")
    : state.theme;
  document.documentElement.dataset.theme = mode;
  $("theme-light-icon").classList.toggle("hidden", mode === "dark");
  $("theme-dark-icon").classList.toggle("hidden", mode !== "dark");
}

/* ---------------- global shortcuts + buttons ---------------- */

function wireChrome() {
  $("newtab-btn").addEventListener("click", () => createTab(""));
  $("back-btn").addEventListener("click", async () => {
    try { await rpc("nav.back", { tab_id: state.activeTabId }); await refresh(); fetchFrame(); } catch (err) { logError(err); }
  });
  $("fwd-btn").addEventListener("click", async () => {
    try { await rpc("nav.forward", { tab_id: state.activeTabId }); await refresh(); fetchFrame(); } catch (err) { logError(err); }
  });
  $("reload-btn").addEventListener("click", async () => {
    try {
      if (state.nav.is_loading) await rpc("nav.stop", { tab_id: state.activeTabId });
      else await rpc("nav.reload", { tab_id: state.activeTabId });
      await refresh(); fetchFrame();
    } catch (err) { logError(err); }
  });
  $("theme-btn").addEventListener("click", () => {
    const current = document.documentElement.dataset.theme;
    setTheme(current === "dark" ? "light" : "dark");
  });
  $("bookmark-btn").addEventListener("click", async () => {
    const url = state.nav.url;
    if (!url) return;
    const existing = state.bookmarks.find((b) => b.url === url);
    try {
      if (existing) await rpc("bookmarks.remove", { id: existing.id });
      else await rpc("bookmarks.add", { url, title: state.tabs.find((t) => t.tab_id === state.activeTabId)?.title || url });
      await refresh();
    } catch (err) { logError(err); }
  });

  $("ntp-search-form").addEventListener("submit", (e) => {
    e.preventDefault();
    const raw = $("ntp-search-input").value;
    const url = resolveAddress(raw);
    if (url) {
      $("ntp-search-input").value = "";
      gotoInActiveTab(url);
    }
  });

  window.addEventListener("keydown", (e) => {
    const inField = e.target.tagName === "INPUT" || e.target.tagName === "SELECT" || e.target.tagName === "TEXTAREA";
    const mod = e.ctrlKey || e.metaKey;
    if (mod && e.key.toLowerCase() === "t") { e.preventDefault(); createTab(""); }
    else if (mod && e.key.toLowerCase() === "w") { e.preventDefault(); if (state.activeTabId != null) closeTab(state.activeTabId); }
    else if (mod && e.key.toLowerCase() === "l") { e.preventDefault(); $("omnibox-input").focus(); }
    else if (mod && e.key.toLowerCase() === "r") {
      if (!inField) { e.preventDefault(); $("reload-btn").click(); }
    }
    else if (mod && e.shiftKey && e.key.toLowerCase() === "t") { e.preventDefault(); document.querySelector('[data-action="reopen"]')?.click(); }
    else if (e.altKey && e.key === "ArrowLeft") { e.preventDefault(); $("back-btn").click(); }
    else if (e.altKey && e.key === "ArrowRight") { e.preventDefault(); $("fwd-btn").click(); }
  });
}

/* ---------------- clock ---------------- */

function tickClock() {
  const now = new Date();
  $("clock-time").textContent = now.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  $("clock-date").textContent = now.toLocaleDateString([], { weekday: "long", month: "long", day: "numeric" });
}

/* ---------------- boot ---------------- */

async function boot() {
  wireChrome();
  wireOmnibox();
  wireMenu();
  wireInput();
  tickClock();
  setInterval(tickClock, 1000);
  matchMedia("(prefers-color-scheme: dark)").addEventListener("change", () => {
    if (state.theme === "system") applyTheme();
  });

  try {
    const settings = await rpc("settings.get", {});
    if (settings.theme) state.theme = settings.theme;
    if (settings.searchEngine) state.searchEngine = settings.searchEngine;
    if (settings.searchTemplate) state.searchTemplate = settings.searchTemplate;
  } catch (err) { logError(err); }
  applyTheme();

  connectEvents();
  await refresh();
}

boot();
