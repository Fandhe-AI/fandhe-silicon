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

- 仕込みは 1 件で、仕込み済みなら最初の説明を保つ。常に `Ok` を返す。
- 確定した投入が仕込みを取る。確定の前に拒んだ投入は取らず、仕込みは残る。
- 取った投入は、群が終わるまで `Pending`、終わったら失敗になる。device のロストの印は立たず、使用中のバッファは群が終わるまで保つ。
- `wait_blocking` は `BackendFailure`（`op` は `wait_blocking`、説明は渡した文字列）を返す。期限なしの待ちも期限付きの待ちも同じ。
- 回収の後も、`poll` は `Lost`、`poll_ex` は `RuntimeError`。`gpu_timing` は `Unavailable`、`on_complete` は `Lost` で呼ぶ。
- ほかの投入の状態は変わらない。実際に `Error` で終わった投入の説明は `the submission ended with an error` のまま。

## 確かめ方

```text
cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection,native-blocking-wait --lib armed
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | 仕込みと、失敗の説明を `wait_blocking` に載せる実装・単体試験 | #4096 |
