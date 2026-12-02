# Metal の背後実装の解放の保留の数・件数の上限・回収の点（TASK-320）の所在と本リポの現状

TASK-320 の作業のうち、Metal の背後実装の解放の保留の数（`pending_release_count`）と、保留したバッファを回収する呼び出しを照らす試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-320。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| `pending_release_count` | `crates/contract/src/backend_metal.rs` の `imp` の `impl MemoryOps for MetalDevice` の `pending_release_count`。解放の保留の一覧の長さを `Some` で返す | `git grep -n "fn pending_release_count" -- crates/contract/src/backend_metal.rs` |
| 解放の保留の一覧の部品 | `crates/contract/src/backend_metal.rs` の `PendingReleases`。`len` は積んである項目の数 | `git grep -n "struct PendingReleases" -- crates/contract/src/backend_metal.rs` |
| 解放の保留と門 | [metal-fault-gate](metal-fault-gate.md) | 同左 |

## 解放の保留の数（1/3）

device に触らない試験（どの OS でも流れる）。`crates/contract/src/backend_metal.rs` の module `pending_release_count_tests`。

| 試験 | 呼ぶ口 | 試験が照らす値 |
| ---- | ------ | -------------- |
| `each_held_buffer_counts_once_even_for_the_same_submission` | `PendingReleases` の `push`・`len`・`take_finished` | 通し番号 7 の 2 項目と 8 の 1 項目を積むと `len` は 3。7 が終わったとして外すと 7 の 2 項目を積んだ順に返し、`len` は 1。全部を外すと残りの 1 項目を返し、`len` は 0 |

device の要る試験。Metal の device に触るので `#[ignore]` を付け、通常の確認では走らず `ignored` と数えられる。

| 試験 | 呼ぶ口 | 試験が照らす値 |
| ---- | ------ | -------------- |
| `each_freed_buffer_of_a_gated_submission_is_counted_until_reclaim` | 公開の口 `MemoryOps::pending_release_count`。門を仕込んで 2 つのバッファを 0 で埋める記録を 1 つの投入で流し、投入が参照しないバッファ・2 つのバッファを順に `free` する。門を開け、投入のコマンドバッファの状態が完了になるまで見てから `poll` を呼ぶ | 確保の前は `Some(0)`。投入が参照しないバッファの `free` の後も `Some(0)`、2 つのバッファの `free` の後は `Some(1)`・`Some(2)`。`poll` が `Pending` を返した後も `Some(2)` で、門を仕込んでからここまでは `GATE_EXPIRY` の半分より短い。コマンドバッファが完了しても、2 回読んでどちらも `Some(2)`。`poll` が `Complete` を返した後は `Some(0)` |

| 置き場 | cfg・feature |
| ------ | ------------ |
| `crates/contract/src/backend_metal.rs` の `pending_release_count_tests` | `test` |
| `crates/contract/src/backend_metal.rs` の `imp::pending_release_count_device_tests`（macOS だけ） | `test`・`fault-injection` |

## 確かめ方

device に触らない試験は次の 1 行で流れる。

```sh
cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::pending_release_count_tests
```

macOS では次の 1 行で device の要る試験が `ignored` と数えられる（`imp` は macOS だけにあるので、ほかの OS では 0 本）。

```sh
cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection --lib backend_metal::imp::pending_release_count_device_tests
```

macOS 以外では、型検査だけを次の 1 行で流す（`aarch64-apple-darwin` の target を入れてから流す。`rust-toolchain.toml` の `targets` には無い）。

```sh
cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --features backend-metal,fault-injection -- -D warnings
```

## 件数の上限・上限を超える負荷・回収の点の device の要る試験（2/3）

`crates/contract/src/backend_metal.rs` の `imp::release_backlog_device_tests`。どの試験も Metal の device に触るので `#[ignore]` を付け、通常の確認では走らず `ignored` と数えられる。`poll` をくり返す待ちと、コマンドバッファの状態を見る周回と、`wait_blocking` に渡す期限は、どれも 5 秒。

| 試験 | 呼ぶ口 | 試験が照らす値 |
| ---- | ------ | -------------- |
| `the_backlog_stays_within_nine_over_ten_thousand_rounds_and_ends_at_zero` | 確保・0 埋めの記録と投入・`free` を 10,000 回くり返す。各回の投入の前に、待っていない印が 8 つあれば、いちばん古い印を `poll` で `Complete` まで待つ。くり返しの後に残りの印を同じく待ち、最後の印にもう 1 回 `poll` を呼ぶ | 各回の後の `pending_release_count` は解放の保留の一覧の長さと同じ `Some` の値で 9 以下、投入済みの表の件数は 9 以下。くり返しの間の投入済みの表の件数の最大は 1 以上。最後の `poll` は `Complete` で、その後の `pending_release_count` は `Some(0)`、投入済みの表の件数は 0。2 つの数の最大を `max_pending_release_count=`・`max_submissions=` の 1 行で標準出力に出す。各回の初めに、始めからの経過が 120 秒より短い |
| `more_than_nine_unfinished_submissions_are_held_without_waiting` | 32 個のバッファを確保してから、バッファごとに門を仕込んで 0 埋めを記録して投入し、`free` する。全部の印に `poll` を呼び、門を開けて全部の印を `poll` で `Complete` まで待ち、最後の印にもう 1 回 `poll` を呼ぶ | 門を仕込む前は `Some(0)`。32 回の投入と `free` はどれも成功し、その後は `Some(32)` で、どの印の `poll` も `Pending`、その後も `Some(32)`。32 回の投入と `free` の後と、2 回目の読みの後の 2 か所で、門を仕込み始めてからの経過が `GATE_EXPIRY` の半分より短い。最後の `poll` は `Complete` で、その後は `Some(0)` |
| `held_buffers_are_released_by_each_of_the_five_calls` | `submit`・`poll`・`poll_ex`・`wait_blocking`・`allocate` の 5 通りに、新しい device で、門を仕込んで 0 埋めを投入し、そのバッファを `free` して門を開け、投入のコマンドバッファの状態が完了になるまで見て 50 ms 眠ってから、その 1 つを呼ぶ | `free` の後は `Some(1)`。コマンドバッファの完了と 50 ms の後も `Some(1)`。`submit`（記録の無い記録先）と `allocate` は成功、`poll` は `Complete`、`poll_ex` は `Complete`、`wait_blocking` は `Ok(())`。呼んだ後は 5 通りとも `Some(0)` |

| 置き場 | cfg・feature |
| ------ | ------------ |
| `crates/contract/src/backend_metal.rs` の `imp::release_backlog_device_tests`（macOS だけ） | `test`・`native-blocking-wait`・`fault-injection` |

macOS では次の 1 行で 3 本が `ignored` と数えられる（ほかの OS では 0 本）。

```sh
cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait,fault-injection --lib backend_metal::imp::release_backlog_device_tests
```

macOS 以外では、型検査だけを次の 1 行で流す（`aarch64-apple-darwin` の target を入れてから流す）。

```sh
cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --features backend-metal,native-blocking-wait,fault-injection -- -D warnings
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | 解放の保留の数を返す口を足し、device の要る試験を足す | #17186 |
| 2/3 | 件数の上限・上限を超える負荷・回収の点の device の要る試験を足す | #17187 |
