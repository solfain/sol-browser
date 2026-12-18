# Stage 1 Audit — Source Verification Log

**Date:** 2026-12-18 · **Method:** direct inspection of `audit/BrowserOS` @ `87894d0ce01e8644c91b0397a1fb4bcd244e63b3`.
Stage 1's audit was re-checked claim-by-claim against the source. This log records what was
confirmed, what was corrected, and what was newly discovered. Corrections have been applied
back into [`BROWSEROS_AUDIT.md`](BROWSEROS_AUDIT.md).

## Confirmed

| # | Claim | Evidence |
|---|---|---|
| C1 | AGPL-3.0 + `LICENSE.ungoogled_chromium` (BSD-3) | `LICENSE`, `LICENSE.ungoogled_chromium` |
| C2 | Chromium build orchestrated by Python `bos_build`; patch store external/private | `tools/build/bos_build/**`, `tools/build/README.md`; `CHROMIUM_VERSION`/`BASE_COMMIT` only in `testdata/` (public tree) |
| C3 | `bpatch` Rust patch CLI, `base + store` model | `tools/bpatch/README.md` |
| C4 | Two products from one tree (`browseros`, `browserclaw`) via `browser/products/` branding | `browser/products/**` |
| C5 | Rust workspace: edition 2024, rust-version 1.94, `unsafe_code = "deny"`, strict clippy | `agent/Cargo.toml` |
| C6 | `claw-server` = Rust/axum/sea-orm/rmcp binary `browseros-claw-server-rs` | `agent/apps/claw-server/Cargo.toml`, `src/main.rs` |
| C7 | CDP port arrives via sidecar JSON; default `49337`; port-conflict exit code 2 | `agent/apps/claw-server/src/config.rs:18` (`DEFAULT_CDP_PORT`), `main.rs` (`EXIT_PORT_CONFLICT`) |
| C8 | TS `browser-core` holds the browser-management model (`PageManager`, `WindowManager`, `Navigation`, `BrowserSession`, `TabGroup`) | `agent/packages/browser-core/src/**` |
| C9 | Windows release path: Authenticode via esigner env (`CODE_SIGN_TOOL_PATH`, `ESIGNER_*`), WinSparkle | `tools/build/bos_build/steps/sign/windows.py`, `steps/setup/winsparkle_test.py` |
| C10 | Appcast feeds per product/platform; extension update manifests | `updates/**` |
| C11 | Server binaries (bun or cargo) bundled & signed inside the browser app | `tools/build/bos_build/products/server_binaries.py` |

## Corrected

| # | Stage-1 claim | Correction | Evidence |
|---|---|---|---|
| X1 | `apps/server` has a `src/browser/` "browser facade over CDP" | **No such directory.** `apps/server/src/` = `agent/ api/ lib/ tools/ + index/main/config…`. The facade is `@browseros/browser-core` (`BrowserSession`), consumed from `src/api/services/mcp/` (`browser-mcp-module.ts`, `browser-tool-dispatch.ts`, `conversation-tab-groups.ts`). `apps/server/CLAUDE.md`'s project shape is stale. | `find agent/apps/server/src`, grep imports |
| X2 | `browseros-cdp` "build.rs generates bindings" (vague) | Precisely: bindings are generated from a **vendored, byte-preserved `protocol/protocol.json`** snapshot produced by the native Chromium build (refreshed via `sync-protocol.sh`, pinned by `protocol.sha256`); `surface.json` selects the compiled API subset and fails generation on a missing selection. | `agent/crates/browseros-cdp/protocol/README.md`, `build.rs` |
| X3 | Bookmarks/history described as engine-only with "CDP domain exists" | The patched engine exposes **custom CDP domains**: `Bookmarks` (CRUD + search) and `History` (search/getRecent/delete). Control surface already exists engine-side. | `protocol/protocol.json` domain dump |

## Newly discovered (load-bearing for SOL design)

| # | Finding | Consequence |
|---|---|---|
| N1 | The engine's `Browser` domain is **extended far beyond stock CDP**: `getProfiles`/`loadProfile` (`BrowserProfileID` lifecycle), window verbs (`getWindows`, `createWindow`, …), full tab verbs (`getTabs`, `createTab`, `moveTab`, `pinTab`, `duplicateTab`, …), tab-group CRUD, `executeBrowserCommand` | SOL's Rust layer should adopt this **extended-CDP dialect** as the engine control plane (`sol-chromium`), not invent a parallel protocol. Port/derive our patch set from this AGPL source. |
| N2 | `surface.json` selection layer keeps codegen cheap and explicit | Adopt verbatim in `sol-chromium/build.rs` design. |
| N3 | Chromium release-minimum is **158.0.8127.18** (public config) | SOL's Chromium pin targets this family (modern, current CDP). |
| N4 | `claw-server` production patterns worth copying: worker stack sizing (8 MiB), version markers for supervision, dedicated port-conflict exit code | Carried into `sol-app` lifecycle design. |
| N5 | `browser-core` `PageInfo`/`TabGroup` shapes (see audit §7.3) | `sol-tabs` types are ported from these verified shapes. |
| N6 | Custom `Passwords` and `WebMCP` domains exist in the snapshot | Passwords stay engine-owned for SOL (import/export only); `WebMCP` reserved for the future AI slot. |

## Sandbox/verification tooling notes

- This workspace sandbox has **no Rust toolchain** and **crates.io is unreachable** (network
  allowlist: github.com, registry.npmjs.org, pypi.org). Compilation is therefore verified by
  **GitHub Actions CI** (`.github/workflows/rust.yml`: `cargo fmt`, `clippy -D warnings`,
  `cargo test`, matrix ubuntu-latest + windows-latest), which has full crates.io access.
- Dependency versions are taken from the audited BrowserOS workspace (`agent/Cargo.toml`) — a
  known-building set — and confirmed green by CI before merge.
