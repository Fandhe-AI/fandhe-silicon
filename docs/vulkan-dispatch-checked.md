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

## 容量不足の束縛の C4 と上限を超える宣言の C8（2/4）

16 バイトのバッファを slot 0 に束縛し、包み越しの `dispatch_checked` が `InvalidArgument` を全文で返し、包みの数が 0 のままであることを照らす。包まない queue で同じ引数を呼んだ戻りとも一致する。続けて `F32` の `[4]`（stride `[1]`・alignment 4）を通し、包みの数が 1 になる。いずれも device の要る試験で、ignore 属性付き。

| 試験 | 入力 | 照らす値 |
| ---- | ---- | -------- |
| `operand_c4_rejects_a_binding_smaller_than_the_declared_bytes` | `F32`・shape `[100]`・stride `[1]`・alignment 4 | `C4: slot 0: required bytes (400) exceed remaining buffer capacity (16)` |
| `operand_c8_rejects_a_declaration_one_byte_over_max_buffer_bytes` | `Bool`・shape `[max_buffer_bytes + 1]`・stride `[1]`・alignment 0 | `C8: slot 0: required bytes (<max+1>) exceed max_buffer_bytes (<max>)` |
| `operand_c8_accepts_a_declaration_of_exactly_max_buffer_bytes_and_c4_stops_it` | `Bool`・shape `[max_buffer_bytes]`・stride `[1]`・alignment 0 | C8 を通り、容量 16 バイトの束縛に対して先頭 `C4` で拒まれる（`C4: slot 0: required bytes (<max>) exceed remaining buffer capacity (16)`） |

`max_buffer_bytes` は包み越しの値で、包まない queue の値と等しいことも照らす。

確かめ方は上の「確かめ方」と同じコマンドで、device に触らない 2 件が通り、ignored が 4 件になる（`--ignored` は付けない）。

## 段

| 段 | Issue | 内容 |
| -- | ----- | ---- |
| 1/4 | #4830 | 数える包み・device に触らない試験・device の要る陽性対照 |
| 2/4 | #4831 | 容量不足の束縛の C4・上限を 1 バイト超える宣言の C8・上限ちょうどの宣言 |
