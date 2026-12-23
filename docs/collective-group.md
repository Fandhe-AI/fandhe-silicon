# 名前を付けた group と rank・集合通信の完了の値

TASK-1801。private spec の本文は写さない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 所在

| 物 | 場所 |
| -- | ---- |
| 型と単体試験 | `crates/core/src/collective.rs` |
| 完了の値・報告の口・使用の表と単体試験 | `crates/core/src/collective/completion.rs` |
| 模擬の参加者（`test-support`） | `crates/core/src/stub_collective.rs` |
| 公開テスト | `crates/core/tests/collective_group.rs`・`crates/core/tests/collective_stub.rs` |
| 公開のパス | `fandhe_silicon_core::collective::{CollectiveGroup, CollectiveParticipant, CollectiveCompletion, CollectiveStatus}` |
| feature | 型は条件なし。`wait_blocking` は `native-blocking-wait`。`StubCollective`・`StubRead`（`fandhe_silicon_core::stub_collective`）は `test-support`。`collective_group` は `test-support`、`collective_stub` は `test-support` と `native-blocking-wait` |

## 口

| 口 | 入力 | 返し |
| -- | ---- | ---- |
| `CollectiveGroup::new` | `&str`・`&[&dyn Device]` | group。rank はスライスの添字 |
| `CollectiveGroup::name` | group | 名前 |
| `CollectiveGroup::size` | group | device の数（`u32`） |
| `CollectiveGroup::participant` | rank | `CollectiveParticipant` |
| `CollectiveParticipant::rank` | 参加者 | rank |
| `CollectiveParticipant::group_size` | 参加者 | device の数 |

- `CollectiveGroup<'d>` のフィールドは `&'d dyn Device` の列。借用中の `destroy` は `E0505`（rustdoc の例）。
- `name` の一意性は調べない。`participant` は `&self` を取る（`ranks_and_names_may_be_repeated`）。
- `Metal` と `Cuda` が混じる列を受ける（`equal_generations_on_different_backends_are_distinct_devices`）。
- 重複の判定の鍵は `(backend(), generation())`（同上・`the_same_device_twice_is_rejected`）。
- `Debug` の出力のフィールドは `name` と `size`（`debug_shows_only_the_name_and_the_size`）。

## 拒否

`errors_follow_the_check_order` が示す重なりの順は、`Unsupported`・`DeviceLost`・重複の `InvalidArgument` の 3 つの間（この順に先のものが返る）。

| 条件 | 返し |
| ---- | ---- |
| `name.is_empty()` | `InvalidArgument` |
| `devices.is_empty()` | `InvalidArgument` |
| `u32::try_from(devices.len())` が失敗 | `InvalidArgument` |
| `backend()` が `Vulkan`・`Dx12Compute`・`Gl` | 添字が最小のものの `Unsupported { op: "collective_group", backend }` |
| 2 回の `generation()` が不一致 | `DeviceLost`（2 回目の値） |
| `(backend(), generation())` が一致する 2 要素 | `InvalidArgument`（文言に 2 つの添字） |

`participant` は `rank >= size` に `InvalidArgument` を返す。空の名前を除き、`InvalidArgument` の文言には group の名前が入る。

## 試験

| 試験 | 示す動き |
| ---- | -------- |
| `ranks_follow_the_given_order` | rank が渡した並びの順になる |
| `empty_name_and_empty_list_are_rejected` | 空の名前と空の並びを拒む |
| `the_same_device_twice_is_rejected` | 同じ device の重複を拒み、その後は同じ device で作れる |
| `vulkan_and_dx12_devices_are_unsupported` | `Vulkan`・`Dx12Compute` が混じると `Unsupported` |
| `gl_devices_are_unsupported` | `Gl` が混じると `Unsupported`。返る種類は、並びで先に拒まれる device のもの |
| `equal_generations_on_different_backends_are_distinct_devices` | 背後実装が違えば、世代が同じでも別の device |
| `a_generation_that_changes_is_device_lost` | 世代が変わる device は `DeviceLost` |
| `a_rank_not_less_than_the_size_is_rejected` | `rank >= size` を拒み、文言に名前が入る |
| `ranks_and_names_may_be_repeated` | 同じ rank と同じ名前を繰り返せる |
| `debug_shows_only_the_name_and_the_size` | `Debug` に adapter の名前が出ない |
| `errors_follow_the_check_order` | 重複より `Unsupported`・`DeviceLost` が先に返る |
| `separately_created_stub_devices_are_distinct` | 別々に作った `StubDevice` は別の device |

長さの変換の境界は `collective.rs` の単体試験で確かめる。

## 完了の値と待ち

| 口 | 入力 | 返し |
| -- | ---- | ---- |
| `CollectiveCompletion::poll` | 完了の値 | 待たずに `CollectiveStatus`（`Pending`・`Complete`）か、失敗の `Err` |
| `CollectiveCompletion::wait_blocking` | `Option<Duration>` | 終わるまで待って `Ok` か `Err`。上限を超えると `Timeout` |

- 報告の対象の rank の `report_done` がそろうと `Complete`。対象は、`Send`・`Receive` では組の 2 rank、ほかは group の全部の rank。`report_failed` が 1 回でもあれば、直後から `poll` は先着の `error` を `Err` で返す。
- `Err(Timeout)` の後も `poll` は `Pending` で、待ちを呼び直せる。`limit` が `None` の呼び出しに `Timeout` は無い。
- `CollectiveCompletion` は `Clone` を持たない（rustdoc の例。`E0277`）。
- `CollectiveCompletion` の `Debug` の出力のフィールドは `group` と `size`（`completion_debug_shows_only_the_group_name_and_size`）。

## 背後実装の口

`#[doc(hidden)]` で、背後実装だけが使う。

| 口 | 動き |
| -- | ---- |
| `__BackendCollectiveOperation::__backend_new` | group と操作の名前から 1 回分を作る。group は借り続けない |
| `completion` | 同じ状態を見る完了の値を返す |
| `report_done`・`report_failed` | rank の結果を 1 回だけ受ける。`rank >= size`、報告の対象でない rank、2 回目は `InvalidArgument` |
| 手放し | 報告していない rank が残り、失敗が無ければ `BackendFailure`（`backend` は rank 0 の device の種類） |
| `__BackendCollectiveUses::record` | バッファを使う集合通信を載せる |
| `__BackendCollectiveUses::check` | 投入がバッファを使えるかを返す（下の表） |
| `__BackendCollectiveUses::in_use` | 載せた集合通信に、報告していない rank が残るものがあるか |

表は `BufferHandle` の `__backend_generation`・`__backend_id`・`__backend_device_id` の組で引く（`the_key_is_generation_id_and_device_id`）。

`check` の返しは、`record` で載せた集合通信ごとに決まる。1 つでも拒まれれば `Err`。

| `poll`・`wait_blocking` の側の状態 | `after` が指すか | `check` | 試験 |
| --------------------------------- | ---------------- | ------- | ---- |
| `Complete` か `Ok` を返した後 | どちらでも | `Ok` | `check_rejects_a_finished_operation_until_it_is_observed` |
| どちらも返していない（失敗なし） | 指す | `Ok` | `check_accepts_only_the_listed_completions` |
| どちらも返していない（失敗なし） | 指さない | `InvalidArgument` | 同上 |
| 失敗した（突き合わせの表の手放しで取り下げたものを除く） | どちらでも | `InvalidArgument` | `a_failed_operation_is_rejected_even_when_listed` |

## 完了の値と使用の表の試験

`collective/completion.rs` の単体試験。

| 試験 | 示す動き |
| ---- | -------- |
| `completes_only_after_every_rank_reports` | 全部の報告まで `Pending`。2 つの完了の値が同じ状態を見る |
| `the_first_failure_is_shown_at_once_and_kept` | 失敗はすぐ見え、最初の値が残る |
| `bad_and_repeated_reports_are_rejected_without_a_change` | `rank >= size` と 2 回目の報告を拒む |
| `dropping_before_every_report_fails_the_operation` | 手放しが `BackendFailure`。先の失敗は残る |
| `check_rejects_a_finished_operation_until_it_is_observed` | 完了を見るまで `check` が拒む |
| `check_accepts_only_the_listed_completions` | `after` に全部そろったときだけ通す |
| `a_failed_operation_is_rejected_even_when_listed` | 失敗は `after` にあっても拒む |
| `the_key_is_generation_id_and_device_id` | 鍵の 3 つのどれかが違えば別のバッファ |
| `a_failed_buffer_stays_in_use_until_every_rank_reports` | 失敗の後も報告が残る間は `in_use` が `true` |
| `a_dropped_operation_keeps_the_buffer_in_use` | 手放しの後も `in_use` が `true` |
| `observed_operations_leave_the_table_and_failed_ones_stay` | 完了を見たものは表から消え、失敗は残る |
| `the_shared_values_are_send_and_sync` | 3 つの型が `Send + Sync` |

feature `native-blocking-wait` の試験。

| 試験 | 示す動き |
| ---- | -------- |
| `a_zero_limit_looks_once_and_can_be_retried` | `Timeout` の後にもう一度待てる |
| `a_wait_without_a_limit_returns_a_finished_result` | `None` の待ちが、成功と失敗の結果を返す |
| `a_successful_wait_observes_the_completion` | `wait_blocking` の `Ok` で完了を見たことになる |
| `another_thread_wakes_on_the_last_report` | 最後の報告で待ちが戻る |
| `another_thread_wakes_on_a_failure` | 失敗の報告で待ちが戻る |
| `another_thread_wakes_when_the_operation_is_dropped` | 手放しで待ちが戻る |
| `a_wait_without_a_deadline_stays_until_the_last_report` | `None` と `Duration::MAX` の待ちが、終わっていない操作で `Timeout` にならず、最後の報告で `Ok` を返す |

## 模擬の参加者

`StubCollective` は、GPU も背後実装も使わずに 1 回分の集合通信を流す。バッファはホストのバイト列。

| 口 | 動き |
| -- | ---- |
| `StubCollective::new` | group・rank ごとのバッファ・`work` を受ける。バッファの数が `group.size()` と違えば `InvalidArgument`。group は借り続けない |
| `arrive` | その rank のバッファを使用の表に載せ、完了の値を返す。`rank >= size` と 2 回目は `InvalidArgument` |
| `finish` | その rank の成功。全部の rank の `arrive` の前は `InvalidArgument`。最後の呼び出しが `work` を 1 回だけ流してから報告する |
| `fail` | その rank の失敗。以後 `work` は流れない |
| `read` | 使用の表の `check` を通ったときだけ `StubRead` を返す |
| `StubRead::bytes` | 待たずに、全部の rank の成功の報告の後は結果の写し、失敗なら `Err`、ほかは `Ok(None)`。成功の経路では完了を見たことにしない |

`finish`・`fail` を呼んだ rank への `finish`・`fail` と、`rank >= size` は `InvalidArgument`。全部の rank の報告の前に `StubCollective` を落とすと、先の失敗が無ければ `BackendFailure` になる。

## 模擬の参加者の試験

`crates/core/tests/collective_stub.rs`。

| 試験 | 示す動き |
| ---- | -------- |
| `every_rank_gets_the_result_after_completion` | 完了の後、全部の rank の結果が要素ごとの和に一致し、`work` は 1 回 |
| `a_wait_past_the_limit_times_out_and_can_be_repeated` | 上限を超えた待ちは `Timeout`。その間は `read` を拒み、待ち直すと `Ok` |
| `a_waiting_thread_returns_after_the_last_finish` | 別のスレッドの待ちが、最後の `finish` の後に戻る |
| `a_finished_operation_is_rejected_until_its_completion_is_observed` | 終わっていても、完了を見る前の `read` は拒む |
| `a_read_after_the_completion_is_accepted_before_the_end` | `after` つきの `read` は終わる前でも受ける。別の集合通信の完了の値では通らない |
| `a_rank_cannot_read_or_finish_before_every_rank_arrives` | 全部の `arrive` の前は、投入した rank の `read` と `finish` を拒む |
| `a_failure_reaches_every_rank` | 失敗が全部の rank の待ち・`poll`・`read` に出て、`work` は流れない |
| `dropping_the_completions_and_the_group_keeps_the_operation` | 完了の値・group・device を落としても操作が終わる |
| `dropping_the_stub_wakes_a_waiting_thread` | 途中の手放しで、待ちが `BackendFailure` で戻り、先に受けた `StubRead::bytes` も `BackendFailure` になる |
| `a_group_of_one_completes_with_rank_zero` | 1 個の group は rank 0 だけで完了する |
| `bad_arguments_and_repeated_calls_are_rejected` | バッファの数の違い・`rank >= size`・2 回目の呼び出しを拒む |
| `completion_debug_shows_only_the_group_name_and_size` | `CollectiveCompletion` の `Debug` に group の名前と大きさだけが出る |

`crates/core/src/stub_collective.rs` の単体試験 `bytes_waits_for_every_report` は、結果があっても報告がそろうまで `bytes` が `Ok(None)` を返し、`bytes` の後も `after` の無い `read` を拒むことを示す。

## 確かめ方

- `cargo test -p fandhe-silicon-core --features test-support --test collective_group`
- `cargo test -p fandhe-silicon-core --features test-support,native-blocking-wait --test collective_stub`
- `cargo test -p fandhe-silicon-core --lib collective`
- `cargo test -p fandhe-silicon-core --features test-support --lib stub_collective`
- `cargo test -p fandhe-silicon-core --features native-blocking-wait --lib collective`
- `cargo test -p fandhe-silicon-core --doc collective`

## 完了の条件の確かめ（4/4）

private spec 側の記録に従う（ポインタのみ）。

時点のコミット: `1c87f731`。

| # | 確かめる項目 | 方法 | 結果 |
| ---- | ---- | ---- | ---- |
| 1 | group と rank の試験 | `crates/core/tests/collective_group.rs` の `#[test]` の名前を `git grep` で引く | 11 本（下の表の「group・rank」） |
| 2 | 完了待ちの試験 | `crates/core/tests/collective_stub.rs` の `#[test]` の名前を `git grep` で引き、`collective/completion.rs` の単体試験を流す | 公開テストは 11 本（下の表の「完了待ち」）。単体試験は下のコマンドの 3 番目の `--lib collective` に入り、feature `native-blocking-wait` の裏の待ちの試験（`collective::completion::tests::blocking`）は 5 番目の `--features native-blocking-wait --lib collective` にだけ入る |
| 3 | 流した試験 | 下の 6 つの `cargo test` | 上から順に `ok. 11 passed; 0 failed`、`ok. 11 passed; 0 failed`、`ok. 14 passed; 0 failed`、`ok. 1 passed; 0 failed`、`ok. 21 passed; 0 failed`、`--doc` は `ok. 2 passed; 0 failed` が 2 回。終了コードはどれも 0 |
| 4 | unsafe の差 | 3 段の squash 自身の差（`<c>^..<c>`）の `crates` の追加行から、コメント行を除いて `unsafe` を数える | `0ba3657e`・`0ad675cc`・`05b70565` の順に 0・0・0 |
| 5 | 依存の差 | 同じ範囲の `Cargo.lock`・`deps-approved.toml`・`deny.toml`・`crates/core/Cargo.toml` の差、`make deps-check` | `Cargo.lock`・`deps-approved.toml`・`deny.toml` の差は無し。`crates/core/Cargo.toml` の差は `0ba3657e` と `05b70565` が `[[test]]` の 1 節だけ、`0ad675cc` は無し。`make deps-check` の終了コードは 0 |
| 6 | main の push の CI | `gh run view 51074456368 --json conclusion,headSha,event,headBranch,jobs` | run `51074456368`・conclusion `success`・event `push`・branch `main`・headSha `05b705654396fc17d96a21c14c820b41c1b47410`。`PR title (Conventional Commits)` は `skipped`、ほかの 8 ジョブ（`ci-complete` を含む）は `success`。headSha は 3/4 のマージの commit そのもので、祖先の確かめ（`git merge-base --is-ancestor`）の終了コードは 0 |

| 区分 | 試験 |
| ---- | ---- |
| group・rank | `ranks_follow_the_given_order`・`empty_name_and_empty_list_are_rejected`・`the_same_device_twice_is_rejected`・`vulkan_and_dx12_devices_are_unsupported`・`equal_generations_on_different_backends_are_distinct_devices`・`a_generation_that_changes_is_device_lost`・`a_rank_not_less_than_the_size_is_rejected`・`ranks_and_names_may_be_repeated`・`debug_shows_only_the_name_and_the_size`・`errors_follow_the_check_order`・`separately_created_stub_devices_are_distinct` |
| 完了待ち | `every_rank_gets_the_result_after_completion`・`a_wait_past_the_limit_times_out_and_can_be_repeated`・`a_waiting_thread_returns_after_the_last_finish`・`a_finished_operation_is_rejected_until_its_completion_is_observed`・`a_read_after_the_completion_is_accepted_before_the_end`・`a_rank_cannot_read_or_finish_before_every_rank_arrives`・`a_failure_reaches_every_rank`・`dropping_the_completions_and_the_group_keeps_the_operation`・`dropping_the_stub_wakes_a_waiting_thread`・`a_group_of_one_completes_with_rank_zero`・`bad_arguments_and_repeated_calls_are_rejected` |

```sh
cargo test -p fandhe-silicon-core --features test-support --test collective_group
cargo test -p fandhe-silicon-core --features test-support,native-blocking-wait --test collective_stub
cargo test -p fandhe-silicon-core --lib collective
cargo test -p fandhe-silicon-core --features test-support --lib stub_collective
cargo test -p fandhe-silicon-core --features native-blocking-wait --lib collective
cargo test -p fandhe-silicon-core --doc collective
make deps-check
```

この module が持たない操作: 和・最大などの演算の口、rank ごとの投入の引数の突き合わせ、`MemoryOps` の `upload`・`download_blocking`・`download_async` に使用の表を当てる処理。
