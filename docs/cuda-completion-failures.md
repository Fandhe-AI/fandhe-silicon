# CUDA の背後実装の完了不明の模擬（TASK-292）の所在と本リポの現状

TASK-292 の作業のうち、CUDA の実機の queue に完了不明の差し込みを被せ、`wait_blocking` の `Timeout` と、100 ミリ秒以上たった後の `poll_ex` の `Unknown` を、
ほかの失敗の値と戻り値だけで区別できることを照らす試験の所在と、本リポで観測できる事実を置く。
同じファイルに置く、完了不明の投入を自動で投入し直さないことの試験（TASK-356 のポインタ）もここに書く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-292。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| デコレータ | `crates/core/src/fault/decorator.rs` の `FaultInjecting`・`FaultScript::CompletionUnknown`（`wait_blocking_with`・`poll_ex_with`） | `git grep -n "CompletionUnknown" -- crates/core/src/fault/decorator.rs` |
| 門 | [cuda-fault-gate](cuda-fault-gate.md) | 同左 |
| `wait_blocking` | [cuda-wait-blocking](cuda-wait-blocking.md) | 同左 |
| 能力不足の模擬 | [cuda-capability-insufficient](cuda-capability-insufficient.md) | 同左 |
| sticky error | `crates/contract/src/backend_cuda.rs` の module の rustdoc | `git grep -n "sticky error を受けた後は" -- crates/contract/src/backend_cuda.rs` |
| 試験 | `crates/contract/tests/backend_cuda_completion_failures.rs` | 下の「device の要る試験（2/8・3/8）」 |

## device の要る試験（2/8・3/8）

公開の口（`Device::queue`・`Device::memory`・`Device::fault_hooks`）と、デコレータの `wait_blocking_with`・`poll_ex_with`・`create_pipeline_with` を呼ぶ統合の試験。
どの試験も本体を別のスレッドで流し、30 秒で打ち切る。経過時間は下限（100 ミリ秒以上）だけを照らし、上限は打ち切りだけが担う。
実機に投入した作業は、どの試験も終わりまでに本物の queue で完了まで待つ（1 本目はロストの前、2 本目は門を開けた後）。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `a_completion_unknown_wait_is_distinct_from_the_other_failures_over_the_cuda_device` | 空の投入を完了まで待った後、筋書き `PassThrough`・`CompletionUnknown` で `wait_blocking(token, Some(100ms))` を呼ぶ。能力不足の模擬の生成、筋書き `RuntimeError` の `poll_ex`、初期化の失敗の差し込みの `request`、模擬のロストの後の `allocate`・`poll_ex` を呼ぶ | `PassThrough` は内側を 1 回呼んで `Ok(())`。`CompletionUnknown` は内側を 0 回呼んで `Err(Timeout)`。`Timeout` は能力不足・初期化の失敗・ロストの値と等しくなく、種類は順に `CompletionUnknown`・`Capability`・`Initialization`・`Runtime`・`DeviceLost`（`poll_ex` の `RuntimeError`・`Lost` の種類を含む）で互いに異なる |
| `a_completion_unknown_poll_ex_stays_unknown_after_the_wait_limit_over_the_cuda_device` | `arm_gate` で止めた空の投入に、筋書き `PassThrough`・`CompletionUnknown` で `poll_ex` を投入の直後と 100 ミリ秒以上たった後に呼ぶ。門を開けて `wait_blocking(token, None)` の後にも呼ぶ | `CompletionUnknown` は直後も 100 ミリ秒以上たった後も内側を 0 回呼んで `Unknown`（種類は `CompletionUnknown`、`Pending`・`Complete` と異なる）。`PassThrough` は直後は `Pending`、100 ミリ秒以上たった後は `Pending` か `Complete`（門が一定の時間で自動に開くため、どちらかだけとは照らさない）で、門を開けて完了を待つと `Complete`。`CompletionUnknown` は内側が完了した後も `Unknown` |
| `a_plain_submit_over_unknown_completion_is_not_retried_over_the_cuda_device` | 筋書き `CompletionUnknown` の `submit_with` で空の投入を 1 回流し、`poll_ex` を 2 回呼ぶ。その後、差し込みを通さずに空の投入を 1 つ足す | `poll_ex` は 2 回とも `Unknown`。その前後で `submit_call_count()` は 1。足した投入の通し番号は、前の投入の 1 つ後 |

| 項目 | 値 |
| ---- | -- |
| ファイル | `crates/contract/tests/backend_cuda_completion_failures.rs` |
| `required-features` | `backend-cuda`・`fault-injection`・`native-blocking-wait`（`crates/contract/Cargo.toml` の `[[test]]`） |
| `#[ignore]` | `requires a CUDA device` |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait --test backend_cuda_completion_failures
```

device の無い環境では 3 件が `ignored` と数えられる。device のある環境では `-- --ignored` を付けて流す。

## 実装の側の rustdoc（5/8）

`crates/contract/src/backend_cuda.rs` の module の rustdoc に、sticky error を受けた後の振る舞いを 1 文足した。
示すのは既存の試験 `after_a_sticky_error_every_operation_returns_device_lost` の範囲で、ロストの前に投入して門で止めていた印の `wait_blocking`（`DeviceLost`）・`poll`（`Lost`）・登録済みの完了の callback（`Lost`）と、`allocate`・`upload`・`download_blocking`・`create_pipeline`・`submit`（`DeviceLost`）。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 2/8・3/8 | 完了不明の `Timeout` と 100 ミリ秒以上たった後の `Unknown` の device の要る試験を ignore 付きで足す | #4159・#4160 |
| 5/8 | 実装の側の rustdoc | #4162 |
