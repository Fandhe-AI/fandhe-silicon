# Metal の背後実装の feature native-handles とネイティブの物を受け渡す 5 つの行の問合せの値

private spec 側の記録に従う（ポインタのみ）。TASK-198 の 2/7。

## 所在

| 内容 | 場所 |
| ---- | ---- |
| feature の宣言 | `crates/contract/Cargo.toml` の `native-handles` |
| 値の分岐 | `crates/contract/src/backend_metal.rs` の `metal_capability_of` |
| device に触れない試験 | 同ファイルの `native_port_tests`（どの OS でも流れる） |
| feature の一覧の試験 | `crates/contract/tests/feature_default_scope.rs`（`OFF_BY_DEFAULT`） |
| 組の登録 | `scripts/build-profiles.sh` の `NATIVE_SETS` |

鍵と値の型・共通の検査は [capability-native-ports](capability-native-ports.md)。

## feature

- `native-handles` は既定で無効で、ほかの feature を含意しない（依存も足さない）。`default` と本番の組の含意に入らないことを `feature_default_scope.rs` が確かめる。
- `backend-metal` が無いビルドでは働きが無い。

## 問合せの値

5 つの鍵は鍵の一覧・機能の表・形式の表・表示先の表・probe・台帳のどれにも無く、捕捉の値と probe の結果によらない。`query` と `query_ex` は同じ関数を通る。

| 鍵 | feature なし | `native-handles` のみ | `native-handles` と `graphics` |
| -- | ------------ | --------------------- | ------------------------------ |
| `API_INSTANCE_FROM_HAL` | `NATIVE_PORT_NO_API` | `NATIVE_PORT_NO_API` | `NATIVE_PORT_NO_API` |
| `API_INSTANCE_AS_HAL` | `NATIVE_PORT_NO_API` | `NATIVE_PORT_NO_API` | `NATIVE_PORT_NO_API` |
| `API_DEVICE_AS_HAL` | `NATIVE_PORT_NOT_BUILT` | `NATIVE_PORT_AVAILABLE` | `NATIVE_PORT_AVAILABLE` |
| `API_DEVICE_CREATE_BUFFER_FROM_HAL` | `NATIVE_PORT_NOT_BUILT` | `NATIVE_PORT_AVAILABLE` | `NATIVE_PORT_AVAILABLE` |
| `API_DEVICE_CREATE_TEXTURE_FROM_HAL` | `NATIVE_PORT_NOT_BUILT` | `NATIVE_PORT_NOT_BUILT` | `NATIVE_PORT_AVAILABLE` |

## 確かめ方

```text
cargo test -p fandhe-silicon-contract --features backend-metal,test-support --lib native_port_tests
cargo test -p fandhe-silicon-contract --features backend-metal,test-support,native-handles,graphics --lib native_port_tests
cargo test -p fandhe-silicon-contract --features backend-metal,test-support,native-handles --lib native_port_tests
cargo test -p fandhe-silicon-contract --test feature_default_scope
```

## 段の表

| 段 | 内容 |
| -- | ---- |
| 2/7 | feature と Metal の返し |
