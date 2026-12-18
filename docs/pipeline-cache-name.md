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
- doctest: 名前の例・値の往復の例・欄で作ると拒まれる `compile_fail` の例

## 確かめ方

```bash
cargo test -p fandhe-silicon-core --test device_fingerprint
cargo test -p fandhe-silicon-core --lib device_fingerprint
cargo test -p fandhe-silicon-core --doc device_fingerprint
```
