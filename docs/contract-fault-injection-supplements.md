# 故障の差し込みの部品（TASK-271）の今の値の補い

[contract-fault-injection.md](contract-fault-injection.md) の今の値の補いの節を、1 ファイルの大きさの上限のために主題で分けて移した。節の本文は原文のまま。本文の「上の」や「冒頭の表」、節の名前で指す節がこの頁に無いときは、contract-fault-injection.md か [contract-fault-injection-usage.md](contract-fault-injection-usage.md) の節を指す。今の値の補いを足すときは、この頁の末尾に置く。

## 今の値の補い（base 48025c6）

上の「試験（7/8）」の「デコレータの 6 つの筋書き」は記録時点の数で、書き換えていない。「使い分けの手順（8/8）」は、手順 2 の筋書きの一覧を 8 種類に、筋書きの表を `SimulatedBudget` を含む 6 行に書き換えた（`CapabilityOverride` の表の行は下の表の「筋書きの表の行」を見る）。いまの `FaultScript` は 8 種類（`PassThrough`・`CompletionUnknown`・`CapabilityInsufficient`・`CapabilityQueryFails`・`AllocationFails`・`SimulatedBudget`・`RuntimeError`・`CapabilityOverride`）で、増えたのは `CapabilityOverride { feature, query }` と `SimulatedBudget { budget_bytes }` の 2 つである。

| 項目 | 今の値 | 確かめ方 |
| ---- | ------ | -------- |
| 定義 | `crates/core/src/fault/decorator.rs:70`（enum `FaultScript` は `:40`） | `grep -n 'CapabilityOverride' crates/core/src/fault/decorator.rs` |
| `query` の働き | 対象の機能なら内側を呼ばず `query.level` を返す（`:308`） | 同上 |
| `query_ex` の働き | 対象の機能なら内側を呼ばず `query` の値をそのまま返す（`:323`） | 同上 |
| 筋書きの表の行 | `CapabilityOverride` は「対象の機能の `query`・`query_ex` が渡した値」。ほかの差し込みは内側へ渡す（上の「能力の問合せの値の差し替え」の節の表） | `cargo test -p fandhe-silicon-core --features fault-injection --test fault_decorator_capability_override` |
| 全ての差し込みとの組 | `crates/core/tests/fault_parts_matrix.rs` の `scripts()`（`:107`）に `CapabilityOverride` の行がある（`:127`）。期待は `:297` | `cargo test -p fandhe-silicon-core --features fault-injection --test fault_parts_matrix` |

`fault_decorator_capability_override` は 3 passed、`fault_parts_matrix` は 6 passed（0 failed; 0 ignored）。

## 今の値の補い（base 3e32680）

記録時点の表と既存の節は書き換えない。以下は base `3e32680` で観測した今の値（実行環境は GPU なしの Linux）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 冒頭の表の「依存の承認」の行 | 記録は `crates/contract` の macOS 向けの 4 件だけ → 記録は `crates/contract` の 5 件（macOS 向けの `objc2` 系 4 件と、wasm32 以外向けの `cudarc` 1 件）。`fandhe-silicon-core` を `used_by` に持つ記録は 0 件のまま | `grep -c '^\[\[approval\]\]' deps-approved.toml`（5 が返る）、`grep -c '^used_by = .*fandhe-silicon-core' deps-approved.toml`（0 が返る） |
| 「依存の承認の件数の現状」の節の `grep -c '^\[\[approval\]\]'` の行 | 4 が返る（4 件は `crates/contract` を `used_by` に持つ macOS 向けの `objc2` 系）→ 5 が返る（`objc2` 系 4 件に、wasm32 以外向けの `cudarc` の 1 件が加わった。5 件とも `used_by` は `fandhe-silicon-contract`） | `grep -c '^\[\[approval\]\]' deps-approved.toml`、`grep -c '^name = "objc2' deps-approved.toml`（4 が返る）、`grep -n -A3 '^name = "cudarc"' deps-approved.toml` |

## 今の値の補い（base 1c25605）

記録時点の表と既存の節は書き換えない。

- 「Metal の `fault_hooks`（TASK-2932）」の節の「ロストの後の操作の拒否はこの段では持たない」は、今のコードと違う。今の Metal の背後実装は、模擬のロストの後に、`allocate`・`upload`・`download_*`・`dispatch_ex`・`dispatch_checked`・コピー・クリア・`submit`・`submit_many`・`wait_blocking` を、ほかの照らしより前に、呼んだ時点の `generation()` を載せた `DeviceLost` で拒み、`poll`・`poll_ex` は `Lost` を返す。`free` はこの照らしを持たない。所在と試験は [metal-device-lost](metal-device-lost.md)
- 同じ節の `free` の項（ロスト前のハンドルで 1 回だけ表から外れる）と、`upload`・`download_*` がロスト前のハンドルを拒む項は、今も変わらない（拒む値は `DeviceLost`）
- 確かめ方: `grep -n 'self.check_not_lost()' crates/contract/src/backend_metal.rs`（15 行）、`grep -n 'fn check_not_lost' crates/contract/src/backend_metal.rs`（1 行）

## 今の値の補い（base 075fb6da）

記録時点の表と既存の節は書き換えない。以下は base `075fb6da` に対するこの変更の後の今の値。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「Metal の `fault_hooks`（TASK-2932）」の節の `FaultHooks` の項 | `simulate_device_lost` だけを上書きし、ほかの 4 操作は既定の本体のまま → `simulate_device_lost`・`arm_gate`・`open_gate` を上書きし、`simulate_runtime_error`・`simulate_validation_report` は既定の本体のまま（所在は [metal-fault-gate](metal-fault-gate.md)） | `grep -n 'fn arm_gate\|fn open_gate\|fn simulate_device_lost' crates/contract/src/backend_metal.rs` |
| 同じ節の device に触る試験の項（`device_tests::lost` と `fault_hooks_are_present_and_the_loss_moves_the_generation_once`） | `arm_gate`・`open_gate` が既定の本体を返すこと → `arm_gate`・`open_gate` が `Ok(())`、`simulate_runtime_error`・`simulate_validation_report` が既定の本体を返すこと | `grep -n 'HookFault::' crates/contract/tests/backend_metal_fault.rs`、`grep -n 'fn the_hooks_are_present_and_only_the_loss_is_overridden' -A12 crates/contract/src/backend_metal.rs` |

## 今の値の補い（base 3ae802a0）

記録時点の表と既存の節は書き換えない。

- 「Metal の `fault_hooks`」で始まる節の状態の部品（理由・コールバック・世代の取り直し）は、feature `fault-injection` の無いビルドにもあり、実際のロストの検出と共有する。`simulate_device_lost` の振る舞いは変わらない。通知先の登録（`DeviceLostNotify`）は `fault-injection` の下のまま。所在は [metal-device-loss-detection](metal-device-loss-detection.md)
- 「今の値の補い（base 1c25605）」の節の確かめ方の `grep -n 'self.check_not_lost()' crates/contract/src/backend_metal.rs` の行数は 20

## 今の値の補い（base 1dcd7241）

記録時点の表と既存の節は書き換えない。以下は base `1dcd7241` に非対応の理由の値 `ProvidedBySameGpu` を足した後の今の値（TASK-1227。[cuda-vulkan-external-memory-query](cuda-vulkan-external-memory-query.md)）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「能力の問合せの値の差し替え（TASK-921 の 1/6）」の `override_returns_the_given_query_for_the_target_key` | 11 通りの値 → 12 通りの値（`Unsupported` の理由に `ProvidedBySameGpu` を足した） | `cargo test -p fandhe-silicon-core --features fault-injection --test fault_decorator_capability_override` |

## 今の値の補い（base fc309f1e）

記録時点の表と既存の節は書き換えない。以下は base `fc309f1e` に対するこの変更の後の今の値（TASK-280。所在は [metal-runtime-error](metal-runtime-error.md)）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「Metal の `fault_hooks`（TASK-2932）」の節の `FaultHooks` の項 | `simulate_device_lost`・`arm_gate`・`open_gate` を上書きし、`simulate_runtime_error`・`simulate_validation_report` は既定の本体のまま → `simulate_device_lost`・`arm_gate`・`open_gate`・`simulate_runtime_error` を上書きし、`simulate_validation_report` は既定の本体のまま | `grep -n 'fn simulate_runtime_error' crates/contract/src/backend_metal.rs` |
| 同じ節の device に触る試験の項（`device_tests::lost` と `fault_hooks_are_present_and_the_loss_moves_the_generation_once`） | `arm_gate`・`open_gate` が `Ok(())`、`simulate_runtime_error`・`simulate_validation_report` が既定の本体を返すこと → `arm_gate`・`open_gate`・`simulate_runtime_error` が `Ok(())`、`simulate_validation_report` が既定の本体を返すこと | `grep -n 'HookFault::' crates/contract/tests/backend_metal_fault.rs`、`grep -n 'fn the_hooks_are_present_and_only_the_validation_report_keeps_the_default' -A12 crates/contract/src/backend_metal.rs` |

## 今の値の補い（base b410c450）

記録時点の表と既存の節は書き換えない。以下は base `b410c450` に対する、`BackendKind::Gl` を試験の並びに足した後の今の値。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「試験（7/8）」の `fault_parts_composition.rs` の背後実装の種類 | `BackendKind` の 4 種 → 5 種 | `cargo test -p fandhe-silicon-core --features fault-injection --test fault_parts_composition` |
