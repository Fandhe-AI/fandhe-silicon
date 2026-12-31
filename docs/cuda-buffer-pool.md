# CUDA の背後実装のバッファの再利用の一覧とゼロ化（TASK-340）の所在と本リポの現状

TASK-340 の作業のうち、CUDA の背後実装の `MemoryOps::allocate`・`free` が使う再利用の一覧とゼロ化の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-340。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装 | `crates/contract/src/backend_cuda.rs` の 1 ファイル | `crates/contract/src/backend_cuda.rs` |
| 部品 | `ReusePool`・`retire_flow`・`BufferEntry`・`CudaDevice::settle_pool`・定数 `POOL_MAX_ENTRIES`・`POOL_MAX_BYTES` | `grep -n 'ReusePool\|retire_flow\|settle_pool' crates/contract/src/backend_cuda.rs` |
| cfg | feature `backend-cuda` かつ `not(target_arch = "wasm32")` | `crates/contract/src/lib.rs` |
| 試験 | 同じファイルの `tests` module。device に触らない | `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda` |
| device の取得・確保 | [cuda-device-request.md](./cuda-device-request.md)（TASK-160） | 同頁 |

## 再利用の一覧とゼロ化（1/4）

`allocate` と `free` の動き:

| 操作 | 順 | 呼ぶもの | 失敗のときの扱い |
| ---- | -- | -------- | ---------------- |
| `free` | 1 | 表から項目を外す（無ければ何もしない） | なし |
| `free` | 2 | 一覧に入れられるか確かめる（`would_accept`） | 入れられなければゼロ化を積まずに解放する |
| `free` | 3 | stream にゼロ化（`memset_zeros`）と完了の印（`record_event`）を積む。host は待たない | 積めなければ一覧に入れずに解放する |
| `free` | 4 | 待つ側に入れる（`retire`） | 入れられなければ解放する。panic は外へ出さない |
| `allocate` | 1 | 今までの検査（長さ 0・上限・`usize`） | 今までどおり |
| `allocate` | 2 | 待つ側の完了を問い合わせる（`settle_pool`） | 問い合わせが失敗したものは一覧から外して解放する |
| `allocate` | 3 | id を払い出し、長さと確保のときの用途のビットが一致するものを使える側から取り出す（`take`） | id が尽きたら `AllocationFailed`（一覧は減らさない） |
| `allocate` | 4 | 取れなければ `alloc_zeros` と `synchronize` で新規に確保する | 今までどおり |

上限は件数 16・大きさの合計 64 MiB で、待つ側と使える側の合計。件数と合計は `checked_add` で数え、あふれは入れない。
再利用の回数と、取り出した slot が直前に入れた slot と一致した回数を数える。

device に触らない試験:

| 試験 | 確かめること |
| ---- | ------------ |
| `pool_takes_only_settled_buffers_with_the_same_key` | 完了を確かめたものだけが、長さと用途のビットが一致する鍵で取り出される。回数の数え方 |
| `pool_drops_buffers_whose_zeroing_cannot_be_confirmed` | 完了を確かめられないものが一覧から外れて返り、件数と合計から引かれる。未完了のものは残る |
| `pool_counts_zeroing_entries_toward_the_limits` | 待つ側の分も件数と合計に数え、上限を超える入れ方は引数を返す |
| `retire_flow_skips_zeroing_when_rejected_and_keeps_failed_buffers_out` | 入れられないときはゼロ化を積まず、ゼロ化の失敗では一覧に入れず、バッファを返す |

## 境界の入力の試験（2/4）

device に触らない試験で、同じファイルの `tests` module にある。

| 試験 | 確かめること |
| ---- | ------------ |
| `pool_entry_limit_is_exact_on_the_zeroing_side_the_ready_side_and_both` | 件数 16 が待つ側だけ・使える側だけ・混在のどれでもちょうどで効き、17 件目は引数を返して一覧が変わらない。1 件外れる・取り出すと 1 件入る |
| `pool_byte_limit_is_exact_and_an_overflowing_sum_leaves_the_pool_unchanged` | 合計がちょうど上限まで入り、1 バイト多いと拒む。長さ `u64::MAX` と件数の `usize` のあふれでも一覧が変わらない |
| `pool_take_matches_only_when_both_length_and_usage_bits_are_equal` | 長さだけ・用途のビットだけ・両方違う鍵は `None` で何も変わらず、両方同じ鍵だけ取れる |
| `pool_settle_keeps_pending_moves_them_later_and_subtracts_only_failed_entries` | 未完了は残り、完了で使える側へ移り、失敗だけが件数と合計から引かれる。使える側のものは問い合わせず、空の一覧では問い合わせない |
| `pool_counts_a_slot_match_only_for_the_most_recently_put_slot` | 後に入れたものから取り、一致は直前に入れた slot のときだけ数える。拒まれた入れ方は直前の slot を動かさない |
| `pool_take_on_an_empty_pool_or_another_key_returns_none_without_counting` | 空の一覧・別の鍵・待つ側にしか無い鍵の取り出しは `None` で、何も数えない。最後の 1 件を取ると鍵が消える |
| `retire_flow_calls_zero_and_put_only_when_allowed_and_returns_what_put_returns` | 呼ぶ順と引数。受け入れないと `zero`・`put` を呼ばず、`zero` の失敗では `put` を呼ばない。本物の一覧と組んだ満杯の場合 |

確かめ方: `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda`

## device の要る試験（3/4）

device に触る試験は、同じファイルの `pool_device_tests` module にある。feature `native-blocking-wait` の組でだけコンパイルされ、各試験は `#[ignore = "requires a CUDA device"]` 付きで、既定では流れない。
再利用の回数・slot 一致の回数・一覧の件数・ハンドルの slot を読む試験専用の口 `test_pool_reuse_count`・`test_pool_slot_match_count`・`test_pool_len`・`test_slot_of` は、同じ feature の組でだけ存在する。

| 試験 | 確かめること |
| ---- | ------------ |
| `a_fresh_allocation_reads_back_all_zero` | 長さ 1・4096・4097・65,536・1 MiB の確保の直後に、全バイトが 0 で読める（4 の倍数を超える残りのバイトは、カーネルで別のバッファへ写して読む）。再利用の回数が 0 |
| `allocate_upload_and_download_blocking_round_trip` | 長さ 4・4100・1 MiB・16 MiB（`max_buffer_bytes` 以下のものだけ。超える長さは `not-run:` の行を出して飛ばす）で、upload した内容が `download_blocking` で同じに読める |
| `reused_buffers_never_expose_previous_contents_over_1000_rounds` | 長さ 4097 の全体への書き込み・`free`・`allocate` を 1,000 回くり返し、確保のたびに全バイトが 0（最後の 1 バイトは、カーネルで書き、カーネルで別のバッファへ写して読む）。最後に回数の 1 行を出し、再利用の回数が 1 以上であることを確かめる |
| `a_different_usage_is_not_reused` | 用途を替えた確保は再利用の回数を増やさず、ハンドルの用途は要求のもので全バイトが 0。元の用途での確保は回数が 1 増え、最初の slot と同じ |
| `a_freed_handle_does_not_alias_the_reused_buffer` | 同じ slot が再利用されても識別子は違い、解放済みハンドルの写しでの `upload` は `InvalidArgument`。写しでの `free` は一覧の件数を変えない |
| `the_pool_is_bounded_and_matches_only_the_same_length` | 上限より 4 本多く確保して全部 `free` すると、一覧の件数が上限ちょうど。長さの違う確保は再利用の回数を増やさない |

確かめ方（device を使わない）: `cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait --lib backend_cuda` は `39 passed; 0 failed; 17 ignored` で通る。`--features backend-cuda` だけの組は `11 ignored` のまま。

device のある環境での流し方: `cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait --lib backend_cuda::pool_device_tests -- --ignored`

## 完了の条件の確かめ（4/4）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-340。ポインタのみ）。

時点のコミット: `6ec43df`

| # | 確かめ | コマンド | 結果 |
| - | ------ | -------- | ---- |
| 1 | 部品と境界の試験 | `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda` | 39 passed; 0 failed; 11 ignored、終了コード 0 |
| 2 | device の要る試験の宣言 | `cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait --lib backend_cuda` | 39 passed; 0 failed; 17 ignored、終了コード 0 |
| 3 | 既存の device の要る試験 | `cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait --test backend_cuda_device` | 0 passed; 0 failed; 12 ignored、終了コード 0 |
| 4 | 個数テスト | `cargo test -p fandhe-silicon-contract --test backend_cuda_unsafe_count` | 1 passed、終了コード 0 |
| 5 | 公開 API | `make public-api-sdk-check` | `sdk_type_refs_total=0`、終了コード 0 |
| 6 | 依存の検査 | `make deps-check`、`grep -c '^\[\[approval\]\]' deps-approved.toml` | 終了コード 0、件数 5 |
| 7 | CI | `gh run view 42484964651 --json conclusion,headSha,jobs`（main の push の run） | conclusion success、headSha `6ec43df8046efae3e65048d4abeb85f6c3e42058`、`make verify (fmt + clippy + test)` success、`make verify + build-profiles (macos-latest)` success、`make deny (cargo-deny)` success |

(1) の出力。

```text
running 50 tests
test result: ok. 39 passed; 0 failed; 11 ignored; 0 measured; 13 filtered out; finished in 0.00s
```

(2) の出力。

```text
running 56 tests
test result: ok. 39 passed; 0 failed; 17 ignored; 0 measured; 13 filtered out; finished in 0.00s
```

(3) の出力。

```text
running 12 tests
test result: ok. 0 passed; 0 failed; 12 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

(4) の出力。

```text
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
```

(5) の出力。

```text
record: commit=6ec43df8046efae3e65048d4abeb85f6c3e42058 documents=10 public_items_total=13838 sdk_type_refs_total=0 sdk_other_refs_total=0 common_declared_deps=0 common_chip_deps=0
```

(6) の出力。

```text
[deps-check.sh] ok: all dependency requirements are pinned to =x.y.z and match deps-approved.toml
5
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/4 | 再利用の一覧とゼロ化 | #4429 |
| 2/4 | 境界の入力の試験 | #4430 |
| 3/4 | device の要る試験 | #4431 |
| 4/4 | 完了の条件の確かめ | #4432 |

## 今の値の補い（base 1417dc5）

記録時点の表と既存の節は書き換えない。以下は base `1417dc5` で観測した今の値（実行環境は GPU なしの Linux）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「device を使わない」確かめ方と (2) の行と出力（`backend-cuda,native-blocking-wait --lib backend_cuda`） | `39 passed; 0 failed; 17 ignored; 0 measured; 13 filtered out` → `50 passed; 0 failed; 17 ignored; 0 measured; 13 filtered out`（`running 67 tests`） | `cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait --lib backend_cuda` |
| (1) の行と出力（`--features backend-cuda --lib backend_cuda`） | `39 passed; 0 failed; 11 ignored; 0 measured; 13 filtered out` → `50 passed; 0 failed; 11 ignored; 0 measured; 13 filtered out`（`running 61 tests`） | `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda` |

## 今の値の補い（base 70ab958）

記録時点の表と既存の節は書き換えない。以下は base `70ab958` で観測した今の値（実行環境は GPU なしの Linux）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「device を使わない」確かめ方と (2) の行と出力（`backend-cuda,native-blocking-wait --lib backend_cuda`） | `50 passed; 0 failed; 17 ignored`（`running 67 tests`）→ `57 passed; 0 failed; 25 ignored; 0 measured; 13 filtered out`（`running 82 tests`） | `cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait --lib backend_cuda` |
| (1) の行と出力（`--features backend-cuda --lib backend_cuda`） | `50 passed; 0 failed; 11 ignored`（`running 61 tests`）→ `57 passed; 0 failed; 19 ignored; 0 measured; 13 filtered out`（`running 76 tests`） | `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda` |

## 今の値の補い（base 5b71dda）

記録時点の表と既存の節は書き換えない。以下は base `5b71dda` に対するこの変更の後の今の値。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「device を使わない」確かめ方と (2) の行と出力（`backend-cuda,native-blocking-wait --lib backend_cuda`） | `57 passed; 0 failed; 25 ignored`（`running 82 tests`）→ `80 passed; 0 failed; 38 ignored; 0 measured; 13 filtered out`（`running 118 tests`） | `cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait --lib backend_cuda` |
| (1) の行と出力（`--features backend-cuda --lib backend_cuda`） | `57 passed; 0 failed; 19 ignored`（`running 76 tests`）→ `80 passed; 0 failed; 24 ignored; 0 measured; 13 filtered out`（`running 104 tests`） | `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda` |

## 今の値の補い（base 90b8b4e）

記録時点の表と既存の節は書き換えない。以下は base `90b8b4e` に対するこの変更の後の今の値。所在は [cuda-copy-clear](cuda-copy-clear.md) の 2/3 の節（TASK-624）。

| 表の行 | 前の値 → 今の値 | 照らす試験 |
| ------ | --------------- | ---------- |
| 「再利用の一覧とゼロ化（1/4）」の `free` の表 | コピーに使っていないバッファの `free` は保留されない → 加えて、コピーに使ったバッファの `free` は投入の完了まで保留される | `buffers_freed_while_their_copy_is_gated_are_held_until_completion` |
| 同上 | 保留の解き方の記述なし → 保留したバッファは `allocate`・`submit`・`submit_many`・`poll` のどれを呼んでも、投入が終わっていれば解かれる | `held_buffers_are_released_at_each_recovery_point` |

## 今の値の補い（base 931ba492）

記録時点の表と既存の節は書き換えない。以下は base `931ba492` に対するこの変更の後の今の値。所在は [cuda-sticky-error](cuda-sticky-error.md) の 1/2 の節（TASK-194）。

| 表の行 | 前の値 → 今の値 | 照らす試験 |
| ------ | --------------- | ---------- |
| 「再利用の一覧とゼロ化（1/4）」の `free` の順 3 の、積めないとき | 一覧に入れずに解放する → 一覧に入れずに解放する。失敗が sticky error なら device をロストへ移し、`free` が戻るまでに通知を呼ぶ | `a_sticky_error_while_freeing_loses_the_device`（device の要る試験） |
| 「再利用の一覧とゼロ化（1/4）」の `allocate` の順 4 の、新規の確保の失敗 | 今までどおり → `alloc_zeros`・`synchronize` の sticky error は移した後の世代の `DeviceLost { generation }` で device をロストへ移す。ほかは今までどおり | `a_sticky_error_on_each_call_path_returns_device_lost_and_notifies_once`（device の要る試験） |

## 今の値の補い（base 67dfc423）

記録時点の表と既存の節は書き換えない。以下は base `67dfc423` に対するこの変更の後の今の値。

| 表の行 | 前の値 → 今の値 | 照らす試験 |
| ------ | --------------- | ---------- |
| 「再利用の一覧とゼロ化（1/4）」の `free` の順 2〜4 の「解放する」 | `CudaSlice` を落とす → `CudaDevice::release_slice` に渡す。memory pool を持つ device では、同期せずに落とす（cudarc が同じ stream に解放を積む）。持たない device では、前の失敗の記録を取り出してから stream を同期し、成功したときだけ落とす（cudarc の `Drop` も続けて同期するので、同期は 2 回になる。2 回目に待つ仕事は、ほかのスレッドがその間に積んだ分だけ）。失敗と panic では落とさずに手放し、そのバッファの GPU のメモリはプロセスが終わるまで使われたままになる | `release_confirmed_drops_the_buffer_only_after_a_successful_wait`・`release_confirmed_drops_without_waiting_when_the_release_is_stream_ordered`（device に触らない）、`a_buffer_of_a_failed_submission_is_returned_despite_an_earlier_record`・`a_buffer_is_kept_when_the_wait_before_its_release_fails`（device の要る試験） |
| 同じ表の `free` の順 3 のゼロ化の途中の panic | 記述なし → 積めないときと同じで、バッファを落とさずに `release_slice` に渡す | `retire_flow_returns_the_buffer_when_zeroing_panics`（device に触らない） |
| 同じ表の `allocate` の順 2 の「一覧から外して解放する」と、順 4 の `synchronize` の失敗 | `CudaSlice` を落とす → `release_slice` に渡す | `unconfirmed_zeroing_and_failed_allocations_release_through_the_same_path`（device の要る試験） |

手放したバッファは、解放の保留の数（`pending_release_count`）にも一覧の件数と大きさにも数えない（`a_buffer_is_kept_when_the_wait_before_its_release_fails`）。memory pool を持たない device では、同期の失敗と取り出した記録が sticky error なら device をロストへ移す。sticky error でない記録は取り出して捨てるので、次の操作の失敗として出ない（同じ試験と `a_buffer_of_a_failed_submission_is_returned_despite_an_earlier_record`）。

device の要る試験は `release_sync_device_tests` の 3 本で、`#[ignore = "requires a CUDA device"]`。device が memory pool を持つかを `memory_pools_supported=` の行で標準出力に出す。持つ device でも、試験のビルドだけの印 `release_as_without_pools` で、持たない device の分岐を `free`・`allocate` から通す。

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::release_sync_device_tests
```
