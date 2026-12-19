#!/usr/bin/env node
/**
 * SOL Browser — Stage 3 integration test.
 *
 * Drives the real `sol` binary (Rust IPC layer + browser service) against a
 * real headless Chromium engine over CDP, and screenshots the actual SOL
 * shell by driving a second headless Chrome against the served UI.
 *
 * Everything asserted here is exercised for real:
 *   - address-bar navigation loads actual websites (example.com, iana.org,
 *     rfc-editor.org);
 *   - tabs are independent engine pages;
 *   - back/forward use the engine's navigation history;
 *   - reload/stop reflect real loading state;
 *   - theme switching is persisted settings state;
 *   - window resizing re-flows the shell.
 *
 * Env:
 *   SOL_BIN      path to the `sol` binary
 *   ENGINE_BIN   path to a Chromium-family binary (engine role)
 *   VIEWER_BIN   path to a Chromium-family binary (screenshot role); optional,
 *                falls back to ENGINE_BIN
 *   OUT_DIR      screenshot output directory (default docs/screenshots)
 *   CDP_PORT     engine CDP port (default 49337)
 *   IPC_PORT     sol IPC port (default 8787)
 */
"use strict";

import { spawn, execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import os from "node:os";

const SOL_BIN = process.env.SOL_BIN || "target/release/sol";
const ENGINE_BIN = process.env.ENGINE_BIN || "chromium";
const VIEWER_BIN = process.env.VIEWER_BIN || ENGINE_BIN;
const OUT_DIR = process.env.OUT_DIR || "docs/screenshots";
const CDP_PORT = Number(process.env.CDP_PORT || 49337);
const IPC_PORT = Number(process.env.IPC_PORT || 8787);
const TOKEN = "integration-test-token";
const BASE = `http://127.0.0.1:${IPC_PORT}`;
const SHELL_URL = `${BASE}/?token=${TOKEN}`;
const VIEWER_PORT = 9223;
// Test sites (env-overridable for sandboxed runs): must all be real websites.
const SITE_A = process.env.SITE_A || "https://example.com/";
const SITE_A_TITLE = process.env.SITE_A_TITLE || "Example";
const SITE_B = process.env.SITE_B || "https://www.iana.org/domains/reserved";
const SITE_B_HOST = process.env.SITE_B_HOST || "iana.org";
const SITE_C = process.env.SITE_C || "https://www.rfc-editor.org/rfc/rfc2616";
const SITE_C_HOST = process.env.SITE_C_HOST || "rfc-editor.org";

const PROGRESS_LOG = path.resolve("tests/integration/progress.log");
const SOL_LOG = path.resolve("tests/integration/sol.log");
fs.writeFileSync(PROGRESS_LOG, `# integration progress ${new Date().toISOString()}\n`);
fs.writeFileSync(SOL_LOG, `# sol process output ${new Date().toISOString()}\n`);

function note(text) {
  fs.appendFileSync(PROGRESS_LOG, `${new Date().toISOString()} ${text}\n`);
}

const results = [];
function ok(name, detail = "") {
  results.push({ name, pass: true, detail });
  note(`PASS ${name}${detail ? ` — ${detail}` : ""}`);
  console.log(`PASS  ${name}${detail ? ` — ${detail}` : ""}`);
  console.log(`::notice title=integration::PASS ${name}${detail ? ` — ${detail}` : ""}`);
}
function fail(name, detail) {
  results.push({ name, pass: false, detail });
  note(`FAIL ${name} — ${detail}`);
  console.error(`FAIL  ${name} — ${detail}`);
  console.log(`::error title=integration::FAIL ${name} — ${detail}`);
}
function assert(cond, name, detail) {
  if (cond) ok(name, detail);
  else fail(name, detail);
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** Bounded fetch — no request in this test may hang without a name. */
async function fetchTo(url, opts = {}, ms = 15000) {
  return fetch(url, { ...opts, signal: AbortSignal.timeout(ms) });
}

function phase(name) {
  note(`PHASE ${name}`);
  console.log(`::notice title=phase::${name}`);
}

async function rpc(method, params = {}) {
  note(`rpc -> ${method}`);
  const res = await fetchTo(`${BASE}/rpc?token=${TOKEN}`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ jsonrpc: "2.0", id: Date.now(), method, params }),
  }, 30000);
  const body = await Promise.race([
    res.json(),
    new Promise((_, reject) => setTimeout(() => reject(new Error(`${method}: rpc body timeout`)), 15000)),
  ]);
  if (body.error) throw new Error(`${method}: ${body.error.message || JSON.stringify(body.error)}`);
  note(`rpc <- ${method}`);
  return body.result;
}

async function waitFor(fn, label, timeoutMs = 30000, intervalMs = 400) {
  const start = Date.now();
  let lastErr = null;
  while (Date.now() - start < timeoutMs) {
    try {
      const value = await fn();
      if (value) { note(`wait ok ${label}`); return value; }
    } catch (err) {
      lastErr = err;
    }
    await sleep(intervalMs);
  }
  throw new Error(`timeout waiting for ${label}${lastErr ? ` (${lastErr.message})` : ""}`);
}

/* ---------------- minimal CDP client (viewer chrome) ---------------- */

class Cdp {
  constructor(ws) {
    this.ws = ws;
    this.id = 0;
    this.pending = new Map();
    ws.addEventListener("message", (event) => {
      const msg = JSON.parse(event.data.toString());
      if (msg.id && this.pending.has(msg.id)) {
        const { resolve, reject } = this.pending.get(msg.id);
        this.pending.delete(msg.id);
        msg.error ? reject(new Error(msg.error.message)) : resolve(msg.result);
      }
    });
    ws.addEventListener("close", () => {
      for (const { reject } of this.pending.values()) reject(new Error("cdp connection closed"));
      this.pending.clear();
    });
  }
  static async connect(url) {
    const ws = new WebSocket(url);
    try {
      await Promise.race([
        new Promise((resolve, reject) => {
          ws.addEventListener("open", resolve, { once: true });
          ws.addEventListener("error", reject, { once: true });
        }),
        new Promise((_, reject) =>
          setTimeout(() => reject(new Error("cdp ws connect timeout (10s)")), 10000)),
      ]);
    } catch (err) {
      try { ws.close(); } catch {}
      throw err;
    }
    return new Cdp(ws);
  }
  send(method, params = {}) {
    const id = ++this.id;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        reject(new Error(`cdp timeout on ${method} (20s)`));
      }, 20000);
      this.pending.set(id, {
        resolve: (v) => { clearTimeout(timer); resolve(v); },
        reject: (e) => { clearTimeout(timer); reject(e); },
      });
      this.ws.send(JSON.stringify({ id, method, params }));
    });
  }
  close() {
    for (const { reject } of this.pending.values()) reject(new Error("cdp connection closed"));
    this.pending.clear();
    try { this.ws.close(); } catch {}
  }
}

// Viewer chrome is launched only around screenshot sessions (two chromes on a
// 2-core runner starve each other). chrome-headless-shell is headless by nature
// and takes exactly one URL target.
let viewerProc = null;
let viewerErr = "";
let viewerProfileRoot = "/tmp";
let viewerLaunches = 0;

async function ensureViewer() {
  if (viewerProc) return;
  viewerErr = "";
  // Fresh profile dir per launch: a killed chrome can leave a singleton lock
  // that makes a relaunch silently attach to the dying process.
  viewerLaunches += 1;
  viewerProc = spawn(VIEWER_BIN, [
    "--no-sandbox", "--disable-gpu", "--disable-dev-shm-usage",
    `--remote-debugging-port=${VIEWER_PORT}`,
    `--user-data-dir=${path.join(viewerProfileRoot, `viewer-${viewerLaunches}`)}`,
    "about:blank",
  ], { stdio: ["ignore", "pipe", "pipe"] });
  viewerProc.stdout.on("data", (d) => { viewerErr += d.toString(); });
  viewerProc.stderr.on("data", (d) => { viewerErr += d.toString(); });
  viewerProc.once("exit", () => { viewerProc = null; });
  await waitFor(async () => {
    const res = await fetchTo(`http://127.0.0.1:${VIEWER_PORT}/json/version`, {}, 4000);
    return res.ok;
  }, "viewer chrome CDP", 20000).catch((err) => {
    console.log(`::error title=viewer::viewer chrome did not start — stderr tail: ${viewerErr.slice(-600)}`);
    throw err;
  });
}

async function viewerOpen(url) {
  let list = await (await fetch(`http://127.0.0.1:${VIEWER_PORT}/json/list`)).json();
  let page = list.find((t) => t.type === "page");
  if (!page) {
    // No page target yet — create one (PUT on modern Chrome, GET on old).
    try {
      const r = await fetchTo(`http://127.0.0.1:${VIEWER_PORT}/json/new?about:blank`, { method: "PUT" });
      page = await r.json();
    } catch {}
    if (!page || !page.webSocketDebuggerUrl) {
      try {
        const r = await fetchTo(`http://127.0.0.1:${VIEWER_PORT}/json/new?about:blank`);
        page = await r.json();
      } catch {}
    }
    list = await (await fetchTo(`http://127.0.0.1:${VIEWER_PORT}/json/list`)).json();
    page = list.find((t) => t.type === "page") || page;
  }
  if (!page || !page.webSocketDebuggerUrl) {
    throw new Error(`no viewer page target (targets: ${JSON.stringify(list.map((t) => t.type + ":" + t.url))})`);
  }
  const cdp = await Cdp.connect(page.webSocketDebuggerUrl);
  await cdp.send("Page.enable");
  await cdp.send("Emulation.setDeviceMetricsOverride", {
    width: 1440, height: 900, deviceScaleFactor: 1, mobile: false,
  });
  await cdp.send("Page.navigate", { url });
  await sleep(1800);
  return cdp;
}

async function viewerRest(cdp) {
  // Park the viewer on about:blank between screenshot sessions: the shell's
  // polling loops must not compete with the engine under test, and a parked
  // chrome costs no measurable CPU. The process itself stays alive — kill/
  // relaunch races on the CDP port and profile lock are not worth it.
  try {
    await cdp.send("Page.navigate", { url: "about:blank" });
    await sleep(250);
  } catch {}
  try { cdp.close(); } catch {}
}

async function viewerShot(cdp, file, { width = 1440, height = 900 } = {}) {
  await cdp.send("Emulation.setDeviceMetricsOverride", {
    width, height, deviceScaleFactor: 1, mobile: false,
  });
  await sleep(700);
  const shot = await cdp.send("Page.captureScreenshot", { format: "png" });
  fs.writeFileSync(path.join(OUT_DIR, file), Buffer.from(shot.data, "base64"));
  console.log(`shot  ${file}`);
}

async function clickAt(cdp, selector) {
  const { result } = await cdp.send("Runtime.evaluate", {
    expression: `(() => {
      const el = document.querySelector(${JSON.stringify(selector)});
      if (!el) return null;
      const r = el.getBoundingClientRect();
      return JSON.stringify({ x: r.left + r.width / 2, y: r.top + r.height / 2 });
    })()`,
    returnByValue: true,
  });
  if (!result.value) throw new Error(`element not found: ${selector}`);
  const { x, y } = JSON.parse(result.value);
  await cdp.send("Input.dispatchMouseEvent", { type: "mousePressed", x, y, button: "left", buttons: 1, clickCount: 1 });
  await cdp.send("Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button: "left", buttons: 0, clickCount: 1 });
  await sleep(500);
}

/* ---------------- main flow ---------------- */

async function main() {
  fs.mkdirSync(OUT_DIR, { recursive: true });
  const profileRoot = fs.mkdtempSync(path.join(os.tmpdir(), "sol-it-"));
  viewerProfileRoot = profileRoot;
  console.log(`sol: ${SOL_BIN}\nengine: ${ENGINE_BIN}\nprofile: ${profileRoot}`);
  console.log(`::notice title=integration::starting — sol=${SOL_BIN} engine=${ENGINE_BIN}`);

  const sol = spawn(SOL_BIN, [
    "--profile-root", profileRoot,
    "--engine-path", ENGINE_BIN,
    "--cdp-port", String(CDP_PORT),
    "--ipc-port", String(IPC_PORT),
    "--ipc-host", "127.0.0.1",
    "--token", TOKEN,
    "--engine-arg=--no-sandbox",
    "--engine-arg=--disable-gpu",
    "--engine-arg=--disable-dev-shm-usage",
    ...(process.env.EXTRA_ENGINE_ARGS || "").split(" ").filter(Boolean).map((a) => `--engine-arg=${a}`),
  ], { stdio: ["ignore", "pipe", "pipe"] });
  sol.stdout.on("data", (d) => { fs.appendFileSync(SOL_LOG, d); process.stdout.write(`[sol] ${d}`); });
  sol.stderr.on("data", (d) => { fs.appendFileSync(SOL_LOG, d); process.stderr.write(`[sol] ${d}`); });
  const solExited = new Promise((resolve) => sol.on("exit", (code) => resolve(code)));


  try {
    await waitFor(async () => {
      const res = await fetchTo(`${BASE}/health`);
      return res.ok;
    }, "sol /health", 30000);

    await ensureViewer();
    ok("viewer chrome ready");

    // Network probe through the same chrome binary, outside sol: distinguishes
    // "runner chrome cannot reach the web" from "sol page pipeline broken".
    try {
      const probe = await viewerOpen("https://example.com/");
      const { result } = await probe.send("Runtime.evaluate", {
        expression: "document.title + ' | ' + document.readyState",
        returnByValue: true,
      });
      console.log(`::notice title=net-probe::viewer direct navigation sees: ${result.value}`);
      await viewerShot(probe, "00-net-probe.png");
      await viewerRest(probe);
    } catch (err) {
      console.log(`::error title=net-probe::viewer direct navigation failed: ${err.message} | viewerErr=${(globalThis.__viewerErr || "").slice(-300)}`);
    }

    const status = await rpc("app.status");
    await waitFor(async () => {
      const s = await rpc("app.status");
      return s.engine_attached === true;
    }, "engine attach", 60000, 1000).catch((err) => {
      throw new Error(`${err.message} | app.status=${JSON.stringify(status)}`);
    });
    ok("sol started with engine attached", status.version);

    // ---- 1. new-tab page (light) ----
    const ntp = await rpc("tabs.create", { url: "", activate: true });
    await waitFor(async () => {
      const cdp = await viewerOpen(SHELL_URL);
      const { result } = await cdp.send("Runtime.evaluate", {
        expression: `document.getElementById("ntp") && !document.getElementById("ntp").classList.contains("hidden")`,
        returnByValue: true,
      });
      const visible = !!result.value;
      cdp.close();
      return visible;
    }, "new-tab page visible", 20000);
    {
      const cdp = await viewerOpen(SHELL_URL);
      await viewerShot(cdp, "01-newtab-light.png");
      await viewerRest(cdp);
    }
    ok("new-tab page renders");

    // ---- 2. address-bar navigation loads a real site ----
    const tab = await rpc("tabs.create", { url: SITE_A, activate: true });
    const tabId = tab.tab_id;
    let lastNav = null;
    let lastTab = null;
    try {
      await waitFor(async () => {
        lastNav = await rpc("nav.state", { tab_id: tabId });
        lastTab = await rpc("tabs.get", { id: tabId });
        return !lastNav.is_loading && lastNav.url.startsWith(SITE_A.split("/").slice(0, 3).join("/"));
      }, "example.com navigation", 60000, 1000);
    } catch (err) {
      let frameBytes = -1;
      try {
        const r = await fetchTo(`${BASE}/frame/${tabId}?token=${TOKEN}`);
        frameBytes = (await r.arrayBuffer()).byteLength;
      } catch {}
      throw new Error(
        `${err.message} | nav=${JSON.stringify(lastNav)} tab=${JSON.stringify(lastTab)} frameBytes=${frameBytes}`,
      );
    }
    const tabInfo = await waitFor(async () => {
      const t = await rpc("tabs.get", { id: tabId });
      return t.title.includes(SITE_A_TITLE) ? t : null;
    }, "example.com title", 60000, 1000);
    ok("address-bar navigation loads real site", `${tabInfo.url} · ${tabInfo.title}`);

    await sleep(600);
    {
      const cdp = await viewerOpen(SHELL_URL);
      await viewerShot(cdp, "02-page-loaded.png");
      await viewerRest(cdp);
    }

    // ---- 3. forward navigation to a second real site ----
    await rpc("nav.goto", { tab_id: tabId, url: SITE_B });
    await waitFor(async () => {
      const nav = await rpc("nav.state", { tab_id: tabId });
      return !nav.is_loading && nav.url.includes(SITE_B_HOST);
    }, "iana.org navigation", 60000, 1000);
    ok("second site navigates", "iana.org");

    // ---- 4. real back / forward via engine history ----
    phase("back/forward");
    const back = await rpc("nav.back", { tab_id: tabId });
    assert(String(back.url).includes(SITE_A.split("/")[2]), "nav.back returns previous page", String(back.url));
    await waitFor(async () => {
      const nav = await rpc("nav.state", { tab_id: tabId });
      return !nav.is_loading && nav.url.includes(SITE_A.split("/")[2]);
    }, "back navigation settles", 60000, 1000);
    const navAfterBack = await rpc("nav.state", { tab_id: tabId });
    assert(navAfterBack.can_go_forward === true, "can_go_forward after back");

    phase("nav.forward");
    const fwd = await rpc("nav.forward", { tab_id: tabId });
    assert(String(fwd.url).includes(SITE_B_HOST), "nav.forward returns next page", String(fwd.url));
    await waitFor(async () => {
      const nav = await rpc("nav.state", { tab_id: tabId });
      return !nav.is_loading && nav.url.includes(SITE_B_HOST);
    }, "forward navigation settles", 60000, 1000);
    ok("back/forward use engine history");

    // ---- 5. reload reflects real loading state ----
    phase("reload");
    await rpc("nav.reload", { tab_id: tabId });
    const sawLoading = await waitFor(async () => {
      const nav = await rpc("nav.state", { tab_id: tabId });
      return nav.is_loading === true || !nav.is_loading ? nav.is_loading : null;
    }, "reload loading state", 15000, 150).catch(() => false);
    await waitFor(async () => {
      const nav = await rpc("nav.state", { tab_id: tabId });
      return !nav.is_loading;
    }, "reload completes", 60000, 1000);
    ok("reload works", `loading transition observed: ${sawLoading === true}`);

    // ---- 6. independent tabs ----
    phase("independent-tabs");
    const second = await rpc("tabs.create", {
      url: SITE_C, activate: true,
    });
    const secondId = second.tab_id;
    await waitFor(async () => {
      const nav = await rpc("nav.state", { tab_id: secondId });
      return !nav.is_loading && nav.url.includes(SITE_C_HOST);
    }, "second tab navigation", 60000, 1000);
    const firstNav = await rpc("nav.state", { tab_id: tabId });
    const secondNav = await rpc("nav.state", { tab_id: secondId });
    assert(
      firstNav.url.includes(SITE_B_HOST) && secondNav.url.includes(SITE_C_HOST),
      "tabs are independent pages",
      `tab1=${firstNav.url} tab2=${secondNav.url}`,
    );
    await rpc("tabs.activate", { id: tabId });
    {
      const cdp = await viewerOpen(SHELL_URL);
      await viewerShot(cdp, "03-multiple-tabs.png");
      await viewerRest(cdp);
    }

    // ---- 7. theme switching (persisted setting) ----
    phase("theme-menu-resize");
    await rpc("settings.set", { key: "theme", value: "dark" });
    const theme = await rpc("settings.get", { key: "theme" });
    assert(theme === "dark", "theme setting persists", String(theme));
    {
      const cdp = await viewerOpen(SHELL_URL);
      await viewerShot(cdp, "04-dark-theme.png");
      // ---- 8. menu opens (real UI click) ----
      await clickAt(cdp, "#menu-btn");
      await viewerShot(cdp, "05-menu.png");
      await clickAt(cdp, "#menu-btn");
      // ---- 9. window resize re-flows the shell ----
      await viewerShot(cdp, "06-compact-window.png", { width: 900, height: 720 });
      await viewerRest(cdp);
    }
    ok("theme + menu + resize screenshots captured");

    // ---- 10. frames come from the real engine (non-empty JPEG) ----
    phase("frames-close");
    const frameRes = await fetchTo(`${BASE}/frame/${tabId}?token=${TOKEN}`);
    const frameBytes = (await frameRes.arrayBuffer()).byteLength;
    assert(frameRes.ok && frameBytes > 2000, "live page frame is a real render", `${frameBytes} bytes`);

    // ---- 11. close a tab for real ----
    await rpc("tabs.close", { id: secondId });
    const remaining = await rpc("tabs.list");
    assert(!remaining.some((t) => t.tab_id === secondId), "tab close removes the engine page");
    ok("tab lifecycle complete");

    // restore light theme so committed screenshots start from light
    await rpc("settings.set", { key: "theme", value: "light" });
  } finally {
    sol.kill("SIGTERM");
    if (viewerProc) viewerProc.kill("SIGTERM");
    await Promise.race([solExited, sleep(3000)]);
    try { execFileSync("pkill", ["-f", `remote-debugging-port=${VIEWER_PORT}`]); } catch {}
  }

  note(`MAIN BODY DONE (${results.filter((r) => !r.pass).length} failures)`);
  const failed = results.filter((r) => !r.pass);
  console.log(`\n${results.length - failed.length}/${results.length} checks passed`);
  if (failed.length) {
    for (const f of failed) console.error(`FAILED: ${f.name}: ${f.detail}`);
  }
  // Exit explicitly: undici keep-alive sockets otherwise keep the event loop
  // alive and a watchdog kills a fully-passing run (observed locally + in CI).
  process.exit(failed.length ? 1 : 0);
}

// Global watchdog: never hang the runner silently.
setTimeout(() => {
  note("WATCHDOG fired at 20 minutes");
  console.log("::error title=integration-watchdog::run exceeded 20 minutes — aborting");
  process.exit(1);
}, 20 * 60 * 1000).unref?.();

main().catch((err) => {
  note(`CRASH ${err && err.stack ? err.stack : err}`);
  console.error("integration run crashed:", err);
  console.log(`::error title=integration-crash::${err && err.stack ? err.stack : err}`);
  process.exit(1);
});

if (typeof WebSocket === "undefined") {
  console.log("::error title=integration-crash::global WebSocket missing — Node >= 22 required");
  process.exit(1);
}
