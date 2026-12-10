# CUDA のゼロ化の完了待ちの数を読む試験（TASK-563）の所在と本リポの現状

TASK-563 の作業のうち、CUDA の背後実装で 0 埋めの投入をくり返す間に、解放の保留の数・投入済みの表の件数・ゼロ化の完了を待つバッファの数を読んで最大値を出す試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-563。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

どれも `crates/contract/src/backend_cuda.rs` の module `release_backlog_device_tests`（`#[cfg(all(test, feature = "fault-injection"))]`）にある。解放の保留の数・投入済みの表の件数の試験は [cuda-release-backlog](cuda-release-backlog.md) にある。

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| `held` | `pending_release_count` が `Some(n)` なら `n`、`None` なら失敗とする補助の関数 | `git grep -n "fn held" -- crates/contract/src/backend_cuda.rs` |
| `submitted` | 投入済みの表の件数を `u64` で返す補助の関数 | `git grep -n "fn submitted" -- crates/contract/src/backend_cuda.rs` |
| `zeroing` | 再利用の一覧でゼロ化の完了を待つバッファの数を返す補助の関数 | `git grep -n "fn zeroing" -- crates/contract/src/backend_cuda.rs` |
| `RoundSample` | 3 つの件数を持つ 1 回の標本。`new` と `total` がある | `git grep -n "struct RoundSample" -- crates/contract/src/backend_cuda.rs` |
| `Maxima` | 標本をためて各件数の最大値などを持つ型。`record` と `line` がある | `git grep -n "struct Maxima" -- crates/contract/src/backend_cuda.rs` |
| device に触らない試験 5 本 | `maxima_keep_the_largest_value_of_each_count`・`the_line_shows_each_non_zero_field_in_its_place`・`total_is_the_sum_of_the_table_count_and_the_zeroing_count`・`zeroing_samples_count_only_non_zero_zeroing`・`the_line_has_the_fixed_shape` | `git grep -n "fn maxima_keep\|fn the_line_\|fn total_is\|fn zeroing_samples" -- crates/contract/src/backend_cuda.rs` |
| device の要る試験 1 本 | `zeroing_is_read_at_two_points_over_ten_thousand_rounds` | `git grep -n "fn zeroing_is_read_at_two_points" -- crates/contract/src/backend_cuda.rs` |

## 数える量

| 量 | 数える場所 |
| -- | ---------- |
| 解放の保留の数 | `held`（`pending_release_count`） |
| 投入済みの表の件数 | `submitted`（`lock_submissions().pending.len()`） |
| ゼロ化の完了を待つバッファの数 | `zeroing`（`d.lock().pool.zeroing.len()`） |
| 合計 | `RoundSample::total`。投入済みの表の件数とゼロ化の完了を待つ数の和で、あふれたら `u64::MAX` |

- 合計は GPU が完了していない作業の個数そのものではない。投入済みの表は先頭から決着したものを外す（`Submissions::reclaim`。`observe_completions` などから呼ばれる）ので、完了していても回収の前の投入は表に残りうる
- 1 つの標本は `held`、`submitted`、`zeroing` の順に呼び、錠を別々に取る。3 つは同じ時点の値ではない

## 数える点

1 回の中に標本は 2 つある。10,000 回で 20,000 標本（出力の `samples=` の値）になる。

| 点 | 位置 |
| -- | ---- |
| 1 つ目 | `submit_clear` の直後（`free` の前） |
| 2 つ目 | `free` の直後 |

上限 9 を照らすのは、2 つ目の点の `held` と `submitted` だけ。`zeroing` には上限も最後の値も照らさない。

## 出力の行

くり返しの後に、`Maxima::line` の 1 行を標準出力に出す。

```text
max_pending_release_count=<数> max_submissions=<数> max_zeroing=<数> max_total=<数> zeroing_samples=<数> samples=<数>
```

全部の印を `poll` で `Complete` まで待ち、最後の印にもう 1 回 `poll` を呼んだ後に、次の 1 行を出す。

```text
final_zeroing=<数>
```

その後 `pending_release_count` が `Some(0)`、投入済みの表の件数が 0 であることを照らす。`final_zeroing` の値は照らさない。

## device に触らない試験

| 試験 | 入力 | 照らす値 |
| ---- | ---- | -------- |
| `maxima_keep_the_largest_value_of_each_count` | 標本 (1,2,0)・(3,1,5)・(0,0,2) | 各件数の最大は 3・2・5、合計の最大は 6 |
| `the_line_shows_each_non_zero_field_in_its_place` | 同じ 3 標本 | 1 行は `max_pending_release_count=3 max_submissions=2 max_zeroing=5 max_total=6 zeroing_samples=2 samples=3` |
| `total_is_the_sum_of_the_table_count_and_the_zeroing_count` | (1,2,3)・(0,`u64::MAX`,1) | 合計は 5 と `u64::MAX` |
| `zeroing_samples_count_only_non_zero_zeroing` | `zeroing` が 0・0・4・1 の 4 標本 | `zeroing_samples=2`・`samples=4` |
| `the_line_has_the_fixed_shape` | 標本なし | 全部 0 の固定の 1 行 |

## device の要る試験

| 項目 | 値 |
| ---- | -- |
| 試験 | `zeroing_is_read_at_two_points_over_ten_thousand_rounds` |
| `#[ignore]` | `requires a CUDA device` |
| 上限 | 全体 130 秒。各回の初めに 120 秒を照らす |
| 回数・窓 | 10,000 回・未完了の投入を 8 件まで |

各回は、窓に印が 8 つあればいちばん古い印を `poll` で `Complete` まで待ち、確保・0 埋めの投入の後に 1 つ目の点で標本を取り、`free` の後に 2 つ目の点で標本を取る。

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --lib release_backlog_device_tests
```

5 本が通り、4 件が `ignored` と数えられる（module 全体の数。device の要る試験の 1 本を含む）。device の要る試験を流すコマンドは次のとおり。

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --lib release_backlog_device_tests::zeroing_is_read_at_two_points_over_ten_thousand_rounds -- --ignored --nocapture
```
