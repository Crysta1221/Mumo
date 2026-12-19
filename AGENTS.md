# Working on Mumo

## Review and commits

- Leave changes unstaged for review. Commit only after the user has reviewed the changes and explicitly authorized a commit.
- When authorized, use the `conv-commits` skill if available. Format the subject as `<gitmoji> <type>: <description>`.

## Rust workspace

- Mumo is a native Rust desktop app using GPUI and GPUI Kit. Windows 11 is the primary target; keep other targets compiling.
- The Tauri app under `backup/` is the reference for UI parity. Keep changes to the native app outside that directory.
- Write concise source comments and documentation in English.
- Find the owning crate in the [workspace map](README.md#ディレクトリ構成). Keep behavior and tests with the owning feature.
- Follow the [module and test layout](docs/development/testing.md). Use `feature.rs` for a leaf and `feature/mod.rs` when it has children, including tests. Avoid sibling `feature.rs` and `feature/`.
- Use `tests.rs` for one unit test file and `tests/mod.rs` for a suite split across files.
- Preserve identifiers used in settings, history, the keyring, and provider configuration. Use typed APIs and existing widgets before adding a new abstraction. Keep streaming work and text input responsive.

## Native UI

- Follow [docs/DESIGN.md](docs/DESIGN.md) for all design tokens, typography, iconography, layout geometry, component reuse, motion curves, and platform UI constraints. Never hardcode raw theme colors or bypass shared UI primitives when a component exists in `crates/mumo-ui/src/components/`.
- Keep feature-specific widgets local. Put widgets shared across features in `crates/mumo-ui/src/components/`.
- Put UI labels, accessibility names, placeholders, and messages in `crates/mumo-ui/locales/ja/` and read them by key with `ui_text!`. Keep persisted values, protocol strings, and user content independent of the UI language.
- Confirm GPUI and other library APIs against their installed sources or official documentation. The application uses native controls and the shared theme tokens. Do not add placeholder data to shipped views.

### Settings

- Put settings pages under `crates/mumo-ui/src/settings/pages/`. Keep settings navigation in `section.rs` and `panel.rs`.
- Route every user-facing settings-page error, including validation and save failures, through `SettingsView::error`, the shared native equivalent of the Sonner settings toaster. Keep error messages in the toast and focus the relevant field when it helps users recover.
- Disable active form inputs (`InputState::set_disabled`) and related action controls while asynchronous operations (such as connection tests or saves) are in flight, and re-enable them once the operation completes.

### Windows

- Keep overlays below the 36 px Windows caption. Preserve native hit testing, Snap Layouts, keyboard focus, and reduced-motion behavior. DWM system backdrops become solid when Windows transparency effects are off or the window is inactive. `SetWindowCompositionAttribute` blur renders black on recent Windows 11 builds. Do not re-investigate those platform findings.

## Verification

Run these checks from the repository root for native code changes on the supported target.

```sh
cargo fmt --all -- --check
cargo test --locked --workspace
cargo build --locked -p mumo-app
cargo clippy --locked --workspace --all-targets -- -D warnings
```

For UI changes, check the native app visually when a suitable environment is available. Report checks that failed or were skipped.
