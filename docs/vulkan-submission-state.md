# Vulkan の背後実装の投入状態と資源の寿命（TASK-334）の所在と本リポの現状

TASK-334 の作業のうち、Vulkan の背後実装で、門で止めた投入に使ったバッファの解放の保留が待ちの `Timeout` の後も続くこと、門を開けた後に `poll` が `Complete` を返して保留が回収されること、`poll_ex` の間も保留が保たれること、`submit` せずに破棄した記録先が通し番号を消費せず開いている記録先を残さないことを照らす試験の所在と、本リポで観測できる事実を置く。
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

## poll_ex の間の保全（3/6）

同じファイル・同じ `#![cfg]`・同じ `#[ignore]`。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `poll_ex_keeps_sources_behind_a_gated_copy_held` | 2 つのコピーを 1 つの記録先に入れて門を仕込んで投入し、2 つの元を `free`、`poll_ex`、期限 100 ms の `wait_blocking`、`poll_ex`、`open_gate`、`poll_ex` の繰り返し、`Complete` を見た後の `poll_ex`、`download_blocking` を呼ぶ | 元の `free` の後は `pending_release_count` が `Some(2)`。`poll_ex` は `Pending`。`Err(Timeout)` の後の `poll_ex` も `Pending` で `Some(2)`。門を開けると `Complete` になり、その後の `poll_ex` も `Complete` で `Some(0)`。コピーの先はそれぞれの元の内容。先の `free` の後も `Some(0)` |

## submit しない記録先の破棄（4/6）

統合の試験は同じファイル・同じ `#![cfg]`・同じ `#[ignore]`。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `an_encoder_dropped_without_submit_leaves_the_sequence_unchanged` | 空の記録先を投入し、コピーを記録した別の記録先を `submit` せずに破棄、その中だけで使った元を `free`、もう一度空の記録先を投入、`wait_blocking`、`dst` の `free` を呼ぶ | 破棄と `free` の後も `pending_release_count` は `Some(0)`。次の投入の `sequence` は前の値 + 1 で `generation` は同じ。`dst` の `free` の後も `Some(0)` |

lib の試験（開いている記録先の件数・払い出した番号・投入済みの表は非公開の欄なので、`crates/contract/src/backend_vulkan.rs` の `#[cfg(test)]` の `submit_device_tests` に置く。`#[ignore = "requires a Vulkan device"]`）:

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `an_unsubmitted_encoder_leaves_no_open_encoder` | 記録先を作り、コピーを記録して破棄し、バッファを `free` する | 作成後の開いている件数は 1、破棄の後は 0。払い出した番号の数と投入済みの表の件数は 0 |

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,native-blocking-wait --test backend_vulkan_submission_state
```

4 件が `ignored` になる。

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::submit_device_tests
```

3 件が `ignored` になる。
