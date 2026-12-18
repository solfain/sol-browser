# SOL Browser

**A premium desktop browser with a genuine Rust application layer, built on Chromium.**

SOL is an original desktop browser for Windows (later macOS/Linux):

- **Chromium engine, kept native** — Blink, V8, networking, sandboxing and the extension
  platform remain the battle-tested C++ engine, on an ungoogled-chromium base with a small,
  surgical patch store.
- **Rust application layer** — browser lifecycle, tab management, navigation coordination,
  profiles, bookmarks, history, downloads, settings, session state and Windows shell
  integration are implemented in Rust (not a wrapper around a JS app layer).
- **Comet-inspired interface** — a calm, premium UI (pill tabs, wide omnibox, icon rail,
  widget new-tab page, light/dark themes) implemented from scratch as SOL's own design
  language. No Comet code or assets.
- **AI-ready, AI-free for now** — the protocol, UI and crate seams reserve an assistant
  slot; no AI features ship until a later phase.

## Status

Completed:

- **Phase 1 — BrowserOS repository audit** → [`docs/phase-1/BROWSEROS_AUDIT.md`](docs/phase-1/BROWSEROS_AUDIT.md)
  (source-verified: [`AUDIT_VERIFICATION.md`](docs/phase-1/AUDIT_VERIFICATION.md))
- **Phase 2 — Rust migration architecture** → [`docs/phase-2/RUST_MIGRATION_ARCHITECTURE.md`](docs/phase-2/RUST_MIGRATION_ARCHITECTURE.md)
- **Comet UI reference & SOL design language** → [`docs/phase-2/COMET_UI_REFERENCE.md`](docs/phase-2/COMET_UI_REFERENCE.md)
- **Stage 2 — Rust workspace design** → [`docs/architecture/RUST_WORKSPACE_DESIGN.md`](docs/architecture/RUST_WORKSPACE_DESIGN.md)
  and **Chromium integration plan** → [`docs/architecture/CHROMIUM_INTEGRATION.md`](docs/architecture/CHROMIUM_INTEGRATION.md)
- **M1 — Rust application foundation**: `crates/` workspace (14 crates: domain models +
  engine channel + IPC server + `sol` entry point), CI-verified on Linux + Windows.

Next: M2 (Chromium integration — engine build, CDP codegen, live tests), per the roadmap in
the architecture documents.

## Repository layout (target)

| Path | Contents |
|---|---|
| `crates/` | Rust workspace: `sol-app`, `sol-ipc`, `sol-tabs`, `sol-engine-bridge`, … |
| `ui/` | SOL interface: design system, shell chrome, NTP/settings/history/downloads/bookmarks |
| `contracts/` | Contract-first protocol schemas (Rust + TS codegen) |
| `browser/` | Product branding (`products/sol/`), version pin |
| `chromium-patches/` | Patch store for the Chromium fork (`bpatch` base+store model) |
| `tools/` | Build CLI (`sol_build`), patch tool (`bpatch`) |
| `updates/` | Auto-update feeds |
| `docs/` | Architecture and planning documents |
| `tests/` | Live CDP integration and UI tests |

## Licensing

SOL Browser is licensed **AGPL-3.0-or-later** (derivative of BrowserOS). See
[`LICENSE`](LICENSE) and [`NOTICE`](NOTICE). Chromium components retain their
own licenses (enumerated in `chrome://credits` of the built product).
