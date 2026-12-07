# Theme modes

The native Direct2D UI now uses a renderer-owned `Theme` instance. No web UI, new dependencies, playback changes or platform API changes are involved.

## Appearance selection and Windows integration

Settings → 外观与显示 → 主题 provides 跟随系统 / 浅色 / 深色 using the existing native segmented control. `theme_mode` is saved as `system`, `light`, or `dark` through the existing atomic/debounced `settings_v2.json` persistence. Startup restores it; older configuration without this field defaults to System.

At startup, `RegGetValueW` reads `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize\AppsUseLightTheme` as a DWORD. Zero selects dark, nonzero selects light, and missing/invalid/unreadable values fall back to dark. The value is cached rather than read every frame. `WM_SETTINGCHANGE` with the exact UTF-16 name `ImmersiveColorSet` refreshes that cache and requests redraw. Explicit Light/Dark selections remain authoritative. No registry values are written.

The effective palette is applied before showing the window and at the start of rendering. Existing `DwmSetWindowAttribute(DWMWA_USE_IMMERSIVE_DARK_MODE)` synchronization sets dark chrome for a dark palette and light chrome for a light palette.

## Tokens

| Tokens | Role / light values |
| --- | --- |
| `bg_base`, `bg_settings` | Main and settings canvas: #F4F5F7 |
| `bg_card`, `bg_settings_card` | White cards; settings retain their separate dark values |
| `bg_tertiary` | Nested surface: #EEF0F3 |
| `bg_sidebar`, `sidebar_opaque` | Light sidebar glass / opaque fallback |
| `bg_card_hover`, `sidebar_pill`, `sidebar_selected` | Black 6–7% overlays |
| `row_active` | Muted accent 8% |
| `text_primary` | #1A1A1F |
| `text_secondary`, `text_muted` | Black 60%; contrast measured after composition |
| `divider`, `card_border` | Black 7.5% / 7% |
| `accent`, `accent_hover` | #AF334A / #992B40 |
| `shadow` | Subtle black shadow; layered settings-card shadows retain light hierarchy |
| `glass_regular_fill`, `glass_opaque_fallback` | White glass / light opaque surface |
| `glass_rim_light`, `glass_rim_subtle` | Black 8% / 6% optical edges |
| `glass_btn_fill`, `glass_btn_hover` | Light control fill / black 7% hover |
| `hero_play_bg`, `hero_play_fg` | #1A1A1F button with white content |
| `signal_green`, `signal_cyan`, `signal_amber`, `signal_purple` | Darkened semantic signal colors |
| `is_light` | Selects theme-specific material/ink behavior |

Legacy uppercase constants remain the exact dark palette and the layout constants retain their existing values. UI neutral foreground/surface/overlay helpers preserve dark inputs and resolve light appearance according to drawing role. Dynamic alpha expressions and content palettes are not globally inverted.

## Renderer application

`AppUi::step_and_render_ex` applies the theme before planning dirty rectangles or drawing. Equal themes are a no-op. `BrushSet` caches 19 common semantic solid brushes; `apply_theme` updates their colors with `SetColor` without recreating their COM objects. Dynamic colors retain the shared scratch brush. Optical gradient stop collections are rebuilt; dependent gradient, glass and lyric GPU caches are invalidated before repaint. DWM window appearance follows the preview.

Album colors are constrained to HSL saturation ≤35% and lightness 55–75%, then mixed at 15% into the canvas for UI backdrop tints. The animated lyric mesh keeps its existing image movement, phase and blur cadence, with a low-saturation color matrix and a 15% composite over the light canvas. Cover artwork itself is unchanged.

## Fixed content and masks

- Cover titles retain RGB(245,245,247); subtitles retain their original white/alpha. Their dark gradient scrims remain fixed and theme-independent.
- Artwork thumbnail playback overlays keep white glyphs over their fixed dark scrim.
- QR contrast colors and platform brand identity colors remain independent of UI themes.
- Technical coverage masks, transparent clears, thermal/frequency palettes and artistic visualizer canvases retain their meaning. Inspector UI panels and text use the current theme.
- Lyrics adapt visible ink, cached visible glyphs and queue chrome; timing, word timestamps, parsing and synchronization are unchanged. Animation/reveal fades remain transient effects rather than a fixed-text contrast promise.

## Contrast evidence

Ratios below include alpha composition, measured with the implementation's color utilities. They describe steady semantic labels, not partially faded transition frames or artwork text.

| Background | Primary | Secondary | Accent |
| --- | ---: | ---: | ---: |
| #F4F5F7 canvas | 15.89 | 5.59 | 5.67 |
| White card | 17.33 | 5.74 | 6.19 |
| Canvas + hover | 13.92 | 5.36 | 4.97 |
| Sidebar | 16.32 | 5.64 | 5.83 |
| Constrained red album tint | 13.36 | 5.29 | 4.77 |

Tests also sample 125 album colors and check text on selected/hover surfaces. Native renderer tests check brush identity, real rendered pixels, gradient stops and theme roundtrips.

## Local visual evidence

Reproducible capture harnesses, logs, baseline images and comparison reports are under ignored `target/theme-audit/`; these are developer QA artifacts, not application/user data or installation resources. Empty-account route captures and populated synthetic fixtures are separate so no login, streaming or backend acceptance is inferred from visual tests.

The dark comparison uses a cached pre-theme v0.1.1 build, not a cryptographically verified build of the exact HEAD commit. It contains 17 captures: 13 are pixel-identical, while four settings scroll captures change within the settings content column around the added preview row and following layout. An earlier intermediate baseline was contaminated by concurrent edits and is excluded from this evidence. Populated fixtures exercise actual Direct2D drawing with local deterministic artwork and test song/lyric metadata, without loading user accounts.

Seven sampled steady secondary labels in the final populated screenshots measure between 5.26:1 and 8.78:1 against adjacent rendered backgrounds. The sampler uses solid glyph interiors and excludes antialiasing edges; it is a focused check rather than a proof over every pixel or animation frame. The native click fixture verifies Light → Dark switching, and all capture runs report zero Direct2D EndDraw errors.

Final checks: `cargo build` completes without warnings; `cargo test --lib -- --test-threads=1` reports 423 passed, 0 failed and 9 ignored; `cargo clippy --all-targets` succeeds with no new warning diagnostics relative to the original baseline; `git diff --check` passes. Playback/login/backend behavior was not re-certified by these visual fixtures.

System integration checks cover registry result interpretation, exact/null/other notification names, serde mode values, isolated real-file persistence for all three choices, old-config defaults, and explicit-mode protection across both system preferences. The updated native click fixture verifies Light → Dark → System selection; current screenshots are in `target/theme-audit/system-light/` and `system-dark/`. The native renderer test also reads back the DWM dark attribute after Light/Dark switching on supported systems. No global Windows theme or real account configuration was altered for these checks.

Current Rust Clippy flags the original visualizer seed `1.618_034` as an approximate new standard-library constant. A narrowly scoped allow preserves the exact existing animation seed. An archived HEAD baseline and the current all-target Clippy diagnostic comparison found no new warning diagnostics; existing project warnings are not globally suppressed.
