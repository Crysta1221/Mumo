# Rust modules and tests

Choose the owning crate from the [workspace map](../../README.md#ディレクトリ構成). Apply these conventions to new modules and when reorganizing existing features.

| Module contents | Implementation | Unit tests |
| --- | --- | --- |
| No children or tests | `feature.rs` | — |
| Child modules | `feature/mod.rs` | — |
| One test file | `feature/mod.rs` | `feature/tests.rs` |
| Multiple test files | `feature/mod.rs` | `feature/tests/mod.rs` and topic files |

## Adding a child module

When adding the first child to `i18n.rs`, move the implementation to `i18n/mod.rs`. Keep the parent declaration `mod i18n;` and its visibility unchanged. Reserve `main.rs` for binary entry points and `lib.rs` for library roots. Check relative paths in `include_str!`, `include_bytes!` and documentation links after a move.

## Unit tests

Declare the test module in the implementation.

```rust
#[cfg(test)]
mod tests;
```

Start with `tests.rs`. When cases cover distinct topics, move it to `tests/mod.rs`, keep shared fixtures there and declare each topic with a line such as `mod presets;`. See the [provider suite](../../crates/mumo-ui/src/settings/pages/providers/tests/mod.rs) and its [preset tests](../../crates/mumo-ui/src/settings/pages/providers/tests/presets.rs).

## Integration tests

Place tests that exercise the public API across features in the crate-level `tests/` directory, alongside `src/`. Run the [pre-PR checks](../../CONTRIBUTING.md#プルリクエストを送る前に) from the workspace root.
