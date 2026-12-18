# Phase 1 — BrowserOS Repository Audit

**SOL Browser · Migration groundwork**
Audited source: `browseros-ai/BrowserOS` (branch `main`), shallow clone at commit
`87894d0ce01e8644c91b0397a1fb4bcd244e63b3` (2026-12-17).
Repository self-description: *"🌐 The browser built for your agents!"* — product name **BrowserOS neo**.

This document is the factual foundation for the SOL migration plan in
[`docs/phase-2/RUST_MIGRATION_ARCHITECTURE.md`](../phase-2/RUST_MIGRATION_ARCHITECTURE.md).
Every path cited below exists in the audited tree unless explicitly marked as external.

---

## 1. Repository at a glance

| Property | Value |
|---|---|
| License | **AGPL-3.0** (`LICENSE`), plus `LICENSE.ungoogled_chromium` (BSD-3-Clause note) |
| Tracked files | 5,889 |
| Languages (by bytes) | Rust ~19.9 MB, TypeScript ~13.2 MB, JavaScript ~2.6 MB, Python ~0.76 MB, Go ~0.37 MB, HTML/CSS/Shell, small C/C++ |
| Primary language | Rust |
| Top-level areas | `browser/` (Chromium build & branding), `agent/` (app platform), `tools/` (build tooling), `updates/` (release feeds), `docs/`, `skills/`, `signatures/` |
| CI | 40 GitHub workflows (`.github/workflows/`): per-platform browser builds/releases, Rust/TS checks, extension feeds, nightlies |
| Contributor model | CLA (`CLA.md`), `CONTRIBUTING.md`, extensive `CLAUDE.md` agent-guides per subsystem |

**Headline finding:** BrowserOS is *not* an Electron/WebView2 wrapper. It is a **Chromium fork
(ungoogled-chromium base + a private patch store)** shipped with a **bundled application platform**
(TypeScript extension/UI + Rust servers) that drives the browser over **CDP** (Chrome DevTools
Protocol) and ships server binaries inside the browser bundle. This is exactly the "engine stays
C++, application layer migrates to Rust" shape SOL needs — and part of the application layer is
already Rust, which we build on and extend.

---

## 2. System architecture (as built)

```
┌──────────────────────────────────────────────────────────────────────────────┐
│ BrowserOS neo desktop app (Chromium fork, ungoogled-chromium base)           │
│                                                                              │
│  Chromium C++ engine (Blink/V8/net/GPU/Profile stores)  ← stays native       │
│  BrowserOS Chromium patches (PRIVATE repo browseros-ai/chromium-patches)     │
│    ├── native AI sidebar & new-tab integration                               │
│    ├── MCP server endpoints baked into the browser                           │
│    ├── branding/resources, entitlements, Sparkle updater (macOS)             │
│    └── ungoogled-chromium privacy patch series                               │
│                                                                              │
│  Bundled extensions (WXT/React, MV3)                                         │
│    apps/app          sidepanel chat, settings, new tab, onboarding,          │
│                      background workers, content scripts                     │
│    apps/claw-app     "cockpit" – agent sessions, replays, connections        │
│                                                                              │
│  Bundled server binaries (built by tools/build, embedded in app resources)   │
│    apps/server       Bun/Hono: MCP tools, AI agent loop, browser facade      │
│    apps/claw-server  Rust/axum/sea-orm/rmcp: cockpit API + MCP endpoint      │
└──────────────────────────────────────────────────────────────────────────────┘
            ▲ CDP (WebSocket/HTTP, localhost)          ▲ HTTP/WS local API
            │                                          │
   agent/crates/browseros-cdp, neo-sdk/*      agent/packages/browser-core (TS)
   (Rust CDP bindings & browser drivers)      (TS browser facade: tabs/pages/
                                               windows/session/input/snapshot)
```

Two generations of backend coexist and both are live:

1. **TS server** (`agent/apps/server`, Bun + Hono) — MCP tools, agent loop, browser facade over CDP.
2. **Rust server** (`agent/apps/claw-server`, binary `browseros-claw-server-rs`) — axum HTTP + WebSocket, sea-orm/SQLite with migrations, `rmcp` MCP server, clap CLI, telemetry hooks.
3. **Rust SDK** (`agent/crates/neo-sdk/*`, notably `neo-server`) — a second, SDK-oriented Rust
   browser-driver stack (`neo-playwright`, `neo-snapshot`, `neo-screencast`, `neo-takeover`, …)
   with its own MCP `run` tool.

For SOL, generation (2)+(3) is the strategic precedent: **the Rust backend is already proven in
this codebase**. The migration converts the remaining TS application/browser-management layer
(generation (1) and the extension background logic) into the Rust application layer.

---

## 3. Component-by-component audit

### 3.1 Chromium integration & build (`browser/`, `tools/`)

| Path | Role | Stack | Notes for SOL |
|---|---|---|---|
| `browser/chromium/` (EXTERNAL) | Private repo `browseros-ai/chromium-patches`: `CHROMIUM_VERSION` pin, `BASE_COMMIT`, `chromium_patches/` per-file patch store (`.store.yaml`, `.features.yaml`), `v8_patches/`, `series_patches/` (`series`, `series.linux`, `series.macos`, `series.windows`) | patch series on Chromium | **Not in this repo.** SOL must own its own patch store (start from ungoogled-chromium; port selected BrowserOS patches under AGPL). |
| `tools/build/` (`bos_build`, Python 3.12+, uv) | Full build orchestration: source provision/cache, patch apply (`patchkit/`), gn configure (`steps/setup/configure.py`), compile (`steps/compile/`, incl. universal macOS), resource branding (`steps/resources/`: `BRANDING` files, `string_replaces.py`, `chromium_replace.py`), packaging (`steps/package/`: macOS/Windows/Linux incl. MSI/NSIS paths, `universalizer_patched.py`), signing (`steps/sign/`: macOS codesign/notarize, **Windows sign + WinSparkle**, Linux), extension bundling (`steps/extensions/`), R2 artifact storage, release lanes/appcasts (`release/`) | Python | Directly adaptable. SOL needs the same pipeline; we port/trim it (M2) rather than rewrite blind. |
| `tools/bpatch/` (Rust CLI) | Patch-store manager: `apply` converges a checkout to `base + store` preserving mtimes (incremental rebuilds), `extract` folds checkout commits back into per-file diffs, `doctor`, base upgrades via `git merge-tree` | Rust | Reusable as-is (AGPL): SOL's patch store uses the same model. |
| `browser/products/` | Product definitions & branding payloads for two products: `browseros/` and `browserclaw/` — `branding/chrome/app/theme/chromium/BRANDING.{debug,release}`, `branding/chrome/{enterprise_companion,updater}/branding.gni`, icon sets (Linux/macOS/ChromeOS scales, `.icns`, `Assets.car`), `dmg/` background art | gn/i18n branding | Template for `browser/products/sol/`. Two products from one tree proves the branding seam works. |
| `browser/entitlements/` | macOS entitlement plists (app, helper, GPU, plugin, renderer, executable) | plist | Keep for macOS; Windows equivalents live in `steps/sign/windows.py`. |
| `browser/docker/` (`neo`, `neo-captcha`) | Docker build environments | Dockerfile | Keep pattern for CI builds. |
| `updates/` | Sparkle/WinSparkle appcast XMLs per product/platform (`appcast*.xml`, `appcast-win*.xml`, `appcast-claw*`), extension update manifests (`update-manifest.xml`, `extensions.json`) + `upload.sh` | XML/JSON feeds | Feed format adopted for `sol-updater` (Windows-first). |

**Chromium version pinning:** `CHROMIUM_VERSION`/`BASE_COMMIT` live in the private patch clone
(`browser/chromium/`); `bos_build` prints `Chromium patch root:` / `Chromium version:` in its plan.
The only public version signal is `tools/build/bos_build/config/BROWSEROS_RELEASE_MIN_CHROMIUM_VERSION`
= **`158.0.8127.18`** (release-minimum Chromium major 158).
ungoogled-chromium patches are listed as part of BrowserOS's patch value proposition
(`tools/build/README.md`).

**Verified engine API extension (Stage 2 discovery):** the patched engine's combined CDP protocol
(`agent/crates/browseros-cdp/protocol/protocol.json`, byte-preserved snapshot of the native build's
protocol, SHA-256-pinned in `protocol.sha256`) carries **custom domains beyond stock CDP**:

- `Browser`: full browser-management verbs — `getProfiles`/`loadProfile` (`BrowserProfileID`),
  `getWindows`/`getActiveWindow`/`createWindow`/`closeWindow`/`activateWindow`/`setWindowVisibility`,
  `getTabs`/`getActiveTab`/`getTabInfo`/`createTab`/`closeTab`/`activateTab`/`moveTab`/
  `duplicateTab`/`pinTab`/`unpinTab`/`showTab`, `getTabGroups`/`createTabGroup`/`updateTabGroup`/
  `closeTabGroup`/`addTabsToGroup`/`removeTabsFromGroup`/`moveTabGroup`, `executeBrowserCommand`,
  plus stock window-bounds and download commands.
- `Bookmarks` (custom): `getBookmarks`, `searchBookmarks`, `createBookmark`, `updateBookmark`,
  `moveBookmark`, `removeBookmark`.
- `History` (custom): `search`, `getRecent`, `deleteUrl`, `deleteRange`.
- `Passwords` and `WebMCP` domains also present.

`protocol/surface.json` is a selection layer that keeps build.rs codegen cost small (a missing
selected API fails generation loudly). This means tab/window/profile/bookmark/history control
*already has an engine-side API* in BrowserOS's fork — SOL's Rust layer speaks this dialect.

### 3.2 Application platform — TypeScript (`agent/apps/`, `agent/packages/`)

| Path | Role | Stack | SOL disposition |
|---|---|---|---|
| `agent/apps/app` | The flagship extension (MV3, WXT+React): `entrypoints/sidepanel/` chat UI, `entrypoints/app/` settings/AI providers/agents/MCP/usage, `entrypoints/newtab/` browser new tab, `entrypoints/onboarding/`, `entrypoints/background/` background jobs & listeners, `*.content*` page integrations | WXT, React, TanStack Query, Radix/shadcn, Tailwind, GraphQL codegen, Sentry, PostHog, better-auth | **UI survives as SOL UI (rewritten to SOL design); background/browser-facing logic migrates to Rust.** |
| `agent/apps/app-onboard`, `agent/apps/claw-onboard` | First-run onboarding apps | TS/React | Rebuild as SOL onboarding UI (Phase 5/6). |
| `agent/apps/claw-app` | "Cockpit": watch agent sessions, replay, manage connections (WXT+React, TanStack Table, xyflow, Rive) | TS/React | Pattern reference for future AI surface; not needed for SOL v1. |
| `agent/apps/server` | Bun/Hono HTTP app: `/health /status /chat /mcp /klavis /agents …`, **AI SDK agent loop**, MCP tool registry, DB (drizzle), identity/metrics/OAuth. Its `BrowserSession`/`PageManager` facade comes from `@browseros/browser-core`, consumed in `src/api/services/mcp/` (`browser-mcp-module.ts`, `browser-tool-dispatch.ts`, `conversation-tab-groups.ts`) | Bun, Hono, drizzle, AI SDK | **Browser facade + lifecycle logic migrate to Rust** (agent loop is AI — deferred per directive E). ⚠️ `apps/server/CLAUDE.md`'s project shape lists a `src/browser/` folder that **no longer exists** — the facade moved to `packages/browser-core` (verified Stage 2). |
| `agent/apps/claw-server` | Rust backend (see 3.3) | Rust | Starting point for `sol-ipc`/`sol-app`. |
| `agent/packages/browser-core` | TS browser abstraction: `backends/cdp.ts`, `core/connection.ts`, `core/navigation.ts`, `core/pages.ts`, `core/windows.ts`, `core/session.ts`, `core/input/*`, `core/observer/*`, `core/snapshot/*`, `core/screenshot*.ts`, `tab-groups.ts`, `browser.ts` | TS | **This is the browser-management layer in TS today → primary Rust migration target** (its module boundaries map 1:1 onto our crate layout). |
| `agent/packages/cdp-protocol` | Generated typed CDP domain APIs (`src/generated/domain-apis/*.ts`: page, target, browser, downloads…) | generated TS | Equivalent becomes Rust codegen in `sol-engine-bridge` (from the same CDP protocol JSON). |
| `agent/packages/browser-mcp` | TS MCP tool implementations over `browser-core` | TS | MCP is AI-adjacent; the *browser control verbs* are reused by Rust crates. |
| `agent/packages/claw-api`, `claw-api-client` | Generated wire DTOs + typed HTTP client from `agent/contracts/claw-api` | generated TS | Pattern for `sol-protocol` codegen (single contract → Rust + TS). |
| `agent/packages/agent-cursor`, `agent-mcp-manager`, `acpx-ai-provider`, `shared`, `diagnostics`, `onboarding-video`, `build-server-tools` | Assorted: agent cursor visuals, MCP config management, AI provider adapter, shared constants/types, diagnostics, media, build helpers | TS | Shared/constants → `sol-core`; rest deferred with AI work. |
| `agent/contracts/` (`claw-api`, `claw-mcp`, `extension-updates`, `hosted-api`) | Contract-first schemas driving codegen & tests (Docker-pinned generator) | specs | Model for SOL's `contracts/sol-ipc`. |

### 3.3 Application platform — Rust (`agent/crates/`, `agent/apps/claw-server`)

Workspace: `agent/Cargo.toml` — **edition 2024, rust-version 1.94, resolver 3**,
`unsafe_code = "deny"`, strict clippy (`unwrap_used`/`expect_used` denied). Binaries are built
with cargo and bundled into the app (`bos_build/products/server_binaries.py`: `source_builder:
"bun" | "cargo"` per server, signed as bundle helpers).

| Crate | Role | Key deps (workspace-pinned) |
|---|---|---|
| `browseros-cdp` | Typed CDP client: WebSocket transport (`tokio-tungstenite`), `RawReply` handling (`serde_json::raw_value`), target correlation; **build.rs generates bindings from a vendored, SHA-256-pinned `protocol/protocol.json`** snapshot of the native build's combined protocol (`sync-protocol.sh` refreshes it), with `surface.json` selecting the compiled API subset | tokio, tokio-tungstenite 0.29, reqwest 0.12 (rustls) |
| `browseros-core` | Primitives shared across drivers: `TabId`, `FrameId`, `TargetId`, viewport `Size`, session types | tokio, serde, uuid, url |
| `browseros-mcp` | MCP server (`rmcp`) exposing browser tools over `browseros-cdp`; snapshots, screenshots (`imagesize`), script eval (`rquickjs`) | rmcp, schemars, rquickjs 0.12 |
| `browseros-decide` | Decision/eval helpers for agent runs | tokio, serde |
| `claw-api` | Wire types shared with generated TS (`contracts/claw-api`) | serde |
| `hosted-api` | Hosted-service API models (generated, `serde_with`) | serde_with |
| `harness-integrations` | Managed AI-harness integrations (Claude Code, Codex, Cursor, …) | tokio |
| `neo-sdk/*` (12 crates) | `neo-server` (SDK server w/ MCP `run` tool), `neo-playwright` (+`neo-playwright-js` engine assets), `neo-snapshot`, `neo-screencast`, `neo-captcha`, `neo-jev`, `neo-http`, `neo-takeover`, `neo-trace`, `neo-telemetry` (OTLP), `neo-sdk-api` | tokio, axum 0.8, opentelemetry 0.33, prost, ts-rs =12.0.1 |
| `apps/claw-server` | Binary `browseros-claw-server-rs`: axum (ws) HTTP API for the cockpit, sea-orm 1.1 + sea-orm-migration (SQLite), `rmcp` MCP endpoint, clap 4.5, tracing, sentry 0.46, posthog-rs, ed25519-dalek, ulid | the workspace set above |

### 3.4 Tooling, CI, releases

| Path | Role |
|---|---|
| `tools/release_secrets/`, `tools/vendor_uploads/` | Release credential sync & vendor upload helpers (Python) |
| `.github/workflows/` | `build-browseros.yml`, `release-{windows,macos,linux}.yml`, `release-claw-server.yml`, `release-extensions*.yml`, `publish-server-ota.yml`, `nightly-*`, `test*.yml`, `code-quality.yml`, `rust-cache-bust.yml`, … |
| `updates/upload.sh`, `release_feeds.py`, `appcast.py` | Feed publication (Sparkle appcast model) |
| `agent/scripts/` (`build`, `codegen`, `dev`, `env`, `release`) + Go dev supervisor | Dev loop (`bun run dev:claw:watch`), remote heavy-job runner |
| `docs/` (Mintlify) | Product docs incl. `docs/images/contributing--architecture.png` |

---

## 4. Where each "browser management" function lives today

This is the core of the migration question. "Application & browser-management layer" in BrowserOS
is currently spread across **three** places: Chromium C++ (engine-side), the TS extension/server,
and the Rust servers.

| Function | Today (BrowserOS) | Evidence | SOL target |
|---|---|---|---|
| **Browser lifecycle** | C++ browser process (Chromium) launched by OS/Sparkle flow; server lifecycle in `apps/server/src/main.ts` (`Application`, CDP connect, shutdown) and `claw-server` main; dev launcher (`agent/scripts`, Go supervisor) | `apps/server/CLAUDE.md` | Rust `sol-app` supervisor owns spawn/health/restart/shutdown of the engine |
| **Tab management** | Chromium `TabStripModel` (C++), exposed via the custom CDP `Browser` tab verbs (`getTabs`, `createTab`, `moveTab`, `pinTab`, tab-group CRUD); mirrored by TS `packages/browser-core` (`pages.ts` `PageInfo`/`PageManager`, `windows.ts`, `tab-groups.ts` `TabGroup`) and extension `chrome.tabs` usage | `packages/browser-core/src/`, `protocol/protocol.json` | Rust `sol-tabs` is source of truth (model, groups, pinning, sessions); C++ strip becomes a view |
| **Navigation coordination** | TS `core/navigation.ts`, `core/pages.ts`; CDP `Page.navigate`/`Target` via `browseros-cdp`; omnibox in C++ chrome | `packages/browser-core/src/core/` | Rust `sol-tabs`/`sol-nav` + engine bridge |
| **Profiles** | Chromium `ProfileManager` (C++); profile dir customization in patch step (`steps/patches/product_user_data_dir_test.py`); Chrome import advertised in README | `tools/build/bos_build/steps/patches/` | Rust `sol-profiles` orchestrates; engine keeps per-profile stores |
| **Bookmarks** | Engine store (C++/JSON) **plus a custom CDP `Bookmarks` domain** (`getBookmarks`, `searchBookmarks`, `createBookmark`, `updateBookmark`, `moveBookmark`, `removeBookmark`) exposed by the patched engine; import from Chrome | `browseros-cdp/protocol/protocol.json` (`Bookmarks` domain) | Rust `sol-bookmarks` (SQLite) owns the store + import; engine domain used for migration/compat |
| **History** | Engine History service (SQLite) **plus a custom CDP `History` domain** (`search`, `getRecent`, `deleteUrl`, `deleteRange`); extension reads top sites/history for suggestions | `protocol/protocol.json` (`History` domain) | Rust `sol-history` (SQLite FTS) + one-time import via the engine domain |
| **Downloads** | Chromium download stack (C++) + `Browser.setDownloadBehavior`/`cancelDownload` + `Page` download events; custom `Browser` domain adds tab/window verbs used by download UI | `protocol/protocol.json` (`Browser`, `Page`) | Rust `sol-downloads` coordinator over engine events |
| **Settings** | Chromium `Preferences` (JSON) + extension settings (`@wxt-dev/storage`, `config.dev.json`) + GraphQL-hosted account settings | `apps/app/entrypoints/app/` | Rust `sol-settings` (typed, versioned) with engine-pref sync |
| **App state / sessions** | `core/session.ts`, extension storage, claw SQLite (sea-orm migrations) | `packages/browser-core/src/core/session.ts` | Rust `sol-state` (session restore, crash recovery) |
| **Windows integration** | `steps/sign/windows.py` (authenticode, WinSparkle), `steps/package/windows.py` (installer), `steps/setup/windows_sdk.py`, `claw-server-windows.yml` | `tools/build/bos_build/steps/` | Rust `sol-win` (windows-rs): single-instance, taskbar, toasts, jump lists, DPI, dark titlebar |
| **Auto-update** | Sparkle/WinSparkle appcasts (`updates/browser/appcast*.xml`), `release/appcast.py`, extension update manifests | `updates/` | Rust `sol-updater` + feed generator |
| **Telemetry/crash** | Sentry (TS + Rust), PostHog, OTLP (`neo-telemetry`) | workspace deps | Optional, **off by default** for SOL |

---

## 5. Data & storage inventory

| Store | Location in BrowserOS | Format |
|---|---|---|
| Cookies / logins / permissions | Chromium profile (engine) | Chromium LevelDB/SQLite (`Cookies`, `Login Data`) |
| History | Chromium profile | `History` SQLite |
| Bookmarks / preferences | Chromium profile | JSON (`Bookmarks`, `Preferences`) |
| Extension state | `@wxt-dev/storage`, chrome.storage | IndexedDB/LevelDB |
| Claw/cockpit state | `~/.browserclaw-dev` / `BROWSERCLAW_DIR` | SQLite via sea-orm + migrations |
| Server DB | `apps/server` drizzle | SQLite + `db:generate` migrations |
| Build artifacts | R2 (`lib/r2.py`), appcasts | binaries + XML feeds |

SOL keeps the Chromium-owned stores for cookies/logins/permissions (engine domain) and **moves
bookmarks/history/settings/session state into Rust-owned SQLite** with one-time importers
(Phase 6).

---

## 6. License & compliance inventory

| Asset | License | Consequence for SOL |
|---|---|---|
| BrowserOS codebase (`agent/`, `tools/`, `browser/`) | **AGPL-3.0** | SOL is a derivative work → **SOL must be distributed under AGPL-3.0-or-later**, including the §13 network-use source obligation. Source publication is mandatory. |
| ungoogled-chromium patches | BSD-3-Clause (`LICENSE.ungoogled_chromium`) | Retain notice. |
| Chromium itself | BSD-3-Clause + component licenses | Retain `chrome://credits`-equivalent attribution. |
| BrowserOS CLA (`CLA.md`) | governs *contributions to BrowserOS* | Irrelevant unless we upstream. |
| Perplexity Comet (UI reference) | proprietary | **Study only.** No Comet code, assets, icons, copy, or naming may be taken. SOL UI is an original implementation of similar patterns. |
| Rust/npm/Python deps | MIT/Apache-2.0/BSD families | Incompatible-with-AGPL licenses (e.g. GPL-only) must be avoided; most of the pinned set (tokio, axum, sea-orm, rmcp, React, Vite) is fine. |

---

## 7. Key findings & implications for SOL

1. **The foundation is a real Chromium fork, not a wrapper.** Chromium engine code must remain C++
   (directive G). The private `chromium-patches` store is where UI/engine customization lives; SOL
   must establish its own patch store on the ungoogled-chromium base (M2), using the `bpatch`
   `base + store` model that BrowserOS proves out.
2. **A genuine Rust application layer is already half-built here.** `browseros-cdp` /
   `browseros-core` / `claw-server` / `neo-sdk` demonstrate the exact target patterns: CDP client
   with vendored-protocol codegen, axum local API, sea-orm persistence, single-crate-per-domain.
   SOL extends this to cover tabs, navigation, profiles, bookmarks, history, downloads, settings,
   sessions — which today are TS (`packages/browser-core`) or C++ (Chromium).
3. **The TS module map is the migration map.** `packages/browser-core`'s files (`navigation.ts`,
   `pages.ts`, `windows.ts`, `session.ts`, `tab-groups.ts`, `backends/cdp.ts`) translate almost
   line-for-line into SOL crates — same seams, Rust ownership. Verified model shapes: `PageInfo`
   (pageId, targetId, tabId, url, title, isActive, isLoading, loadProgress, isPinned, windowId?,
   index?, groupId?), `TabGroup` (groupId, windowId, title, color, collapsed, tabIds).
4. **The engine already speaks a browser-management CDP dialect (verified Stage 2).** The patched
   Chromium exposes custom `Browser` tab/window/profile verbs plus `Bookmarks` and `History`
   domains — so the Rust application layer can drive real engine state over one verified wire
   contract instead of inventing a parallel protocol. SOL's `sol-chromium` crate adopts this
   approach (vendored protocol snapshot + codegen + selection layer).
5. **The UI precedent matches Comet's own architecture.** Comet (per public analysis) = Chromium
   base + web UI (SPA new tab + "Sidecar" pane) + bundled extensions doing orchestration + native
   chrome restyle. SOL = Chromium base + original WebUI surfaces + **Rust orchestration** +
   Comet-inspired restyle. We replace "orchestration in extensions" with "orchestration in Rust"
   — that is precisely the directive's "migrate the application layer to Rust".
6. **Packaging/signing/updates are solved problems in-repo.** `bos_build` covers Windows SDK
   setup, Authenticode signing (esigner), WinSparkle feeds, MSI/installer packaging; `updates/`
   shows the feed layout. SOL ports these with rebranding (`products/sol/`).
7. **License is the hardest constraint.** AGPL propagates to the whole SOL distribution. This is
   compatible with a commercial product (dual-licensing/SaaS later) but source must ship.
8. **No AI in v1 (directive E).** The BrowserOS AI pieces (agent loop, MCP tools, providers,
   cockpit) are deliberately *out* of scope; the architecture keeps clean slots for them
   (`sol-ai` crate slot, sidecar pane, protocol namespaces) so Phase-later AI needs no redesign.

Audit complete. The concrete migration plan follows in Phase 2.
