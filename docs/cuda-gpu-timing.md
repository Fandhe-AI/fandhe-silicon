# CUDA の背後実装の `gpu_timing` の返しを device で照らす試験（TASK-608）の所在と本リポの現状

TASK-608 の作業のうち、CUDA の背後実装の `CommandQueue::gpu_timing` の 4 つの返しを device で照らす試験の所在と、Metal の試験との対応を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-608。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 試験のファイル | `crates/contract/tests/backend_cuda_gpu_timing.rs` | 同ファイル |
| `required-features` | `backend-cuda`・`fault-injection`・`native-blocking-wait` | `grep -n -A1 'backend_cuda_gpu_timing' crates/contract/Cargo.toml` |
| cfg | wasm32 以外 | 同ファイルの先頭 |
| 本体 | `crates/contract/src/backend_cuda.rs` の `gpu_timing`・`gpu_timing_of`・`Submissions::timing_of` | 同ファイル |
| 関連頁 | [cuda-query-set.md](cuda-query-set.md)（`gpu_timing` の部品と返しの条件） | 同頁 |

どの試験も `#[ignore = "requires a CUDA device"]` を付け、本体を別のスレッドで流して上限 30 秒で打ち切る。device は `ComputeOnly`・`ProductIndependent`。投入は空の記録先だけを使う。

## 4 つの返しと照らす試験

| 返し | 条件 | 照らす試験 |
| ---- | ---- | ---------- |
| `Available` | 表に時刻がある | `available_after_wait_blocking_is_read_only`・`available_after_a_sleep_then_wait_blocking`・`pending_while_gated_is_not_changed_by_reading`（どれも門で止めた投入を、門を開けた後に待つ）。`backend_cuda_query_set.rs` の `gpu_timing_follows_how_the_submission_was_waited` |
| `Pending` | 投入して完了していない、または解決の書き込みが残る | `pending_while_gated_is_not_changed_by_reading`。`backend_cuda_query_set.rs` の `gpu_timing_follows_how_the_submission_was_waited` |
| `Reclaimed` | 完了して回収された、時刻を残さずに完了した、または表から捨てられた投入 | `a_token_reclaimed_by_poll_stays_reclaimed`・`reclaimed_after_on_complete_delivery`。`backend_cuda_query_set.rs` の `the_oldest_of_1025_timed_submissions_is_reclaimed` |
| `Unavailable` | ロスト済み、別 device・世代違いの印、払い出していない番号（0 を含む） | `foreign_and_unissued_tokens_are_unavailable`。`backend_cuda_query_set.rs` の `simulated_loss_rejects_create_write_and_timing` |

- `gpu_timing` の呼び出しは表を変えず、回収もしない。`available_after_wait_blocking_is_read_only` は取得を繰り返しても同じ値が返ることを、`pending_while_gated_is_not_changed_by_reading` は取得を挟んでも後の待ちで時刻が残ることを照らす
- 時刻を残すのは `wait_blocking(token, None)` が `Ok` を返し、待ちの冒頭で投入が投入済みの表に残っていたときだけ。門を閉じずに投入した空の記録先は直ちに完了し、`submit` の末尾の回収で表から外れうるので、その後の待ちでは時刻が残らず `Reclaimed` になる。`poll` が回収した投入と、`on_complete` の callback が `Complete` を受けた投入は `Reclaimed` のまま

## Metal の試験との対応

Metal の試験は `crates/contract/tests/backend_metal_device.rs` にある（最後の行だけ `backend_metal_gpu_timing_lost.rs`）。

| Metal の試験 | CUDA の試験 |
| ------------ | ----------- |
| `gpu_timing_is_available_after_wait_blocking` | `backend_cuda_gpu_timing.rs` の `available_after_wait_blocking_is_read_only` |
| `gpu_timing_is_available_after_a_sleep_then_wait_blocking` | `backend_cuda_gpu_timing.rs` の `available_after_a_sleep_then_wait_blocking` |
| `gpu_timing_before_waiting_is_not_available_and_does_not_reclaim` | `backend_cuda_gpu_timing.rs` の `pending_while_gated_is_not_changed_by_reading`・`backend_cuda_query_set.rs` の `gpu_timing_follows_how_the_submission_was_waited` |
| `gpu_timing_of_a_token_reclaimed_by_poll_is_reclaimed` | `backend_cuda_gpu_timing.rs` の `a_token_reclaimed_by_poll_stays_reclaimed` |
| `gpu_timing_after_a_bounded_wait_is_not_available` | `backend_cuda_query_set.rs` の `gpu_timing_follows_how_the_submission_was_waited` |
| `gpu_timing_after_on_complete_is_not_available` | `backend_cuda_gpu_timing.rs` の `reclaimed_after_on_complete_delivery` |
| `gpu_timing_of_a_foreign_or_unissued_token_is_unavailable` | `backend_cuda_gpu_timing.rs` の `foreign_and_unissued_tokens_are_unavailable` |
| `gpu_timing_table_drops_the_oldest_after_1025_waits` | `backend_cuda_query_set.rs` の `the_oldest_of_1025_timed_submissions_is_reclaimed` |
| `backend_metal_gpu_timing_lost.rs` の `gpu_timing_is_unavailable_after_the_simulated_loss` | `backend_cuda_query_set.rs` の `simulated_loss_rejects_create_write_and_timing` |

## 確かめ方

`--ignored` を付けないと、全本が `ignored` と数えられ、device に触らない。

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait --test backend_cuda_gpu_timing
```

device の要る側は、次のコマンドで流す。`Available` の値は `--show-output` を付けたときだけ標準出力に出る。

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait --test backend_cuda_gpu_timing -- --ignored --show-output
```

## 完了の条件の確かめ（2/2）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-608。ポインタのみ）。

確かめの時点のコミットは `71957d4a492d431b8940342e273bd7fb9871ea9c`。1/2 の squash `3c46894c` と、`Available` の試験を直した `cc56148c` はその祖先にある。

| # | 確かめる項目 | 方法 | 見るところ |
| - | ------------ | ---- | ---------- |
| 1 | device に触らない試験 | `cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait --lib backend_cuda::gpu_timing_tests` | `test result: ok.` で `0 failed` |
| 2 | device の要る試験の宣言 | `cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait --test backend_cuda_gpu_timing`（`--ignored` を付けない） | 足した全本が `ignored, requires a CUDA device` と数えられ、`0 failed`。device に触らない。`Cargo.toml` の `[[test]]` の `required-features` は `backend-cuda`・`fault-injection`・`native-blocking-wait` |
| 3 | CI | 時点のコミットの push の `ci.yml` の run `48571062926` | 結論が `success`、`headSha` が時点のコミットと一致。verify のジョブのログで次を引くと `backend_cuda::gpu_timing_tests` の `ok` と `requires a CUDA device` の行が出る |

```sh
gh run view 48571062926 --json conclusion,headSha
gh run view 48571062926 --log | grep -e 'backend_cuda::gpu_timing_tests' -e 'backend_cuda_gpu_timing' -e 'requires a CUDA device'
```

出力の読み方:

- 通ったかは `test result: ok.` と `0 failed` で読む。`ignored` は流していないことを示し、通ったことを示さない
- `backend_cuda_gpu_timing` は `--ignored` を付けない限り全本が `ignored` で、通常の `cargo test` と CI はこの試験の本体を流さない

device の要る試験は「確かめ方」の節のコマンドで流す。値も見るときは `-- --ignored --show-output` を付ける。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/2 | 試験と対応の頁 | #14156 |
| 2/2 | 完了の条件の確かめ | #14157 |
