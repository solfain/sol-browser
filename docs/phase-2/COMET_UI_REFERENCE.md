# Phase 2 — Comet UI Reference & SOL Design Language

**SOL Browser · UI/UX study (reference only — no Comet code or assets are used)**
Supporting document for [`RUST_MIGRATION_ARCHITECTURE.md`](RUST_MIGRATION_ARCHITECTURE.md) (M3).

Study sources: the public Comet product page (perplexity.ai/comet), independent press reviews
(TestingDocs UI walkthrough, XDA, MakeUseOf, Cybernews, Second Talent), and a public security
analysis of Comet's layout ("SPA + Sidecar"). Screenshots were studied for *patterns only*.
Perplexity's names, icons, copy, and code are proprietary; everything below is SOL's original
implementation of similar interaction patterns.

---

## 1. Comet window anatomy (observed)

```
┌─ titlebar ──────────────────────────────────────────────── ┐
│ ( pill tab ) ( pill tab ) +                    [─][□][×]   │  ← rounded tab pills
├─ toolbar ───────────────────────────────────────────────── ┤
│ ← → ⟳ 🎤 [ omnibox: site info + URL          ★ 🔗 ]  ☰ 🎙 Assistant ⌄ 👤 │
├─ bookmarks bar (optional, favicons) ────────────────────── ┤
├─ rail ┬─ secondary sidebar ─┬─ content ──────┬─ sidecar ── ┤
│ logo  │  Home/threads list  │  page / NTP    │ Assistant   │
│  +    │  Library section    │                │ (collapsible│
│ icons │  (threads, spaces)  │                │  right dock)│
│ 👤    │                     │                │             │
└───────┴─────────────────────┴────────────────┴─────────────┘
```

**Observed elements (Windows light theme & macOS dark theme):**

1. **Tab strip** — pill/rounded-rectangle tabs on a titlebar row; active tab is a raised card with
   favicon + title + hover close; `+` button; optional tab-group coloring. Tabs scroll
   horizontally. Window controls at top-right (Windows) / traffic lights (macOS).
2. **Toolbar** — back, forward, reload, voice button; **wide rounded omnibox** with site favicon
   and domain; right cluster: bookmark star, copy-link button, extensions puzzle, menu (hamburger),
   voice/waveform, **"Assistant" affordance** with icon + chevron, avatar. Omnibox placeholder on
   new tabs: *"Ask anything or navigate…"* — a **dual-purpose input** (URL/search + AI query).
   Omnibox tint adapts to page theme (dark/light page → matching chrome).
3. **Left icon rail** (~72–120 px): product glyph at top, big **+** (new tab/ask), then labeled
   destinations — Home, Discover, Spaces, History, Finance, More — and at the bottom Account
   (avatar with plan badge) and an upgrade shortcut. Secondary sidebar expands next to the rail
   (Home: interest categories; Library: recent threads list with "View All").
4. **New tab page** — centered composer card ("Ask anything. Type @ for mentions and / for
   shortcuts.") with mode chips (search / research / ideas), attachment + globe + paperclip + mic
   icons and a colored send/voice button; **widget cards** below (analog clock, weather with
   gradient, stocks with sparkline, task cards, quick-link chips with favicons); floating bottom
   pills ("Try Assistant", "Edit widgets"); floating round buttons (translate, help).
5. **Assistant sidecar** — collapsible right dock with its own header (title + new/history/close),
   conversation stream, **@tab picker** listing open tabs with favicons, and its own composer.
   Per public analysis it also hosts workflow visualization; we reserve the slot only.
6. **Pages** — Chromium-like content area; Perplexity answer pages render as ordinary tabs with
   in-page composer, Answer/Sources/Tasks tabs, Share/Export/Rewrite footer actions.
7. **Themes** — warm-white light (`~#F7F6F3` chrome on white cards) and near-black dark
   (`~#0E0E0E` with `~#1A1A1A` cards, 1px soft borders); accent is a **teal/cyan** family used on
   send buttons, active chips, and small highlights. Generous radii (10–16 px), soft shadows,
   spacious padding, one clean grotesk typeface.
8. **Motion** — sidebar slide, smooth omnibox tint transitions, gentle card hover lifts, sidecar
   open/close; nothing flashy; ~150–250 ms eased transitions.
9. **Interaction patterns to mirror** — dual-purpose omnibox; `@tab` mentions (future AI);
   split view (two tabs side-by-side); link-copy one-tap; context-menu AI items (future);
   status/hover URL hint; bookmarks bar toggle; downloads tray (`Ctrl+J`).

---

## 2. SOL design language (original)

SOL ("sun") gets its own identity: **solar warmth over deep space** — premium, calm, precise.
Nothing is copied from Comet; the patterns above are re-skinned and re-proportioned.

### 2.1 Brand

- **Name:** SOL Browser. **Mark:** an original minimal sun — a circle with a soft corona ring
  (geometric, works at 16 px). Wordmark: "SOL" in the display face with wide tracking.
- **Voice:** concise, quietly confident ("Ready when you are.", "Search or enter address").

### 2.2 Color tokens (CSS variables; both themes)

| Token | Light | Dark | Use |
|---|---|---|---|
| `--sol-bg` | `#F4F1EC` (warm paper) | `#0F1115` (deep ink) | window chrome, rail |
| `--sol-surface` | `#FFFFFF` | `#171A21` | cards, tabs active, omnibox |
| `--sol-surface-2` | `#EDE8E1` | `#1E222B` | hover, chips |
| `--sol-border` | `#E0D9CF` | `#2A2F3A` | 1px hairlines |
| `--sol-text` | `#1C1A17` | `#ECE9E4` | primary text |
| `--sol-text-dim` | `#6E675E` | `#9BA1AC` | secondary text |
| `--sol-accent` | `#E8622C` (solar coral) | `#FF7A45` | primary actions, active states |
| `--sol-accent-2` | `#F2A03D` (amber) | `#FFB25C` | gradients, badges |
| `--sol-focus` | `#2563EB` | `#5B8CFF` | focus rings (a11y) |
| `--sol-danger` | `#C0392B` | `#FF6B5E` | destructive |

Gradient signature: `linear-gradient(135deg, --sol-accent-2, --sol-accent)` used sparingly
(send buttons, brand glyph glow, progress accents).

### 2.3 Typography, radius, elevation, motion

- **Type:** UI: *Inter* (variable) 13 px base / 15 px content; display: *Sora* or *General Sans*
  for NTP hero + wordmark. Tab labels 12.5 px medium.
- **Radius:** tabs 10 px, omnibox/cards 14 px, chips/buttons 999 px (pill), sidecar 16 px.
- **Elevation:** 1px border + `0 1px 2px rgba(0,0,0,.06)`; modal `0 12px 32px rgba(0,0,0,.18)`.
- **Motion:** 160 ms `cubic-bezier(.2,.8,.2,1)` for state, 240 ms for panels (sidecar/rail);
  `prefers-reduced-motion` disables transforms.

### 2.4 Component mapping (Comet pattern → SOL implementation)

| Comet pattern | SOL component (ui/packages/sol-ui) | Notes |
|---|---|---|
| Pill tab strip | `TabStrip` | pill cards, favicon+title, hover close, group color dots; scroll + overflow menu |
| Wide rounded omnibox | `Omnibox` | dual-purpose: URL/search; placeholder "Search or enter address" (AI phrasing reserved); page-adaptive tint (M4) |
| Toolbar cluster | `Toolbar` | back/fwd/reload, star, copy-link, downloads, menu, **Assistant slot (disabled v1)**, profile avatar |
| Icon rail + sidebar | `Rail` + `SidePanel` | Home, History, Bookmarks, Downloads, Spaces (placeholder), Settings; collapsible |
| NTP composer | `AskBox` (v1 = search/address) | mode chips stub (Search active; others disabled), mic/attach icons present but inert until AI |
| Widget cards | `WidgetGrid` | Clock, Weather (stub data), Quick links (top sites from `history.*`) — user-togglable |
| Sidecar dock | `SideDock` | collapsed placeholder in v1; hosts future AI |
| Floating pills/buttons | `FloatingActions` | "Customize", translate/help |
| Answer/source cards | — | future AI surface only |

### 2.5 Themes & chrome behavior

- Light/dark follow system with manual override in `settings.appearance`.
- Omnibox + chrome adapt to page luminance (Comet's "omnibox adapts to the page"): engine bridge
  reports page theme color (`Page` theme-color events) → CSS variable shift (M4).
- Windows: dark titlebar sync via `sol-win` (DWM immersive dark mode).

---

## 3. Interaction spec (v1 scope)

| Behavior | v1 | Implementation |
|---|---|---|
| New tab (Ctrl+T) → focus AskBox | ✅ | `tabs.create` + `sol://newtab` |
| Omnibox: URL → navigate; text → default search engine | ✅ | `nav.goto` / `nav.search` |
| Tab pills: drag reorder, close, reopen closed (Ctrl+Shift+T) | ✅ | `sol-tabs`/`sol-state` |
| Tab groups (color + name) | ✅ (M4) | `tabs.group.*` |
| Split view (two tabs side-by-side) | ✅ (M4) | `windows.split` |
| Rail destinations + secondary sidebar recents | ✅ | `history.recent`, `bookmarks.tree` |
| Downloads shelf/tray (Ctrl+J) | ✅ (M4) | `downloads.*` |
| Bookmarks bar toggle + star | ✅ (M4) | `bookmarks.*` |
| Find in page, zoom, print, extensions | ✅ (M4) | engine + bridge |
| @tab mentions, Assistant dock, workflow viz, agent mode | ❌ reserved | `ai.*` dormant |
| Voice input | ❌ reserved | button slot only |

---

## 4. What we explicitly do NOT take from Comet

- No Perplexity logos, glyphs, illustrations, copy strings, sounds, or CSS/code.
- No "Perplexity", "Comet", "Spaces", "Discover", "Sidecar" naming — SOL uses its own names
  (Spaces → "Workspaces" placeholder; Discover → "Explore"; Sidecar → "Dock").
- No replication of their proprietary widget content (e.g. branded finance cards) — ours are
  generic and locally sourced.

The result must read as a **premium commercial browser in its own right**: Comet's *caliber and
rhythm*, SOL's *identity*.
