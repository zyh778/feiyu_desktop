# Design System · 大肥鱼 (dafeiyu-desktop)

## 1. Visual World & Principles

- **Mode**: Operate (desktop companion settings console & instant AI quick-ask utility).
- **Theme identity**: **Harbor Porcelain** (light) and **Deep Abyss Slate** (dark), both subtly tinted from the mascot's ocean cerulean hue (~214°).
- **Layout foundations**:
  - **Apple Human Interface Guidelines — Layout**: Safe-area outer margins (`24px` Expanded, `16px` Medium, `14px` Compact), clear top-to-bottom / leading-to-trailing hierarchy, tight grouping within sheets, generous separation between sections, progressive disclosure (`<details class="disclosure">`) for persona prompt, memory rounds, and physics tuning.
  - **Material Design 3 — Canonical Layouts**:
    - **Large Expanded (`>= 1160px`)**: 3-pane workspace — Leading Navigation Rail (`196px`) with live scroll-spy active pill + Center Primary Workspace + Trailing Supporting Live Pet Stage Pane (`280px`).
    - **Expanded (`860px – 1159px`)**: 2-pane Supporting Pane — Left Live Stage Rail (`272px`) + Right Primary Workspace + sticky top segmented navigation bar.
    - **Medium (`600px – 859px`)**: Compact horizontal Companion Strip + persistent sub-header segmented navigation + full-width Primary Workspace.
    - **Compact (`< 600px`)**: Single-column grouped sheets + centered pet stage preview + scrollable sub-header navigation + 2-column Action Feed.
    - **AI Providers (`#sec-ai`)**: M3 List-Detail (stacked full-width provider grid + spacious editor below `1420px` so URLs and placeholders never truncate; side-by-side 2-pane at `>= 1420px`).
    - **Action Library (`#sec-actions`)**: M3 Feed (search + category/Favorites/Recent filter pills + responsive multi-column tile grid).

## 2. Color Tokens

| Token | Harbor Porcelain (Light) | Deep Abyss Slate (Dark) | Role |
| :--- | :--- | :--- | :--- |
| `--page` | `#eff4f9` | `#0d1420` | Canvas background |
| `--surface` | `#ffffff` | `#151f2f` / `#182334` | Elevated sheet / titlebar / composer |
| `--well` | `#f4f7fb` | `#1c283c` / `#1f2c41` | Inset group, pills, action tiles |
| `--ink` | `#122033` | `#edf3fc` | Primary text (≥14:1 contrast) |
| `--ink-secondary` | `#43566e` | `#b6c6db` | Secondary text & labels (≥7:1) |
| `--ink-muted` | `#546982` | `#91a6c2` | Placeholders & captions (≥4.8:1) |
| `--border` | `#d5e0ec` | `#26354d` | Hairline dividers & single elevation |
| `--border-strong` | `#b6c6d9` | `#384c6b` | Interactive input/button borders |
| `--accent` | `#1d5fd1` | `#5a9bff` | Primary interactive cerulean |
| `--accent-soft` | `#e4effd` | `rgba(90,155,255,0.17)` | Active selection & soft badges |
| `--accent-text` | `#14449c` | `#a8cbff` | Text on soft accent surfaces (≥7.5:1) |
| `--ok` / `--ok-bg` | `#12734d` / `#e0f4eb` | `#43d69d` / `rgba(67,214,157,0.14)` | Active/success states |
| `--warn` / `--warn-bg` | `#945808` / `#fdf1dc` | `#f5bb58` / `rgba(245,187,88,0.15)` | Unsaved/pending warnings |
| `--danger` / `--danger-bg` | `#b52b40` / `#fce8ec` | `#ff8295` / `rgba(255,130,149,0.16)` | Destructive actions & errors |

## 3. Typography & Rhythm

- **Font stack**: `"Segoe UI Variable Text", "Segoe UI", system-ui, -apple-system, "PingFang SC", "Noto Sans CJK SC", "Microsoft YaHei UI", sans-serif` (offline native stack).
- **Scale**: `h1` `21px/1.18` (700, `-0.025em`) → `h2` `16px/1.3` (650, `-0.015em`) → `h3` `13.5px/1.35` (600) → body/inputs `13.5px–14.5px` → micro-labels/hints **`12px` floor** (zero sub-12px body text).
- **Numerals**: `font-variant-numeric: tabular-nums` on version badges, latencies, weights, counts, and effective pet dimensions.
- **Spacing scale**: 4 / 8 / 12 / 16 / 20 / 24 px.

## 4. Elevation, Surfaces & Interaction

- **Single elevation declaration**: Settings sheets declare elevation once via `1px solid var(--border)` without wide blurred box shadows. Floating toasts and the Quick Assistant desktop shell use directional offset shadows.
- **Flat in-shell overlays**: Quick Assistant's Model Picker and Chat History panels render as full-plane in-shell sheets under the titlebar (zero nested bordered cards).
- **Scroll hygiene**: Quick Assistant's conversation stream applies a soft top/bottom CSS mask fade so scrolled tables/code blocks never slice harshly against chrome edges.
- **Motion**: Crisp 130–160 ms ease transitions for hover, switches, and focus states; honors `prefers-reduced-motion: reduce`.
- **Keyboard ergonomics**:
  - Settings: `Ctrl/Cmd+S` saves the active section (`AI 供应商` or `外观与行为`).
  - Quick Assistant: `Ctrl/Cmd+K` model picker, `Ctrl/Cmd+H` history, `Ctrl/Cmd+N` new chat, `Esc` dismisses overlays → stops streaming → closes window.
- **Safety confirmations**: Destructive controls (`清空历史`, `退出大肥鱼`) require two-step armed confirmation (3.5s auto-disarm).
