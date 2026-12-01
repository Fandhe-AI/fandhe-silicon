# Metal の背後実装の dispatch の記録時の照らし（TASK-776）の所在と本リポの現状

TASK-776 の作業のうち、Metal の背後実装の `CommandQueue::dispatch_ex`（簡易版の `dispatch` と `dispatch_checked` から届く経路を含む）が記録の時点に `dispatch_dims` を照らす形と、記録の時点の拒否を確かめる試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-776。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 口 | `crates/contract/src/backend_metal.rs` の `impl CommandQueue for MetalDevice` の `dispatch_ex`。`dispatch` は上書きせず、共通の crate の既定の本体が `dispatch_ex` を呼ぶ。`dispatch_checked` も `dispatch_ex` を呼ぶ | `git grep -n -F -e "fn dispatch_ex(" -e "fn dispatch_checked(" -- crates/contract/src/backend_metal.rs` |
| `dispatch_dims` の照らし | 同じファイルの `check_dispatch_args`。`dispatch_ex` は上限に `limits().max_dispatch_dims` と同じ値を渡す | `git grep -n -F -e "fn check_dispatch_args(" -e "max_dispatch_dims: self.limits.max_dispatch_dims," -- crates/contract/src/backend_metal.rs` |
| 試験 | 同じファイルの `dispatch_check_tests` module。device に触らず、どの OS でも流れる | 下の「確かめ方」 |

## dispatch_dims の 0 と上限の照らし（1/3）

`check_dispatch_args` は、`dispatch_dims` のどれかの軸が 0 のときと、どれかの軸が上限を超えるときに `InvalidArgument` を返す。

| 入力 | 返す値 | 試験 |
| ---- | ------ | ---- |
| 各軸が上限ちょうどまで | 通る | `dispatch_dims_pass_up_to_the_limit_on_each_axis` |
| どれかの軸が 0 | `dispatch_dims contains zero`。上限を超える軸があっても、この文を返す | `dispatch_dims_reject_a_zero_on_any_axis_before_the_limit` |
| どれかの軸が上限を超える | `dispatch_dims exceeds the limit` | `dispatch_dims_reject_one_more_than_the_limit_on_each_axis` |
| `dispatch_dims` の 0 または上限の超過と、`threads_per_threadgroup` の 0・配置にあって渡されない slot の組 | `dispatch_dims` の文 | `dispatch_dims_are_checked_before_the_threads_and_the_slots` |

試験が渡す上限は `[4, 4, 4]` と `[u32::MAX; 3]`。上限が `[u32::MAX; 3]` のときは、`u32` のどの値も上限を超えない（`[u32::MAX; 3]` が通ることを照らす）。

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::dispatch_check_tests
```

4 件が通る。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | dispatch_dims の 0 と上限の照らしを device に触らずに試す | #14517 |
