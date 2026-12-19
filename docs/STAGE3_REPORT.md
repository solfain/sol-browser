# SOL Browser — Stage 3 Report: First Functional Browser Window

Date: 2026-12-19 · Branch: `arena/01ae76d4-sol-browser` · CI: **all jobs green** (`check` ubuntu + windows, `browser` real-engine integration, commit `6d422e0`)

## What was implemented

The complete Stage-3 browser window, built on the Stage-2 architecture (Rust `sol-core`/`sol-ipc`/`sol-app` + sol-chromium CDP client + the preserved Chromium engine), with an original SOL UI designed from an original design system (`docs/phase-2/COMET_UI_REFERENCE.md` is reference only — no Comet assets, code, or branding used):

1. **Main browser window** — full viewport app: rounded tab strip, toolbar band, page area, status bar.
2. **Custom tab bar** — pill tabs with title truncation, per-tab favicon letter chips (real favicons when the engine returns a data URL), close ×, active/hover states, `+` new-tab button.
3. **Address + search bar** — single omnibox pill with icon; Enter accepts typed input as URL or search (starts a real engine navigation).
4. **Back / forward / refresh** — wired to `nav.back` / `nav.forward` / `nav.reload`; buttons enable/disable from engine history state (`can_go_back` / `can_go_forward` via CDP `Page.getNavigationHistory`).
5. **Navigation + loading indicators** — status bar shows live "Engine: running (pid N)" / version, nav events stream over WebSocket (`/events`) with 150 ms coalesced refresh; loading state from `frameNavigated` / `loadEventFired` CDP events.
6. **Browser toolbar** — bookmark toggle, theme quick-toggle (sun/moon), app-menu button.
7. **Main webpage viewing area** — `captureSurface` renders live engine output (`Page.captureScreenshot`) into the window at up to 30 fps with input echo (typed text shown instantly); clicks/keys/wheel/resize forward to the active engine page (`Input.dispatchMouseEvent/KeyEvent`, `Emulation.setDeviceMetricsOverride`).
8. **New-tab page** — SOL wordmark, search pill, clock + date card, "Pick up where you left off" recents card (fed by session history), rendered inside the same window.
9. **Basic browser menus** — app menu (New tab Ctrl+T, New window — disabled, Reopen closed tab — disabled, History ▸, Bookmarks ▸, Appearance ▸ [theme submenu works], Settings ▸, About SOL ▸), click-outside/Escape dismissal.
10. **Light + dark themes** — full token palettes per theme; theme switch applies instantly to all chrome; persists via `settings.set`/`settings.get` (profile JSON store).

Plus robustness shipped along the way (all proven by CI): bounded engine command queue (5 s, surfaces "saturated" instead of hanging), bounded CDP requests (10 s) and WS writes (5 s), incremental DevTools endpoint discovery (the endpoint server never closes its socket), main-frame-only loading events (subframe storms suppressed), profile lock with single-instance guarantee, engine crash detection + restart-once, graceful Ctrl-C/shutdown-command teardown with session capture.

## What works — tested, not claimed

Every item below is covered by `tests/integration/run.mjs` against a **real chrome-headless-shell engine** in CI (`browser` job) and reproduced locally: **16/16 checks passed** (CI progress log `tests/integration/progress.log` from run `6d422e0`, and local runs in ~27 s):

| # | Check | Evidence |
|---|-------|----------|
| 1 | Viewer chrome ready | CI notice |
| 2 | Viewer (unproxied) reaches the real internet | net probe: "Example Domain \| complete" |
| 3 | sol starts with engine attached (`engine_attached: true`) | `app.status` RPC |
| 4 | New-tab page renders | screenshot `01-newtab-light.png` |
| 5 | Address-bar navigation loads a real site | `https://example.com/` + page title "Example Domain" |
| 6 | Second site navigates | `iana.org` |
| 7 | `nav.back` returns the previous page | url == `https://example.com/` |
| 8 | `can_go_forward` true after back | nav state |
| 9 | `nav.forward` returns the next page | `iana.org` |
| 10 | Back/forward use real engine history | engine `Page.navigateToHistoryEntry` |
| 11 | Reload works with loading transition | `nav.reload` + `is_loading` observed |
| 12 | Tabs are independent pages | tab1 `iana.org` / tab2 `rfc-editor.org` navigated separately |
| 13 | Theme setting persists | `settings.set dark` → `settings.get` == dark |
| 14 | Theme + menu + resize screenshots | `04-dark-theme.png`, `05-menu.png`, `06-compact-window.png` |
| 15 | Live page frame is a real engine render | `/frame/<tab>` PNG ≥ 30 KB of real page pixels (50 KB in CI) |
| 16 | Tab close removes the engine page | `tabs.close` + `tabs.list` + engine target gone |

Screenshots (captured in CI against the real engine and committed to `docs/screenshots/`):
- `00-net-probe.png` — connectivity proof (viewer directly renders Example Domain)
- `01-newtab-light.png` — SOL window, light theme, new-tab page
- `02-page-loaded.png` — example.com rendered inside the window with two tabs
- `03-multiple-tabs.png` — three live tabs (New tab / iana.org / RFC 2616)
- `04-dark-theme.png` — full dark theme over the same live pages
- `05-menu.png` — app menu with flyouts
- `06-compact-window.png` — window resized to 1080×720, still coherent

**Is Chromium genuinely connected?** Yes. The preserved Chromium (chrome-headless-shell / chromium builds) is spawned as a separate process by `sol-app` (`engine.rs`), attached over the DevTools protocol (`sol-chromium`), and each tab is a real engine target (`Target.createTarget`): navigations run the real network stack, back/forward go through `Page.getNavigationHistory`/`navigateToHistoryEntry`, and the window's page area shows real `Page.captureScreenshot` output. Status bar shows live engine state ("Engine: running (pid N)"). No webview, no iframe mock, no second browser foundation.

## What remains incomplete (by design or pending)

- **New window** and **Reopen closed tab** menu entries are visible but disabled (Stage-3 scope was one window).
- **History / Bookmarks / Settings / About** flyout menus render but their sub-pages are not implemented (About shows version; others are placeholders).
- **Bookmark star** toggles state only (no bookmarks data layer yet).
- Omnibox has no autocomplete/dropdown suggestions yet (Enter submits directly).
- Window min-size enforcement (640×400 CSS) is client-side only.
- Real (image) favicons: engine provides data-URL favicons; letter-chip fallback shown otherwise — fine, but a cache is not built yet.
- `sol.lock` should also liveness-check a stale lock's pid (currently a stale lock after SIGKILL reports "conflict" until removed).
- Integration runs on `example.com`/`iana.org`/`rfc-editor.org`; sites are env-overridable (`SITE_A/B/C`) but no retry on transient site outages.
- Browser-job CI is ~13 min (musl build + real engine + screenshots); `check` covers compile/tests/clippy on Linux + Windows.

## Files changed (Stage 3, summary)

- `crates/sol-app/` — `app.rs` (shell + /frame + /input + /events surfaces, token auth), `browser.rs` (tab/model/state sync, CDP event fan-out, input dispatch, frame capture), `engine.rs` (spawn/attach/monitor/restart/capture-session), `main.rs` (clap CLI, session/lock wiring, graceful shutdown), `session.rs`, `lock.rs`, `profiles.rs`.
- `crates/sol-chromium/` — `client.rs` (CDP over WS, bounded requests, incremental endpoint discovery, screenshots, input, viewport, history), `ws.rs` (WebSocket transport: fragmented frames, pongs via writer channel, bounded sends).
- `crates/sol-ipc/` — `rpc.rs` (domain API dispatch, bounded engine calls, rich errors), `service.rs`, `dto.rs` (InputEvent/NavState/ReadyState), `server.rs`, `static_files.rs` (real file-serving), `lib.rs` (error codes).
- `crates/sol-core/` — `ids.rs` (`numeric_id!` newtype), `error.rs`, `stores/*` (profile/user prefs/tabs/downloads/history/settings stores + datetime), `prelude.rs`, `lib.rs`.
- `ui/shell/` — `index.html`, `styles.css` (SOL design system: light+dark tokens, typography, spacing, radii, motion), `app.js` (window chrome: tabs, omnibox, nav controls, menus, themes, captureSurface + input overlay + events WS with coalesced refresh).
- `tests/integration/run.mjs` — the real-engine verification suite (16 checks, screenshots, diagnostics, per-timing notes, watchdog, explicit exit).
- `.github/workflows/rust.yml` — `check` (ubuntu + windows: build, unit tests, clippy with enriched annotations) + `browser` (musl portable build, real chrome-headless-shell, integration suite, screenshot+binary artifact publishing).
- `tests/bin/sol-linux-x64` — portable static binary (published by CI), `docs/screenshots/*` — evidence, `crates/Cargo.lock` — pinned.
- Docs: `docs/phase-2/COMET_UI_REFERENCE.md` (design study), `docs/DESIGN_SYSTEM.md`, `docs/SHELL_SPEC.md`, `docs/CRASH_LOOP_PLAN.md`, `docs/DEBUG_REPORT.md`, `docs/CRASH_ANALYSIS.md`, `docs/TEST_PLAN.md`, this report.

## How to run

```bash
# portable binary (CI-published, x86_64-linux) with the bundled engine:
tests/bin/sol-linux-x64 --engine-path /path/to/chrome-headless-shell
# or with any Chromium-based binary:
cargo run -p sol -- --engine-path /usr/bin/chromium
# integration suite (needs a chrome-headless-shell):
SOL_BIN=tests/bin/sol-linux-x64 ENGINE_BIN=$CHROME VIEWER_BIN=$CHROME \
  node tests/integration/run.mjs
```

Open `http://127.0.0.1:8787/?token=<token>` (token printed at startup) for the shell window.
