# テストの配置

実行するコマンドは [PR 前の共通チェック](../../CONTRIBUTING.md#プルリクエストを送る前に)を参照してください。

単体テストは対象のモジュールの下にある `tests/` に配置します。例えばプロバイダーのプリセットを追加するときは、[tests/presets.rs](../../crates/mumo-ui/src/settings/pages/providers/tests/presets.rs) にテストを追加します。テストファイルを増やした場合は、同じディレクトリの [mod.rs](../../crates/mumo-ui/src/settings/pages/providers/tests/mod.rs) で宣言してください。例えば `presets.rs` なら `mod presets;` と書きます。

実装が `providers/mod.rs` の場合、テストは `providers/tests/mod.rs` です。実装が `providers/models.rs` なら `providers/models/tests/mod.rs` に配置します。どちらも実装側に次の宣言を残します。

```rust
#[cfg(test)]
mod tests;
```

公開 API を使って複数の機能をまとめて検証する結合テストは、各 crate の直下にある `tests/` に配置してください。
