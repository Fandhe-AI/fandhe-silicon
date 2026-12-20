# device を包む検証の層（TASK-1563）

`Device` を包む型 `ValidationLayer` と、それを有効にする feature `api-validation` の所在と、本リポの現状の事実を置く頁。
private spec 側の記録に従う（ポインタのみ）。

## 所在

- 型: `crates/core/src/validation_layer.rs`。公開のパスは `fandhe_silicon_core::validation_layer::ValidationLayer`（feature `api-validation` の裏）
- 受け口の module `validation` とは別。呼び手が明示に包んだときだけ働く
- 契約の crate の同名の feature は core の同名の feature へ転送する。`default` にも本番の組にも入れない

## 型と関数（骨組みの段）

- 持つ欄は中の `Box<dyn Device>` が 1 つだけ。型引数は無く、`Debug` と `Drop` は実装しない。外から構造体式では作れない（`compile_fail,E0451` の doctest）
- `new(Box<dyn Device>)`・`into_inner(self) -> Box<dyn Device>`・`inner(&self) -> &dyn Device`
- `Capabilities` と `Device` の全 method を、既定の本体を持つ method も含めて中の同じ method へ渡す。`memory()`・`queue()`・`query_sets()`・`external_interop()`・`graphics()` も中の値をそのまま返す
- `destroy` は中の `destroy` を 1 回呼ぶ
- この段は用途の検査をしない。層は安全の検査の代わりにならず、中の device の常時の検査がそのまま働く

## feature の扱い

| 場所 | 内容 |
| ---- | ---- |
| `crates/core/Cargo.toml` | `api-validation = []` |
| `crates/contract/Cargo.toml` | `api-validation = ["fandhe-silicon-core/api-validation"]` |
| `crates/contract/tests/feature_default_scope.rs` | テスト・診断専用の 5 つ目として、`default` と本番の組の含意に入らないことを検査する |
| `scripts/upper-layer-check.sh` | 測定のビルドで有効になってはいけない feature の一覧に入れる |
| `scripts/build-profiles.sh` | native の組と wasm32 の組に 1 行ずつ足す |

## 試験

- `validation_layer_forward`（`crates/core/tests/validation_layer_forward.rs`）: trait のソースから method の名前を読み、層の `impl` に宣言の数だけあり中の同じ method を呼ぶこと、口の有無・識別の値・能力の値が包む前と同じこと、`destroy` が中へ 1 回届くこと、`inner()`・`into_inner()` の返す device から元の型が引けること

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --features api-validation
cargo test -p fandhe-silicon-core --features api-validation --doc validation_layer
cargo check -p fandhe-silicon-core --target wasm32-unknown-unknown --features api-validation
cargo test -p fandhe-silicon-contract --test feature_default_scope
make upper-layer-check
make build-profiles
```
