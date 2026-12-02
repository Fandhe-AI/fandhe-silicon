# Vulkan の背後実装の解放の保留の数・投入済みの表の件数・回収の点（TASK-333）の所在と本リポの現状

TASK-333 の作業のうち、Vulkan の背後実装の解放の保留の数（`pending_release_count`）・投入済みの表の件数と、保留したバッファを回収する呼び出しを照らす試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-333。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| `pending_release_count` | `crates/contract/src/backend_vulkan.rs` の `impl MemoryOps for VulkanDevice` の `pending_release_count` | `git grep -n "fn pending_release_count" -- crates/contract/src/backend_vulkan.rs` |
| 解放の保留と門 | [vulkan-fault-gate](vulkan-fault-gate.md) | 同左 |
| コピーとクリアの記録 | [vulkan-copy-clear](vulkan-copy-clear.md) | 同左 |
| 試験 | `crates/contract/src/backend_vulkan.rs` の `release_backlog_device_tests` | 下の「device の要る試験（1/3）」 |

## device の要る試験（1/3）

`crates/contract/src/backend_vulkan.rs` の module `release_backlog_device_tests`（`#[cfg(test)]`）。crate の中の投入済みの表の件数も読む。試験は本体を別のスレッドで流し、上限の時間で打ち切る。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `the_backlog_stays_within_nine_over_ten_thousand_rounds_and_ends_at_zero` | 確保・0 埋めの記録と投入・`free` を 10,000 回くり返す。各回の初めに、待っていない印が 8 つあれば、いちばん古い印を `poll` で `Complete` まで待つ。くり返しの後に残りの印を同じく待ち、最後の印にもう 1 回 `poll` を呼ぶ | 各回の後の `pending_release_count` は `Some` で 9 以下、投入済みの表の件数は 9 以下。最後の `poll` は `Complete` で、その後の `pending_release_count` は `Some(0)`、投入済みの表の件数は 0。2 つの数の最大を `max_pending_release_count=`・`max_submissions=` の 1 行で標準出力に出し、投入済みの表の件数の最大は 1 以上。各回の初めの経過は 120 秒未満で、本体は 130 秒で打ち切る |

| 項目 | 値 |
| ---- | -- |
| module | `release_backlog_device_tests` |
| `#[ignore]` | `requires a Vulkan device` |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib release_backlog_device_tests
```

1 件が `ignored` と数えられる。

## device の要る試験（2/3）

`VulkanDeviceProvider::request` で取った device の公開の口（`Device::memory`・`Device::queue`・`Device::fault_hooks`）を呼ぶ統合の試験。どの試験も本体を別のスレッドで流し、30 秒で打ち切る。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `more_than_nine_unfinished_submissions_are_held_without_waiting` | 32 個のバッファを確保してから、バッファごとに門を仕込んで 0 埋めを記録して投入し、`free` する。全部の印に `poll` を呼び、門を開けて全部の印を `poll` で `Complete` まで待ち、最後の印にもう 1 回 `poll` を呼ぶ | 門を仕込む前は `Some(0)`。32 回の門の仕込みと投入と `free` は 250 ms より早く終わり、どの門の仕込みと投入も成功する。その後は `Some(32)` で、どの印の `poll` も `Pending`、その後も `Some(32)` で、最初の門の仕込みからここまでは 250 ms より早く終わる。最後の `poll` は `Complete` で、その後は `Some(0)` |
| `held_buffers_are_released_by_each_of_the_five_calls` | `submit`・`poll`・`poll_ex`・`wait_blocking`（上限 10 秒）・`allocate` の 5 通りに、門を仕込んでコピーを投入し、コピーの元を `free` して門を開け、コピーの先の `download_blocking` が通るまで繰り返して 50 ms 待ってから、その 1 つを呼ぶ | `free` の後は `Some(1)`。コピーの先の `download_blocking` は、通るまで `InvalidArgument("buffer is in use by an unfinished submission")`。通って 50 ms の後も `Some(1)`。`submit` は `Ok`、`poll` は `Complete`、`poll_ex` は `Complete`、`wait_blocking` は `Ok(())`、`allocate` は `Ok`。呼んだ後は 5 通りとも `Some(0)` |

| 項目 | 値 |
| ---- | -- |
| ファイル | `crates/contract/tests/backend_vulkan_release_backlog.rs` |
| `required-features` | `backend-vulkan`・`fault-injection`・`native-blocking-wait`（`crates/contract/Cargo.toml` の `[[test]]`） |
| `#[ignore]` | `requires a Vulkan device` |

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,native-blocking-wait --test backend_vulkan_release_backlog
```

2 件が `ignored` と数えられる。
