# CUDA の背後実装のバッファの明示の破棄の内部の入口（TASK-350）の所在と本リポの現状

TASK-350 の作業のうち、CUDA の背後実装の内部の入口 `destroy_buffer` と、手放しの行き先を持つ項目の型の所在、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-350。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 入口 | `crates/contract/src/backend_cuda.rs` の `CudaDevice::destroy_buffer`。`MemoryOps` の口ではなく、契約の口からは呼ばない。この module の試験だけが呼ぶ | `git grep -n "fn destroy_buffer" -- crates/contract/src/backend_cuda.rs` |
| `free` との違い | `free` はゼロ化して再利用の一覧へ回す。`destroy_buffer` はゼロ化も一覧への回しもせず、`release_slice` に渡して手放す | `git grep -n "fn release_slice\|fn retire_entry" -- crates/contract/src/backend_cuda.rs` |
| 共通の検査 | 別 device の識別子・表に無い識別子・世代の違うハンドルは何もしない。表から外すときに `resolves.release` も呼ぶ | `remove_issued_on_held_entries_ignores_forged_ids` |
| 手放しの行き先 | 手放しを遅らせる列の項目 `Held` が `ReleaseTo`（`Pool`・`Native`）を持つ。`free` は `Pool` で積む | `git grep -n "enum ReleaseTo\|struct Held" -- crates/contract/src/backend_cuda.rs` |
| 次の一歩 | 純粋関数 `release_step`。`Pool` は最後に使った投入の完了だけで決まる。`Native` は完了を確かめていない投入がある、または解決の転送が残る間は手放さない | `release_step_holds_native_items_while_a_transfer_remains` |
| 使用中のとき | 待たず、拒まない。手放しを遅らせる列（`pending`）に行き先つきで積み、既存の回収の点（`release_finished` を呼ぶ 5 か所）で手放す。回収の点は足していない | `pending_releases_take_ready_keeps_order_and_destination`・`take_ready_with_release_step_holds_native_until_the_transfer_ends` |
| 完了を確かめていない投入 | 判定は `Submissions::is_unfinished` だけで行う。投入済みの処理は打ち切らず、トークンの状態も変えない | `git grep -n "fn is_unfinished" -- crates/contract/src/backend_cuda.rs` |
| 件数 | `pending_release_count` は `free` と破棄が手放しを遅らせたバッファの合計（手放しを遅らせる列の長さ）。ゼロ化の完了待ちは数えない | `git grep -n "fn pending_release_count" -- crates/contract/src/backend_cuda.rs` |
| 破棄の後の参照 | 表から外れているので、`free` の後と同じ既存の拒否になる。新しい拒否は足していない | 同上の表の外し方 |

破棄の入口に新しい同期・待ちは無く、unsafe も足していない（`release_slice` を呼ぶだけ）。

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda --lib tests::
cargo test -p fandhe-silicon-contract --features backend-cuda --test backend_cuda_unsafe_count
```

device に触らない試験だけで、`--ignored` は付けない。

## device の要る試験（2/4）

`crates/contract/src/backend_cuda.rs` の module `destroy_buffer_device_tests`（`#[cfg(all(test, feature = "fault-injection"))]`）に置く。`--features backend-cuda` だけのビルドにはこの module が無い。どの試験も本体を別のスレッドで流して 30 秒で打ち切る。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `destroying_an_unused_buffer_hands_it_back_without_the_pool` | `destroy_buffer`・対照の `free` | 表から外れる・解放の保留の数が 0・再利用の一覧の件数が増えない・手放した数が 1 増える。対照の `free` は一覧の件数が 1 増え、手放した数は変わらない |
| `destroying_foreign_unknown_or_stale_handles_changes_nothing` | `destroy_buffer` | 別 device・表に無い識別子・世代の違う写し・`free` 済みと破棄済みの写しで、表の件数・一覧の件数・保留の数・手放した数が変わらない。自 device と別 device の同じ識別子のバッファが残り、後で破棄できる |
| `a_destroyed_buffer_is_rejected_by_later_records_and_by_the_submit` | `copy_buffer_to_buffer`・`clear_buffer`・`submit` | 破棄したバッファの記録が `InvalidArgument`。破棄の前に記録したコピーを含む投入が `InvalidArgument` で、投入の数と投入済みの表の件数が変わらない |
| `a_destroyed_bound_buffer_is_rejected_by_dispatch_and_by_the_submit` | `dispatch`・`dispatch_ex`・`submit` | 破棄したバッファを束縛する dispatch が `dispatch_ex: unknown buffer handle` で、記録先の記録が変わらない。束縛を記録した後の破棄で、投入が slot を含む `InvalidArgument` になり、投入の数が進まない |
| `destroying_after_a_simulated_loss_removes_the_entry_without_panicking` | `destroy_buffer` | 模擬のロストの後でも panic せず表から外れる。写しの破棄は何も変えない |

device の要る試験なので `#[ignore = "requires a CUDA device"]` を付けている。

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --lib backend_cuda::destroy_buffer_device_tests
```

device の無い環境では 5 件が `ignored` と数えられる。

## device の要る試験（3/4）

`crates/contract/src/backend_cuda.rs` の module `destroy_in_use_device_tests`（`#[cfg(all(test, feature = "fault-injection", feature = "native-blocking-wait"))]`）に置く。`--features backend-cuda` だけ、または `fault-injection` だけのビルドにはこの module が無い。どの試験も本体を別のスレッドで流して 30 秒で打ち切る。門は仕込む前に、バッファの確保と書き込みを済ませる。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `destroying_the_source_of_a_gated_copy_releases_it_after_completion` | `destroy_buffer`・`poll`・`upload` | 門で止めたコピーの元を破棄すると、解放の保留の数が 1・投入済みの表の件数が 1・手放した数が変わらない。完了の前の `poll` は `Pending` で、同じ値のまま。門を開けて 4 バイトを書いて stream を同期しても変わらない。完了の後の `poll` で保留が 0・手放した数が 1 増え、再利用の一覧の件数は変わらない。コピー先の読み戻しは元の内容と一致する |
| `a_timed_out_wait_keeps_a_destroyed_buffer_until_completion` | `destroy_buffer`・`wait_blocking`・`poll_ex` | 期限つきの `wait_blocking` が `Timeout` を返した後も、保留の数・投入済みの表の件数・手放した数が変わらず、`poll_ex` は `Pending`。門を開けて完了まで待つ `wait_blocking` の後に保留が 0・手放した数が 1 増える。読み戻しは元の内容と一致する |
| `free_returns_a_gated_buffer_to_the_pool_while_destroy_does_not` | `free`・`destroy_buffer`・`poll` | 腕ごとに新しい device で、門で止めたコピーの元を手放す。どちらも完了の前は保留が 1。完了の後の回収の点で保留が 0 になり、`free` は再利用の一覧の件数が 1 増えて手放した数は変わらない。破棄は一覧の件数が変わらず、手放した数が 1 増える |
| `destroy_and_free_on_one_submission_are_counted_together` | `destroy_buffer`・`free`・`poll` | 同じ投入の元を破棄し、先を `free` すると、保留の数は合計 2。完了の後の回収の点で 0 になり、一覧の件数が 1 増え、手放した数が 1 増える |

device の要る試験なので `#[ignore = "requires a CUDA device"]` を付けている。

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait --lib backend_cuda::destroy_in_use_device_tests
```

device の無い環境では 4 件が `ignored` と数えられる。
