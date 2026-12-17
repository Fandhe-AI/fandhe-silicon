# パイプラインの作成の仕事と取り消しの口（TASK-1708）

パイプラインの作成を所有の値の仕事にする型の所在と、本リポの現状の事実を置く頁。
private spec 側の記録に従う（ポインタのみ）。

## 所在

- `crates/core/src/pipeline_build.rs`。公開のパスは `fandhe_silicon_core::pipeline_build`（feature の条件なし）
- 基盤はスレッドを起こさず、完了のコールバックも持たない

## 公開の名前

| 名前 | 内容 |
| ---- | ---- |
| `PipelineBuild` | 作成の仕事。入力と配置の写し・取り消しの印・背後実装の仕事の箱を持つ。`Clone` は持たない。native では `Send` |
| `PipelineBuild::run(self)` | 呼んだスレッドで作成を 1 回行う。値を消費するので 2 回は書けない |
| `PipelineBuild::canceller(&self)` | `PipelineBuildCanceller` を返す |
| `PipelineBuildCanceller` | 取り消しの口。`Clone`。`cancel(&self)` は印を立てるだけで、何度呼んでも 1 回と同じ。native では `Send + Sync` |
| `PipelineBuildError` | `#[non_exhaustive]`。`Failed(ContractError)`・`Cancelled(CancelCause)`。`source()` は `Failed` のときだけ中のエラーを返す |
| `CancelCause` | `#[non_exhaustive]`。`Requested`・`DeviceLost { generation }` |
| `__BackendBuildJob`・`__BackendBuildJobBox`・`PipelineBuild::__backend_new` | `#[doc(hidden)]`。背後実装向けの口 |

`Display` は `pipeline build failed`・`pipeline build cancelled by request`・`pipeline build cancelled by device loss (generation N)`。

## 入力の写し

`__backend_new` は `PipelineInput` の 10 variant の全部と `BindingLayout` の `slots` を所有の値へ写す。
確保は `try_reserve_exact` の後に写し、失敗は `ContractError::AllocationFailed` で返る
（要素数 × 要素の大きさ。あふれは `u64::MAX`）。

## `run` の順

1. device がロストしていれば `Cancelled(DeviceLost { generation })`。作成を呼ばない
2. 取り消しの印が立っていれば `Cancelled(Requested)`。作成を呼ばない
3. include の探索先の借用の列を組む。確保の失敗は `Failed(AllocationFailed)`
4. 作成を 1 回呼ぶ
5. 戻った後に、ロスト → 作成が返した `ContractError::DeviceLost` → 取り消しの印の順で照らし、最初に当たったものを原因にする
6. 原因があれば `Cancelled(原因)`。作成が `Ok` なら、作った物を `discard` に 1 回渡す。原因が無ければ `Ok` か `Failed(e)`（`e` は変えない）

`Cancelled(DeviceLost { .. })` は、`cancel` を呼んでいなくても device のロストに当たれば返りうる。
`run` が戻った後の `cancel` は何も変えない。`run` せずに落とすと、作成も `discard` も呼ばずに写しと箱を手放す。

## この段の試験

- `crates/core/src/pipeline_build.rs` の単体試験: 確保の失敗の値、10 variant の写しを借用へ戻したときの一致、`run` の順（create・discard の回数と引数を数える mock で、作成前のロスト・取り消し、作成後のロスト・`DeviceLost`・取り消し、`Failed` の素通し、`Ok` で原因なしなら discard しないこと）
- 同ファイルの doctest: 複製した口からの `cancel` と `Cancelled(Requested)`、ロストでの `Cancelled(DeviceLost { .. })`、`Send` の確かめ、`run` の 2 回目が書けないこと

## 確かめ方

```bash
cargo test -p fandhe-silicon-core --lib pipeline_build
cargo test -p fandhe-silicon-core --doc pipeline_build
```

## 完了と失敗の試験

`crates/core/tests/pipeline_build_job.rs`。feature なしで、外の crate から `PipelineBuild` を組んで走らせる。

| 試験 | 確かめること |
| ---- | ------------ |
| `starting_does_not_create` | 仕事を組んだだけでは作成を呼ばない |
| `completed_build_returns_the_created_pipeline` | 作成が返したパイプラインがそのまま返る。作成は 1 回で、`discard` は呼ばれず、箱は 1 回落ちる |
| `failed_build_returns_the_same_error` | 作成が返した 5 種類の `ContractError` が、`Failed` の中で同じ値のまま返る |
| `run_uses_copies_after_the_originals_are_dropped` | 10 variant のそれぞれで、元の入力と配置を落とした後の `run` が同じ中身を作成へ渡す |
| `failure_of_one_build_does_not_affect_another` | 片方の仕事が失敗しても、もう片方は完了する |
| `create_runs_on_the_thread_that_calls_run` | 作成は `run` を呼んだスレッドで走る（wasm32 では外す） |
| `display_and_source_of_each_error` | `Display` の全体と、`source()` が `Failed` のときだけ中のエラーを返すこと |

```bash
cargo test -p fandhe-silicon-core --test pipeline_build_job
```

## 取り消しの試験

同じ `crates/core/tests/pipeline_build_job.rs`。作成・`discard`・箱の破棄を、起きた順の列の全体で照らす。

| 試験 | 確かめること |
| ---- | ------------ |
| `cancel_before_run_skips_create` | `run` の前の `cancel` は `Cancelled(Requested)` になり、作成を呼ばない |
| `cancel_during_create_discards_the_created_pipeline` | 作成の途中の `cancel` は `Cancelled(Requested)` になる。作った物は `discard` に 1 回渡り、箱はその後に落ちる |
| `cancel_during_failing_create_reports_the_request` | 途中の `cancel` の後に作成が失敗しても `Cancelled(Requested)`。`discard` は呼ばれない |
| `cancel_after_run_returned_changes_nothing` | `run` が戻った後の `cancel` で `discard` は呼ばれない |
| `cloned_and_repeated_cancel_equal_one_cancel` | 複製した口からの `cancel` と 2 回の `cancel` は 1 回と同じ（`run` の前・作成の途中） |
| `loss_before_run_cancels_without_request` | `cancel` を呼ばなくても、`run` の前のロストは `Cancelled(DeviceLost { generation })` になり、作成を呼ばない |
| `loss_during_create_discards_the_created_pipeline` | 作成の途中のロストは `Cancelled(DeviceLost { .. })` になる。作った物は `discard` に 1 回渡り、箱はその後に落ちる |
| `loss_during_failing_create_reports_the_loss` | 途中のロストの後に作成がほかのエラーを返しても `Cancelled(DeviceLost { .. })` |
| `device_lost_error_from_create_is_a_cancellation` | 作成が返した `ContractError::DeviceLost` は、同じ世代の `Cancelled(DeviceLost { generation })` になる |
| `loss_takes_priority_over_a_request` | ロストと `cancel` の両方があるときの原因はロスト（`run` の前・作成の途中） |
| `dropping_without_run_only_drops_the_job` | `run` せずに落とすと、作成も `discard` も呼ばず、箱が 1 回落ちる |
| `cancelling_one_build_does_not_affect_others` | 1 つの仕事を取り消しても、先に完了した仕事の物は `discard` に渡らず、後の仕事は完了する |

## 作成の開始と並列の数

`ComputeOps`（`crates/core/src/execution/compute.rs`）の既定の本体つきの method が 2 つある。

- `begin_create_pipeline`: 既定は `UnsupportedExtensionDefault { op: "begin_create_pipeline" }` を返し、`create_pipeline` を呼ばない。上書きした実装は作成を呼ばずに `PipelineBuild` を返し、結果は `PipelineBuild::run` が返す。
- `build_parallelism`: 同時に走らせられる作成の仕事の数。既定は 1（直列）。

包みの `ScopedDevice` は 2 つを中の口へ転送する。口が無いときは、前者が `Unsupported`、後者が 1 を返す。開始の `Err` は範囲へ写り、仕事の `run` の失敗は写らない。

`crates/core/tests/compute_begin_create.rs` の試験。

| 試験 | 確かめること |
| ---- | ------------ |
| `default_bodies_refuse_and_report_one` | 必須の 3 つだけの実装で、開始は `UnsupportedExtensionDefault`、並列の数は 1。作成は呼ばれない |
| `all_outcomes_are_reachable_through_dyn` | `dyn ComputeOps` から開始した仕事の `run` が、完了・`Failed`・`Cancelled(Requested)`・`Cancelled(DeviceLost)` を返す |
| `sync_and_started_creation_report_the_same_error` | 同期の作成の `Err(e)` と、開始した仕事の `Failed(e)` が同じ値 |
| `starting_on_a_lost_device_fails` | ロストした device の開始は `Err(DeviceLost)`。仕事は組まれない |
| `overridden_parallelism_is_returned` | 上書きした並列の数が返る |

包みの側は `scoped_device_forward`（転送・値・口が無いときの値）と `scoped_device_scopes`（`a_failed_build_run_is_not_copied`）が確かめる。

```bash
cargo test -p fandhe-silicon-core --test compute_begin_create
cargo test -p fandhe-silicon-core --test scoped_device_forward --test scoped_device_scopes --all-features
```
