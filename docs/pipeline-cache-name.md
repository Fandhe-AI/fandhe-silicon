# device の識別の値とキャッシュの保存先の名前（TASK-1683）

## 所在

- module: `crates/core/src/device_fingerprint.rs`（feature の条件なし）
- 公開のパス: `fandhe_silicon_core::device_fingerprint::{DeviceFingerprint, pipeline_cache_name}`

## 型と関数の動き

- `DeviceFingerprint` は `u64` を 1 つ持つ値の型。欄は非公開で、`from_u64`（const）で作り、`as_u64`（const）で取り出す。`Copy`・`Eq`・`Hash` を持つ。
- `pipeline_cache_name(fingerprint)` は `String` を返す。失敗も panic もせず、状態を持たない。
    - 名前は固定の接頭辞 `fandhe_silicon_cache_`（21 バイト）に、値を 0 で埋めた 16 桁の小文字の 16 進を続けた 37 バイト。
    - 文字は英小文字・数字・`_` だけで、`/`・`\`・`.`・NUL・空白・大文字を含まない。
    - 同じ値には同じ名前を返し、違う値には違う名前を返す。
- `Device::fingerprint` は `Result<DeviceFingerprint, ContractError>`、`Device::registry_entry_id` は `Result<RegistryEntryId, ContractError>` を返す（`RegistryEntryId` は `crates/core/src/device.rs`。TASK-1417）。
    - 既定の本体は `Unsupported` を返す。
    - Metal の device の返しは [metal-device-identifiers](./metal-device-identifiers.md) を参照。
    - `ScopedDevice`・`ValidationLayer`・`SharedDevice`・`SharedMetalDevice` は中の device の答えを返す。`ScopedDevice` の記録の行に値は書かない。

## 契約のキャッシュキーの口との違い

| 項目 | `pipeline_cache_name` | `ComputeOps::pipeline_cache_key` |
| ---- | --------------------- | -------------------------------- |
| 入力 | `DeviceFingerprint` | `&PipelineInput<'_>` と `bool` |
| 戻り | `String` | `Option<CacheKey>` |
| 置き場 | 自由関数 | `ComputeOps` の method |

`CacheKey` と `pipeline_cache_key` は変えていない。同じ値の識別でソースだけが違う入力では、キーは違い名前は等しい。同じ入力で識別の値が違うと、キーは等しく名前は違う。

## 対応する試験

- `crates/core/tests/device_fingerprint.rs`: `name_has_the_fixed_form`・`same_value_gives_the_same_name`・`different_values_give_different_names`・`name_characters_and_length`・`fingerprint_keeps_its_value`・`name_is_not_the_artifact_cache_key`
- module の中の試験: `prefix_is_fixed_ascii`
- `Device` の識別の 2 操作:
    - `crates/core/tests/device_trait_shape.rs`: `identifiers_are_unsupported_by_default`
    - `crates/core/tests/scoped_device_forward.rs`: `values_are_returned_unchanged`
    - `crates/core/tests/validation_layer_forward.rs`: `identity_and_capability_values_are_unchanged`
    - `crates/contract/tests/shared_device_forward.rs`: `every_declared_method_reaches_the_shared_device`・`the_shared_metal_device_forwards_the_identifiers`
    - `crates/core/tests/device_trace_ops.rs`: `the_identifiers_are_written_without_their_values`
- doctest: 名前の例・値の往復の例・欄で作ると拒まれる `compile_fail` の例

## 確かめ方

```bash
cargo test -p fandhe-silicon-core --test device_fingerprint
cargo test -p fandhe-silicon-core --lib device_fingerprint
cargo test -p fandhe-silicon-core --doc device_fingerprint
```

## 完了の条件の確かめ（2/2）

TASK-1683 の 1/2（`4d6db847`）が足した型・関数・試験を、base `0c9091e4a749a3a4dc5d9fa93eef1c15596dadef` で 1 つずつ引いた出力を置く。

### 型・関数・試験の所在

宣言は `git grep -nE '^ *(pub )?(const )?(fn|struct) <名前>\b' <base> -- <ファイル>` で引いた。module の宣言は `git grep -n 'pub mod device_fingerprint' <base> -- crates/core/src/lib.rs` で引いた。出力は `パス:行:宣言` の形で、先頭の `<base>:` は落とした。試験の補助の型・関数は載せていない。

```text
crates/core/src/lib.rs:73:pub mod device_fingerprint;
crates/core/src/device_fingerprint.rs:26:pub struct DeviceFingerprint(u64);
crates/core/src/device_fingerprint.rs:31:    pub const fn from_u64(value: u64) -> Self {
crates/core/src/device_fingerprint.rs:37:    pub const fn as_u64(self) -> u64 {
crates/core/src/device_fingerprint.rs:54:pub fn pipeline_cache_name(fingerprint: DeviceFingerprint) -> String {
crates/core/src/device_fingerprint.rs:64:    fn prefix_is_fixed_ascii() {
```

```text
crates/core/tests/device_fingerprint.rs:32:fn name_has_the_fixed_form() {
crates/core/tests/device_fingerprint.rs:44:fn same_value_gives_the_same_name() {
crates/core/tests/device_fingerprint.rs:54:fn different_values_give_different_names() {
crates/core/tests/device_fingerprint.rs:61:fn name_characters_and_length() {
crates/core/tests/device_fingerprint.rs:78:fn fingerprint_keeps_its_value() {
crates/core/tests/device_fingerprint.rs:151:fn name_is_not_the_artifact_cache_key() {
```

| 名前 | 宣言の件数 |
| ---- | ---------- |
| `DeviceFingerprint` | 1 |
| `from_u64` | 1 |
| `as_u64` | 1 |
| `pipeline_cache_name` | 1 |
| `prefix_is_fixed_ascii` | 1 |
| 外からの試験 6 本の各名前 | 1 |

### 試験の件数

| コマンド | passed | failed | ignored |
| -------- | ------ | ------ | ------- |
| `cargo test -p fandhe-silicon-core --test device_fingerprint` | 6 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --lib device_fingerprint` | 1 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --doc device_fingerprint` | 3 | 0 | 0 |

`--doc` の 3 件は、まとめて走る 2 件と `compile_fail` の 1 件の合計。

### `#[ignore]` の数

行頭の属性の行だけを数える。コマンドは `git grep -c '^ *#\[ignore' <base> -- <ファイル>`。

| ファイル | 数 |
| -------- | -- |
| `crates/core/src/device_fingerprint.rs` | 0 |
| `crates/core/tests/device_fingerprint.rs` | 0 |

### 依存と unsafe の差

1/2 の squash そのものの差で測る。依存の差は `git show --format= <sha> -- Cargo.lock deps-approved.toml Cargo.toml | wc -l`、`crates/core/Cargo.toml` の差は `git show --format= <sha> -- crates/core/Cargo.toml | wc -l`、unsafe の差は `git show --format= -U0 <sha> -- crates` の変更行（`---`・`+++` を除く）のうち `unsafe` を含む行の数、`#[ignore]` の増減は `git show --format= -U0 <sha>` の変更行のうち行頭の `#[ignore` の属性の行の数。

| 段 | squash | 依存の差（行） | `crates/core/Cargo.toml` の差（行） | unsafe の差（行） | `#[ignore]` の増減（行） |
| -- | ------ | -------------- | ------------------------------------ | ----------------- | ------------------------ |
| 1/2 | `4d6db847` | 0 | 0 | 0 | 0 |

### CI の run

1/2 のマージ（`4d6db847f07c65e5232fede5da4554ee45b6328e`）の main の push の run は `50237228517`（head は `4d6db847f07c65e5232fede5da4554ee45b6328e`、結論は success）。
