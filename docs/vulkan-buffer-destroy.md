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
