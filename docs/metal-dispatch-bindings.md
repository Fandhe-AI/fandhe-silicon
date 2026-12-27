# Metal の `dispatch_ex` の束縛と定数の渡し方の試験（TASK-433）の所在と本リポの現状

TASK-433 の作業のうち、GEMM→加算→Relu とバッチの積和→部分 Top-k を Metal の `dispatch_ex` で流したときに、渡した束縛・定数と確保の呼び出しを控えて期待と照らす試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-433。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 呼び出しの控えと照らし | `crates/contract/src/dispatch_call_probe.rs` の `CallProbe` と `check_calls`（単体試験のビルドの中だけ） | `git grep -n -F -e "struct CallProbe" -e "fn check_calls(" -- crates/contract/src` |
| 2 つのフローの共通の本体 | `crates/contract/src/dispatch_flow.rs`（単体試験のビルドの中だけ） | `git grep -n "fn run_" -- crates/contract/src/dispatch_flow.rs` |
| 2 つのフローの共通の入力・参照・判定 | `crates/contract/src/dispatch_flow_cases.rs`（単体試験のビルドの中だけ） | `git grep -n "fn .*_verdict(" -- crates/contract/src/dispatch_flow_cases.rs` |
| GEMM→加算→Relu の試験 | `crates/contract/src/metal_flow_device_tests.rs` の `device::bindings` | 下の「device の要る試験」 |
| バッチの積和→部分 Top-k の試験 | `crates/contract/src/metal_batch_topk_device_tests.rs` の `device::bindings` | 同上 |
| カーネルの受け付けと、2 つのフローの出力の試験 | [metal-kernel-accept](metal-kernel-accept.md) | 同左 |
| dispatch の記録 | [metal-dispatch-record](metal-dispatch-record.md) | 同左 |

## 束縛・定数の渡し方の試験

`CallProbe` は受けた `Device` を包む。下の「2 つのフローの共通の本体」は `&dyn Device` を受けるので、包んだ device をそのまま渡して流す。

| 口 | 包みの動き |
| -- | ---------- |
| `Device::memory()`・`Device::queue()` | 包み自身を返す |
| `allocate` | 内側の device へ渡し、通った確保を識別子と一緒に控える |
| `dispatch_ex`・`dispatch`・`dispatch_checked`・`dispatch_prechecked`・`dispatch_with_attributes`・`dispatch_threads_ex`・`dispatch_with_options`・`dispatch_checked_with_options`・`dispatch_prechecked_with_options`・`dispatch_indirect_ex` | 内側の同じ口へ渡し、束縛・定数と内側が受けたかを 1 件控える（`dispatch_indirect_ex` の引数のバッファは控えに含まない） |
| `submit`・`submit_many`・`submit_ex`・`submit_exportable` | 内側の同じ口へ渡し、通った投入を 1 件控える |
| `copy_buffer_to_buffer`・`clear_buffer` | 1 件控えて、内側へ渡す |
| 残りの口（既定の本体のあるものを含む） | 控えずに内側の同じ口へ渡す |

数えるのは `MemoryOps::allocate` のバッファだけ。`compute()`・`textures()`・`graphics()`・`external_interop()` が返す口で作る資源と、それらの口での記録・投入は控えない。

`CallProbe::open` は包むときに先頭の 1 件を、`CallProbe::finish` はフローの後に末尾の 1 件を確保して解放する。`finish` は出力の判定を受け、一致でなければ呼び出しを照らさずにその判定を返す。一致なら `check_calls` が控えを次の順で照らし、最初に見つけた違いを標準出力に出して不一致を返す。

| 順 | 照らすもの | 期待 |
| -- | ---------- | ---- |
| 1 | 先頭と末尾 | `open` の確保で始まり、`finish` の確保で終わる |
| 2 | コピーとクリア | 1 件も無い |
| 3 | dispatch の数 | フローの段の数 |
| 4 | dispatch ごとの結果 | 内側の device が受けた |
| 5 | dispatch ごとの束縛 | slot は 0 からの連番、`offset` はどれも 0、個数は段の入力と出力のバッファの数 |
| 6 | dispatch ごとの定数 | slot とバイト列の並びが期待と同じ |
| 7 | dispatch ごとの記録と投入の間 | 確保が無く、投入がある |
| 8 | 確保の数 | 段の束縛の数の和から、前の段の出力をそのまま束縛して使い回すバッファの数を引いた値（先頭と末尾の 1 件ずつを含まない） |
| 9 | 確保の識別子 | 先頭の 1 件から末尾の 1 件まで、ハンドルの識別子が 1 ずつ進む |

4〜7 は dispatch ごとに続けて照らし、終わってから次の dispatch へ進む。Metal の背後実装の `allocate` は通るたびに識別子を 1 つ進めるので、背後実装の中から包みを通らずに `allocate` が呼ばれると、先頭の 1 件と末尾の 1 件の間のどこでも、識別子が飛んで食い違いになる。

段ごとの期待（`flow_dispatches`・`batch_dispatches`）:

| フロー | 段 | 束縛の数 | 定数の slot |
| ------ | -- | -------- | ----------- |
| GEMM→加算→Relu（512³・2048³） | GEMM | 3 | 3・4・5・6 |
| GEMM→加算→Relu（37×41×53） | GEMM | 3 | 3 |
| GEMM→加算→Relu | 加算 | 3 | 3 |
| GEMM→加算→Relu | Relu | 2 | 2 |
| バッチの積和→部分 Top-k | 得点・部分 Top-k | 3 ずつ | 3 ずつ |

device に触らない試験:

| module | 試験 | 照らす値 |
| ------ | ---- | -------- |
| `dispatch_call_probe::pure_tests` | `matching_calls_pass_with_one_or_two_submits` | 段ごとに投入する控えと、1 つの記録先に続けて記録して 1 回で投入する控えの両方が通る |
| 同上 | `bindings_and_constants_are_compared_per_dispatch` | `offset`・束縛の slot・束縛の個数・定数の slot・定数の値・定数の個数・定数の順・dispatch の数の違いが、それぞれの食い違いになる |
| 同上 | `allocations_transfers_and_missing_submits_are_detected` | 記録と投入の間の確保、確保の数の違い、先頭の前・途中・末尾の前の識別子の飛び、先頭または末尾の欠け、投入の欠け、コピーとクリアが、それぞれの食い違いになる |
| 同上 | `every_recording_and_submitting_entry_is_recorded_once` | 試験用の device を包み、dispatch を記録する 4 つの口・投入する口・コピーとクリアを 1 回ずつ呼んだ控えの並び。内側の device が拒んだ dispatch は食い違いになる |
| 同上 | `an_allocation_inside_the_wrapped_device_shows_as_a_gap` | 最初の確保の前・確保の間・最後の確保の後のどこに包みを通らない確保を 1 件挟んでも、識別子の飛びの食い違いになる |
| 同上 | `finish_checks_the_calls_only_when_the_output_matched` | 出力の判定が一致でなければ控えに触れずにその判定を返し、一致なら控えを照らす |
| 同上 | `the_probe_forwards_every_method_of_the_traits` | 共通の crate の `Capabilities`・`Device`・`MemoryOps`・`CommandQueue` のソースにあるどの関数も、包みが内側の同じ名前の関数へ渡す（`memory()`・`queue()` は包み自身を返す） |
| 同上 | `enclosing_functions_see_every_kind_of_declaration` | 次の試験の走査が、`pub`・`pub(crate)`・`unsafe`・`const`・`async`・`extern` の付いた宣言も関数の始まりとして扱う |
| 同上 | `the_backend_sets_constants_by_value_and_creates_buffers_only_in_allocate` | `crates/contract/src/backend_metal.rs` のコードの行で、`setBytes` を含むのは `set_constants` の 1 行、`newBuffer` を含むのは `allocate`・描画先からバッファへの写しの中間のバッファを作る `prepare_target_copy`・device の要る試験の部品 `native_buffer` の 1 行ずつだけ |
| `metal_flow_device_tests::pure_tests` | `flow_dispatches_pass_four_or_one_constant_to_gemm_and_one_to_elementwise` | 上の表の GEMM→加算→Relu の行と、定数の 1 個のバイト数が 4〜16 であること |
| 同上 | `reversing_the_constants_keeps_the_slot_of_each_value` | 定数の並びを逆にした起動の形で、slot ごとの値と残りの欄が変わらない |
| `metal_batch_topk_device_tests::pure_tests` | `batch_dispatches_pass_three_buffers_and_one_constant_per_stage` | 上の表のバッチの積和→部分 Top-k の行と、定数のバイト列 |

## 2 つのフローの共通の本体

`dispatch_flow` は、背後実装の選択とカーネルの供給と入力の列を受けて、確保から解放までを流す。呼ぶのは共通の crate の trait の口だけで、背後実装の module には触れない。

| 受けるもの | 形 |
| ---------- | -- |
| 背後実装の選択 | `open_device::<P>(backend)` の `P`（`DeviceProvider`）と `BackendKind`。作る device は ComputeOnly・ProductIndependent |
| カーネルの供給 | 段ごとの `StageKernel`。`PipelineInput` と、起動の形 `StageLaunch`（配置の slot・定数の slot と値・threadgroup の数・スレッド数・threadgroup メモリ） |

| 関数 | 段と束縛（slot 0 から順） | バッファの数 | うち次の段に使い回す数 |
| ---- | ------------------------- | ------------ | ---------------------- |
| `run_gemm` | GEMM（`a`・`b`・出力） | 3 | 0 |
| `run_gemm_add_relu` | GEMM（`a`・`b`・出力）、加算（GEMM の出力・第 2 項・出力）、Relu（加算の出力・出力） | 6 | 2（`FLOW_SHARED_BUFFERS`） |
| `run_scores_topk` | 得点（クエリ・文書・得点）、部分 Top-k（得点・候補の値・候補の番号） | 5 | 1（`BATCH_SHARED_BUFFERS`） |

どの関数も次の順で流す。どこで失敗しても、確保したバッファを解放してから、段・手順・種類の固定の語の失敗を返す。

1. 段のすべてのパイプラインを作る
2. バッファを確保し、入力を書き込む
3. 1 つの記録先に、段を続けて `dispatch_ex` で積む（`offset` は 0）
4. 1 回の `submit` で投入し、`wait_blocking` で、全段の合計 10 秒を上限に待ち、`poll` が `Complete` であることを確かめる
5. 段の出力をすべて `download_blocking` で読む（段の間では読まない）

Metal の試験は、`metal_flow_device_tests`・`metal_batch_topk_device_tests` の device の部分が `MetalDeviceProvider` とカーネルの供給を渡して、この本体で流す。CUDA の試験は、`cuda_cudac_flow_device_tests`（[cuda-cudac-flow](cuda-cudac-flow.md)）の device の部分が `CudaDeviceProvider` と CUDA C のカーネルを渡して、同じ本体で流す。

待ちの失敗（時間切れを含む）では、投入が終わる前に `free` を呼ぶことがある。本体は投入の終わりを待ち直さず、使っている投入が終わるまで解放を保留する背後実装の `free` の動きに頼る。Metal の背後実装は使っている投入の組（`in_flight`）、CUDA の背後実装は使った投入の通し番号の組（`uses`。dispatch が束縛したバッファにも付く）を照らし、終わっていなければ解放の保留の一覧に置く。

device に触らない試験（`dispatch_flow::pure_tests`）は、`StubDevice` に host で計算する dispatch を足した試験用の device で流す。

| 試験 | 照らす値 |
| ---- | -------- |
| `the_flow_chains_the_stages_through_shared_buffers_in_one_submit` | 3 段の出力が前の段の出力から計算した値で、控えの照らしが束縛・定数・使い回すバッファの数 2 で通る。投入は 1 回 |
| `the_batch_passes_the_scores_buffer_to_the_second_stage` | 得点・候補の値・候補の番号と、控えの照らしが使い回すバッファの数 1 で通ること。投入は 1 回 |
| `the_single_stage_returns_its_output` | 1 段だけの出力と控え |
| `every_failure_names_its_step_and_frees_the_buffers` | compute の口が無いとき、パイプライン・確保・書き込み・記録・投入・待ち・`poll`・読み出しの失敗と、読み出したバイト列が短いときのそれぞれ（15 通り）で、失敗の段・手順・種類と、解放されずに残るバッファが 0 であること |
| `the_flow_does_not_depend_on_a_backend` | 本体のソースに、`dispatch_flow_cases` のほかの crate の中の module・背後実装の種類・条件付きのコンパイルの字句が無い |

## 2 つのフローの共通の入力・参照・判定

`dispatch_flow_cases`（`crates/contract/src/dispatch_flow_cases.rs`）は、device に触らない部品を持つ。device の試験は、ここで作った入力を `dispatch_flow` に渡し、戻った出力をここの判定に渡す。

| 部品 | 内容 |
| ---- | ---- |
| `addend`・`flow_reference` | 加算の第 2 項と、GEMM・加算・Relu の CPU の参照（`FlowOutputs`） |
| `Scale`・`SMALL`・`LARGE`・`generate_inputs`・`reference_scores` | バッチの規模、クエリと文書の入力、得点の CPU の参照 |
| `scores_launch`・`topk_launch` | 得点と部分 Top-k の起動の形（配置・定数・threadgroup の数・スレッド数） |
| `merge_candidates` | 候補の枠の併合。有限でない値と番兵の番号を外し、値の降順・同じ値は番号の昇順に `k` 件 |
| `stage_verdict`・`flow_verdict`・`batch_verdict` | 出力を CPU の参照と比べた判定。比べの行と出力の行を標準出力に出す |
| `output_line` | 出力 1 つの行 `output <名前> len=<要素数> bytes=<バイト数> sha256=<64 桁>`。sha256 は要素をリトルエンディアンで並べたバイト列の値 |

標準出力の比べの行は、GEMM→加算→Relu が段ごとに `flow=a shape=<形状> stage=<段> len=… max_abs_diff=… verdict=…`、バッチが `flow=b scale=<N:D:Q> k=… scores_max_abs_diff=… topk_matched=… verdict=…`。

判定の試験（`dispatch_flow_cases::pure_tests`）:

| 試験 | 照らす値 |
| ---- | -------- |
| `flow_verdict_needs_every_stage_to_match` | 3 段とも参照どおりなら一致。どれか 1 段の値が違うか、長さが足りなければ不一致 |
| `batch_verdict_needs_the_scores_and_every_query_to_match` | 得点と全クエリの上位が合えば一致。得点だけが違う・1 クエリの候補の番号だけが違う・候補や得点が足りない、のどれでも不一致 |
| `flow_reference_is_ascending_mul_add_then_add_then_relu` | GEMM は `k` の昇順の `mul_add`、加算は和、Relu は正の値をそのまま・それ以外（NaN・`-0.0` を含む）を `+0.0`。長さが合わなければ失敗 |
| `output_lines_hash_the_little_endian_words` | `output` の行の形と sha256 |
| `the_cases_do_not_depend_on_a_backend` | この module のソースに、crate の中のほかの module・背後実装の種類・条件付きのコンパイルの字句が無い |

## device の要る試験

どれも `#[ignore = "touches the Metal device; run only in a dedicated device session"]` 付き。出力の比べ方は [metal-kernel-accept](metal-kernel-accept.md) の試験と同じ関数で、出力と呼び出しの両方が期待と合うときだけ通る。標準出力には、出力の比べの行と（段が 1 つの試験を除いて）`output` の行に加えて、出力が一致したときだけ `calls allocations=<数> dispatches=<数> submits=<数> constant_slots=<段ごとの slot>` の行を出す。`allocations` は先頭と末尾の 1 件ずつを含まない。どの試験も `submits=1` になる。定数の値とハンドルの識別子は出さない。

| module | 試験 | 照らす値 |
| ------ | ---- | -------- |
| `metal_flow_device_tests::device::bindings` | `flow_sq512_passes_constants_by_slot_without_allocating`・`flow_sq2048_passes_constants_by_slot_without_allocating`・`flow_odd_passes_constants_by_slot_without_allocating` | 3 段の出力が CPU の参照と一致し、3 件の dispatch が上の表のとおりで、フローの確保がバッファ 6 つだけ |
| 同上 | `gemm_sq512_accepts_four_constants_in_reverse_slot_order` | 定数 4 個を slot の降順に渡した GEMM の出力が CPU の参照と一致し、フローの確保がバッファ 3 つだけ |
| `metal_batch_topk_device_tests::device::bindings` | `batch_small_passes_one_constant_per_stage_without_allocating`・`batch_large_passes_one_constant_per_stage_without_allocating` | 得点と部分 Top-k が CPU の参照と一致し、2 件の dispatch が上の表のとおりで、フローの確保がバッファ 5 つだけ |

受ける環境変数は [metal-kernel-accept](metal-kernel-accept.md) の同じファイルの試験と同じ。流し方:

```bash
cargo test --release -p fandhe-silicon-contract \
  --features backend-metal,native-blocking-wait,test-support \
  --lib device::bindings -- --ignored --test-threads=1 --nocapture
```

macOS で 6 件が流れる。

## 確かめ方

device に触らない試験:

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait,test-support \
  --lib -- dispatch_call_probe dispatch_flow metal_flow_device_tests::pure_tests metal_batch_topk_device_tests::pure_tests
```

device の要る試験の型検査（macOS でなくてもよい）:

```bash
cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin \
  --features backend-metal,native-blocking-wait,test-support --lib --tests -- -D warnings
```

CUDA の feature だけでも、共通の本体と共通の部品の試験が流れる:

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support \
  --lib -- dispatch_call_probe dispatch_flow cuda_cudac_flow_device_tests::pure_tests
```

## 段の表

| 段 | 内容 | 所在 |
| -- | ---- | ---- |
| 束縛・定数の渡し方の試験 | 呼び出しの控えと照らし、期待の表、device の要る試験 | 上の「束縛・定数の渡し方の試験」「device の要る試験」 |
| 2 つのフローの共通の本体 | 背後実装の選択とカーネルの供給を受ける本体と、device に触らない試験 | 上の「2 つのフローの共通の本体」 |
| Metal の試験の載せ替え | `metal_flow_device_tests`・`metal_batch_topk_device_tests` の device の部分を共通の本体で流す | 同上と「device の要る試験」 |
| 2 つのフローの共通の入力・参照・判定 | Metal の 2 つのファイルの純粋な部品を 1 つの module に移す | 上の「2 つのフローの共通の入力・参照・判定」 |
| CUDA の試験の載せ替え | `cuda_cudac_flow_device_tests` の device の部分を共通の本体と共通の判定で流す | 上の「2 つのフローの共通の本体」と [cuda-cudac-flow](cuda-cudac-flow.md) |
