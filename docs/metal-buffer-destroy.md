# Metal の背後実装のバッファの明示の破棄（TASK-324）の所在と本リポの現状

TASK-324 の作業のうち、共通の口 `MemoryOps::destroy` と Metal の背後実装の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-324。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 口 | `crates/core/src/memory/ops.rs` の `MemoryOps::destroy(&self, buffer: BufferHandle)`。値で受け、戻り値は無く、既定の本体も無い。`compile_fail` の例を rustdoc に持つ | `git grep -n "fn destroy(&self, buffer" -- crates/core/src/memory/ops.rs` |
| 行き先 | 列挙 `ReleaseTo`（`Pool`・`Native`）。私有の `release_buffer(buffer, to)` を `free`（`Pool`）と `destroy`（`Native`）が呼ぶ | `git grep -n "enum ReleaseTo\|fn release_buffer" -- crates/contract/src/backend_metal.rs` |
| `free` との違い | `free` は 0 埋めして再利用の一覧へ回す（`GpuOnly` のバッファを除く。こちらは `free` でもネイティブの資源を手放す。[memory-placement](memory-placement.md)。ヒントが `MemoryUsage` の device は、`allocate` の系で確保したバッファの `free` でも、一覧へ回さずネイティブの資源を手放す。[metal-device-descriptor](metal-device-descriptor.md)）。`destroy` は 0 埋めも再利用の一覧への回しもせず、ネイティブの資源を手放す。一時資源は、どちらでも 0 で埋めて領域の空きへ戻す（[transient-buffer](transient-buffer.md)） | `git grep -n "fn destroy(&self, buffer" -- crates/contract/src/backend_metal.rs` |
| 使用中のとき | 手放しを遅らせる列 `pending` に `(BufferEntry, ReleaseTo)` を積む。`release_finished` が、終わった投入の項目を `let_go` で手放す。`Pool` は再利用の一覧へ（`allocate` の系で確保したバッファのうち、`GpuOnly` の物と、ヒントが `MemoryUsage` の device の物は `drop`）、`Native` は `drop` | `git grep -n "fn release_finished" -- crates/contract/src/backend_metal.rs` |
| 件数 | `pending_release_count` は `free` と `destroy` が遅らせた分の合計 | `git grep -n "fn pending_release_count" -- crates/contract/src/backend_metal.rs` |

## 試験（device に触らない）

| 試験 | 所在 |
| ---- | ---- |
| `destroyed_handle_is_invalid_argument` | `crates/core/tests/stub_device_memory.rs` |
| `destroy_ignores_foreign_and_unknown_handles` | `crates/core/tests/stub_device_memory.rs` |
| `destroy_forwards_and_drops_the_recorded_usage` | `crates/core/tests/validation_layer_checks.rs` |
| `destroy_does_not_fall_back_to_the_inner_free` | `crates/core/tests/validation_layer_checks.rs` |
| `destroy_rejects_later_use_like_free` | `crates/core/tests/stub_device_memory_destroy.rs` |
| `pending_release_count_after_destroy_matches_free` | `crates/core/tests/stub_device_memory_destroy.rs` |
| `destroy_of_another_devices_handle_leaves_own_buffer` | `crates/core/tests/stub_device_memory_destroy.rs` |
| `scoped_destroy_reaches_inner_destroy_once_and_never_free` | `crates/core/tests/stub_device_memory_destroy.rs` |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --features test-support,api-validation --test stub_device_memory_destroy --test stub_device_memory --test validation_layer_checks
make doctest-error-code-check
```

- 1 つ目は `test result: ok.` の行で失敗の数が 0 であることを見る
- `make doctest-error-code-check` は口の rustdoc の `compile_fail,E0505`・`compile_fail,E0382` のエラーコードを照合する

## 試験（device の要る）

どの試験も `#[ignore = "touches the Metal device; run only in a dedicated device session"]` 付き。`imp::buffer_destroy_device_tests` は feature `native-blocking-wait` と `fault-injection` の下にある。

| 試験 | module |
| ---- | ------ |
| `destroying_an_idle_buffer_releases_it_without_pooling` | `imp::device_tests::dispatch` |
| `destroying_a_buffer_of_a_held_submission_defers_without_pooling` | `imp::device_tests::dispatch` |
| `destroying_an_unused_buffer_skips_the_reuse_pool` | `imp::buffer_destroy_device_tests` |
| `destroying_foreign_unknown_or_stale_handles_is_ignored` | `imp::buffer_destroy_device_tests` |
| `destroying_a_buffer_of_a_gated_copy_defers_until_reclaim` | `imp::buffer_destroy_device_tests` |
| `destroying_a_buffer_of_a_timed_out_submission_keeps_it` | `imp::buffer_destroy_device_tests` |
| `a_destroyed_buffer_is_rejected_by_later_records_and_submissions` | `imp::buffer_destroy_device_tests` |
| `destroying_cancels_a_waiting_read` | `imp::buffer_destroy_device_tests` |
| `destroying_after_a_simulated_loss_does_not_panic` | `imp::buffer_destroy_device_tests` |
| `dropping_the_device_with_a_deferred_destroy_does_not_panic` | `imp::buffer_destroy_device_tests` |

## device の要る試験の流し方

```sh
cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait,fault-injection --lib -- --ignored buffer_destroy_device_tests device_tests::dispatch::destroying_
```

`--ignored` を付けたときだけ流れ、Metal の device の要る回でだけ流す。流した結果は書かない。

## 完了の条件の確かめ（4/4）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-324。ポインタのみ）。

2/4 の squash は `24c15442`（PR #22690）、3/4 の squash は `a55faaf7`（PR #22692）。値は `a55faaf7` で引いた。

| # | 項目 | 方法 | 値 |
| - | ---- | ---- | -- |
| (1) | 試験の名前 | 上の 18 本を `git grep -n "fn <名前>(" a55faaf7 -- crates` で 1 つずつ引く | どれも 1 件（同名の試験が別ファイルにある 2 本は `backend_metal.rs` で 1 件） |
| (2) | `#[ignore` | `backend_metal.rs` の行頭の属性（上の理由の字句）の数 | 2/4 の前 328、2/4 の後 330、3/4 の後 338。削除 0 |
| (3) | unsafe | 2/4 の前から `a55faaf7` までの `crates` の差で `unsafe` を含む行 | 0 |
| (4) | 依存 | 同じ範囲の `Cargo.lock`・`Cargo.toml`・`deps-approved.toml`・`deny.toml`・各 crate の `Cargo.toml` の差 | `crates/core/Cargo.toml` の `[[test]]` 1 項目（4 行）だけ。依存の行は 0 |
| (5) | CI | `a55faaf7` を祖先に持つ main の push の `ci.yml` | run `50720524897`（headSha `a55faaf7`）・結論 `success` |
