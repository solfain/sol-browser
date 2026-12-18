# SOL Rust Workspace Design

**Stage 2 · module architecture for the SOL application layer**
Supersedes the crate sketch in [`../phase-2/RUST_MIGRATION_ARCHITECTURE.md`](../phase-2/RUST_MIGRATION_ARCHITECTURE.md)
where they differ (names refined here). Companion: [`CHROMIUM_INTEGRATION.md`](CHROMIUM_INTEGRATION.md).
Audit basis: [`../phase-1/BROWSEROS_AUDIT.md`](../phase-1/BROWSEROS_AUDIT.md) +
[`AUDIT_VERIFICATION.md`](../phase-1/AUDIT_VERIFICATION.md).

---

## 1. Design principles

1. **Domain crates are pure.** Tabs, bookmarks, history, downloads, settings, profiles, sessions
   contain real logic and persistence models but no I/O, no async, no CDP — unit-testable with
   `cargo test` alone. I/O lives at the edges (`sol-chromium`, `sol-ipc`, `sol-app`, `sol-win`).
2. **One shared vocabulary (`sol-core`).** All cross-module IDs and snapshots live in `sol-core`,
   ported from the *verified* BrowserOS shapes (`PageInfo`, `TabGroup`, window/profile semantics)
   so the Rust model is wire-compatible with the extended CDP dialect.
3. **The engine is a peer, not a dependency.** Chromium is driven over the extended CDP dialect
   (`sol-chromium`); nothing domain-level imports transport types. This keeps the future AI
   slot (`sol-ai`) able to consume the same stores and engine channel without redesign.
4. **Contract-first IPC.** The UI and future integrations talk to `sol-ipc` only; the Rust layer
   is the single state owner and translates to engine verbs.
5. **Compile-safe incrementality.** Every stage of this workspace builds and tests green in CI
   (`.github/workflows/rust.yml`) before it grows.

## 2. Directory structure

```
sol-browser/
├── crates/
│   ├── Cargo.toml            # workspace: members, shared lints & dependency pins
│   ├── sol-core/             # IDs, snapshots, errors, shared enums          (layer 0)
│   ├── sol-tabs/             # tab model: lifecycle, order, pinning, groups  (layer 1)
│   ├── sol-window/           # window model: lifecycle, bounds, focus        (layer 1)
│   ├── sol-nav/              # navigation coordination: stacks, states       (layer 1)
│   ├── sol-state/            # app/session state: restore, recently-closed   (layer 1)
│   ├── sol-profiles/         # profile catalog, paths, switching             (layer 1)
│   ├── sol-bookmarks/        # bookmark tree store + Chrome-format import    (layer 1)
│   ├── sol-history/          # visit store + search + eviction               (layer 1)
│   ├── sol-downloads/        # download state machine + coordinator model    (layer 1)
│   ├── sol-settings/         # typed settings schema + store + events        (layer 1)
│   ├── sol-chromium/         # engine channel: CDP transport, protocol,      (edge)
│   │                         #   engine process supervision (EngineProcess)
│   ├── sol-win/              # native Windows integration (single-instance,  (edge)
│   │                         #   taskbar, toasts, jump lists, theme, DPI)
│   ├── sol-ipc/              # local API: JSON-RPC/WS + REST over axum       (edge)
│   └── sol-app/              # bin `sol`: lifecycle & wiring (clap, tokio)   (edge)
├── contracts/sol-ipc/        # protocol schema → Rust + TS codegen (M2+)
├── ui/                       # SOL interface (Phase 5)
├── browser/products/sol/     # branding payloads (Phase 4)
├── chromium-patches/         # patch store, bpatch base+store (Phase 4)
├── tools/                    # sol_build, bpatch (Phase 4)
└── tests/                    # live engine integration tests (Phase 4+)
```

## 3. Modules: responsibilities & public surface

### 3.1 `sol-core` (layer 0 — no deps beyond serde/thiserror)

Shared vocabulary, ported from verified BrowserOS shapes (`packages/browser-core`):

- IDs: `TabId(u32)`, `PageId(u32)`, `TargetId(String)`, `WindowId(i64)`, `ProfileId(String)`,
  `GroupId(String)`, `DownloadId(u64)`, `BookmarkId(u64)`, `VisitId(u64)`.
  (`PageInfo.pageId/tabId`, `TabGroup.groupId/windowId`, CDP `BrowserProfileID` semantics —
  see verification log N1/N5.)
- Snapshots: `TabSnapshot` (url, title, is_active, is_loading, load_progress, is_pinned,
  window_id, index, group_id — the `PageInfo` field set), `WindowSnapshot`, `GroupSnapshot`
  (`TabGroup` field set), `ProfileSnapshot`, `SessionSnapshot`.
- Navigation model types: `NavEntry`, `NavState` (`Pending/Loading/Committed/Failed`).
- Download model types: `DownloadState`, `DownloadProgress`.
- Errors: `SolError` (thiserror) with `NotFound/Conflict/Invalid/Engine/Storage/Ipc` variants.

### 3.2 `sol-tabs` (layer 1)

Tab model as source of truth: create/close/activate/reorder/duplicate, pin/unpin, mute flag,
group CRUD (`TabGroup` semantics: title, color, collapsed, tab_ids), per-window ordering,
event emission (`TabEvent::{Created,Updated,Closed,Moved,Activated,Grouped}`).
Ported from `PageManager` + `tab-groups.ts` behaviors; pure state machine + unit tests.

### 3.3 `sol-window` (layer 1)

Window model: create/close/activate, bounds (x, y, w, h, maximized/fullscreen), focused window,
per-window tab ordering reference. Mirrors `WindowManager` verbs (`list/create/close/activate`
→ model ops) minus CDP transport.

### 3.4 `sol-nav` (layer 1)

Navigation coordination per tab: back/forward stack (`NavEntry`), pending URL, commit/fail
transitions, redirect chain records, reload/stop intent. Ports `Navigation` class semantics.

### 3.5 `sol-state` (layer 1)

Application state: `SessionStore` (save/restore `SessionSnapshot`s, crash marker semantics),
`RecentlyClosed` stack (tabs/windows with restore payloads), clean-shutdown marker.

### 3.6 `sol-profiles` (layer 1)

Profile catalog (the verified `getProfiles/loadProfile` semantics: id, display name, path,
loaded flag, `is_default`), path layout (`<root>/Profiles/<id>`), create/switch/delete,
import-from-Chrome plan records. Engine-side loading happens via `sol-chromium` verbs (M2).

### 3.7 `sol-bookmarks` (layer 1)

Bookmark tree (`BookmarkNode`: id, parent, title, url, index, folder flag), CRUD + move,
search, bar visibility flag; Chrome-format (`Bookmarks` JSON) importer/parser.

### 3.8 `sol-history` (layer 1)

Visit store (`Visit`: url, title, visit_time, transition kind), URL dedupe with visit counters,
substring search with limit, time-range delete, size-cap eviction. Engine import via the custom
CDP `History` domain lands in M2 (importer seam: `HistoryImporter`).

### 3.9 `sol-downloads` (layer 1)

`DownloadTask` state machine — `Pending → InProgress → {Completed, Failed, Cancelled}` with
bytes progress, target-path suggestion with collision numbering (`file (2).ext`), dangerous-flag
and quarantine flags. Coordinator model maps engine events (`Page` download events) to tasks.

### 3.10 `sol-settings` (layer 1)

Typed `Settings` struct: `appearance` (theme: `System/Light/Dark`, density), `search` (engine
URL template), `startup` (`NewTab/Restore/Specific`), `downloads` (dir, ask-each-time),
`bookmarks_bar` (visible), `privacy` placeholders. Defaults, `SettingKey` enum, change events,
serialize-on-change JSON store shape.

### 3.11 `sol-chromium` (edge)

The engine channel. See [`CHROMIUM_INTEGRATION.md`](CHROMIUM_INTEGRATION.md) for the full plan.
Skeleton contents: JSON-RPC message types (`CdpRequest/CdpResponse/CdpEvent`) with id
correlation, transport trait `EngineTransport` (send/recv; testable with an in-memory duplex),
hand-typed subset of the extended-CDP surface (`BrowserCommand` enum for tab/window/profile/
bookmark/history verbs), `EngineProcessSpec` (command-line builder: `--remote-debugging-port`,
`--user-data-dir`, `--no-first-run`, product switches) and `EngineSupervisor` states
(`Stopped/Starting/Ready/Lost`). Protocol codegen from a vendored `protocol/protocol.json`
(build.rs, `surface.json` selection) arrives at M2 mirroring `browseros-cdp`.

### 3.12 `sol-win` (edge)

Native Windows integration, split in two layers so the workspace builds everywhere:

- **portable core (always compiled):** single-instance lock model (lock file + PID), AppUserModelID
  string derivation, taskbar state enum (`None/Indeterminate/Normal/Error/Paused`), jump-list
  model (recent/ frequent items), toast payload schema, window theme (dark titlebar) state,
  DPI-aware bounds math.
- **`#[cfg(windows)]` FFI layer (M2, `windows` crate pinned & CI-verified):** `CreateMutexW`/
  file-lock single instance, `DwmSetWindowAttribute` dark titlebar, taskbar list COM, toast
  activation, jump-list COM, per-monitor DPI awareness.

The skeleton implements the portable core fully (real logic + tests) and documents the FFI
seams; Win32 bindings enter when CI verifies the exact `windows` crate version (M2).

### 3.13 `sol-ipc` (edge)

Local API over axum (pattern source: `claw-server`'s `build_router` + `TcpListener`):

- `GET /health` → status JSON.
- `POST /rpc` (JSON-RPC 2.0 batch) + `GET /events` (WebSocket event stream).
- `RpcState` = `Arc<Mutex<…>>` handles to the domain stores; dispatch routes
  `app.ping`, `app.status`, `tabs.*`, `windows.*`, `nav.*`, `bookmarks.*`, `history.*`,
  `downloads.*`, `settings.*`, `profiles.*`, `session.*` onto the stores.
- Token auth via `Authorization: Bearer` (per-run secret written to `<profile>/sol-ipc.json`
  together with the bound port — BrowserOS sidecar-JSON pattern).
- Contract codegen to TypeScript (`contracts/sol-ipc`) lands with the UI (Phase 5).

### 3.14 `sol-app` (edge — binary `sol`)

Lifecycle owner: clap CLI (`--profile-root`, `--engine-path`, `--cdp-port`, `--ipc-port`,
`--user-data-dir`), tracing init, single-instance acquisition (`sol-win`), store initialization,
`sol-ipc` startup, engine supervision via `sol-chromium` (spawn only when `--engine-path` is
configured; otherwise report `engine: not configured` in `app.status` and keep the shell alive),
session save on shutdown, SIGINT/Ctrl-C graceful shutdown, exit codes
(`0` ok, `2` port conflict — the verified `claw-server` convention).

## 4. Module dependency graph

```
                    sol-core
                       ▲
   ┌───────────┬───────┼────────┬───────────┬────────────┐
   │           │       │        │           │            │
sol-tabs  sol-window sol-nav sol-state sol-profiles  sol-bookmarks
   │                          │                        sol-history
   │                          │                        sol-downloads
   │                          │                        sol-settings
   └──────────────┬───────────┴───────────┬────────────┘
                  │                       │
            sol-chromium              sol-ipc ──────► (all domain crates)
                  │                       │
                  │                    sol-win
                  └───────────┬───────────┘
                           sol-app  (binary; wires everything)
```

Rules enforced in `Cargo.toml`s:

- Layer-1 crates depend only on `sol-core` + serde/thiserror (no cycles, no async).
- `sol-chromium` does not depend on domain crates; it speaks snapshots/commands from `sol-core`.
- `sol-ipc` is the only crate holding the composed store state; `sol-app` is the only binary.

## 5. Technology choices (with verification basis)

| Concern | Choice | Basis (verified in BrowserOS) |
|---|---|---|
| Async runtime | `tokio` 1.x, rt-multi-thread + signal/process/net/io-util | `agent/Cargo.toml` workspace pin `tokio = 1.52` |
| HTTP + WS server | `axum` 0.8 (ws), `tower` 0.5, `http` 1 | workspace pins; `claw-server` usage |
| CDP WebSocket client | `tokio-tungstenite` 0.29 (rustls-webpki-roots), `futures-util` 0.3 | `browseros-cdp` Cargo.toml |
| Serialization | `serde` 1 + `serde_json` 1 (incl. `raw_value` when codegen lands) | workspace pins |
| Errors | `thiserror` 2 (typed libs), `anyhow` 1 (binaries) | workspace pins |
| Logging | `tracing` 0.1 + `tracing-subscriber` 0.3 (env-filter) | workspace pins |
| CLI | `clap` 4.5 derive | workspace pins |
| IDs/time | `uuid` 1 (v4+serde), `chrono` 0.4 | workspace pins |
| Persistence (M2+) | `sea-orm` 1.1 + `sea-orm-migration` (SQLite) for history/bookmarks durability | `claw-server` usage |
| Windows FFI (M2) | `windows` crate, version pinned by CI verification | `claw-server-windows.yml` exists; pin chosen at M2 |
| Lint posture | `unsafe_code = "deny"`; clippy `unwrap_used`/`expect_used` denied (allows at test modules) | `agent/Cargo.toml` workspace lints |

All versions are held in `[workspace.dependencies]`; CI (`fmt`, `clippy -D warnings`, `test`,
ubuntu + windows matrix) is the compilation gate in this sandbox (no local toolchain / no
crates.io route — see verification log).

## 6. Reuse / replace / preserve (BrowserOS → SOL)

| BrowserOS component | Decision | Notes |
|---|---|---|
| Chromium engine + ungoogled patches | **Preserve** | untouched engine; SOL patch store adds branding/restyle/bridge only |
| Extended CDP dialect (`Browser` tab/window/profile verbs, `Bookmarks`, `History` domains) | **Reuse (as spec + patch base)** | AGPL derivative allowed; SOL's `sol-chromium` speaks this dialect |
| `browseros-cdp` crate (vendored protocol + codegen) | **Reuse pattern / replace code** | `sol-chromium` mirrors `protocol.json` + `surface.json` + build.rs approach with SOL protocol snapshot |
| `packages/browser-core` TS model | **Replace (port to Rust)** | `sol-tabs`/`sol-window`/`sol-nav` port the verified shapes |
| `apps/server` Bun server | **Replace** (app parts) / **Defer** (AI agent loop) | lifecycle & browser facade → `sol-app`/`sol-chromium`; AI loop out of scope |
| `claw-server` Rust server | **Reuse patterns** | axum router, config/sidecar JSON, exit codes, supervision markers → `sol-ipc`/`sol-app` |
| `browseros-core`/`browseros-mcp`/`neo-sdk` | **Defer** | AI/automation stack; seams reserved (`ai.*`) |
| `apps/app` extension UI (newtab/settings/onboarding) | **Replace** (rewrite as SOL WebUI) | Phase 5, Comet-inspired SOL design |
| `apps/app` background/content scripts | **Replace** | orchestration moves to Rust (`sol-app`/`sol-chromium`) |
| `bos_build` + `bpatch` | **Reuse** (port/trim) | Phase 4: `sol_build`, `bpatch` under `tools/` |
| `browser/products/*` branding flow | **Reuse** | `browser/products/sol/` |
| `updates/` appcasts + `release/appcast.py` | **Reuse** | `sol-updater` feeds, Windows-first |
| Passwords/cookies/permissions (engine stores) | **Preserve** | engine-owned; import/export only |

## 7. Foundation build-out (what this stage ships)

- [x] Workspace `crates/Cargo.toml` with the layering above and pinned `[workspace.dependencies]`.
- [x] All 14 crates compiling with real model logic + unit tests (domain layer) and working
      edge skeletons (IPC server with live `/health` + `/rpc` dispatch; engine supervisor model;
      CLI entry point).
- [x] CI workflow `rust.yml` (build/test/clippy with deny lints on ubuntu + windows) green —
      verified 2026-12-18 on run `50388478407` (both `check (ubuntu-latest)` and
      `check (windows-latest)` passing). This sandbox has no Rust toolchain and cannot reach
      crates.io, so CI is the authoritative build verifier; the workflow surfaces cargo
      diagnostics as check-run annotations to close the fix loop.
- [ ] M2 (next): vendored protocol codegen in `sol-chromium`, real WS transport against a built
      engine, `sea-orm` persistence, `windows` FFI layer.
