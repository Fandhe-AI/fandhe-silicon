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

## 完了の条件の確かめ（5/8）

基準は main のコミット `18926d1f`。TASK-2047 の 2/8〜4/8 が足したものを、このコミットで引いた結果を件数と名前で示す。device の要る試験はこの確かめでは流していない。

### squash

| 段 | PR | 短い SHA |
| -- | -- | -------- |
| 2/8 | #22708 | `af56f3d4` |
| 3/8 | #22709 | `5948e5b7` |
| 4/8 | #22710 | `18926d1f` |

### 試験の名前の件数

12 本を `git grep -cwE 'fn <名前>' 18926d1f -- crates` で 1 本ずつ引くと、どれも 1 件。

- `crates/contract/src/backend_metal.rs`（各 1）: every_combination_has_one_fixed_value_per_capture・atomic_orders_other_than_relaxed_have_no_row・no_combination_reaches_a_supported_level・the_capture_failure_gives_s0_only_on_rows_that_read_the_capture・the_rows_are_unique_and_sourced・the_existing_queries_do_not_change
- `crates/contract/src/metal_sync_combination_device_tests.rs`（各 1）: observe_line_has_the_fixed_form・decode_output_reads_seen_and_value・the_two_kernels_define_one_entry_and_use_the_named_functions・observe_two_workgroups_flag_and_value・observe_two_workgroups_with_barrier_and_fetch
- `crates/contract/tests/backend_metal_compute_extension_query.rs`（各 1）: sync_combinations_from_the_device_match_the_table

### `#[ignore]` の数

`git show 5948e5b7 | grep -cE '^\+\s*#\[ignore'` は 3。内訳は device_tests.rs に 2、統合の試験に 1。理由の字句は 3 件とも同じ 1 種。device の要る試験の増えた分と一致する。

### unsafe の差と依存の差

| squash | unsafe の差（行） | 依存の差 |
| ------ | ----------------- | -------- |
| `af56f3d4` | 0 | なし |
| `5948e5b7` | 0 | なし |
| `18926d1f` | 0 | なし |

- unsafe: `git diff -U0 <c>^ <c> -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe`
- 依存: `git diff --stat <c>^ <c> -- Cargo.toml Cargo.lock crates/contract/Cargo.toml deps-approved.toml` の出力が空
- `git diff --stat af56f3d4^ 18926d1f -- crates/contract/tests/backend_metal_unsafe_count.rs` の出力が空

### CI の run

- run 番号: `50823298037`（event は push、branch は main）
- headSha: `18926d1f875dca131d8b460701640a57838b872a`
- conclusion: `success`
- 確かめ: `gh run view 50823298037 --json conclusion,headSha,jobs`。`ci-complete`・`make verify + build-profiles (macos-latest)`・`hook script tests (macos-latest)`・`make deny`・`make check`・`make verify`・wasm32 の job・hook script tests (ubuntu) はどれも `success`。PR の題の job は `skipped`
