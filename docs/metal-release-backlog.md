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

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | 解放の保留の数を返す口を足し、device の要る試験を足す | #17186 |
