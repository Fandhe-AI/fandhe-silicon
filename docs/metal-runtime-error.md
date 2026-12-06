# Metal の背後実装の `simulate_runtime_error`（TASK-280）の所在と、本リポの現状の事実

feature `fault-injection` のビルドで、Metal の device が次に確定する投入 1 件を、説明つきの失敗にする仕込みの所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-280。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

確かめ方は `git grep -n "<名前>" -- crates/contract/src/backend_metal.rs`。

| 項目 | 事実 | 名前 |
| ---- | ---- | ---- |
| 仕込み | device の口と、投入済みの表の欄 | `FaultHooks::simulate_runtime_error`・`Submissions::arm_failure` |
| 確定 | 確定する投入が仕込みを取る | `commit_records`・`attach_armed_failure` |
| 失敗の記録 | 通し番号から説明への表と、完了を失敗に寄せる分類 | `failure_details`・`forced` |
| 待ちの戻り | 説明を `BackendFailure` に載せる | `wait_result`・`failure_detail_of` |
| 単体試験 | device に触らない | `an_armed_failure_is_pending_until_its_group_ends_then_fails` ほか |

## 現状の形

device に触らない単体試験で確かめている範囲（投入済みの表の遷移と `wait_result` の戻り）だけを書く。

- 仕込みは 1 件で、仕込み済みなら最初の説明を保つ。常に `Ok` を返す。
- 取った投入は、群が終わるまで `Pending`、終わったら失敗になる。
- `wait_result` は、説明のある投入に `BackendFailure`（`op` は `wait_blocking`、説明は渡した文字列）を返す。
- 説明の表は取り除く経路が無く、仕込みを取った投入の数だけ増える（試験用の feature の裏だけ）。
- ほかの投入の状態は変わらない。実際に `Error` で終わった投入の説明は `the submission ended with an error` のまま。

`wait_blocking`・`poll`・`poll_ex` の戻りは、節「device の要る試験（2/3）」の 3 本が Metal の device の上で照らす。確定の前に拒んだ投入が仕込みを取らないこと・`on_complete`・`gpu_timing` への結線は、本書の約束にしない。

## device の要る試験（2/3）

| 試験 | 照らす値 |
| ---- | -------- |
| `an_armed_runtime_error_fails_the_next_submission_with_its_description` | 仕込みの後の投入は、`wait_blocking` が上限なし・ありのどちらでも `BackendFailure`（`op` は `wait_blocking`、`backend` は Metal、説明は `injected`）で、`failure_class()` は `Runtime`。`poll` は `Lost`、`poll_ex` は `RuntimeError`。別の投入で回収を進めた後も、`poll` は `Lost`、`poll_ex` は `RuntimeError`、`wait_blocking` は同じ `BackendFailure` |
| `the_device_keeps_working_after_the_injected_failure` | 失敗の後も世代は変わらない。確保・書き込み・読み戻しの往復は値を保つ。新しい投入は `wait_blocking` が `Ok(())`、`poll` と `poll_ex` は `Complete` |
| `only_the_armed_submission_fails_among_three` | 投入 A・仕込み・投入 B・投入 C の順で、B だけが `BackendFailure`。A と C は `Ok(())` と `Complete` で、B の失敗の後も `Complete` のまま。B の `poll_ex` は `RuntimeError` |

- ファイル: `crates/contract/tests/backend_metal_runtime_error.rs`
- `required-features`: `backend-metal`・`fault-injection`・`native-blocking-wait`
- cfg: `target_os = "macos"`
- ignore の属性の理由: `touches the Metal device; run only in a dedicated device session`
- 本体の上限: 30 秒

## 確かめ方

```text
cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection,native-blocking-wait --lib armed
cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection,native-blocking-wait --test backend_metal_runtime_error
```

macOS で device の無い流しでは 3 件が ignored と数えられ、macOS 以外では 0 件になる。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | 仕込みと、失敗の説明を `wait_blocking` に載せる実装・単体試験 | #4096 |
| 2/3 | 差し込みで失敗にした投入の wait_blocking・poll・poll_ex の device の要る試験 | #4100 |
