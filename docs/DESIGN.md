# Mumo Design System

Authoritative design tokens, typography, component rules, motion curves, and platform constraints for Mumo's native Rust / GPUI interface.

## 1. Color & Theme Tokens

Never hardcode raw hex or RGB colors in UI views. Always consume semantic tokens from `mumo_core::theme::ThemePalette` (synced into `MumoTheme` and `gpui_kit::base::Theme` via `crate::theme_sync::sync_base_theme`).

### Semantic Tokens (`ThemePalette`)

| Group | Tokens | Usage |
| --- | --- | --- |
| Base surfaces | `background`, `foreground`, `content` | Window chrome (`background`), primary ink (`foreground`), elevated workspace canvas (`content`) |
| Cards & overlays | `card`, `card_foreground`, `popover`, `popover_foreground` | Elevated cards, dialogs, popovers, dropdown menus |
| Primary actions | `primary`, `primary_foreground`, `primary_hover`, `ring` | Primary CTA buttons, active indicators, focus rings |
| Secondary & muted | `secondary`, `secondary_foreground`, `secondary_hover`, `muted`, `muted_foreground` | Secondary buttons, grouped card fills (`muted` at `0.50` alpha), helper/secondary text |
| Accent & destructive | `accent`, `accent_foreground`, `destructive` | Active selection highlights, destructive actions and error states |
| Borders & inputs | `border`, `input`, `input_background` | Hairlines (`surface_border` = `border` at `0.72` alpha), input shells (`input` at `0.48` alpha on `input_background`) |
| Sidebar | `sidebar`, `sidebar_foreground`, `sidebar_primary`, `sidebar_primary_foreground`, `sidebar_accent`, `sidebar_accent_foreground`, `sidebar_border`, `sidebar_ring` | Navigation rail, session history list, sidebar controls |
| Data visualization | `chart[0..5]` | Charts and multi-series indicators |
| Status (`StatusColors`) | `status.good`, `status.info`, `status.important`, `status.warn`, `status.bad` | Each exposes `color` (foreground/accent) and `background_alpha` (soft badge fill) |
| Interaction alphas | `hover_alpha`, `hover_strong_alpha`, `CONTROL_ALPHA (0.5)` | Hover/active overlays computed via `motion::hover_bg`, `motion::hover_strong_bg`, and `motion::mix_color_oklch` |

### Color Schemes & Built-In Presets

- **Schemes (`ColorScheme`)**: `Light` and `Dark`, resolved from `settings.theme` (`"system" | "light" | "dark"`) and `window.appearance()`.
- **OKLCH Pipeline**: Non-default palettes and smooth theme crossfades (`mix_palette`) operate in OKLCH (`mumo_core::theme::Oklch`) to preserve perceptual lightness and contrast.
- **Built-In Presets (`PRESETS`, default `"space"`)**:
  - `space` (Space — default handcrafted dark/light palette)
  - `washi` (Parchment — hue `75`, chroma `0.045`, tint `0.018`)
  - `grove` (Forest — hue `152`, chroma `0.055`, tint `0.015`)
  - `ocean` (Ocean — hue `215`, chroma `0.055`, tint `0.016`)
  - `ember` (Amber — hue `38`, chroma `0.060`, tint `0.016`)
  - `iris` (Iris — hue `285`, chroma `0.055`, tint `0.016`)
- **Contrast Requirements**:
  - Text selection colors are computed automatically (`theme_sync::text_selection_color`) to maintain at least **4.5:1** text contrast and **1.6:1** surface contrast across `input_background`, `content`, `background`, `card`, and `popover`.
  - Pending or inactive indicators (such as inactive stepper dots) must use neutral muted tones (`rgba_alpha(palette.muted_foreground, 0.35)`) rather than theme-tinted `input` colors.

## 2. Typography & Fonts

- **Primary Font**: `Figtree`, loaded from static TTF weight instances in `assets/fonts/Figtree-*.ttf` (`MumoAssets` explicitly excludes `Figtree-Variable.ttf` so native font matching selects exact weights).
- **CJK / System Fallback Stack**: `["Yu Gothic UI", "Meiryo UI", "Noto Sans CJK JP"]`, configured on the workspace root.
- **Type scale**: Use `mumo_ui::typography::TextRole` for text size and line-height together. Apply the role to the text child of a button, where it overrides the button's default line height. Set weight and color where their meaning depends on the state.
  - `Body` (16/24): chat and translation prose, user messages, composer text, and readable document passages. `SupportingProse` (15/24) is used for correction feedback and notes. Translation notes and back-translation checks use `ResultBullet` (14/24).
  - `UiBody` and `InteractiveItem` (14/21), `Control` (14/20), `Secondary` (13/20): standard UI copy, list names, controls, and secondary details.
  - `Helper` (12/17), `Label` (12/18), `Caption` (11/17), `CompactBadge` (11/15): help, labels, captions, and pills.
  - `ControlCompact` and `Tooltip` (12/16); `CardTab` (13/20) for result-card tabs.
  - Headings use `Lead` (15/22), `SectionHeading` (16/22), `SmallHeading` (17/24), `Subheading` (18/25), `PageHeading` (20/28), `StepHeading` (21/28), or `HeroHeading` (26/34). `QuizPrompt` (17/30) is also used for featured examples and correction text.
  - Use `ui_font()` for application surfaces and their text measurements. Windows caption controls, graphic icons, rendered PDF pages, and in-place Snapshot glyphs use their own metrics.

## 3. Iconography & Visual Assets

- **UI Icons**: Phosphor Icons (`crate::assets::{PhosphorIcon, PhosphorWeight, icon, icon_weighted}`), typically `14px–18px` inline and `24px–36px` in empty/status states.
- **Provider Logos**: Embedded SVGs in `assets/logos/*.svg` via `color_logo_image` / `mono_logo_svg` and `parts::logo_tile`.
- **Flags & Mascot**: Country flags in `assets/flags/*.svg`; animated ghost mascot via `components::assistant_avatar` (`AvatarVariant::Ghost`, `AvatarMood::{Neutral, Happy}`).

## 4. Layout, Surfaces & Radii

- **Windows Caption Bar**: Reserve a `36px` top titlebar on Windows. All dialogs, overlays, onboarding views, and elevated content surfaces must render **below** the `36px` caption (`crate::titlebar::overlay_bounds(window)`).
- **Sidebar Breakpoint**:
  - Expanded width: `256px`
  - Collapsed rail width: `56px`
  - Responsive sheet breakpoint: `768px`
  - Content surface corner radius beside the desktop sidebar: `18px` (`rounded_tl(px(18.))`).
- **Grouped Cards (`settings::parts`)**:
  - Card radius: `SETTINGS_CARD_RADIUS = 18px` (`rounded(px(18.))`), `1px` `border`, fill `rgba_alpha(palette.muted, 0.50)`, `overflow_hidden()`.
  - Standard settings row (`group_row`): `min_h(px(64.))`, `px(16.)`, `py(12.)`, `gap(px(12.))`, optional `1px` top divider.
  - Section spacing: `10px` between heading and card (`settings_group`); `16px–20px` between sections.
- **Pill Controls**: Buttons, text input shells, switches, and status badges use full pill geometry (`rounded_full()`).

## 5. Core Components & Interaction Rules

Reuse shared primitives from `crates/mumo-ui/src/components/` rather than building ad-hoc styled divs.

- **Buttons (`mumo_button`, `mumo_icon_button`)**:
  - Variants: `Default` (primary), `Outline`, `Secondary`, `Ghost`, `Destructive`, `Link`.
  - Sizes: `Xs` (`24px`), `Sm` (`32px`), `Default` (`36px`), `Lg` (`40px`); square icon buttons `IconXs` (`24px`), `IconSm` (`32px`), `Icon` (`36px`), `IconLg` (`40px`).
  - Text buttons use `16px` horizontal padding per side. Keep square icon controls and width-constrained toolbar controls at their specified dimensions.
  - Disabled state: `0.38` opacity and default cursor.
- **Switches (`mumo_switch`)**: `36×20px` pill track, `16px` circular thumb, `200ms` `EASE_SETTLE` slide.
- **Inputs (`parts::input_shell` + `gpui_kit::base::input::InputState`)**:
  - Pill shell (`rounded_full`, `px(12.)`, `py(7.)`, `input` border at `0.48` alpha, `input_background` fill).
  - Inline actions (such as password visibility toggles) sit inside the pill shell.
  - Because `gpui_kit::base::input::Input` has no `.disabled(bool)` builder method, disabling form fields during async operations (such as connection tests or saves) must call `InputState::set_disabled(true, cx)` on every active input state and restore `false` on completion.
- **Dialogs (`mumo_dialog`)**: Sizes `Center`, `Command`, `Settings`, `FullscreenBelowTitlebar`. Scrim clicks do not dismiss unless explicitly wired; block dismissal while destructive or active download tasks are running.
- **Toasts (`mumo_toast`)**: Sonner-style floating notifications (`ToastTone::{Success, Error, Info}`). Route all settings validation, save, and connection-test feedback through the shared toast layer instead of inline error banners when a toast fits recovery.
- **Popovers & Pickers**: Use `list_popover` and `mumo_select` for searchable or structured lists.

## 6. Motion & Reduced Motion

All animations live in `crates/mumo-ui/src/motion/mod.rs` and must honor `cx.reduce_motion()`.

- **Standard Curves**:
  - `EASE_SETTLE` `(0.2, 0.9, 0.3, 1.0)` — default UI settles, switches, stepper dots, palette transitions, onboarding choreography.
  - `EASE_OUT` `(0.0, 0.0, 0.58, 1.0)` — exits and quick hover/press transitions.
  - `EASE_IN_OUT` `(0.42, 0.0, 0.58, 1.0)` — sheets and symmetric fades.
  - `EASE_SPRING` `(0.3, 1.25, 0.4, 1.0)` — playful spring retargets.
- **Standard Durations**:
  - Switch toggle: `200ms`
  - Sheet / popover presence: `150ms–200ms`
  - Sidebar width & step transitions: `260ms–300ms`
  - Palette OKLCH crossfade: `500ms`
- **Constraints**:
  - Never replay entrance animations on in-place state updates (such as switching theme presets on the same step).
  - Start startup-screen choreography only after the window is actually revealed (`maybe_signal_ready`), not during hidden initialization.

## 7. Platform & Localization Constraints

- **Windows 11 Primary Target**: Preserve native caption hit testing, Snap Layouts, keyboard focus management, and reduced-motion behavior.
- **Backdrops**: DWM system backdrops turn solid when Windows transparency effects are disabled or the window is inactive. Do not use `SetWindowCompositionAttribute` blur (it renders black on current Windows 11 builds).
- **Localization & Copy**: Keep all user-facing strings in `crates/mumo-ui/locales/ja/` and read them with `ui_text!`. Keep UI copy concise and free of placeholder fluff; keep persisted keys, IDs, and protocol values independent of the UI language.
