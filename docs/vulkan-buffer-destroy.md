# Vulkan の背後実装のバッファの明示の破棄（TASK-337）の所在と本リポの現状

TASK-337 の作業のうち、Vulkan の背後実装の内部の入口 `destroy_buffer` の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-337。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 入口 | `crates/contract/src/backend_vulkan.rs` の `VulkanDevice::destroy_buffer`。`BufferHandle` を値で受け、戻り値は無い。共通の口（`MemoryOps`）には足さず、この module の試験だけが呼ぶ | `git grep -n "fn destroy_buffer" -- crates/contract/src/backend_vulkan.rs` |
| `free` との違い | `free` は全バイトを 0 にして再利用の一覧へ回す。`destroy_buffer` は 0 埋めも再利用の一覧への回しもせず、`destroy_raw_buffer` で native の資源として手放す | `git grep -n "fn release_entry" -- crates/contract/src/backend_vulkan.rs` |
| 手放しの行き先 | 列挙 `ReleaseTo`（`Pool`・`Native`）を `BufferEntry` の欄 `release_to` に持つ。`allocate` は `Pool` で作り、`destroy_buffer` が `Native` に替える | `git grep -n "ReleaseTo" -- crates/contract/src/backend_vulkan.rs` |
| 表から外す | `free` と共通の `take_issued_buffer`。別 device・表に無い識別子・世代の違うハンドルは何もしない（panic しない）。外せたら解決先の台帳も更新する | `git grep -n "fn take_issued_buffer" -- crates/contract/src/backend_vulkan.rs` |
| 使用中でないとき | 最後に使った投入が無いか `submission_unfinished` が偽なら、呼び出しの中で手放す | `git grep -n "fn plan_release" -- crates/contract/src/backend_vulkan.rs` |
| 使用中のとき | 待たず拒まず、`free` と同じ列 `pending` に積む。既存の回収の点（`retire_finished`）で、最後に使った投入が終わった項目を `release_entry` が行き先どおりに手放す。回収の点は足していない | `git grep -n "release_entry" -- crates/contract/src/backend_vulkan.rs` |
| 完了を観測していない投入 | 判定は `submission_unfinished`（`Submissions::is_unfinished`）だけ。真の間は手放さず列に残る | 同上 |
| 件数 | `pending_release_count` は、`free` が遅らせた分と `destroy_buffer` が遅らせた分の合計（`pending.len()`） | `git grep -n "fn pending_release_count" -- crates/contract/src/backend_vulkan.rs` |

## 試験（device に触らない）

`crates/contract/src/backend_vulkan.rs` の module `copy_clear_tests`。

| 試験 | 照らす値 |
| ---- | -------- |
| `plan_release_decides_now_or_after_from_the_last_submission` | 投入が無ければ判定を呼ばず `Now`。終わっていれば `Now`、終わっていなければ `After(通し番号)` |
| `pending_releases_keep_order_and_release_to` | 行き先の違う項目を積んでも、`take_finished` が積んだ順と各項目の `release_to` を保つ |
| `pending_len_counts_entries_from_both_paths` | 行き先が `Pool` の項目と `Native` の項目を同じ列で数える |
| `take_issued_buffer_ignores_foreign_unknown_and_stale_handles` | 別 device・表に無い識別子・世代違いは `None` で表が変わらず、正しいハンドルは `Some` で表から外れる |

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib -- plan_release pending_ take_issued
cargo test -p fandhe-silicon-contract --test backend_vulkan_unsafe_count
```

## 試験（device の要る）

`crates/contract/src/backend_vulkan.rs` の module `buffer_destroy_device_tests`。どの試験も `#[ignore = "requires a Vulkan device"]` 付きで、本体を別のスレッドで流して 30 秒で打ち切る。
束縛を使う dispatch の試験は置いていない（Vulkan の `dispatch_ex` は `unsupported` を返す）。

| 試験 | 照らす値 |
| ---- | -------- |
| `destroying_an_unused_buffer_releases_it_without_the_reuse_pool` | 使っていないバッファの破棄の後、解放の保留の数は `Some(0)`・再利用の一覧の長さは 0・表の件数は 0。同じ手順の `free` は一覧の長さが 1 になる |
| `destroying_foreign_unknown_or_stale_handles_is_ignored` | 識別子 0・`u64::MAX`・破棄済み・世代違い・別の device の識別子のハンドルの破棄は何も変えず、自分のバッファは表に残って `upload` が通り、後で破棄できる。2 つの device の同じ識別子のバッファは、一方の device の破棄でもう一方が外れない |
| `a_destroyed_buffer_is_rejected_by_later_records_and_submissions` | 破棄したバッファを使うコピーの記録は `InvalidArgument("unknown buffer handle")`。記録の後に元を破棄したコピーの投入は `InvalidArgument` で、投入済みの表の件数は変わらず、次の投入の通し番号は 1 進む |
| `destroying_after_a_simulated_loss_removes_the_buffer_once`（feature `fault-injection`） | 模擬のロストの後の破棄は panic せず表の件数が 0 になる。同じ写しの 2 回目の破棄でも 0 のままで、再利用の一覧の長さは 0 |

一覧の確かめ方（device は要らない）:

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection --lib buffer_destroy_device_tests -- --list --ignored
```

## 試験（使用中のバッファの破棄・device の要る）

同じ module `buffer_destroy_device_tests` の中で、feature `fault-injection` と `native-blocking-wait` の下にある。どの試験も `#[ignore = "requires a Vulkan device"]` 付きで、30 秒で打ち切る。
行き先が `Native` の項目を `release_entry` が native の資源として手放した回数を数える欄 `native_destroy_calls` は、試験のビルドだけにある（製品のビルドには存在しない）。
回収の点を 1 回通す呼び出しには、期限つきの `wait_blocking` を使う。

| 試験 | 照らす値 |
| ---- | -------- |
| `destroying_a_source_of_a_gated_copy_waits_for_completion_and_keeps_the_copy` | 門で止めたコピーの元を破棄した直後は、解放の保留の数が `Some(1)`・投入済みの表の件数が 1・`poll` が `Pending`・手放しの回数が 0。門を開けただけでも変わらない。`wait_blocking` が `Ok` を返した後は、解放の保留の数が `Some(0)`・表の件数が 0・手放しの回数が 1・再利用の一覧の長さが 0。コピー先の読み戻しは元の内容と一致する |
| `destroying_a_buffer_keeps_it_while_a_timed_wait_returns_timeout` | 門を開けずに期限つきの `wait_blocking` が `Timeout` を返した後も、解放の保留の数が `Some(1)`・手放しの回数が 0・表の件数が 1・`poll` が `Pending`。門を開けて完了を待つと、解放の保留の数が `Some(0)`・手放しの回数が 1・表の件数が 0 |
| `free_returns_a_used_buffer_to_the_reuse_pool_but_destroy_does_not` | 使用中でなくなったバッファは、`free` で再利用の一覧の長さが 1 になり、破棄では増えず手放しの回数が 1 になる。使用中に呼んだ `free` と破棄は、合わせて解放の保留の数が `Some(2)`。完了の後は解放の保留の数が `Some(0)`・一覧の長さが 2（`free` の分）・手放しの回数が 2（破棄の分） |

一覧の確かめ方（device は要らない）:

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,native-blocking-wait --lib buffer_destroy_device_tests -- --list --ignored
```
