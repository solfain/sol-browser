# Phase 2 — SOL Rust Migration Architecture

**SOL Browser · concrete migration plan**
Companion to [`docs/phase-1/BROWSEROS_AUDIT.md`](../phase-1/BROWSEROS_AUDIT.md) and
[`docs/phase-2/COMET_UI_REFERENCE.md`](COMET_UI_REFERENCE.md).

> **Stage 2 refinement:** module names and boundaries were finalized (and the audit re-verified
> against source) in [`../architecture/RUST_WORKSPACE_DESIGN.md`](../architecture/RUST_WORKSPACE_DESIGN.md)
> and [`../architecture/CHROMIUM_INTEGRATION.md`](../architecture/CHROMIUM_INTEGRATION.md);
> where the two differ, the Stage 2 documents govern (`sol-engine-bridge` → `sol-chromium`,
> windows module split into `sol-window` + `sol-win`).

---

## 1. Goals and constraints (from the directive)

| # | Constraint | Architectural consequence |
|---|---|---|
| G1 | BrowserOS is the codebase foundation | We reuse its proven seams: CDP control plane, `base + store` patch model, product/branding tree, appcast updates, bundled-servers packaging, TS module map. |
| G2 | Application & browser-management layer in **Rust** | Browser lifecycle, tabs, navigation, profiles, bookmarks, history, downloads, settings, app state, Windows integration live in a Rust workspace (`crates/`). Not a wrapper: these are genuine Rust implementations with their own persistence. |
| G3 | **Chromium C++ engine preserved** | Blink/V8/net/content/extension machinery/storage engines stay native. We add a *small, surgical* patch set on ungoogled-chromium — no engine rewrite. |
| G4 | Comet is the **UI/UX reference** | Original SOL implementation of Comet-like patterns (see COMET_UI_REFERENCE). No Comet code or assets. |
| G5 | No Tauri/WebView2 second browser | The shell window *is* the Chromium browser window. No sidecar webview framework. |
| G6 | No AI yet, modular later | Protocol, UI and crate seams reserve AI slots (`sol-ai`, sidecar pane, `ai.*` RPC namespace) that stay dormant. |
| G7 | Preserve working browser functionality | Every milestone ships with live browser tests against a real engine build (CDP-driven), following BrowserOS's `neo-playwright` live-test pattern. |
| G8 | Respect licenses | SOL distributes under **AGPL-3.0-or-later** (derivative of BrowserOS); Chromium/ungoogled notices retained. |
| G9 | Verify every dependency & API | Each dependency is pinned in `Cargo.lock`/`package-lock.json`; the initial set is the *known-building* BrowserOS workspace set (audit §3.3), upgraded one at a time with CI. |

---

## 2. Target architecture

### 2.1 Process model

```
sol.exe  (RUST — sol-app supervisor; the application layer)
├── single-instance mutex + profile directory ownership
├── sol-ipc     HTTP + WebSocket API on 127.0.0.1:<ephemeral> (token-authed)
├── sol-engine-bridge ──── CDP over WebSocket ───────────────┐
├── sol-tabs / sol-nav / sol-profiles / sol-bookmarks /      │
│   sol-history / sol-downloads / sol-settings / sol-state   │
├── sol-win   (Windows shell integration, windows-rs)        │
├── sol-updater (appcast client)                             │
└── spawns & supervises                                      ▼
    sol-browser.exe  (CHROMIUM FORK — C++ engine + SOL patches)
    ├── Chromium engine processes (browser/gpu/renderer/utility/net)
    ├── SOL chrome UI (native frame, Comet-inspired restyle) ──┐
    ├── sol:// WebUI surfaces (NTP, settings, history, …)      │ sol-ipc
    └── small C++ bridge (chrome events ⇄ Rust)  ──────────────┘ (localhost WS)
```

**Round-trip rule:** *UI → Rust (state owner) → CDP → engine.* The UI never talks to the engine
directly except for passive rendering APIs. Rust is the single source of truth for all application
state; the C++ `TabStripModel`/`Browser` command handlers become *views and effectors* driven by
the bridge.

### 2.2 Why this shape

- It is exactly how BrowserOS already works (Rust `claw-server` + `browseros-cdp` driving the
  fork), extended downward to own the browser-management functions currently in TS/C++.
- It is how Comet itself is structured (Chromium base + web UI surfaces + orchestration layer) —
  except our orchestration layer is a native Rust process instead of bundled extension JS, which
  is both faster and the directive's requirement.
- It keeps patch surface minimal (G3): chrome restyle + bridge + scheme/branding, no engine logic.

---

## 3. What migrates to Rust (source mapping)

Migration sources are BrowserOS paths at the audited commit. "Port" = reimplement in Rust using
the source as behavioral spec (line-for-line translation where applicable); "reuse" = carry the
file over under AGPL with light reshaping.

| SOL crate (target) | Migrates from (BrowserOS) | Mode | Covers |
|---|---|---|---|
| `sol-core` | `agent/crates/browseros-core`, `agent/packages/shared` | port + reuse | IDs (`TabId`, `WindowId`, `ProfileId`), error taxonomy, config types, constants |
| `sol-engine-bridge` | `agent/crates/browseros-cdp` (+ `agent/packages/cdp-protocol` codegen model), `agent/apps/server/src/browser/` facade | reuse CDP client; port facade | CDP transport, typed domains, engine process lifecycle (spawn/health/restart), download/window events |
| `sol-tabs` | `agent/packages/browser-core/src/core/{pages,windows}.ts`, `tab-groups.ts`, `core/session.ts` | port | Tab model, tab groups, pinning, window model, session graph |
| `sol-nav` | `agent/packages/browser-core/src/core/navigation.ts`, `backends/cdp.ts` (nav paths) | port | Navigation coordination, history stack semantics, redirects, load lifecycle |
| `sol-profiles` | Chromium `ProfileManager` semantics + `steps/patches/product_user_data_dir_*` behavior | port (new) | Profile create/switch/delete, Chrome import orchestration, locks, per-profile paths |
| `sol-bookmarks` | Chromium bookmark model + CDP `bookmarks` domain + Chrome `Bookmarks` JSON import | port (new) | Bookmark tree CRUD, folders, dedupe, import/export |
| `sol-history` | Chromium `History` DB import + nav-event capture | port (new) | Visit store, FTS search, typed visits, eviction policy |
| `sol-downloads` | CDP `Browser.setDownloadBehavior` / `Page.downloadProgress` paths (`cdp-protocol` domain APIs) | port | Coordinator, progress/state machine, file naming, quarantine, resume, shelf events |
| `sol-settings` | `apps/app` settings model + Chromium `Preferences` keys we control | port (new) | Typed settings schema, migrations, engine-pref sync channel |
| `sol-state` | `core/session.ts`, extension storage patterns | port | Session restore, crash recovery, recently-closed, workspace persistence |
| `sol-ipc` | `agent/apps/claw-server` (axum app skeleton) + `contracts/claw-api` codegen flow | reuse pattern | JSON-RPC/WS + REST, contract-first codegen to TS, auth token |
| `sol-win` | `steps/sign/windows.py`, `steps/package/windows.py`, `claw-server-windows.yml` knowledge | port (new) | single-instance, AppUserModelID, taskbar states, jump lists, toasts, dark titlebar, DPI, protocol/file associations |
| `sol-updater` | `updates/` appcast model, `release/appcast.py`, WinSparkle flow | port | Update check/download/apply on Windows |
| `sol-app` (bin) | `apps/server/src/main.ts` lifecycle patterns | port | Supervisor wiring, CLI (clap), graceful shutdown |

**Deferred (AI, Phase later):** `agent/apps/server/src/agent/`, `browseros-mcp`, `neo-sdk`,
`harness-integrations`, `acpx-ai-provider`, cockpit (`claw-app`). Their *seams* are kept: the
`ai.*` protocol namespace, the sidecar UI pane (collapsed), `sol-ai` crate slot.

**Rewritten as SOL UI (not Rust):** `agent/apps/app` entrypoints (`newtab`, `app` settings pages,
onboarding) → `ui/` packages styled per COMET_UI_REFERENCE; `sidepanel` chat UI → deferred.

---

## 4. What remains native (Chromium C++)

| Area | Why it stays |
|---|---|
| Blink, V8, compositor, GPU, net stack, storage engines (cookies/Logins/permissions/LevelDB/SQLite formats) | Directive G3; unrewritable engine surface |
| Content layer, site isolation, sandboxing, extensions platform (C++), PDFium, media, spellcheck, autofill engines | Chromium-owned |
| `TabStripModel` & browser-window Views **as rendering surfaces** | They *display* tabs/windows; semantics owned by `sol-tabs` via bridge |
| Omnibox controller mechanics (autocomplete engine) | We restyle visuals & route actions to Rust; ranking stays C++ initially |
| Downloads engine plumbing (`net::`, `DownloadTargetDeterminer`) | Events exposed to `sol-downloads`; engine keeps file I/O |

**Patch surface (SOL's chromium-patches store, in `bpatch` per-file model):**

1. `P1-Branding` — resources, strings, icons from `browser/products/sol/` (mirrors BrowserOS `products/` flow).
2. `P2-Chrome-UI-Restyle` — tab strip pill shapes, toolbar layout, sidebar rail, omnibox visuals, menus (Comet-inspired; see UI doc). Views/Skia theme + minor layout patches only.
3. `P3-Sol-Bridge` — a small `//chrome/browser/sol/` native bridge: exposes chrome-level events (tab/omnibox/window/toolbar actions, downloads shelf hooks, session restore hooks) to `sol-app` over localhost WS, and accepts commands (create/close/activate tab, navigate, theme). ~2–5 KLoC target.
4. `P4-Scheme` — `sol://` WebUI scheme registration + resource hosting for `ui/` bundles.
5. `P5-Engine-Prefs` — optional: settings sync channel (apply Rust settings to engine prefs).
6. `P6-Ungoogled` — carried ungoogled-chromium series (privacy, webstore enable as desired).

Everything else in Chromium is untouched.

---

## 5. Interface design

### 5.1 `sol-ipc` (UI ⇄ Rust ⇄ integrations)

- **Transport:** HTTP + WebSocket on `127.0.0.1`, ephemeral port written to
  `<profile>/sol-ipc.json` with a per-run secret token (BrowserOS sidecar-JSON pattern).
- **Style:** JSON-RPC 2.0 over WS for commands/events; REST for static/debug.
- **Contract-first:** `contracts/sol-ipc/` schema → generated Rust types (`sol-ipc`) **and**
  generated TS client (`ui/packages/sol-client`) — same dual codegen approach as
  `contracts/claw-api` (verify generator container pin; fall back to `ts-rs`/`specta`).
- **Namespaces (v1):** `app.*` `tabs.*` `nav.*` `windows.*` `profiles.*` `bookmarks.*`
  `history.*` `downloads.*` `settings.*` `session.*` `shell.*` (win integration) `updates.*`
  — plus dormant `ai.*`.
- **Events:** `tabs.updated`, `nav.committed`, `downloads.progress`, `settings.changed`,
  `session.restored`, `theme.changed`, …

### 5.2 `sol-engine-bridge` (Rust ⇄ Chromium)

- **Transport:** CDP over WebSocket (engine `--remote-debugging-port` on loopback with token),
  typed per-domain modules generated from `browser_protocol.json` (pinned to our Chromium
  version), modeled on `browseros-cdp`.
- **Pinned domains (v1):** `Target`, `Page`, `Browser`, `Runtime`, `Network`, `Emulation`,
  `Input` (for later automation), download events via `Browser`/`Page`.
- **`P3-Sol-Bridge` native channel** for what CDP cannot express (chrome UI intents, native
  window placement, first-run, default-browser prompts). Same WS auth model.

### 5.3 UI surfaces (`sol://`)

| Surface | URL | Backend |
|---|---|---|
| New tab | `sol://newtab` | `tabs.*`, `settings.*`, `history.*` (top sites) |
| Settings | `sol://settings` | `settings.*`, `profiles.*`, `updates.*` |
| History | `sol://history` | `history.*` |
| Downloads | `sol://downloads` | `downloads.*` |
| Bookmarks manager | `sol://bookmarks` | `bookmarks.*` |
| Sidecar pane (future AI) | right dock, collapsed in v1 | `ai.*` (dormant) |

---

## 6. Source tree layout (this repository, going forward)

```
sol-browser/
├── README.md, LICENSE (AGPL-3.0-or-later), NOTICE
├── docs/
│   ├── phase-1/BROWSEROS_AUDIT.md
│   └── phase-2/{RUST_MIGRATION_ARCHITECTURE,COMET_UI_REFERENCE}.md
├── crates/                        # ← the Rust application layer (Phase 3)
│   ├── Cargo.toml                 # workspace: edition 2024, rust-version pinned
│   ├── sol-core/
│   ├── sol-engine-bridge/
│   ├── sol-tabs/
│   ├── sol-nav/
│   ├── sol-profiles/
│   ├── sol-bookmarks/
│   ├── sol-history/
│   ├── sol-downloads/
│   ├── sol-settings/
│   ├── sol-state/
│   ├── sol-ipc/
│   ├── sol-win/
│   ├── sol-updater/
│   └── sol-app/                   # binary: sol.exe
├── contracts/sol-ipc/             # contract-first protocol schema
├── ui/                            # Comet-inspired SOL UI (Phase 5)
│   ├── packages/{sol-design,sol-client,sol-ui}/
│   └── apps/{shell-chrome,newtab,settings,history,downloads,bookmarks}/
├── browser/
│   ├── SOL_VERSION
│   └── products/sol/              # branding/, icons/ (mirror BrowserOS products/)
├── chromium-patches/              # our bpatch store (base + store model)
│   ├── chromium_patches/  v8_patches/  series_patches/
├── tools/
│   ├── bpatch/                    # reuse BrowserOS Rust tool (AGPL)
│   └── build/                     # ported bos_build ("sol_build")
├── updates/                       # appcast feeds (Windows-first)
└── tests/                         # live CDP integration tests + UI tests
```

The BrowserOS reference clone stays git-ignored under `audit/` (re-cloneable); it is the
behavioral spec, not a submodule.

---

## 7. Dependency plan (verified baseline)

Initial workspace dependencies are taken from the BrowserOS `agent/Cargo.toml` **known-building
set** (audit §3.3) — each is verified by its use in the audited codebase; upgrades happen
one-at-a-time in CI:

| Concern | Crate | Baseline (from BrowserOS workspace) |
|---|---|---|
| Async runtime | `tokio` | 1.52 (rt-multi-thread, macros, net, io-util, time, sync, signal, process, fs) |
| HTTP/WS server | `axum` (ws), `tower`, `http` | 0.8 / 0.5 / 1 |
| WS client (CDP) | `tokio-tungstenite` | 0.29 (rustls-tls-webpki-roots) |
| Serialization | `serde`, `serde_json` (raw_value), `serde_repr` | 1.x |
| Persistence | `sea-orm`, `sea-orm-migration`, `sqlx` (sqlite) | 1.1 / 1.1 / 0.8 |
| CLI | `clap` (derive) | 4.5 |
| HTTP client | `reqwest` (rustls) | 0.12 |
| Errors/telemetry | `thiserror` 2, `anyhow` 1, `tracing` 0.1 + `tracing-subscriber` 0.3 | as pinned |
| IDs/time | `uuid` 1, `ulid` 1.2, `chrono` 0.4, `time` 0.3 | as pinned |
| TS bridge codegen | `ts-rs` (pinned `=12.0.1`, generated files committed) | as pinned |
| Windows integration | `windows` / `windows-rs` (verify latest compatible at M1; ADDED) | to verify |
| UI stack (npm) | React 19, Vite 7, Tailwind 4, Zustand or TanStack Query (only where needed) | to verify via registry.npmjs.org at Phase 5 |
| Patch/build tooling | Rust `bpatch` (reuse), Python 3.12 + `uv` for `sol_build` (port) | as BrowserOS |

Policy: `unsafe_code = "deny"` and clippy `unwrap_used`/`expect_used` denied (BrowserOS
workspace lint posture), `Cargo.lock` committed, `cargo deny`/`cargo audit` in CI, dependency
licenses checked against AGPL compatibility (G8).

---

## 8. Milestones

Each milestone has **acceptance criteria verified by running code** (G7) — no mockups.

### M0 — Audit & architecture (done)
- [x] BrowserOS audit (`docs/phase-1/BROWSEROS_AUDIT.md`)
- [x] Migration plan, interfaces, tree, deps (this document)
- [x] Comet UI reference & SOL design language (`COMET_UI_REFERENCE.md`)

### M1 — Rust application skeleton (Phase 3)
- Workspace `crates/` compiles on Windows (MSVC) & Linux (CI): `sol-core`, `sol-ipc`, `sol-app`.
- `sol-app` starts, opens `sol-ipc` (token-authed), health endpoint answers; graceful shutdown; unit tests green; CI workflow runs `cargo check/test/clippy/fmt`.
- **Accept:** `cargo test` green in CI on Windows; `curl` health check from a test.

### M2 — Chromium integration (Phase 4)
- `sol_build` (ported bos_build subset) fetches pinned ungoogled-chromium source, applies our patch store (`bpatch`), builds branded `sol-browser.exe` (debug preset) on Windows CI or documented local flow.
- `sol-engine-bridge` (CDP codegen + client) connects to the built engine: enumerate targets, navigate, receive tab/window events.
- `sol-app` supervises engine: spawn with profile dir, detect crash, restart policy, single-instance.
- Patch P1 (branding) + P3 (bridge) + P4 (`sol://` scheme) land in the store.
- **Accept:** automated test launches `sol-browser.exe` under `sol-app`, navigates to a page via `sol-ipc` (`nav.goto`), asserts load event — live CDP test.

### M3 — Comet-inspired SOL interface (Phase 5)
- `ui/` design system (tokens, light/dark, motion) per COMET_UI_REFERENCE; chrome restyle patch P2 (pill tabs, toolbar, rail, omnibox look).
- Working surfaces: `sol://newtab` (ask-style box = search/URL entry), tab strip driven by `sol-tabs` state, toolbar actions routed to Rust, theme switch.
- **Accept:** visual walkthrough on Windows dark+light; every visible control performs its real action through `sol-ipc` against a live engine (no dead pixels).

### M4 — Browser functionality & persistence (Phase 6)
- `sol-tabs`/`sol-nav` complete (groups, pinning, restore); `sol-bookmarks`, `sol-history`, `sol-downloads`, `sol-settings`, `sol-state` with SQLite migrations; Chrome/Edge importers (bookmarks, history, passwords→engine, settings subset).
- Full surfaces: settings/history/downloads/bookmarks UIs; find-in-page, print, zoom, extensions install flow (ungoogled webstore enable), PDF viewer (engine), split view.
- **Accept:** end-to-end suite: import from Chrome profile fixture → browse session → kill process → session restored; bookmarks/history/downloads round-trip tests.

### M5 — Testing, optimization, Windows packaging (Phase 7)
- Test matrix: unit, protocol contract, live CDP integration (BrowserOS `neo-playwright`-style launcher with isolated profile), UI component tests, startup/perf budgets (cold start, memory).
- Packaging: signed installer (Authenticode), `sol-updater` + appcast feed, Start-menu/taskbar pinning (AppUserModelID), crash-free shutdown; `chrome://credits` attribution page.
- **Accept:** installer runs on clean Windows VM, updates from feed N→N+1, perf budget report, AGPL source bundle published.

### M6+ — AI slot (out of scope now)
- `sol-ai` crate, `ai.*` protocol, sidecar pane activation, optional MCP endpoint — enabled without touching M1–M5 seams.

---

## 9. Risks & mitigations

| Risk | Impact | Mitigation |
|---|---|---|
| Chromium patch maintenance across upgrades | Build breaks | Small patch surface (P1–P6), `bpatch` base+store model, pinned `CHROMIUM_VERSION`, upgrade as dedicated milestone |
| CDP gaps for chrome-level control | Blocked features | `P3-Sol-Bridge` native channel scoped early in M2 |
| AGPL obligations surprise | Legal | NOTICE + LICENSE from day one; no copyleft-incompatible deps; source bundle in release process (M5) |
| Rust⇄UI round-trip latency | UX jank | WS + evented state push (no polling); UI state cache mirrors Rust store |
| Scope creep toward AI | Delay | `ai.*` namespace dormant; UI sidecar collapsed; review gate per milestone |
| Windows-only integration drift | Portability | Keep `sol-win` isolated behind `sol-platform` trait; CI also builds Linux debug |

---

## 10. Testing strategy

1. **Unit tests** — every crate, `cargo test` in CI (Windows + Linux).
2. **Contract tests** — generated clients from `contracts/sol-ipc` checked against server (pattern: BrowserOS `test:claw-mcp-contract`).
3. **Live engine tests** — launcher starts a private headless engine + fresh profile per suite, supplies CDP port, cleans up (pattern: `bun run test:browser` / `neo-playwright`); suites never share a browser.
4. **Persistence tests** — SQLite migration up/down, import fixtures (Chrome-format files), crash-restore simulation (kill -9 mid-session).
5. **UI tests** — component tests (Vitest) + smoke against live `sol-ipc`.
6. **Packaging tests** — install/uninstall/update in CI VM images.

---

*This plan is executable top-to-bottom: M1 can start immediately; M2 requires building the engine
(debug preset) which is the first heavy CI job; M3 is design + patch work in parallel with M2's tail.*
