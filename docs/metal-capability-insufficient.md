# Metal の背後実装の能力不足の模擬と能力の要求の照らし（TASK-176）の所在と本リポの現状

TASK-176 の作業のうち、Metal の背後実装の device に故障の差し込みのデコレータを被せ、能力不足の模擬が返す値とほかの失敗との区別を公開の口から照らす試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-176。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| デコレータ | `crates/core/src/fault/decorator.rs` の `FaultInjecting`・`FaultScript` | `git grep -n "pub struct FaultInjecting" -- crates/core/src/fault/decorator.rs` |
| 能力の問合せ | [metal-capability-query](metal-capability-query.md) | 同左 |
| 模擬のロスト | [metal-device-lost](metal-device-lost.md) | 同左 |
| 初期化の失敗の差し込み | [metal-device-request](metal-device-request.md) | 同左 |
| 試験 | `crates/contract/tests/backend_metal_capability_insufficient.rs` | 下の「能力不足の模擬の device の要る試験（1/6）」 |
| compute の受け付け | `accept_compute_request`（`crates/contract/src/backend_metal.rs`） | `git grep -n "fn accept_compute_request" -- crates/contract/src/backend_metal.rs` |
| compute の生成 | `create_pipeline_with_requirements` の上書き | `git grep -n "fn create_pipeline_with_requirements" -- crates/contract/src/backend_metal.rs` |
| dispatch の当て直し | `dispatch_ex`（`crates/contract/src/backend_metal.rs`） | `git grep -n "fn dispatch_ex" -- crates/contract/src/backend_metal.rs` |
| 描画の生成 | `create_render_pipeline_with_requirements`・`create_render_pipeline_with_depth_and_requirements` の上書き（`graphics` の裏）と `new_render_pipeline_requiring` | `git grep -n "fn new_render_pipeline_requiring" -- crates/contract/src/backend_metal.rs` |

## 能力不足の模擬の device の要る試験（1/6）

公開の口（`Device` の能力の問合せ・`Device::compute`・`Device::queue`・`Device::memory`・`Device::fault_hooks`）と、デコレータの `create_pipeline_with`・`poll_ex_with`・`query`・`query_ex` を呼ぶ統合の試験。どの試験も本体を別のスレッドで流し、30 秒で打ち切る。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `a_simulated_shortage_names_the_feature_and_both_levels_over_the_metal_device` | `feature:SHADER_FLOAT32_ATOMIC` を `S2` で要る筋書き `CapabilityInsufficient` と、筋書き `PassThrough` のデコレータを同じ device に被せ、問合せとパイプラインの生成を呼ぶ | device の問合せの元の値を保存し、差し込みの前後でその値が変わらないことを確かめる（元の値は固定しない）。筋書き `CapabilityInsufficient` の問合せは `Unsupported`（`query_ex` の理由は `NotSupported`、根拠は無し）で、`feature:EXPERIMENTAL_MESH_SHADER` の `query_ex` は device の値と同じ。生成は内側を 0 回呼び、`CapabilityInsufficient { feature: feature:SHADER_FLOAT32_ATOMIC, required: S2, actual: Unsupported }` を返し、種類は `Capability`。筋書き `PassThrough` の生成は前後とも `Ok` |
| `the_simulated_shortage_is_distinct_from_the_other_failures_over_the_metal_device` | 同じ device で、能力不足の模擬の生成、空の投入の印への筋書き `RuntimeError`・`CompletionUnknown` の `poll_ex`、模擬のロストの後の `allocate`・`poll_ex` を呼び、初期化の失敗の差し込みの `request` を呼ぶ | 能力不足は上と同じ値。`poll_ex` は `RuntimeError`・`Unknown`、ロストの後の `allocate` は `DeviceLost { generation }`（device の世代）、`poll_ex` は `Lost`。能力不足・初期化の失敗・ロストの 3 つの値は互いに異なり、種類は順に `Capability`・`Initialization`・`DeviceLost`・`Runtime`・`CompletionUnknown` で互いに異なる |

| 項目 | 値 |
| ---- | -- |
| ファイル | `crates/contract/tests/backend_metal_capability_insufficient.rs` |
| `required-features` | `backend-metal`・`fault-injection`（`crates/contract/Cargo.toml` の `[[test]]`） |
| cfg | `#![cfg(target_os = "macos")]`（macOS 以外では 0 件） |
| `#[ignore]` | `touches the Metal device; run only in a dedicated device session` |

## compute のパイプラインの生成（2/6）

`create_pipeline_with_requirements` は、ロスト、宣言のまとめ（`merge_requirements`）、入力の分類、コンパイルの計画・`layout.slots`・function constant の検査、能力の照らし（`check_requirements`。最初の不足 1 件）の順に行い、そのあとで Metal の API を呼ぶ。通れば、まとめた要求の列を持つ handle を返す。`create_pipeline` は空の宣言のままで、能力を問い合わせない。

device の要らない単体試験（`crates/contract/src/backend_metal.rs` の `compute_requirement_tests`。どの OS でも流れる）:

| 試験 | 入力 | 照らす値 |
| ---- | ---- | -------- |
| `declared_s0_or_unsupported_is_invalid_before_classification` | `S0`・`Unsupported` の宣言と、分類で落ちる入力・重複した slot | `merge_requirements` と同じ `InvalidArgument`。問合せは 0 回 |
| `input_plan_slot_and_constant_checks_come_before_the_capability_check` | 不足する宣言と、`CudaC`・`Wgsl`・重複した slot・重複した function constant | 入力・slot・定数の `Err`。問合せは 0 回 |
| `a_vulkan_only_feature_is_short_with_unsupported` | `feature:VULKAN_EXTERNAL_MEMORY_FD` を `S1` で要る宣言 | `CapabilityInsufficient { required: S1, actual: Unsupported }`。問合せは 1 回 |
| `a_failed_capture_is_short_with_s0` | 捕捉の失敗の能力で `feature:SHADER_F16` を `S1` で要る宣言 | `actual: S0` の `CapabilityInsufficient` |
| `an_s2_requirement_accepts_s3_and_s2_and_rejects_s1` | `S2` を要る宣言に `S3`・`S2`・`S1` の機能 | 前の 2 つは `Ok`、`S1` は `CapabilityInsufficient` |
| `only_the_first_shortage_is_reported` | 満たす 1 件のあとに不足 2 件の宣言。同じ機能の `S1`・`S2` の宣言 | 最初の不足だけ・問合せは 2 回。`S2` の 1 件にまとまる |
| `an_empty_declaration_does_not_query` | 空の宣言 | `Ok`・まとめた列は空・問合せは 0 回 |

device の要る試験は 1 本（`create_pipeline_with_requirements_keeps_the_merged_requirements`）で、`#[ignore = "touches the Metal device; run only in a dedicated device session"]` を付ける。まとめた要求の列が handle に載り、パイプラインの表が 1 件増え、`create_pipeline` の handle の列は空であることを照らす。

## dispatch の当て直し（3/6）

`dispatch_ex` は、引数の検査の後に、パイプラインの handle が持つ能力の要求の列を能力の問合せに当て直す。

| 順 | 照らすもの | 外れたときの値 |
| -- | ---------- | -------------- |
| 1 | ロスト | `DeviceLost` |
| 2 | 記録先 | `InvalidArgument` |
| 3 | パイプラインの device と表 | `DeviceMismatch`・`InvalidArgument` |
| 4 | 束縛のバッファ | `DeviceMismatch`・`InvalidArgument` |
| 5 | 引数の値（`check_dispatch_args`） | `InvalidArgument` |
| 6 | handle の要求の当て直し | 最初の不足 1 件の `CapabilityInsufficient` |

- 拒否は記録先を変えない
- `dispatch` は既定の本体から、`dispatch_checked` は引数の宣言の検査の後に `dispatch_ex` へ届く
- 要求の列が空なら問い合わせない

device の要る試験（`requirement_dispatch_device_tests`。cfg は `test` と `fault-injection`。どれも `#[ignore = "touches the Metal device; run only in a dedicated device session"]`）:

| 試験 | 入力 | 照らす値 |
| ---- | ---- | -------- |
| `dispatch_ex_rechecks_the_pipeline_requirements_before_recording` | `feature:VULKAN_EXTERNAL_MEMORY_FD` を `S1` で要るパイプラインと空のパイプラインを `dispatch_ex` へ | 前者は `CapabilityInsufficient { required: S1, actual: Unsupported }` で記録は増えず、後者は `Ok` で 1 件増える |
| `dispatch_and_dispatch_checked_reach_the_same_recheck` | 同じ 2 つを `dispatch`・`dispatch_checked` へ（2 回） | 前者は同じ不足で記録は不変、後者は `Ok` |
| `dispatch_checks_the_record_operands_before_the_pipeline_requirements` | 不足するパイプラインに、開いていない記録先・0 の次元・配置に無い slot・宣言の無い束縛、ロストの後の各入力 | 引数の `InvalidArgument` が先、ロストでは `DeviceLost` が先。記録は不変 |

## 描画のパイプラインの生成（4/6）

2 つの口は、次の順で照らしてから `new_render_pipeline` を呼ぶ。

| 順 | 照らすもの | 外れたときの値 |
| -- | ---------- | -------------- |
| 1 | ロスト | `DeviceLost` |
| 2 | 宣言のまとめ（`merge_requirements`） | `InvalidArgument` |
| 3 | 入力（`check_render_inputs`） | `InvalidArgument`・`ArtifactRejected` |
| 4 | 能力（`check_requirements`。最初の不足 1 件） | `CapabilityInsufficient` |
| 5 | 色・深度の形式の写しと Metal の API | 既存の `new_render_pipeline` のとおり |

- 不足のときは描画の表の件数も次の番号も変わらない
- 空の宣言は能力を問い合わせず、handle の要求の列は空
- 既存の `create_render_pipeline`・`create_render_pipeline_with_depth` は宣言なしのまま

module `requirement_render_device_tests`（cfg は `test`・`graphics`・`fault-injection`。各試験は `#[ignore]` 付き）。

| 試験 | 入力 | 照らす値 |
| ---- | ---- | -------- |
| `a_render_pipeline_with_a_short_requirement_is_rejected` | `feature:VULKAN_EXTERNAL_MEMORY_FD` を `S1` で要る宣言を 2 つの口へ | `CapabilityInsufficient { required: S1, actual: Unsupported }`・表は不変 |
| `a_render_pipeline_keeps_the_declared_requirements` | 空の宣言と、満たす機能の `S1` を 2 件重ねた宣言 | 空は空の列、後者はまとめた列と device の識別子を持ち、表が 2 件増え、深度つきの項目の深度は `Depth32Float` |
| `the_render_input_checks_come_before_the_capability_check` | 重複した slot と不足の宣言・`S0` の宣言、ロストの後の同じ入力 | `InvalidArgument`・`merge_requirements` と同じ `InvalidArgument`・`DeviceLost`。表は不変 |

## 公開の口からの実の不足（5/6）

`Device::compute()` の `create_pipeline_with_requirements` と、`Profile::Graphics` の device の `graphics()` の宣言つきの 2 つの生成に、`feature:VULKAN_EXTERNAL_MEMORY_FD` を `S1` で要る宣言を渡す。この機能は Metal では常に `Unsupported` を返す。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `a_real_shortage_is_reported_through_the_compute_port` | `compute()` の `create_pipeline_with_requirements`（不足の宣言と空の宣言） | 不足の宣言は `CapabilityInsufficient { required: S1, actual: Unsupported }`・種類は `Capability`。空の宣言の同じ入力は `Ok` |
| `a_satisfied_requirement_passes_through_the_compute_port` | 実行時に `query` が `S1` 以上を返す最初の機能を選び、その機能を `S1` で要る宣言を渡す | 生成は `Ok`。handle の `__backend_requirements` が `merge_requirements` の値と等しく、空でない |
| `a_real_shortage_differs_from_the_simulated_one_and_the_loss` | 実の不足、1/6 の模擬の不足、初期化の失敗の差し込みの `request`、模擬のロストの後の `allocate` | 実の不足と模擬の不足は値が違い種類は同じ `Capability`。初期化の失敗・ロストとは値も種類も違う |
| `a_real_shortage_is_reported_through_the_graphics_ports` | `graphics()` の `create_render_pipeline_with_requirements`・`create_render_pipeline_with_depth_and_requirements`（`DepthFormat::Depth32Float`）。cfg は `graphics` | 2 つとも compute と同じ `CapabilityInsufficient`。空の宣言は 2 つとも `Ok` |

どの試験も `#[ignore = "touches the Metal device; run only in a dedicated device session"]` を付け、本体を別のスレッドで流して 30 秒で打ち切る。

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection --test backend_metal_capability_insufficient
```

macOS では 5 件が `ignored` と数えられ、macOS 以外では `running 0 tests` になる。

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection,graphics --test backend_metal_capability_insufficient
```

macOS では 6 件が `ignored` と数えられ、macOS 以外では `running 0 tests` になる。

```bash
cargo test -p fandhe-silicon-contract --features backend-metal --lib compute_requirement_tests
```

どの OS でも 7 件が通る（`--ignored` は付けない）。

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection --lib requirement_dispatch_device_tests
```

macOS では 3 件が `ignored` と数えられ、macOS 以外では 0 件になる。

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection,graphics --lib requirement_render_device_tests
```

macOS では 3 件が `ignored` と数えられ、macOS 以外では 0 件になる。
