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

doctest は 11 本（うちコンパイルが通らないことを見るもの 5 本）。

## 申告を能力の問合せに当てる検査（2/5）

`DeviceDescriptor::check_requirements` は、`Capabilities` を満たす値を受け、機能の申告を並びの順に `query` で照らし、全部が満たされた後に上限の申告を並びの順に `query_value` で照らす。最初の 1 件で止め、後ろは問い合わせない。

| 場合 | 返す値 |
| ---- | ------ |
| 機能の段階が足りない（`S0`・`Unsupported` を含む） | `CapabilityInsufficient { feature, required, actual }` |
| 上限の値が足りない | `LimitInsufficient { limit, required, actual: Some(値) }` |
| 上限の値が得られない（段階が `S0`・`Unsupported`） | `LimitInsufficient { limit, required, actual: None }` |
| 申告の値の形が違う・adapter の値が小数・`xlimit:subgroup_min_size` の申告 | `InvalidArgument` |

- 整列の最小の 5 つの鍵（`limit:min_uniform_buffer_offset_alignment`・`limit:min_storage_buffer_offset_alignment`・`xlimit:min_texture_to_buffer_copy_alignment`・`xlimit:min_intersection_function_buffer_alignment`・`xlimit:min_intersection_function_stride_alignment`）は、申告の値が adapter の値以上なら満たす。ほかの鍵は、申告の値が adapter の値以下なら満たす
- `LimitValue::Unlimited` は、どの申告も満たす。幅と高さの組は、幅・高さの順に照らし、`required`・`actual` に満たさない成分の値を載せる。同じ鍵が 2 度あれば、どちらも照らす
- `ContractError::LimitInsufficient` の失敗の種類は `Capability`、エラーの範囲の種類は `Validation`

`crates/core/tests/device_descriptor_requirements.rs`（9 本）

| 名前 | 確かめること |
| ---- | ------------ |
| `an_empty_descriptor_passes_without_asking` | 申告が無ければ問い合わせない |
| `every_pair_of_levels_follows_the_order_from_s1_to_s6` | 段階の 48 組と、`query` の値が変わらないこと |
| `every_listed_limit_is_compared_in_its_own_direction` | `LIMIT_VALUE_KEYS` と `XLIMIT_VALUE_KEYS` の全部の鍵の向き |
| `an_extent_is_compared_by_width_then_height` | 組の成分ごとの照らし |
| `a_limit_without_a_value_is_insufficient` | 値の無い問合せ 2 通りと、一覧に無い鍵 |
| `every_level_with_a_value_is_compared` | `S1`〜`S6` |
| `shapes_must_match_unless_the_limit_is_unlimited` | 値の形の 8 組 |
| `features_come_before_limits_and_the_first_failure_stops` | 照らす順と、止まる位置 |
| `a_device_behind_dyn_can_be_checked` | `&dyn Capabilities` |

## 呼び出しの記録の書き出し（3/5）

`crates/core/src/device_trace.rs`（`#[doc(hidden)]`。背後実装のための口）。`__backend_begin_trace` が記録を始め、`TraceRecording::__backend_record` が操作 1 つを 1 行で書く。

| 項目 | 事実 |
| ---- | ---- |
| `Trace::Off` | `Ok(None)`。ファイルを作らない |
| ファイル | 指定のディレクトリの中の `fandhe-silicon-trace-<番号>.txt`。番号は 1 から順に試し、すでにある名前は上書きせず次へ進む（9,999 まで） |
| 始められないとき | `DeviceUnavailable`。ディレクトリが無い・ディレクトリでない・作れない・書けない・番号が尽きた、の場合。文字列は、呼び出しが失敗した場合はその名前とエラーの `Debug`、ディレクトリでない・番号が尽きた場合は固定の文。パスは入らない |
| 1 行目 | `fandhe-silicon-trace 1`（形式の名前と版） |
| 2 行目から | `<操作の名前> <結果> <名前>=<数>...`。結果は `ok` か `ContractError` の値の名前 |
| 載らないもの | バッファの中身・エラーの説明の文字列・パス・ホストの情報（引数の型が `&'static str` と `u64` だけ） |
| 途中で書けなくなったとき | 操作の結果は変えない。それより後は書かず、`write_error` が最初の失敗の種類を返す |

`crates/core/tests/device_trace_file.rs`（6 本）が実際のファイルで、`device_trace.rs` の `mod tests`（3 本）が行の形と書き込みの失敗を確かめる。

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --test device_descriptor_values
cargo test -p fandhe-silicon-core --test device_descriptor_requirements
cargo test -p fandhe-silicon-core --test device_trace_file
cargo test -p fandhe-silicon-core --lib device_trace
cargo test -p fandhe-silicon-core --doc device_descriptor
```
