# device の記述子（TASK-1422）の所在と本リポの現状

device の記述子の型・申告の検査・呼び出しの記録の所在と、本リポの現状の事実を置く。
記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1422。ポインタのみ）。
本書の事実は、本リポのコードと下の「確かめ方」のコマンドの出力から書いている。

## 所在

| 項目 | 値 |
| ---- | -- |
| ファイル | `crates/core/src/device_descriptor.rs` |
| 公開のパス | `fandhe_silicon_core::device_descriptor` |
| 公開の条件 | feature の条件なし（`crates/core/src/lib.rs`） |

## 記述子の型と値の検査（1/5）

`DeviceDescriptor` は `DeviceRequest` とは別の型で、`#[non_exhaustive]`。外の crate は `DeviceDescriptor::default()` から欄を書き換えて作る。

| 欄 | 型 | 既定 |
| -- | -- | ---- |
| `required_features` | `Vec<Requirement>`（機能と要る段階の組。並びの順に照らす） | 空 |
| `required_limits` | `Vec<(ValueKey, RequiredLimitValue)>`（値は `Integer`・`Extent`。小数は持たない） | 空 |
| `experimental_features` | `ExperimentalFeatures`（`disabled`・`enabled` で作り、`is_enabled` で読む） | 承諾なし |
| `memory_hints` | `MemoryHints`（`Performance`・`MemoryUsage`・`Manual { min_block_bytes, max_block_bytes }`） | `Performance` |
| `trace` | `Trace`（`Off`・`Directory(PathBuf)`） | `Off` |

`check_values` は能力の問合せを見ず、次の順で最初の誤りを `InvalidArgument` で返す。

| 順 | 誤り |
| -- | ---- |
| 1 | 承諾なしで、`feature:EXPERIMENTAL_` で始まる鍵を申告している |
| 2 | 要る段階が `S0`・`Unsupported` |
| 3 | `Manual` の下限が 0、または下限が上限より大きい |

`check_experimental_use` は、操作の要求の列に実験機能があり承諾が無いとき、最初のその要求の鍵を載せた `InvalidArgument` を返す。
`is_experimental_feature` は鍵の接頭辞だけを見る。

この module を呼ぶ背後実装のコードは無い（`git grep -n device_descriptor -- crates/contract` が 0 件）。

## 対応するテスト

`crates/core/tests/device_descriptor_values.rs`（7 本）

| 名前 | 確かめること |
| ---- | ------------ |
| `the_default_declares_nothing_and_passes` | 既定の 5 つの欄と、検査を通ること |
| `declarations_keep_their_order_and_duplicates` | 申告の並びと重複を変えないこと |
| `every_level_is_accepted_or_rejected_by_one_rule` | 8 つの段階のうち `S1`〜`S6` だけが通る |
| `the_manual_range_needs_a_positive_minimum_not_above_the_maximum` | 境の値 25 組と、ほかの 2 値 |
| `experimental_keys_are_told_apart_by_their_prefix` | `FEATURE_QUERY_KEYS` の全部の鍵と、接頭辞の違う鍵 |
| `consent_decides_only_the_experimental_requirements` | 承諾の有無で変わるのは実験機能の要求だけ |
| `the_first_mistake_is_consent_then_level_then_range` | 照らす順 |

doctest は 10 本（うちコンパイルが通らないことを見るもの 5 本）。

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --test device_descriptor_values
cargo test -p fandhe-silicon-core --doc device_descriptor
```
