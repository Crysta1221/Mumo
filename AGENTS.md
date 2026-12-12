# Project Instructions

- Write concise source comments and documentation in English.
- Mumo is a native Rust desktop app using GPUI and GPUI Kit. Windows 11 is the primary target; keep other targets compiling.
- Follow [docs/DESIGN.md](docs/DESIGN.md) for all design tokens, typography, iconography, layout geometry, component reuse, motion curves, and platform UI constraints. Never hardcode raw theme colors or bypass shared UI primitives when a component exists in `crates/mumo-ui/src/components/`.
- The Tauri app under `backup/` is the reference for UI parity. Keep changes to the native app outside that directory.
- Use the [source map in README.md](README.md#source-layout) to locate an implementation. Keep related behavior in the owning feature and move components shared by multiple features to `crates/mumo-ui/src/components/`.
- Put settings pages under `crates/mumo-ui/src/settings/pages/`. Keep settings navigation in `section.rs` and `panel.rs`.
- Route every user-facing settings-page error, including validation and save failures, through `SettingsView::error`, the shared native equivalent of the Sonner settings toaster. Keep error messages in the toast and focus the relevant field when it helps users recover.
- Disable active form inputs (`InputState::set_disabled`) and related action controls while asynchronous operations (such as connection tests or saves) are in flight, and re-enable them once the operation completes.
- Put UI labels, accessibility names, placeholders, and messages in `crates/mumo-ui/locales/ja/` and read them by key with `ui_text!`. Keep persisted values, protocol strings, and user content independent of the UI language.
- Preserve identifiers used in settings, history, the keyring, and provider configuration. Use typed APIs and existing widgets before adding a new abstraction. Keep streaming work and text input responsive.
- Confirm GPUI and other library APIs against their installed sources or official documentation. The application uses native controls and the shared theme tokens. Do not add placeholder data to shipped views.
- Keep overlays below the 36 px Windows caption. Preserve native hit testing, Snap Layouts, keyboard focus, and reduced-motion behavior. DWM system backdrops become solid when Windows transparency effects are off or the window is inactive. `SetWindowCompositionAttribute` blur renders black on recent Windows 11 builds. Do not re-investigate those platform findings.
- Run the native checks from the repository root: `cargo test --locked --workspace`, `cargo build --locked -p mumo-app`, and `cargo clippy --locked --workspace --all-targets -- -D warnings` for the supported target. Run native visual checks for UI changes when a suitable environment is available.
- Create a local commit after completing implementation. Use the `conv-commits` skill if available and the subject format `<gitmoji> <type>: <description>`.
