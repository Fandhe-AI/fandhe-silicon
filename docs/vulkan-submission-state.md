# Vulkan の背後実装の投入状態と資源の寿命（TASK-334）の所在と本リポの現状

TASK-334 の作業のうち、Vulkan の背後実装で、門で止めた投入に使ったバッファの解放の保留が待ちの `Timeout` の後も続くこと、門を開けた後に `poll` が `Complete` を返して保留が回収されることを照らす試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-334。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装のファイル | `crates/contract/src/backend_vulkan.rs` | 同左 |
| 解放の保留の数と門 | [vulkan-fault-gate](vulkan-fault-gate.md) | 同左 |
| `wait_blocking` | [vulkan-wait-blocking](vulkan-wait-blocking.md) | 同左 |
| `poll`・`poll_ex` | [vulkan-poll](vulkan-poll.md) | 同左 |
| 記録先の集合と投入 | [vulkan-command-submit](vulkan-command-submit.md) | 同左 |
| コピーの記録 | [vulkan-copy-clear](vulkan-copy-clear.md) | 同左 |

## 投入状態の試験の枠と Timeout の後の保留（1/6）

どの試験も Vulkan の device に触るので `#[ignore]` を付け、通常の確認では走らず `ignored` になる。どの試験も本体を別のスレッドで流し、30 秒以内に終わらなければ失敗とする。

統合の試験（公開の口の `Device::memory`・`Device::queue`・`Device::fault_hooks`）:

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `a_timeout_keeps_the_freed_source_of_a_gated_copy_held` | 門を仕込んでコピーを投入し、元を `free` してから、期限 100 ms の `wait_blocking` を呼ぶ | 作成直後と `free` の前の `pending_release_count` は `Some(0)`。`free` の後は `Some(1)`。`wait_blocking` は `Err(Timeout)` で、その後も `Some(1)` |

| 項目 | 値 |
| ---- | -- |
| ファイル | `crates/contract/tests/backend_vulkan_submission_state.rs` |
| ファイル先頭の `#![cfg]` | 非 wasm32 かつ `backend-vulkan`・`fault-injection`・`native-blocking-wait` |
| `#[ignore]` | `requires a Vulkan device` |

## 門を開けた後の Complete と回収（2/6）

同じファイル・同じ `#![cfg]`・同じ `#[ignore]`。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `the_gate_opening_completes_the_copy_and_the_count_drops_to_zero` | `upload` の後に門を仕込んでコピーを投入し、元を `free`、期限 100 ms の `wait_blocking`、`open_gate`、`poll` の繰り返し、`Complete` を見た後の `poll`、`download_blocking`、`dst` の `free` を呼ぶ | `free` の後と `Err(Timeout)` の後は `pending_release_count` が `Some(1)`。門を開けると `poll` が `Complete` になり、その後の `poll` も `Complete` で `Some(0)`。コピーの先は元の内容。`dst` の `free` の後も `Some(0)` |

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,native-blocking-wait --test backend_vulkan_submission_state
```

2 件が `ignored` になる。
