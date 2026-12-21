# Metal の背後実装の同期の組の問合せ（TASK-2047）の所在と本リポの現状

`MetalDevice` の `query_sync_combination` が操作・スコープ・順序の 32 組に返す値と試験を置く。

## 所在

`crates/contract/src/backend_metal.rs` の `impl Capabilities for MetalDevice` の `query_sync_combination` が、捕捉した値を `metal_sync_combination_of` へ渡す。下位の API は呼ばない。表は `METAL_SYNC_COMBINATION_TABLE` の 2 行（`source` は `Metal Feature Set Tables`）。

## 32 組の値

| 組 | 捕捉の失敗 | Apple の family なし・1〜6 | family 7〜9 |
| -- | ---------- | -------------------------- | ----------- |
| `AtomicAccess`・`Device`・`Acquire` か `Release` | `S0`・理由なし・根拠なし | `Unsupported`・`NotSupported`・`RuntimeApi` | `UNLISTED_FEATURE_QUERY` |
| ほかの 30 組（行なし） | `UNLISTED_FEATURE_QUERY` | 同左 | 同左 |

`UNLISTED_FEATURE_QUERY` は `Unsupported`・`UnknownFeature`・根拠なし。family 7〜9 では 32 組のどれも `S1` 以上にならない。

## 試験

device に触らない試験（どの OS でも流れる）。先頭の 6 本は module `sync_combination_tests`、後の 3 本は module `metal_sync_combination_device_tests::pure_tests`。

| 試験 | 照らす値 |
| ---- | -------- |
| `every_combination_has_one_fixed_value_per_capture` | 32 組 × 捕捉 11 が上の表と等しい |
| `atomic_orders_other_than_relaxed_have_no_row` | atomic の relaxed 以外の 10 組が行なし |
| `no_combination_reaches_a_supported_level` | どの値も `S0` か `Unsupported` |
| `the_capture_failure_gives_s0_only_on_rows_that_read_the_capture` | 捕捉の失敗で `S0` は行の 2 組だけ |
| `the_rows_are_unique_and_sourced` | 表の組が重ならず `source` が空でない |
| `the_existing_queries_do_not_change` | compute の拡張の鍵の値が既存と同じ |
| `observe_line_has_the_fixed_form` | 観測の行の形 |
| `decode_output_reads_seen_and_value` | 出力の 2 語の解釈 |
| `the_two_kernels_define_one_entry_and_use_the_named_functions` | 2 本のカーネルの字句 |

device の要る試験（macOS・`#[ignore]`）。

| 試験 | 照らす値 |
| ---- | -------- |
| `sync_combinations_from_the_device_match_the_table` | 32 組が `Unsupported`、行なしの 30 組は上の値 |
| `observe_two_workgroups_flag_and_value` | fence のカーネルの観測の 1 行（assert しない） |
| `observe_two_workgroups_with_barrier_and_fetch` | `threadgroup_barrier` のカーネルの観測の 1 行 |

## 流し方

device の要る試験は、device の要る回でだけ次で流す。

```bash
cargo test -p fandhe-silicon-contract --lib --features backend-metal,native-blocking-wait,test-support metal_sync_combination -- --ignored
cargo test -p fandhe-silicon-contract --features backend-metal --test backend_metal_compute_extension_query -- --ignored
```
