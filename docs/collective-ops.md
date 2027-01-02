# 集合通信の要求の検査と投入の突き合わせ

TASK-1802。private spec の本文は写さない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 所在

| 物 | 場所 |
| -- | ---- |
| 要求の型と検査 | `crates/core/src/collective/request.rs` |
| 突き合わせの表 | `crates/core/src/collective/matching.rs` |
| 使用の表の照らしと登録 | `crates/core/src/collective/completion.rs` |
| CPU の参照 | `crates/core/src/parity/collective_reference.rs` |
| 公開テスト | `crates/core/tests/collective_match.rs` |
| CPU の参照と、模擬の参加者の結果を比べる公開テスト | `crates/core/tests/collective_ops.rs` |
| 公開のパス | `fandhe_silicon_core::collective::{CollectiveRequest, CollectiveRange, ReduceOp}` |
| CPU の参照の公開のパス | `fandhe_silicon_core::parity::collective_reference`（feature `test-support`） |
| 背後実装の口（`#[doc(hidden)]`） | `fandhe_silicon_core::collective::{__BackendCollectiveMatcher, __BackendCollectiveMatch, __BackendCollectiveBuffer, __BackendCollectiveDependency}` |
| feature | 型は条件なし。`collective_match` は `test-support`。上限つきの待ちの試験は `native-blocking-wait` も要る |

## 要求

範囲は `CollectiveRange { buffer, offset, size }`（バイト）。`ReduceOp` は `Sum`・`Mean`・`Max`・`Min`。

| 要求 | 入力 | 書き換わる範囲 |
| ---- | ---- | -------------- |
| `AllReduce` | `range`・`dtype`・`op` | 全部の rank の `range` |
| `AllGather` | `input`・`output`（大きさは入力 × 参加者の数） | 全部の rank の `output` |
| `ReduceScatter` | `input`・`output`（大きさは入力 ÷ 参加者の数）・`dtype` | 全部の rank の `output` |
| `CopyFromRank` | `range`・`source` | `source` 以外の rank の `range` |
| `Send` | `range`・`to` | 無し（`range` は読む範囲） |
| `Receive` | `range`・`from` | その参加者の `range` |

## 拒否

`__BackendCollectiveMatcher::submit` が返す。拒むときは、突き合わせの表も使用の表も変えない。

| 条件 | 返し | 試験 |
| ---- | ---- | ---- |
| 参加者の group の device の並びが、表を作った group と違う | `InvalidArgument` | `a_participant_of_a_group_of_other_devices_is_rejected` |
| `resolve` が `Err` を返す | その値 | `malformed_ranges_and_types_are_rejected` |
| 大きさ 0・4 の倍数でない位置や大きさ・バッファの外 | `InvalidArgument` | 同上 |
| `AllReduce`・`ReduceScatter` の `Bool`・`ComplexF32`・`ComplexF16`、整数の `Mean` | `InvalidArgument` | 同上 |
| 出力の大きさが、表の「要求」の関係と合わない | `InvalidArgument` | 同上 |
| `ReduceScatter` の要素数が参加者の数で割り切れない | `InvalidArgument` | `an_element_count_not_divisible_by_the_group_size_is_rejected` |
| 同じ投入の入力と出力が重なる | `InvalidArgument` | `malformed_ranges_and_types_are_rejected` |
| `source` が参加者の数以上 | `InvalidArgument` | `a_different_source_rank_is_rejected` |
| `to`・`from` が参加者の数以上か、自分の rank | `InvalidArgument` | `send_and_receive_are_matched_per_pair_in_either_order` |
| 種類・型・演算・大きさ・`source` が、最初の投入と違う | `InvalidArgument` | `a_submission_that_differs_from_the_first_is_rejected_and_can_be_corrected`・`a_different_source_rank_is_rejected` |
| `Send` と `Receive` の大きさが違う | `InvalidArgument`（後に来た側） | `send_and_receive_are_matched_per_pair_in_either_order` |
| ほかの参加者の範囲と同じ実体で重なる | `InvalidArgument` | `a_range_shared_with_another_rank_is_rejected`・`a_send_and_a_receive_that_share_a_range_are_rejected` |
| 使用の表に載るバッファで、`after` が指さず完了を見ていない | `InvalidArgument` | `a_buffer_of_a_waiting_submission_needs_its_completion` |
| 使用の表に載るバッファで、載せた集合通信が失敗している（`after` が指していても。突き合わせの表の手放しで取り下げたものを除く） | `InvalidArgument`（`__BackendCollectiveUses::check`） | `a_failed_operation_is_rejected_even_when_listed`（`completion.rs` の単体テスト） |

## 突き合わせの動き

`submit` の `Ok` は、完了の値と `Option<__BackendCollectiveMatch<T>>` の組。

- `Send`・`Receive` 以外の要求は、その rank で何回目の `submit` かで入る先が決まる。全部の rank の分が入った呼び出しで `Some` になる。`group_size()` が 1 なら毎回 `Some`。
- `Send`・`Receive` は上の回数に数えない。(送り元, 送り先) を鍵にした列の先頭と向きが逆なら、その呼び出しで `Some` になり、逆でなければ列の末尾に入る。
- `__BackendCollectiveMatch` は `operation`・`payloads`・`after` を持つ。`payloads` と `after` の添字は対応し、rank の番号順。`Send`・`Receive` では添字 0 が送る側。
- `after` の要素の型 `__BackendCollectiveDependency` が持つ口は `poll` だけ。これが `Complete` を返しても、`__BackendCollectiveUses::check` の結果は変わらない。
- `Send`・`Receive` の `operation` は、2 つの rank の `report_done` がそろうと `Complete` になる。
- `submit` が `Ok` なら、2 つ目が `None` でも、渡した `uses` の `in_use` はそのバッファに `true` を返す。
- `__BackendCollectiveUses::check_and_record` は、表の錠を 1 回取り、渡した全部のバッファの `check` が通ったときだけ載せる。
- 突き合わせの表を落とすと、`Some` になっていない投入の完了の値は `BackendFailure` になり、そのバッファは使用の表から外れる。`Some` で返した `operation` には触れない。
- 呼び手が守ることは `__BackendCollectiveMatcher::submit` の rustdoc のとおり。

## CPU の参照

入力と返しはバイト列。`inputs[r]` が rank `r` の入力。拒むときは `InvalidArgument`。

| 関数 | 返し | 拒む入力 |
| ---- | ---- | -------- |
| `reference_all_reduce` | 全部の入力を要素ごとに `op` で合わせた結果 | 入力が無い、長さが 0・そろわない・要素の倍数でない、`Bool`・`ComplexF32`・`ComplexF16`、整数の `Mean` |
| `reference_all_gather` | 入力を rank の順に並べた列 | 入力が無い、長さが 0・そろわない |
| `reference_reduce_scatter` | 和を入力の数で等分し、添字 `r` に rank `r` の区間を入れた列 | 入力が無い、長さが 0・そろわない・要素の倍数でない、`Bool`・`ComplexF32`・`ComplexF16`、要素数が入力の数で割り切れない |
| `reference_copy_from_rank` | rank `source` の入力 | 入力が無い、長さが 0・そろわない、`source` が入力の数以上 |

整数の `Sum` は `wrapping_add` で足す（`U32` の `u32::MAX`・2・3 は 4、`I32` の `i32::MAX`・1 は `i32::MIN`）。`F32`・`F16` の和と平均は、rank 0 から順に f64 で足し（平均は f64 で割り）、要素の型へ 1 回だけ丸める。

## 試験

| 試験 | 示す動き |
| ---- | -------- |
| `the_kth_submissions_of_each_rank_are_matched` | 各 rank の k 番目の投入がそろい、全部の報告で完了する |
| `a_submission_that_differs_from_the_first_is_rejected_and_can_be_corrected` | 食い違う投入を拒み、先の投入が残って、直した投入でそろう |
| `a_different_source_rank_is_rejected` | 範囲外の `source` と、食い違う `source` を拒む |
| `malformed_ranges_and_types_are_rejected` | 範囲・型・出力の大きさの誤りと、別の device のハンドルを拒む |
| `a_range_shared_with_another_rank_is_rejected` | ほかの参加者と重なる範囲を拒み、重ならない範囲を受ける |
| `a_send_and_a_receive_that_share_a_range_are_rejected` | 相手の範囲と重なる `Receive` を拒み、重ならない範囲でそろう |
| `send_and_receive_are_matched_per_pair_in_either_order` | 組ごとに投入の順でそろい、2 つの rank の報告で完了する |
| `send_and_receive_do_not_count_as_group_submissions` | `Send` は、ほかの要求の順の数えに入らない |
| `a_buffer_of_a_waiting_submission_needs_its_completion` | 待っている投入のバッファは、`after` に完了の値があるときだけ受ける |
| `a_match_returns_what_each_rank_waits_for` | そろったときに rank ごとの `after` が返る |
| `a_send_can_match_before_the_waiting_submission_it_follows` | 待っている投入より先に `Send` がそろっても `after` が返り、表の手放しで前提が失敗になる |
| `a_rejected_submission_records_none_of_its_buffers` | 拒んだ投入のバッファは 1 件も載らない |
| `two_groups_that_share_a_device_do_not_both_take_a_buffer` | 1 つの使用の表を分け合う 2 つの突き合わせの表へ同じバッファを同時に投入すると、片方だけが通る |
| `a_participant_of_a_group_of_other_devices_is_rejected` | 違う device の並びの group の参加者を拒み、同じ並びの group は受ける |
| `a_group_of_one_is_matched_at_once` | 1 rank の group では、最初の呼び出しが `Some` を返す |
| `dropping_the_matcher_fails_waiting_submissions_and_frees_their_buffers` | 手放しで、そろっていない投入が失敗して表から外れ、そろった分は残る |
| `an_element_count_not_divisible_by_the_group_size_is_rejected` | 割り切れない要素数を拒む |
| `every_operation_rejects_a_zero_or_misaligned_range` | `AllReduce` のほかの 5 つの要求が、大きさ 0 と、4 の倍数でない位置・大きさ・バッファを超える範囲を拒む |
| `every_group_operation_rejects_a_size_or_type_that_differs_from_the_first` | `AllGather`・`ReduceScatter`・`CopyFromRank` が、先の投入と大きさか型の違う投入を拒み、直した投入でそろう |
| `a_reduce_scatter_output_that_is_not_a_multiple_of_four_bytes_is_rejected` | `F16` の `ReduceScatter` が、出力の大きさが 4 の倍数でない投入を拒む |
| `a_send_without_its_receive_times_out` | 相手の無い `Send` の上限つきの待ちは `Timeout` で、相手が来て報告がそろうと `Ok`（`native-blocking-wait`） |
| `reduction_references_have_fixed_values` | `U32`・`I32`・`F32`・`F16` の合わせた結果が固定の値と一致する |
| `a_nan_in_any_rank_gives_a_nan` | どの rank の NaN も、4 つの演算の結果の同じ要素を NaN にする |
| `copying_references_follow_the_rank_order` | 並べる・写す・分ける結果が rank の順になり、範囲外の `source` を拒む |
| `references_reject_unusable_inputs` | 使えない入力を `InvalidArgument` で拒む |
| `simulated_participants_agree_with_the_references` | 1〜4 rank の模擬の参加者が投入してそろった集合通信の結果が、CPU の参照と一致する（`U32`・`I32` と `AllGather`・`CopyFromRank`・`Send`・`Receive` はバイト列の一致、`F32`・`F16` の合わせる要求は許容差 `T1`） |

## 確かめ方

- `cargo test -p fandhe-silicon-core --features test-support --test collective_match`
- `cargo test -p fandhe-silicon-core --features test-support,native-blocking-wait --test collective_match`
- `cargo test -p fandhe-silicon-core --features test-support --test collective_ops`

## 完了の条件の確かめ（5/5）

private spec 側の記録に従う（ポインタのみ）。

時点のコミット: `9f20d15c`。

| # | 確かめる項目 | 方法 | 結果 |
| ---- | ---- | ---- | ---- |
| 1 | 要求の検査と突き合わせの試験 | `crates/core/tests/collective_match.rs` の `#[test]` の名前を引き、下の 1 番目と 2 番目の `cargo test` を流す | 18 本（下の表の「検査・突き合わせ」）。`a_send_without_its_receive_times_out` は `native-blocking-wait` の裏で、2 番目にだけ入る |
| 2 | CPU の参照と、模擬の参加者の試験 | `crates/core/tests/collective_ops.rs` の `#[test]` の名前を引き、下の 3 番目を流す | 5 本（下の表の「参照・模擬の参加者」） |
| 3 | 完了の値の `Debug` の試験 | `crates/core/tests/collective_stub.rs` の下の表の「`Debug`」を、下の 4 番目で流す | 4 番目の `cargo test` の中で通る |
| 4 | 流した試験 | 下の 6 つの `cargo test` | 上から順に `ok. 17 passed; 0 failed`、`ok. 18 passed; 0 failed`、`ok. 5 passed; 0 failed`、`ok. 12 passed; 0 failed`、`ok. 21 passed; 0 failed`、`--doc` は `ok. 2 passed; 0 failed` が 2 回。終了コードはどれも 0 |
| 5 | unsafe の差 | 4 段の squash 自身の差（`<c>^..<c>`）の `crates` の追加行と削除行（コメント行を含む）から `unsafe` の語を数える | `fd09a0cd`・`1f6adf81`・`27cdd79c`・`61b85cc6` の順に 0・0・0・0 |
| 6 | 依存の差 | 同じ範囲の `Cargo.lock`・`deps-approved.toml`・`deny.toml`・ルートの `Cargo.toml`・`crates/core/Cargo.toml` の差、`make deps-check` | `Cargo.lock`・`deps-approved.toml`・`deny.toml`・ルートの `Cargo.toml` の差は無し。`crates/core/Cargo.toml` の差は `1f6adf81` と `27cdd79c` が `[[test]]` の 1 節だけ、`fd09a0cd` と `61b85cc6` は無し。`make deps-check` の終了コードは 0 |
| 7 | main の push の CI | `gh run view 51298069025 --json conclusion,headSha,event,headBranch,jobs` | run `51298069025`・conclusion `success`・event `push`・branch `main`・headSha `61b85cc63a6573337081bc730d7a34ae979559e0`。`PR title (Conventional Commits)` は `skipped`、ほかの 8 ジョブ（`ci-complete` を含む）は `success`。headSha は 4/5 のマージの commit そのもので、祖先の確かめ（`git merge-base --is-ancestor`）の終了コードは 0 |

| 区分 | 試験 |
| ---- | ---- |
| 検査・突き合わせ | `the_kth_submissions_of_each_rank_are_matched`・`a_submission_that_differs_from_the_first_is_rejected_and_can_be_corrected`・`a_different_source_rank_is_rejected`・`malformed_ranges_and_types_are_rejected`・`a_range_shared_with_another_rank_is_rejected`・`a_send_and_a_receive_that_share_a_range_are_rejected`・`send_and_receive_are_matched_per_pair_in_either_order`・`send_and_receive_do_not_count_as_group_submissions`・`a_buffer_of_a_waiting_submission_needs_its_completion`・`a_match_returns_what_each_rank_waits_for`・`a_send_can_match_before_the_waiting_submission_it_follows`・`a_rejected_submission_records_none_of_its_buffers`・`two_groups_that_share_a_device_do_not_both_take_a_buffer`・`a_participant_of_a_group_of_other_devices_is_rejected`・`a_group_of_one_is_matched_at_once`・`dropping_the_matcher_fails_waiting_submissions_and_frees_their_buffers`・`an_element_count_not_divisible_by_the_group_size_is_rejected`・`a_send_without_its_receive_times_out` |
| 参照・模擬の参加者 | `reduction_references_have_fixed_values`・`a_nan_in_any_rank_gives_a_nan`・`copying_references_follow_the_rank_order`・`references_reject_unusable_inputs`・`simulated_participants_agree_with_the_references` |
| `Debug` | `completion_debug_shows_only_the_group_name_and_size` |

```sh
cargo test -p fandhe-silicon-core --features test-support --test collective_match
cargo test -p fandhe-silicon-core --features test-support,native-blocking-wait --test collective_match
cargo test -p fandhe-silicon-core --features test-support --test collective_ops
cargo test -p fandhe-silicon-core --features test-support,native-blocking-wait --test collective_stub
cargo test -p fandhe-silicon-core --features native-blocking-wait --lib collective
cargo test -p fandhe-silicon-core --doc collective
make deps-check
```

拒む入力の試験を 3 本足した後の `collective_match` は、上の 1 番目の `cargo test` で 20 本、2 番目で 21 本（上の表の 17 本・18 本は、時点のコミットの値）。

この module が持たない操作: 利用者が呼ぶ集合通信の操作の口（`CollectiveRequest` を引数に取る公開の関数は `#[doc(hidden)]` の `__BackendCollectiveMatcher::submit` だけで、`Device`・`CollectiveGroup`・`CollectiveParticipant` に要求を受ける method は無い）。
