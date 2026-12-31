# 加速構造の作成と非対応の返しを模擬するスタブの所在（TASK-685）

## 所在

| 項目 | 内容 |
| ---- | ---- |
| 実装 | `crates/core/src/fault/ray_tracing.rs` |
| 公開のパス | `fandhe_silicon_core::fault::ray_tracing::{PrepareCallback, RayTracingSupport, StubRayTracing}` |
| feature の条件 | `fault-injection` |

## 動き

背後実装も `Device` も使わない模擬で、`Capabilities` と `FaultHooks` を実装する。

### 作成と解放

- `create_blas` と `create_tlas` は、模擬のロスト（`DeviceLost`）、種類による不在（`Unsupported`）の順に照らし、次に引数の照らしの代わりの `check_arguments` を呼ぶ。ロストか不在なら呼ばない。`check_arguments` の `Err` はそのまま返す。その後、`QueryFailed` は `CapabilityInsufficient` を返す。
- 識別子は BLAS と TLAS で共通の連番で、1 から数え、使い回さない。尽きたら `BackendFailure`。
- `create_tlas` は空の槽を `max_instances` 個持つ値を返し、確保できなければ `AllocationFailed`。上限は照らさない。
- 失敗した作成は、数も識別子も変えない。
- `free_blas` は、別の device・別の世代・知らない識別子の handle には何もしない。圧縮の準備を待っている BLAS では、その callback に `InvalidArgument` を渡してから戻る。模擬のロストの後も、ほかの呼び出しが `DeviceLost` を渡すより先に解放すれば同じ値を渡す。
- `created_count` は、解放していない BLAS の数と、作った TLAS の数の和。TLAS は落としても減らない。

### 圧縮の準備

構築の投入と GPU の終わりは、呼ぶ側が `submit_build`（または `submit_build_with`）・`end_build` で起こして模擬する。

| 口 | 動き |
| ---- | ---- |
| `submit_build` | 前の構築の結果と準備を消す。その BLAS の準備を待つ callback には、この呼び出しの中で `InvalidArgument` を渡す。続けて、ほかの BLAS の待ちを駆動する。`Err` を返すときも駆動する |
| `submit_build_with` | 引数の照らしの代わりの `check_arguments` を受ける `submit_build`。照らす順は、模擬のロスト、種類による不在、handle、`check_arguments`、模擬のロストの照らし直し、記録。`check_arguments` は handle の照らしまで通ったときだけ、錠の外で 1 回呼び、通った後に模擬のロストと handle を照らし直す。`Err` はそのまま返す。`check_arguments` の間にロストが起きて通ったときは `DeviceLost` を返し、待つ callback にも `DeviceLost` を渡す。どちらの断りも構築を記録せず、前の結果と圧縮の準備を消さない。駆動は `submit_build` と同じで、`submit_build` はこれを常に `Ok` の関数で呼ぶ |
| `end_build` | 最後の構築の結果（圧縮後の大きさかエラー）を覚える。callback は呼ばない。終わっていない構築が無ければ `InvalidArgument` |
| `prepare_compaction` | 断るときと、構築が終わっているときは、その場で callback を呼ぶ。ほかは、駆動・取り消し・手放しの口を待つ |
| `ready_for_compaction` | 準備が完了したときだけ `Ok(true)`。状態を変えず、callback も呼ばない。`Ok(())` を受けた callback が同じ BLAS をすぐに問い合わせた場合も、それまでにその BLAS の作り直し・解放と模擬のロストが無ければ `Ok(true)` |
| `poll`・`poll_ex`・`submit`・`allocate`・`wait_blocking` | 駆動する口。構築が終わった準備の callback を、呼んだスレッドで、戻る前に呼ぶ。模擬のロストの後は、待つ callback の全部に `DeviceLost` を渡す |
| `compact` | 準備が完了した BLAS から、新しい BLAS を返す。元は変えない。完了していなければ `InvalidArgument` |

- `wait_blocking` は feature `native-blocking-wait` を有効にしたビルドだけにある。`submit` は加速構造の構築を含まない投入の模擬で、`allocate` は何も確保しない。
- `prepare_compaction` に渡した callback は、`prepare_compaction`・駆動する口（`submit_build`・`submit_build_with` を含む）・`free_blas`・`destroy`・`Drop` のどれかから呼ばれる場合、実行が 1 度になる。その時点でスタブは内部の錠を持たないので、callback からスタブの口を呼べる。
- 照らす順は、模擬のロスト（`DeviceLost`）、種類による不在（`Unsupported`）、handle（別の device は `DeviceMismatch`、知らない識別子と別の世代は `InvalidArgument`）、段階の不足（`CapabilityInsufficient`）、状態。段階を照らすのは `prepare_compaction` と `ready_for_compaction` だけ。`QueryFailed` は BLAS を払い出さないので、公開の口から呼ぶと handle のエラーが先に返る。
- `WithoutCompaction`・`NotSupported`・`NotEnabled`・`SameGpuVulkan` では、圧縮の口が `Unsupported` を返す。`submit_build`・`end_build` は、種類による不在（`NotSupported`・`NotEnabled`・`SameGpuVulkan`）を断る。
- `prepare_compaction` が受け付けるのは、準備を始めていない BLAS のうち、圧縮を許して作り、構築を投入したものに限る。ほか（`compact` で作った BLAS を含む）は `InvalidArgument`。
- `end_build` にエラーを渡した構築では callback がそのエラーを受け、大きさ 0 を渡した構築では `BackendFailure` を受ける。次の `submit_build` より前に `prepare_compaction` を呼び直しても、結果は変わらない。

### 破棄と `Drop`

準備を待つ callback は、スタブを手放すときに呼び切る。

| 手放し方 | callback に渡す値 |
| ---- | ---- |
| `destroy` | 全部に `DeviceLost`。構築が終わっているものも同じ |
| 模擬のロストの後の `Drop` | 全部に `DeviceLost` |
| ほかの `Drop` | 終わった構築は、その結果（`Ok(())` かエラー）。`end_build` を呼んでいない構築は、成功で終わったと模擬して `Ok(())` |

### 問合せ

| 種類 | 作成の 4 つの鍵 | 圧縮の 2 つの鍵 | `blas.rs:handle:189` | 作成 |
| ---- | ---- | ---- | ---- | ---- |
| `Available` | 使える | 使える | 非対応（`NotSupported`） | 作る |
| `WithoutCompaction` | 使える | 非対応（`NotSupported`） | 同左 | 作る |
| `NotSupported` | 非対応（`NotSupported`、根拠 `RuntimeApi`） | 同左 | 非対応（`NotSupported`） | `Unsupported` |
| `NotEnabled` | 使える | 使える | 非対応（`NotSupported`） | `Unsupported` |
| `SameGpuVulkan` | 非対応（`ProvidedBySameGpu { Vulkan }`） | 同左 | 非対応（`NotSupported`） | `Unsupported` |
| `QueryFailed` | `S0`（理由・根拠なし） | 同左 | 同左 | `CapabilityInsufficient` |

- 鍵は `api:wgpu/src/api/` で始まる。作成の 4 つは `blas.rs:new:82`・`blas.rs:set_blas:95`・`device.rs:create_blas:754`・`device.rs:create_tlas:777`、圧縮の 2 つは `blas.rs:prepare_compaction_async:327`・`blas.rs:ready_for_compaction:337`。
- 「使える」は段階 `S2`・根拠 `RuntimeApi`。ほかの鍵は `UNLISTED_FEATURE_QUERY`。
- `limits` は 3 項目とも 0。
- `CapabilityInsufficient` の `feature` は呼んだ口の鍵、`required` は `S2`、`actual` は `S0`。圧縮の準備は callback にその場で渡し、問合せは `Err` で返す。

### 故障の差し込み

`simulate_device_lost` だけを受け、ほかの口は既定の実装のまま。

## 試験

| ファイル | 内容 |
| -------- | ---- |
| `crates/core/tests/ray_tracing_stub.rs` | 作成と解放・スタブの BLAS を指すインスタンス・種類ごとの問合せの値・作れない種類の返し・照らしの順・`QueryFailed` の問合せの値と断り |
| `crates/core/tests/ray_tracing_stub_compaction.rs` | 圧縮の準備の順・callback の回数と値・問合せの値・handle の照らし・模擬のロスト・圧縮できない種類・圧縮・駆動する口と呼ぶスレッド・`destroy` と `Drop` |
| `crates/core/tests/ray_tracing_stub_descriptors.rs` | 作成と構築の記述の検査（TASK-2085）をつないだ断りと状態の不変・`submit_build_with` の照らす順と呼び出し・引数の照らしの間のロスト・圧縮を許さない BLAS の準備の断り・最大数の位置の槽・スタブの BLAS を指すインスタンスの照らし |
| `crates/core/src/fault/ray_tracing.rs`（単体試験） | 識別子と構築の番号が尽きたときの返し・引数の照らしの間のロストで記録が変わらないこと・圧縮を許すかの値の保持・`QueryFailed` の圧縮の準備と問合せの断り、識別子を進めないこと |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --features fault-injection --test ray_tracing_stub
cargo test -p fandhe-silicon-core --features fault-injection --test ray_tracing_stub_compaction
cargo test -p fandhe-silicon-core --features fault-injection --test ray_tracing_stub_descriptors
cargo test -p fandhe-silicon-core --features fault-injection --lib fault::ray_tracing
cargo test -p fandhe-silicon-core --features fault-injection,native-blocking-wait --test ray_tracing_stub_compaction
make verify
```

## 完了の条件の確かめ（TASK-685 の 6/6）

private spec 側の記録に従う（ポインタのみ）。
時点のコミット: `35787cfb9bed7a9263609d290d1d52cb886c3756`。手元の確かめは、このコミットの作業木で、Linux で流した。

| 段 | PR | squash |
| -- | -- | ------ |
| 2/6 | #23497 | `48ac144b` |
| 3/6 | #23512 | `91a46001` |
| 4/6 | #23524 | `2a18a5ec` |

1/6・5/6 の PR は無い。試験は 2/6〜4/6 に入っている。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 段の squash が時点のコミットにある | 出力 (1) | 終了コードはどれも 0 |
| (2) | 試験 | 出力 (2) | 35 本（`ray_tracing_stub` 13・`ray_tracing_stub_compaction` 16・単体試験 6）。どれも 0 failed・0 ignored |
| (3) | 下の操作と試験の対応の表の試験 | 表の試験の名前を、出力 (2) を流した際の試験ごとの行と照らす | 35 本の名前がすべて表にあり、すべて ok |
| (4) | 公開面 | 出力 (3) | `wgpu_type_refs_total=0`・`wgpu_other_refs_total=0`・`webgpu_names_total=0` |
| (5) | 依存と CI の設定 | 3 つの squash の親との差と、`make deps-check`（出力 (4)） | 差は `crates/core/Cargo.toml` の `[[test]]` の宣言 2 件だけで、依存の行と CI の設定の差は無い。終了コード 0 |
| (6) | unsafe | 3 つの squash の親との `crates` の差の `unsafe` を含む行と、`crates/core/src/lib.rs` の属性（出力 (5)） | 増減は無い。`forbid(unsafe_code)` がある |
| (7) | 公開の口の範囲 | 3 つの squash の親との `src` の差のファイルと、`fault` の module の条件（出力 (6)） | 差は `fault` の 2 ファイルだけで、`fault` は feature `fault-injection` の裏 |
| (8) | `BlasHandle` の公開の関数 | 出力 (7) | 4 つで、どれも `#[doc(hidden)]`。番地を返す関数は無い |
| (9) | 全体の検査 | 出力 (8) | 終了コードはどれも 0 |

操作と試験の対応（「単体」は `crates/core/src/fault/ray_tracing.rs`、ほかは `crates/core/tests/ray_tracing_stub*.rs`）:

| 対象 | 試験 |
| ---- | ---- |
| 作成・解放・識別子・数 | `an_available_device_creates_and_frees`・`a_device_without_compaction_creates`・`dropping_a_tlas_keeps_the_count`・`a_successful_creation_checks_arguments_once_outside_the_lock`、単体 `exhausted_identifiers_are_an_error_without_side_effects` |
| スタブの BLAS を指す `TlasInstance`（`new`・`set_blas`） | `instances_point_at_blases_of_the_stub` |
| 種類ごとの問合せの値 | `the_answers_follow_the_kind`・`a_failed_capability_query_answers_s0_for_every_key` |
| 作れない種類の返し | `creation_is_refused_without_side_effects` |
| 照らす順 | `the_first_failing_check_wins`・`a_lost_device_refuses_every_kind_before_the_arguments`・`a_failed_capability_query_is_reported_after_the_arguments`・`a_failed_capability_query_checks_compaction_handles_first` |
| `QueryFailed` の断り | `a_failed_capability_query_refuses_creation_without_side_effects`、単体 `a_failed_capability_query_refuses_compaction_of_a_known_blas`・`a_failed_capability_query_keeps_the_identifiers` |
| 準備の順と問合せ | `ready_is_true_only_after_the_preparation_ends`・`the_callback_sees_a_ready_blas`・`a_finished_build_answers_at_once`・`one_poll_answers_every_waiting_blas` |
| 準備の断り | `a_blas_that_cannot_be_compacted_is_refused`・`preparing_twice_is_refused_and_keeps_the_first`、単体 `the_compaction_flag_is_kept_per_blas` |
| 作り直し・解放での取り消し | `a_new_build_or_a_release_cancels_the_wait`・`a_release_after_a_loss_answers_before_the_poll` |
| 構築の失敗と、構築の終わり | `a_failed_build_gives_the_same_error_each_time`・`a_build_ends_only_once`、単体 `exhausted_build_numbers_are_an_error_without_side_effects` |
| handle の照らし | `handles_are_checked_by_their_owner` |
| 模擬のロスト | `a_lost_device_answers_once`・`one_poll_after_a_loss_answers_every_waiting_blas` |
| 圧縮できない種類・構築の口の断り | `devices_without_compaction_refuse_both_calls`・`builds_are_refused_only_where_creation_is` |
| `compact` | `compaction_needs_a_ready_blas`、単体 `exhausted_identifiers_refuse_compaction_without_side_effects` |

出力 (1):

```text
$ for c in 48ac144b 91a46001 2a18a5ec; do git merge-base --is-ancestor $c 35787cfb; echo "$c exit=$?"; done
48ac144b exit=0
91a46001 exit=0
2a18a5ec exit=0
```

出力 (2)（`running` と `test result:` の行。`finished in` から後は省く）:

```text
$ cargo test -p fandhe-silicon-core --features fault-injection --test ray_tracing_stub
running 13 tests
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-core --features fault-injection --test ray_tracing_stub_compaction
running 16 tests
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-core --features fault-injection --lib fault::ray_tracing
running 6 tests
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 598 filtered out
```

出力 (3)（`record:` と `ok:` の行）:

```text
$ make public-api-check
record: commit=35787cfb9bed7a9263609d290d1d52cb886c3756 documents=10 public_items_total=40496 wgpu_type_refs_total=0 wgpu_other_refs_total=0
ok: 10 public API document(s) checked, no wgpu-family references
$ make public-api-webgpu-check
record: commit=35787cfb9bed7a9263609d290d1d52cb886c3756 documents=2 public_items_total=10673 public_functions_total=1805 blocking_wait_names_total=0 pipeline_create_functions_total=9 pipeline_input_checked=1 pipeline_input_violations_total=0 interop_documents=2 ext_interop_checked=1 external_interop_items_total=0 semaphore_handle_defined=1 submit_wait_params_total=4 interop_violations_total=0 webgpu_names_total=0 submit_token_checked=1 submit_token_ops_total=25 submit_token_violations_total=0
ok: 2 public API document(s) checked, no blocking-wait names, pipeline input ok, ext-interop ok, submit token ops ok
```

出力 (4):

```text
$ for c in 48ac144b 91a46001 2a18a5ec; do echo "== $c"; git diff -U0 $c^ $c -- Cargo.lock deps-approved.toml Cargo.toml '*/Cargo.toml' .github | grep '^[+-]'; done
== 48ac144b
--- a/crates/core/Cargo.toml
+++ b/crates/core/Cargo.toml
+[[test]]
+name = "ray_tracing_stub"
+required-features = ["fault-injection"]
+
== 91a46001
--- a/crates/core/Cargo.toml
+++ b/crates/core/Cargo.toml
+[[test]]
+name = "ray_tracing_stub_compaction"
+required-features = ["fault-injection"]
+
== 2a18a5ec
$ make deps-check > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (5):

```text
$ for c in 48ac144b 91a46001 2a18a5ec; do echo "$c +$(git diff -U0 $c^ $c -- crates | grep '^+' | grep -v -e '^+++ ' -e 'forbid(unsafe_code)' | grep -c unsafe) -$(git diff -U0 $c^ $c -- crates | grep '^-' | grep -v -e '^--- ' -e 'forbid(unsafe_code)' | grep -c unsafe)"; done
48ac144b +0 -0
91a46001 +0 -0
2a18a5ec +0 -0
$ git grep -n 'forbid(unsafe_code)' -- crates/core/src/lib.rs
crates/core/src/lib.rs:73:#![forbid(unsafe_code)]
```

出力 (6):

```text
$ for c in 48ac144b 91a46001 2a18a5ec; do echo "== $c"; git diff --name-only $c^ $c -- 'crates/*/src/*'; done
== 48ac144b
crates/core/src/fault.rs
crates/core/src/fault/ray_tracing.rs
== 91a46001
crates/core/src/fault/ray_tracing.rs
== 2a18a5ec
crates/core/src/fault/ray_tracing.rs
$ grep -n -B1 '^pub mod fault;' crates/core/src/lib.rs
159-#[cfg(feature = "fault-injection")]
160:pub mod fault;
```

出力 (7):

```text
$ sed -n '/^impl BlasHandle {/,/^}/p' crates/core/src/ray_tracing.rs | grep -E 'doc\(hidden\)|pub fn'
    #[doc(hidden)]
    pub fn __backend_new(generation: u64, id: u64, device_id: u64) -> Self {
    #[doc(hidden)]
    pub fn __backend_generation(&self) -> u64 {
    #[doc(hidden)]
    pub fn __backend_id(&self) -> u64 {
    #[doc(hidden)]
    pub fn __backend_device_id(&self) -> u64 {
```

出力 (8)（各コマンドの終了コード）:

```text
make check exit=0
make verify exit=0
make deny exit=0
make deps-check exit=0
make wasm-verify exit=0
make public-name-check exit=0
make doctest-error-code-check exit=0
make public-api-check exit=0
make public-api-webgpu-check exit=0
```
