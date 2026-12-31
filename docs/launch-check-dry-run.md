# compute の起動の前の照らし・dry run・指定の型（TASK-2040）の所在と本リポの現状

起動の前の照らしの関数・dry run の入口・compute の指定の型の所在と、本リポの現状の事実を置く。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。
対応づけは TASK-2040 のポインタだけにする。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-2040。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 起動の前の照らし

すべて `crates/core/src/execution/launch_check.rs`（`fandhe_silicon_core::execution`。feature の条件なし）。

| 名前 | 内容 |
| ---- | ---- |
| `validate_constant_alignment` | 定数の `bytes` の長さが 1 件ずつ 4 の倍数か。違えば `InvalidArgument` |
| `ThreadgroupLimits` | 次元ごとのスレッド数・積・共有メモリの上限の 3 欄 |
| `validate_threadgroup` | スレッドグループの大きさと共有メモリを上限に照らす。違えば `InvalidArgument` |
| `validate_threadgroup_declaration` | スレッドグループの大きさと共有メモリを、シェーダーの宣言の値と照らす。違えば `InvalidArgument` |
| `indirect_dispatch_decision` | 間接の dispatch のグループ数を上限と比べ、実行するか何も実行しないかを返す |
| `IndirectDispatchDecision`・`IndirectDispatchSkip` | 上の判定と、実行しない理由 |

- 照らす順は、各関数の rustdoc の `# Errors` 節にある。
- 上限と宣言の値は呼び手が渡す。能力は問い合わせず、成果物から値を読むこともしない。
- `validate_constant_alignment` は、CUDA と Metal の背後実装の `dispatch_ex` が呼ぶ。
- `validate_threadgroup` は、CUDA の `record_dispatch` が `check_threadgroup_size` を通して呼ぶ。渡すのは大きさと device の上限で、共有メモリは空の列を渡すので照らさない（別に `check_dynamic_memory` が照らす。[launch-attributes](launch-attributes.md)）。
- ほかの関数は、背後実装の `dispatch_ex`・`CommandQueue::dispatch_checked` からは呼ばれていない。

## dry run の入口

`crates/core/src/execution/dry_run.rs`（`fandhe_silicon_core::execution`。feature の条件なし）。

| 名前 | 内容 |
| ---- | ---- |
| `dry_run_dispatch` | `create_pipeline_checked`・`create_encoder`・`dispatch_checked` の順に呼び、記録先を投入せずに破棄する |
| `DryRunReport` | 作ったパイプラインを `pipeline` に持つ |

- 失敗は、呼んだ操作の値のまま返る。compute の口が無い device では `Unsupported`（`op` は `dry_run_dispatch`）。
- 背後実装の操作は足していない。

## compute の指定の型

`fandhe_silicon_core::execution`。feature の条件なし。

| 名前 | 場所 | 内容 |
| ---- | ---- | ---- |
| `ComputePipelineOptions` | `crates/core/src/execution/pipeline_options.rs` | 共有メモリを使う前に 0 で埋めるかの指定。`new` に真偽を渡して作る。`Default` は無い |
| `DispatchOptions` | `crates/core/src/execution/dispatch_options.rs` | 1 回の dispatch に添える指定。既定は何も添えない |
| `DispatchTimestampWrites` | 同上 | 時刻を書く問合せの組と、開始・終了の添字 |
| `validate_dispatch_timestamp_writes` | 同上 | 時刻の書き込みの指定を、組の種類・添字の有無・重なり・範囲の順に照らす。違えば `InvalidArgument` |

- 指定を受ける操作は「指定を受ける操作」の節にある。
- `validate_dispatch_timestamp_writes` は、組と記録先の device と、device が時刻の問合せを持つかを照らさない。GL の内側の dispatch の記録（[gl-pipeline-input](gl-pipeline-input.md)）が呼ぶ。

## 指定を受ける操作

| 操作 | 場所 | 引数 |
| ---- | ---- | ---- |
| `ComputeOps::create_pipeline_with_options` | `crates/core/src/execution/compute.rs` | `create_pipeline` の引数と `&ComputePipelineOptions` |
| `ComputeOps::create_pipeline_checked_with_options` | 同上 | `create_pipeline_checked` の引数と `&ComputePipelineOptions` |
| `CommandQueue::dispatch_with_options` | `crates/core/src/execution/submit.rs` | `dispatch_ex` の引数と `&DispatchOptions` |
| `CommandQueue::dispatch_checked_with_options` | 同上 | `dispatch_checked` の引数と `&DispatchOptions` |
| `CommandQueue::dispatch_prechecked_with_options` | 同上 | `dispatch_prechecked` の引数と `&DispatchOptions` |

- 既定の本体は、指定の値に依らず、引数を読まずに `UnsupportedExtensionDefault`（`op` は操作の名前）を返す。何も添えない `DispatchOptions` でも、`new(false)` の `ComputePipelineOptions` でも同じで、指定を受けない操作へは渡さない。
- `StubDevice` は 5 つとも上書きしない。

| 包む型 | 作成の 2 つ | dispatch の 3 つ |
| ------ | ----------- | ---------------- |
| `ScopedDevice` | 中へそのまま渡し、失敗を範囲へ 1 回写す。旗 `STRICT_WEBGPU_COMPLIANCE` は、WGSL でない入力を拒む | 中へそのまま渡し、失敗を範囲へ 1 回写す |
| `ValidationLayer` | 中の `ComputeOps` をそのまま返す | 束縛の各バッファの用途（`STORAGE`）を照らしてから中へ渡す |
| `CallProbe`（`crates/contract` の試験用） | 中の `ComputeOps` をそのまま返す | 中へ渡し、1 件控える |

記録の行の欄は、指定を受けない操作の欄に次を足したもの。旗 `STRICT_WEBGPU_COMPLIANCE` は、指定の値では拒まない。

| 操作 | 足す欄 |
| ---- | ------ |
| 作成の 2 つ | `zero_initialize_workgroup_memory`（0 か 1） |
| dispatch の 3 つ | 時刻の指定があれば `query_set`、添字があれば `beginning_index`・`end_index` |

## スレッドの総数を渡す dispatch と、最大のスレッド数の問合せ

| 操作 | 場所 | 本体 |
| ---- | ---- | ---- |
| `CommandQueue::dispatch_threads_ex` | `crates/core/src/execution/submit.rs` | `dispatch_ex` と同じ並びで、`dispatch_dims` の所にスレッドの総数を取る。既定の本体は引数を読まずに `UnsupportedExtensionDefault { op: "dispatch_threads_ex" }` |
| `ComputeOps::pipeline_max_threads` | `crates/core/src/execution/compute.rs` | パイプラインを受け、1 グループの最大のスレッド数（`u32`）を返す。既定の本体は無い |

| 実装 | `dispatch_threads_ex` | `pipeline_max_threads` |
| ---- | --------------------- | ---------------------- |
| Metal・Vulkan | 上書きしない | ロストの後は `DeviceLost`、それ以外は引数を読まずに `Unsupported` |
| CUDA | 総数を切り上げたグループの数にして記録する。倍数でない総数は、WGSL から作ったパイプラインだけで受ける（下の順） | ロストの後は `DeviceLost`、別の device は `DeviceMismatch`、表に無ければ `InvalidArgument`、ほかは作成の時に保持した値 |
| GL | 上書きしない | `Device::compute()` が `None` |
| `StubDevice` | 上書きしない | `Unsupported` |
| `ScopedDevice` | 旗 `STRICT_WEBGPU_COMPLIANCE` があれば中を呼ばずに `Unsupported`、ほかは中へ渡す。失敗は範囲へ 1 回写す | 同じ。中の口が無くなれば `Unsupported` |
| `ValidationLayer` | 束縛の各バッファの用途（`STORAGE`）を照らしてから中へ渡す | 中の `ComputeOps` をそのまま返す |
| `CallProbe`（`crates/contract` の試験用） | 中へ渡し、1 件控える | 中の `ComputeOps` をそのまま返す |

記録の行の欄は、`queue.dispatch_threads_ex` が `queue.dispatch_ex` と同じ（`x`・`y`・`z` はスレッドの総数）、`compute.pipeline_max_threads` が `pipeline`。旗 `STRICT_WEBGPU_COMPLIANCE` を持たせた `ScopedDevice` は、機能 ID `cap:DISPATCH_THREADS`・`cap:PIPELINE_MAX_THREADS`（`thread_dispatch_key`）で照らし、どちらも拒む。

CUDA の `record_dispatch` は `check_threads_per_group` で `threads_per_threadgroup` の 3 軸の積を `pipeline_max_threads` の値と比べ、大きければ `InvalidArgument` を返す。続けて `check_threadgroup_size` が、0 を含むこと、device の軸ごとの上限、積の上限の順に照らし、外れれば `InvalidArgument` を返す。`dispatch_ex`・`dispatch_threads_ex`・`dispatch_indirect_ex`・`dispatch_with_attributes` は、どれもここを通る。拒否は記録先を変えない。

能力の問合せは次の値を返す。Metal・Vulkan・`StubDevice` は、4 つとも表に行の無い鍵の値（`UnknownFeature`）。

| 機能 ID | 問うこと | CUDA |
| ------- | -------- | ---- |
| `cap:PIPELINE_MAX_THREADS` | 最大のスレッド数を返せるか | 提供 |
| `cap:DISPATCH_THREADS` | 総数を渡す dispatch の操作があるか | 提供 |
| `cap:DISPATCH_THREADS_NON_MULTIPLE` | 倍数でない総数を、入力の種類によらず受けるか | 非対応 |
| `cap:DISPATCH_THREADS_NON_MULTIPLE_WGSL` | 倍数でない総数を、WGSL から作ったパイプラインで受けるか | 提供 |

CUDA の `dispatch_threads_ex` は、次の順で照らす。拒否は記録先を変えない。

1. ロストの後は `DeviceLost`
2. 記録先がこの device で開いていなければ `InvalidArgument`
3. パイプラインが別の device なら `DeviceMismatch`
4. 総数か `threads_per_threadgroup` に 0 があれば `InvalidArgument`
5. パイプラインが表に無ければ `InvalidArgument`
6. どれかの軸の総数が倍数でなく、パイプラインが印（下）を持たなければ `Unsupported { op: "dispatch_threads_ex" }`
7. 軸ごとに切り上げた商をグループの数にして、`dispatch_ex` と同じ `record_dispatch` の残りで照らして記録する。グループの数の上限は、切り上げた数で照らす

印は、総数の外のスレッドが入口の最初の文で戻ること（[変換の出力](./wgsl-cuda-c.md) の `skips_threads_outside`）。変換の結果からだけ入り、CUDA C・PTX から作ったパイプラインは持たない。
カーネルに渡す総数は、受けた値そのもの（[起動の属性](./launch-attributes.md) の「CUDA の WGSL のカーネルに渡す総数」）。
変換は `num_workgroups` を `gridDim` から、`local_invocation_index` を `threadIdx` と `blockDim` から作り、受けた総数を使わない（`crates/core/src/wgsl/cuda_c_tests.rs` の `builtin_components`）。倍数でない総数でも、値は起動したグループの数と `threads_per_threadgroup` で決まる。

## 外の crate からの試験

どれも公開のパスだけを使う。

`crates/core/tests/launch_check.rs`:

| 試験 | 確かめること |
| ---- | ------------ |
| `every_constant_length_is_a_multiple_of_four` | 長さ 0〜64 の全部。合計でなく 1 件ずつ見る |
| `threads_stay_within_every_limit` | 0・次元ごとの上限・積の上限・積のあふれ |
| `threadgroup_memory_counts_the_static_part` | 共有メモリの和に、パイプラインの持つ分を足して比べる |
| `launch_rules_are_checked_in_order` | 複数の外れがあるときに返す 1 件 |
| `a_declaration_must_match_exactly` | 宣言より小さい値も大きい値も拒む |
| `indirect_groups_run_only_within_the_limit` | 0・1・上限の前後の全部の組 |

`crates/core/tests/dry_run_dispatch.rs`（feature `test-support`）:

| 試験 | 確かめること |
| ---- | ------------ |
| `a_dry_run_records_once_and_never_submits` | 呼ぶ操作の順と、投入の操作を呼ばないこと |
| `a_failed_pipeline_stops_before_the_encoder` | パイプラインの作成の失敗がそのまま返り、記録先を作らない |
| `a_device_without_compute_is_unsupported` | compute の口が無い device の返し |
| `refusals_come_back_as_the_usual_path_returns_them` | 宣言の照らしと記録の拒否がそのまま返る |

`crates/core/tests/compute_options.rs`:

| 試験 | 確かめること |
| ---- | ------------ |
| `pipeline_options_keep_the_explicit_value` | 渡した真偽がそのまま読める |
| `pipeline_options_with_different_values_are_different_keys` | 真と偽の値が、集合の中で別の鍵になる |
| `dispatch_options_add_nothing_by_default` | 既定の指定は何も添えず、`new` の時刻の指定は両方の添字が無い |
| `timestamp_writes_are_checked_for_every_pair` | 3 つの種類・個数 0〜4・添字の有無と 0〜5 の全部の組の、通る・断ると断る理由 |
| `timestamp_writes_are_checked_in_order` | 複数の外れがあるときに返す 1 件 |

2 つの操作の試験:

| 試験 | 場所 | 確かめること |
| ---- | ---- | ------------ |
| `dispatch_threads_ex_is_refused_without_calling_dispatch_ex` | `crates/core/tests/dispatch_default_impl.rs` | 既定の本体は総数に依らず断り、`dispatch_ex` を呼ばない |
| `compute_threads_operations_are_refused` | `crates/core/tests/stub_device_dispatch_checked.rs` | 試験用の device の返しと、4 つの機能 ID の答え |
| `a_thread_grid_passes_through_the_wrapper_unchanged` | `crates/core/tests/scoped_device_forward.rs` | 総数とグループの大きさが変わらずに中へ届く |
| `a_thread_grid_passes_through_the_layer_unchanged` | `crates/core/tests/validation_layer_forward.rs` | 同じ（検証の層） |
| `a_thread_grid_and_the_maximum_are_written_under_their_own_names` | `crates/core/tests/device_trace_ops.rs` | 記録の行の全文 |
| `metal_refuses_both_operations`・`vulkan_refuses_both_operations`・`cuda_rejects_a_handle_of_another_device` | `crates/contract/tests/compute_threads_without_support.rs` | 背後実装の返し。device が要るので `#[ignore]` |
| `the_keys_have_fixed_names_and_order`・`the_keys_do_not_appear_in_the_other_lists` | `crates/core/tests/thread_dispatch_keys.rs` | 4 つの機能 ID の名前と順。ほかの一覧に無い |
| `strict_rejects_only_the_listed_operations_before_the_inner_device` | `crates/core/tests/scoped_device_strict.rs` | 旗を持たせた device が、2 つの操作を中を呼ばずに拒む |
| `the_thread_dispatch_keys_answer_the_same_for_every_capture_and_probe` | `crates/contract/src/backend_cuda.rs` | CUDA の 4 つの鍵の答え |
| `the_thread_dispatch_keys_are_unlisted` | `crates/contract/src/backend_metal.rs`・`backend_vulkan.rs` | Metal・Vulkan の 4 つの鍵の答え |
| `the_thread_grid_answers_match_the_checks` | `crates/contract/src/backend_cuda.rs` | `cap:DISPATCH_THREADS` と倍数でない総数の 2 つの鍵の答えが、変換したカーネルの印と照らしの返しに合う |
| `the_mark_of_skipped_threads_comes_from_the_translation` | `crates/contract/src/backend_cuda.rs` | 印が変換の返り値のまま入る |
| `backend_cuda_partial_groups_need_the_mark_of_the_translation` | `crates/contract/tests/backend_cuda_dispatch_gate.rs` | 印を写す所が 1 つであることと、照らしの位置・渡す総数（ソースの字句。device に触らない） |
| `a_thread_grid_becomes_the_rounded_up_group_counts`・`a_remainder_needs_a_kernel_that_skips_the_threads_outside`・`the_rounded_up_groups_meet_the_dispatch_limit`・`a_zero_is_rejected_before_the_remainder` | `crates/contract/src/backend_cuda/compute_extension.rs` | 切り上げた商、倍数でない軸と印の組、切り上げた数と上限、0 の拒否 |
| `a_thread_grid_is_recorded_only_for_multiples_of_the_group`・`a_remainder_is_recorded_for_a_translated_kernel` | `crates/contract/src/backend_cuda/compute_extension_device_tests.rs` | CUDA C と WGSL の、記録までの返しと、記録したグループの数と総数。device が要るので `#[ignore]` |
| `a_threadgroup_must_stay_within_the_pipeline_thread_maximum` | `crates/contract/src/backend_cuda/compute_extension.rs` | ちょうど・超過・積のあふれ・0 を含む組 |
| `the_thread_maximum_stays_within_the_device_limit` | `crates/contract/tests/backend_cuda_dispatch_threads.rs` | 値の範囲と、別の device・作っていない印の返し。device が要るので `#[ignore]` |
| `a_remainder_or_a_zero_is_rejected_and_records_nothing` | `crates/contract/tests/backend_cuda_dispatch_threads.rs` | CUDA C の倍数でない総数と、CUDA C と WGSL の 0 の拒否。device が要るので `#[ignore]` |
| `a_remainder_is_recorded_for_wgsl_and_the_submission_is_refused` | `crates/contract/tests/backend_cuda_dispatch_threads.rs` | WGSL の倍数でない総数は記録され、単体試験のほかのビルドの投入は `Unsupported`。device が要るので `#[ignore]` |
| `the_compute_extension_keys_answer_on_a_device` | `crates/contract/tests/backend_cuda_dispatch_threads.rs` | 行の無い拡張の鍵と 4 つの機能 ID の答え。device が要るので `#[ignore]` |
| `a_threadgroup_of_exactly_the_maximum_runs_and_one_more_is_rejected` | `crates/contract/src/backend_cuda/compute_extension_device_tests.rs` | 最大ちょうどの投入の結果と、1 つ超えた拒否。device が要るので `#[ignore]` |
| `a_thread_grid_runs_each_cuda_c_thread_once`・`a_thread_grid_runs_each_wgsl_thread_once` | `crates/contract/src/backend_cuda/compute_extension_device_tests.rs` | 倍数の総数の投入で、各スレッドが 1 回ずつ書く。device が要るので `#[ignore]` |
| `a_threadgroup_passes_up_to_every_device_limit`・`a_threadgroup_outside_a_device_limit_is_rejected_in_order` | `crates/contract/src/backend_cuda.rs` | CUDA の 1 グループの大きさの、上限ちょうど・0・軸ごとの超過・積の超過・積のあふれと、返す文の順。device に触らない |
| `every_dispatch_goes_through_the_one_record_function`・`the_threadgroup_size_is_checked_once_with_the_device_limits` | `crates/contract/tests/backend_cuda_threadgroup_limits_source.rs` | 4 つの操作が `record_dispatch` を通ることと、照らしの回数・位置・渡す上限（ソースの字句。device に触らない） |
| `a_threadgroup_outside_the_device_limits_is_rejected_on_every_path` | `crates/contract/src/backend_cuda/compute_extension_device_tests.rs` | 3 つの操作で、0 と上限の外の大きさが断られて記録が増えない。軸の上限ちょうどは記録される。device が要るので `#[ignore]` |
| `the_shared_memory_is_checked_once_with_the_limit_of_the_pipeline` | `crates/contract/tests/backend_cuda_threadgroup_limits_source.rs` | 共有メモリの照らしの回数と、パイプラインを作るときに決めた上限を渡すこと（ソースの字句。device に触らない） |
| `shared_memory_outside_the_limits_is_rejected_on_every_path` | `crates/contract/src/backend_cuda/compute_extension_device_tests.rs` | 4 つの操作で、共有メモリの合計の超過・静的な量を読めていないこと・静的な量の超過が断られて記録が増えない。上限ちょうどの合計は記録される。device が要るので `#[ignore]` |
| `an_indirect_dispatch_runs_every_thread_of_a_translated_kernel`・`a_cluster_launch_runs_every_thread_of_a_translated_kernel` | `crates/contract/src/backend_cuda/compute_extension_device_tests.rs` | 軸ごとに総数の違う WGSL を、グループの数をバッファから読む dispatch と cluster の大きさを付けた起動で走らせ、各スレッドが自分の番号の語に 1 回ずつ書く。cluster を受けない device では断られることだけを照らし、その旨を出力に 1 行出す。device が要るので `#[ignore]` |
| `a_remainder_on_one_axis_runs_only_the_threads_inside`・`a_remainder_on_every_axis_runs_only_the_threads_inside`・`a_thread_grid_within_one_group_runs_only_the_threads_inside` | `crates/contract/src/backend_cuda/compute_extension_device_tests.rs` | 倍数でない総数（1 軸ずつ・全部の軸・1 スレッドだけ・1 グループより小さい）で、総数の中のスレッドだけが 1 回ずつ書く。語は切り上げた範囲のスレッドごとに 1 つで、総数の外の語は初めの値のまま。device が要るので `#[ignore]` |
| `the_numbering_cases_have_the_named_remainders`・`every_launched_thread_has_its_own_word`・`a_wrong_return_condition_changes_the_expected_words` | `crates/contract/src/backend_cuda/compute_extension_device_tests.rs` | 上の試験の総数の表と期待の語。戻る条件の取り違え（軸の入れ替え・1 軸の抜け・`>=` と `>`）は、全部の軸に余りのある総数で必ず期待の語と食い違う。device に触らない |
| `the_extra_threads_and_the_launch_times_are_printed` | `crates/contract/src/backend_cuda/compute_extension_device_tests.rs` | 余分に走るスレッドの数と、起動の時間を 1 行で出す（下）。照らすのは、書いた語と、戻る行の無いカーネルが倍数でない総数を断ることで、時間は照らさない。device が要るので `#[ignore]` |
| `the_extra_threads_are_the_launched_ones_outside_the_grid`・`the_times_are_written_on_one_line`・`only_the_return_is_removed_for_the_timed_kernel` | `crates/contract/src/backend_cuda/compute_extension_device_tests.rs` | 余分の数（0・1 軸・全部の軸・`u64` に収まらない積）、出力の行の形、比べるカーネルから除くのが戻る行だけであること。device に触らない |
| `the_counting_wgsl_sources_are_translated` | `crates/contract/src/backend_cuda/compute_extension_device_tests.rs` | 上の WGSL のソースが変換を通って印を持つ。device に触らない |

`the_extra_threads_and_the_launch_times_are_printed` の行の欄は次のとおり。時間はどれもマイクロ秒で、`runs` 回の最小。`<名前>` は、倍数でない総数の `inside`、切り上げた総数の `rounded`、切り上げた総数を戻る行の無いカーネルで走らせた `no_return`。

| 欄 | 値 |
| -- | -- |
| `threads`・`block` | 総数と 1 グループの大きさ |
| `extra_threads` | 切り上げたグループの数と 1 グループの大きさの積から、総数の積を引いた数 |
| `runs` | 測った回数 |
| `<名前>_launch_us` | 記録と `submit` が戻るまで |
| `<名前>_done_us` | 完了を待ち終えるまで |
| `<名前>_gpu_us` | `gpu_timing` の終わりと始まりの差。取れなければ `unavailable` |

dispatch を走らせる試験が単体試験の側にあるのは、`DISPATCH_EXECUTION_ENABLED` が単体試験のビルドだけで開くため。

指定を受ける操作の試験:

| 試験 | 場所 | 確かめること |
| ---- | ---- | ------------ |
| `dispatch_options_are_refused_without_calling_dispatch_ex` | `crates/core/tests/dispatch_default_impl.rs` | 既定の本体は指定の値に依らず断り、`dispatch_ex` を呼ばない |
| `creation_options_are_refused_without_creating_a_pipeline` | `crates/core/tests/compute_extension_ops_shape.rs` | 同じ（作成の 2 つ） |
| `operations_with_options_are_refused` | `crates/core/tests/stub_device_dispatch_checked.rs` | `StubDevice` は 5 つとも既定の本体の誤りを返す |
| `options_pass_through_the_wrapper_unchanged` | `crates/core/tests/scoped_device_forward.rs` | 5 つの操作の指定が変わらずに中へ届く |
| `dispatch_options_pass_through_the_layer_unchanged` | `crates/core/tests/validation_layer_forward.rs` | 同じ（検証の層。dispatch の 3 つ） |
| `options_are_written_only_when_they_are_given` | `crates/core/tests/device_trace_ops.rs` | 記録の行の全文。時刻の欄は指定したときだけ |

## 確かめ方

```text
cargo test -p fandhe-silicon-core --test launch_check
cargo test -p fandhe-silicon-core --features test-support --test dry_run_dispatch
cargo test -p fandhe-silicon-core --test compute_options
cargo test -p fandhe-silicon-core --doc execution::launch_check
cargo test -p fandhe-silicon-core --doc execution::dry_run
cargo test -p fandhe-silicon-core --doc execution::pipeline_options
cargo test -p fandhe-silicon-core --doc execution::dispatch_options
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait --test backend_cuda_dispatch_threads -- --ignored
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib compute_extension_device_tests -- --ignored
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait --lib compute_extension_device_tests
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait --lib the_extra_threads_and_the_launch_times_are_printed -- --ignored --nocapture
```

## 確かめ（3/3）

2 つの段の squash は次のとおり。

| 段 | squash |
| -- | ------ |
| 1/3 | `3855509d7a60f2eff8b1f690bf58b968c6d8bd21` |
| 2/3 | `728fe373750ff807f384b543f56e5ca7cba5db8f` |

### 試験の件数

次の表の 4 つのコマンドの終了コードは、どれも 0。

| コマンド | passed | failed | ignored |
| -------- | ------ | ------ | ------- |
| `cargo test -p fandhe-silicon-core --test launch_check` | 6 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --features test-support --test dry_run_dispatch` | 4 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --doc execution::launch_check` | 3 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --doc execution::dry_run` | 1 | 0 | 0 |

「外の crate からの試験」の `launch_check.rs` と `dry_run_dispatch.rs` の表の 10 の名前は、1 つ目と 2 つ目のコマンドの出力にすべてあり、どれも ok。

### feature なしの実行

`cargo test -p fandhe-silicon-core`（feature なし）の終了コードは 0。出力で `Running tests/dry_run_dispatch.rs` を検索した件数は 0 で、この試験のファイルは流れない（`[[test]]` に `required-features = ["test-support"]` がある）。同じ出力の `Running tests/launch_check.rs` は 1 件。

### `make public-api-check`

終了コードは 0。最後の行は `ok: 10 public API document(s) checked` で始まる。

### 依存と unsafe の差

各段の squash そのものの差（`c^..c`）で測った。2/3 の `crates/core/Cargo.toml` の差は `[[test]]` の 1 項目（`name = "dry_run_dispatch"`・`required-features = ["test-support"]`）だけで、依存の行ではない。

| 段 | 依存の差（ルートの `Cargo.toml`・`Cargo.lock`・`deps-approved.toml`） | `crates` の変更行のうち `unsafe` を含む行 | 同じく `#[ignore` を含む行 |
| -- | ------------------------------------------------------------------ | ------------------------------------------ | -------------------------- |
| 1/3 | 0 行 | 0 | 0 |
| 2/3 | 0 行 | 0 | 0 |

### CI の run

| 項目 | 値 |
| ---- | -- |
| 2/3 の squash を祖先に持つ main の push の run | `51614189836` |
| run の head | `728fe373750ff807f384b543f56e5ca7cba5db8f` |
| 結論 | success |
