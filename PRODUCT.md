# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

## Users

Desktop users on Windows 10/11 and Linux (Debian/Ubuntu) who want an always-available, lightweight animated desktop companion ("大肥鱼", chibi blue-haired whale maid from `PC2005-cloud/dsh-pet`) paired with an instant, offline-capable AI quick-ask utility.

*(Inferred from repository docs and brief in unattended `/goal` mode: primary audience is Chinese-speaking power users / developers running desktop environments who configure OpenAI-compatible or local Ollama AI endpoints.)*

## Product Purpose

Deliver a standalone desktop pet and instant AI assistant that runs smoothly without requiring DSH, external CDNs, or a browser tab:
- Keep all 106 original transparent VP9+Alpha animations alive with tactile physics, resting mode, and spontaneous whispers.
- Provide a clean, fast Settings console (`desktop/settings.html`) for managing multiple AI providers, appearance/behavior/physics, global hotkeys, chat history limits, and browsing/playing all 106 actions.
- Provide a zero-flicker Quick Assistant popup (`desktop/assistant.html`) invoked globally via hotkey on the cursor's monitor, supporting 5 modes (ask, translate, summary, explain, pet chat with memory), SSE streaming, offline Markdown/KaTeX/highlight.js rendering, model/provider switching, and persistent chat history.

## Positioning

A standalone cross-platform hybrid desktop pet (Rust native layered/ARGB transparent window + WebView2/WebKitGTK for on-demand settings/assistant pages, sharing data format with the Node/Electron 1.3.2 build) that preserves byte-identical upstream animations while offering zero-cloud-dependency rich AI tooling.

## Operating Context

- Settings window: opened on demand (`1060x860` default, resizable down to compact ~640–760px widths and expanded wide desktop windows), used occasionally to configure providers, tune animation frequency & pet scale, test connections, manage hotkeys, and browse/trigger animations.
- Quick Assistant floating window: summoned dozens of times daily via global hotkey (`600x280`–`640x400`, resizable `440x240` up to half screen height), used in short focused bursts over active coding/reading/browsing windows, in both light and dark OS ambient environments.
- Tray & right-click menu: used for quick sleep/wake, whisper, action playback, and window recall.
- Both HTML surfaces are served locally from `127.0.0.1:<port>` inside both the Rust hybrid WebView (`include_str!`) and Electron (`readFile`).

## Capabilities and Constraints

- Confirmed functionality:
  - 106 original `.webm` transparent animations grouped into categories (`待机`, `转向`, `拖拽`, `点击回应`, `移动`, `小动作`, `玩耍`, `吃什么`, `时节`, `文字`, `余额档位`, `碎碎念`, `工作状态`).
  - Multi-provider OpenAI-compatible AI management (CRUD, active selection, preset quick-fill, `/models` discovery, manual model ID, connection test, `0600` local key storage with zero plaintext echo, cross-origin key isolation).
  - Global hotkey recording & atomic conflict rollback, login autostart, sleep/wake mode, auto-whisper interval (30–86400s), pet size cap (`240–900px`) & screen width ratio (`sizePercent >= 1%`), throw scope (`single`/`cross`), fixed mode, drag spring toggle, animation weight distribution (`idle + turn + move <= 100%`).
  - Quick Assistant 5 modes (`ask`/`translate`/`summary`/`explain`/`pet`), SSE streaming + stop generation, 6-turn context carry-over, offline Markdown/KaTeX/code highlighting + copy buttons, pin/unpin, 8-edge resize, provider/model popover, persistent chat history (`0–100` sessions).
- Technical constraints:
  - Zero external CDN requests (strict CSP in `assistant.html`; fully offline assets).
  - Must preserve DOM/API compatibility contracts tested by `desktop/desktop.test.mjs`, `desktop/api-integration-runner.mjs`, and `desktop/settings-features-ui.cjs` (`#throw-scope`, `#autostart`, `#assistant-history-limit`, `#clear-assistant-history`, `#drag-spring`, `#history-btn`, `#history-panel`, no `#event-rotation`, no `#save-app`).
  - Single self-contained HTML files (`desktop/settings.html`, `desktop/assistant.html`) embedded directly into Rust via `include_str!` and served directly by Node.
  - Shared data directory and JSON/JSONC schema compatibility between Rust 2.0 and Electron 1.3.2.
- Explicit user request constraints:
  - Layout architecture should draw from Apple Human Interface Guidelines Layout (margins, safe areas, visual hierarchy, alignment & grouping, progressive disclosure) and Material Design 3 Canonical Layouts (adaptive window size classes, List-Detail, Supporting Pane, Feed).

## Brand Commitments

- Name: **大肥鱼** (`dafeiyu-desktop`), mascot asset `assets/logo.png` (blue-haired chibi whale maid) and `assets/tray-icon.png`.
- Bundled display font asset for pet bubble: `assets/fonts/上首软糖体.ttf`.
- Voice: friendly, clear, concise Simplified Chinese UI copy ("大肥鱼", "陪伴", "碎碎念", "快捷问答").
- Preserve upstream attribution (`PC2005-cloud/dsh-pet`) and non-commercial notice for original animation assets.

## Evidence on Hand

- 106 original `.webm` animations in `assets/webm/` with metadata/categories in `assets/config.jsonc`.
- 27 expression meme PNGs in `assets/memes/` and icon/cursor assets in `assets/pic/`.
- Real local backend routes serving `/desktop/*` and `/dsh-pet-7340/*`.
- No fabricated metrics, testimonials, or commercial claims permitted.

## Product Principles

1. **Instant clarity over decoration**: every control names its action in plain Chinese, groups related settings cleanly, and communicates real state (saved, dirty, sleeping, registered, error with recovery).
2. **Adaptive canonical layout**: Settings and Quick Assistant gracefully adapt across Compact, Medium, and Expanded sizes without horizontal overflow or awkward crowding.
3. **Calm precision beside real desktop work**: Quick Assistant feels native, light on visual noise, fast to scan, and comfortable in both bright daytime and dark evening desktop environments.
4. **Companion warmth without clutter**: keep the animated blue whale maid present as the heart of the experience (live stage, expressive state, playful action browsing) while never obscuring productivity controls.
5. **Cross-runtime parity and offline safety**: Rust hybrid and Electron builds share identical UI, data formats, security boundaries, and offline resilience.

## Accessibility & Inclusion

- Preserve semantic HTML controls, keyboard navigation (`Tab`, `Enter`, `Space`, `Escape`), visible focus rings, `aria-pressed`/`aria-expanded`/`aria-live`/`role="status"` states, `prefers-reduced-motion` support, and WCAG AA contrast (≥4.5:1 body/placeholder, ≥3:1 large text) across light and dark themes.
