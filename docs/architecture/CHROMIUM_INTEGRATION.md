# SOL ↔ Chromium Integration Plan

**Stage 2 · how the Rust application layer talks to the preserved Chromium engine**
Companion to [`RUST_WORKSPACE_DESIGN.md`](RUST_WORKSPACE_DESIGN.md). Verified facts in
[`../phase-1/AUDIT_VERIFICATION.md`](../phase-1/AUDIT_VERIFICATION.md) (N1–N6, C7, X2–X3).

---

## 1. Principle

Chromium stays the engine (C++). The Rust layer never links against Chromium; it **drives and
observes** it through bounded channels. Three channels, in order of preference:

| Channel | Used for | Status |
|---|---|---|
| **① Extended CDP dialect** (loopback WebSocket) | tabs, windows, profiles, bookmarks, history, downloads control, page navigation, runtime | primary — verified dialect exists (N1) |
| **② Native bridge** (`//chrome/browser/sol/` patch, small) | chrome-level intents (omnibox submit, toolbar clicks, theme/DWM), first-run, session hooks CDP lacks | M2/M3 patch work |
| **③ Shared files** (`sol-ipc.json`, profile dirs) | discovery: CDP port/token hand-off, IPC port hand-off, profile layout | skeleton implements |

No Tauri/WebView2, no engine rewrite, no parallel browser.

## 2. The extended CDP dialect (verified in BrowserOS's patched engine)

BrowserOS's Chromium carries custom CDP domains that map **exactly** onto the modules SOL must
implement (evidence: `agent/crates/browseros-cdp/protocol/protocol.json`):

| Domain | Commands (verified) | SOL consumer |
|---|---|---|
| `Browser` (extended) | `getProfiles`, `loadProfile` (`BrowserProfileID`), `getWindows`, `getActiveWindow`, `createWindow`, `closeWindow`, `activateWindow`, `setWindowVisibility`, `getWindowBounds`, `setWindowBounds`, `setContentsSize` | `sol-profiles`, `sol-window` |
| `Browser` (extended) | `getTabs`, `getActiveTab`, `getTabInfo`, `createTab`, `closeTab`, `activateTab`, `moveTab`, `duplicateTab`, `pinTab`, `unpinTab`, `showTab`, `getTabForTarget`, `getTargetForTab` | `sol-tabs` |
| `Browser` (extended) | `getTabGroups`, `createTabGroup`, `updateTabGroup`, `closeTabGroup`, `addTabsToGroup`, `removeTabsFromGroup`, `moveTabGroup` | `sol-tabs` (groups) |
| `Browser` (stock+) | `setDownloadBehavior`, `cancelDownload`, `executeBrowserCommand`, `getVersion`, `getBrowserCommandLine` | `sol-downloads`, `sol-app` |
| `Bookmarks` (custom) | `getBookmarks`, `searchBookmarks`, `createBookmark`, `updateBookmark`, `moveBookmark`, `removeBookmark` | `sol-bookmarks` (import/compat) |
| `History` (custom) | `search`, `getRecent`, `deleteUrl`, `deleteRange` | `sol-history` (import/compat) |
| `Target` (stock) | `createTarget`, `attachToTarget`, `setAutoAttach`, `getTargets`, … | `sol-chromium` transport |
| `Page` (stock) | `navigate`, `getNavigationHistory`, `loadEventFired`, `frameNavigated`, `downloadWillBegin`, `downloadProgress`, `lifecycleEvent` | `sol-nav`, `sol-downloads` |
| `Passwords`, `WebMCP` | present in snapshot | engine-owned / future AI slot |

**Decision:** SOL adopts this dialect as its engine contract. Our fork's patch set derives from
the same AGPL source (permitted; we ship AGPL), so `sol-chromium` can speak the identical verbs.
This is the "preserve essential existing functionality, avoid unnecessary rewrites" path: the
control verbs already exist and are proven — we take over the *caller* side in Rust.

## 3. Protocol plumbing (mirrors `browseros-cdp`, verified X2)

```
chromium build ─(browser_protocol.json + js_protocol.json combined)─►
    sol-chromium/protocol/protocol.json   byte-preserved snapshot
    sol-chromium/protocol/protocol.sha256 integrity pin
    sol-chromium/protocol/surface.json    compiled-API selection (fails loudly if missing)
    sol-chromium/build.rs                 codegen → src/generated.rs
```

- Until our first engine build (M2), `sol-chromium` carries a **hand-typed subset** of the
  dialect (`BrowserCommand`, `TabRef`, `WindowRef`, `ProfileRef`, `DownloadEvent`) with the same
  JSON names — the skeleton compiles and tests without a live engine.
- At M2 the snapshot is extracted from our own build via `sync-protocol.sh` (pattern from
  `agent/crates/browseros-cdp/protocol/`); generated bindings replace the hand types behind the
  same public API.

## 4. Process model & supervision

```
sol.exe (sol-app)
  │  1. acquire single-instance lock (sol-win)
  │  2. write <profile>/sol-ipc.json  { ipc_port, token }
  │  3. spawn engine (sol-chromium::EngineSupervisor):
  │        sol-browser.exe
  │          --remote-debugging-port=<cdp_port>      (loopback only)
  │          --user-data-dir=<profile>/Profiles/<id>
  │          --no-first-run --no-default-browser-check
  │          --sol-app-port=<ipc_port> --sol-app-token=<token>   (bridge channel ②)
  ▼
  CDP client connects ws://127.0.0.1:<cdp_port>  (channel ①)
```

Supervision states (`EngineSupervisor`): `Stopped → Starting → Ready → Lost → (restart policy)`.
Verified conventions carried over (`claw-server`): **exit code 2 = port conflict** (supervisor
relaunches with a new port); version marker strings in logs for cross-process debugging; worker
stack sizing notes for the runtime.

Engine events (tab created/navigated/download progress…) flow: **engine → sol-chromium →
sol-app (applies to domain stores) → sol-ipc event stream → UI**. Commands flow the reverse way.
The stores are always authoritative for application state; the engine is authoritative for
rendered page state and engine-owned data (cookies, passwords, permissions).

## 5. Chrome-level UI intents (channel ②)

CDP has no notion of "user clicked the back button" or "omnibox submitted". The SOL chrome UI
(restyled native frame + WebUI surfaces) sends these intents over the native bridge patch to
`sol-ipc` (`nav.back`, `nav.goto`, `tabs.new`, …). The Rust layer decides, then issues engine
verbs. The bridge stays ~2–5 KLoC and does no business logic.

## 6. State ownership split

| State | Owner | Engine role |
|---|---|---|
| Tab/window/group model, sessions, recently-closed | **Rust** (`sol-tabs`/`sol-window`/`sol-state`) | effector + event source via dialect |
| Bookmarks, history, app settings | **Rust** (SQLite at M2) | import/compat via `Bookmarks`/`History` domains |
| Downloads coordination (paths, policy, history) | **Rust** (`sol-downloads`) | performs file I/O; emits `Page` download events |
| Cookies, saved passwords, site permissions, form autofill | **Engine** (Chromium profile stores) | owner; Rust only imports/exports |
| Rendered page state | **Engine** | owner |

## 7. Failure & safety rules

1. CDP listener binds **loopback only**; token required (never expose the port publicly).
2. Every engine verb call carries a timeout; `Lost` connection triggers bounded reconnect with
   backoff, then supervised restart (session snapshot already held by `sol-state`).
3. The Rust layer never parses engine binary formats — profile *files* (cookies/History DB) are
   read only through engine domains or one-shot importers with documented formats.
4. Patch surface stays minimal (branding, chrome restyle, `sol://` scheme, bridge) so Chromium
   version bumps remain a patch-rebase exercise, not a fork merge.

## 8. Milestone mapping

| Milestone | Integration work |
|---|---|
| **M1 (this stage)** | transport message model, `EngineTransport` trait, supervisor state machine, spec builder, all unit-tested without live engine |
| **M2** | vendored `protocol/protocol.json` codegen, real WS client, engine build (`sol_build`), spawn/supervise real `sol-browser.exe`, live CDP tests (`tests/`), bookmark/history importers, downloads event wiring |
| **M3** | bridge channel ② patch, chrome intents wired to `sol-ipc`, theme/DWM sync |
| **M4** | settings→engine-pref sync channel, split view/window bounds verbs, session restore against live engine |
| **M6+** | `WebMCP`/`ai.*` slot activation — no redesign of the above |
