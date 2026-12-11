# Vulkan の背後実装の `dispatch_checked` の宣言の照らしと `dispatch_ex` の呼び出しの数の試験（TASK-449）の所在と本リポの現状

TASK-449 の作業のうち、Vulkan の device の queue の上で `dispatch_checked` が `dispatch_ex` を呼ぶ回数を数える包みと、その試験の所在、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-449。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 既定の本体 | `crates/core/src/execution/submit.rs` の `CommandQueue::dispatch_checked`。宣言を照らし、通ったときだけ `dispatch_ex` を 1 回呼ぶ（[dispatch-checked-default](dispatch-checked-default.md)） | 同左 |
| 照らしの文言 | `crates/core/src/execution/dispatch_check.rs`（先頭は `C4:`〜`C8:`） | [dispatch-operand-check](dispatch-operand-check.md) |
| Vulkan の上限 | `crates/contract/src/backend_vulkan.rs` の `max_buffer_bytes`（`self.limits.max_buffer_bytes`）。`dispatch_checked` は上書きしない | 下の `the_vulkan_backend_does_not_override_dispatch_checked` |
| 試験 | `crates/contract/src/vulkan_dispatch_checked_device_tests.rs`（契約の crate の単体試験のビルドの中の module）。feature `backend-vulkan`・`native-blocking-wait` の組で有効になる | 下の「試験」 |
| ignore の理由 | device の要る試験は `requires a Vulkan device` | 同左 |

## 試験

数える包み `CountingQueue` は、内側の `&dyn CommandQueue` へ口を渡し、`dispatch_ex` だけ呼び出しを数えてから渡す。`dispatch_checked` は上書きしないので、既定の本体が検査を通したときに呼ぶ `dispatch_ex` だけが数になる。

| 試験 | 呼ぶ口 | 入力 | 照らす値 |
| ---- | ------ | ---- | -------- |
| `counting_queue_counts_dispatch_ex_reached_through_the_default_body` | 偽の queue を包んだ `dispatch_checked` | `F32` の shape `[0]`（拒否）・`[4]`（通る） | 拒否は包みの数 0・偽の数 0、通る宣言は 1・1、続けて 2 回通すと 2・2 |
| `the_vulkan_backend_does_not_override_dispatch_checked` | `backend_vulkan.rs` のソース | `fn dispatch_checked` の出現 | 0 回 |
| `operand_valid_declaration_reaches_dispatch_ex_exactly_once`（device の要る試験・ignore 付き） | `allocate`・包み越しの `dispatch_checked`・`free` | 16 バイトのバッファを slot 0 に束縛、`F32` の `[4]`（stride `[1]`・alignment 4） | 包みの数が 1、戻りが先頭 `C` と数字の `InvalidArgument` ではない。device の部分は別のスレッドで流して 60 秒で打ち切る |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan,native-blocking-wait --lib vulkan_dispatch_checked_device_tests
cargo clippy -p fandhe-silicon-contract --all-targets --features backend-vulkan,native-blocking-wait -- -D warnings
```

`--ignored` は付けない。device に触らない 2 件が通り、1 件が ignored になる。

## 段

| 段 | Issue | 内容 |
| -- | ----- | ---- |
| 1/4 | #4830 | 数える包み・device に触らない試験・device の要る陽性対照 |
