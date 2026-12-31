# GL の背後実装の問合せの組（TASK-2695・TASK-2696）

GL の背後実装が、問合せの種類から GL の target を選ぶ関数と、device の内側で組を作って破棄する関数と、問合せの命令を記録先へ足す関数と GL へ送る関数の所在と、模擬で確かめた動きを置く。
対応は TASK-2695・TASK-2696（private spec 側の記録に従う。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 選ぶ関数 | `crates/contract/src/backend_gl/query.rs` の `target`。`#![forbid(unsafe_code)]` で、GL を呼ばない | 同ファイル |
| GL の呼び出し | `crates/contract/src/backend_gl/gl.rs` の `Current::create_query`・`delete_query`・`begin_query`・`end_query`・`write_timestamp`・`write_results_to_buffer`・`query_result`・`write_buffer`（[gl-backend-skeleton](gl-backend-skeleton.md)） | 同ファイル |
| 作成と破棄 | `crates/contract/src/backend_gl/device/query_sets.rs` の `GlDevice::create_query_set`・`destroy_query_set` | 同ファイル |
| 命令の記録 | 同じファイルの `GlDevice::begin_query`・`end_query`・`write_timestamp`。命令は `crates/contract/src/backend_gl/encoder.rs` の `Command`（[gl-command-encoder](gl-command-encoder.md)）。dispatch の記録（[gl-pipeline-input](gl-pipeline-input.md)）も `WriteTimestamp` を足す | 同ファイル |
| 命令の実行 | 同じファイルの `QuerySets::begin`・`end`・`write_timestamp`。投入（[gl-submit](gl-submit.md)）が順番の間に呼ぶ | 同ファイル |
| 解決 | 同じファイルの `GlDevice::resolve_query_set`（記録）・`run_resolve`（実行）。台帳は共通の `ResolveLedger`（`crates/core/src/query_set.rs`） | 同ファイル |
| 呼ぶ所 | 作成・破棄・記録を呼ぶのは試験だけなので、公開の投入がこの命令を実行することは無い。右のコマンドが出す試験でない行は、上の「命令の実行」のもの。`Device::query_sets()` は `None` | `grep -rnE '\.((create\|destroy\|resolve)_query_set\|(begin\|end)_query\|write_timestamp)\(' crates/contract/src/backend_gl` |

## target の選び方

試験は `backend_gl::query::tests`。

| 種類 | 返す値 | 試験 |
| ---- | ------ | ---- |
| `Occlusion`（デスクトップの GL 4.3 未満） | `GL_ANY_SAMPLES_PASSED` | `occlusion_is_exact_only_before_desktop_4_3` |
| `Occlusion`（デスクトップの GL 4.3 以上と GLES） | `GL_ANY_SAMPLES_PASSED_CONSERVATIVE`。隠れていても、通ったと答えることがある | 同上 |
| `Timestamp` | `GL_TIMESTAMP` | `timestamps_have_one_target` |
| `PipelineStatistics` | `Unsupported` | `pipeline_statistics_are_refused` |

コマンドは `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl::query`。

## 作成と破棄

試験は `backend_gl::device::query_sets::tests`。

| 事実 | 試験 |
| ---- | ---- |
| 溜まっていたエラーを読み切り、query を個数の分だけ作り、エラーを読み切る。target は組が持つ | `a_set_is_created_with_its_target_counted_and_deleted_once` |
| 個数は 1〜4096。外れると `InvalidArgument`、`PipelineStatistics` は `Unsupported` で、どちらも GL を呼ばない | `a_refused_set_calls_no_gl_function`・`the_largest_set_has_4096_queries` |
| 途中で名前を作れなければ、そこで止めて、作った分を消す | `a_missing_name_stops_the_creation_and_deletes_the_queries_made_before_it` |
| 作った後のエラーは、組の全部を消して、GL の名前を載せた `BackendFailure`。device は使い続けられる | `a_later_error_deletes_the_whole_set_and_is_named` |
| メモリ不足と、名前もエラーも得られないときは `DeviceLost`。同じ context の別の device も、次の作成で `DeviceLost` | `running_out_of_memory_loses_every_device_of_the_context` |
| 作成の前から溜まっていたほかのエラーは、context に取っておき、作成は失敗しない | `an_earlier_error_is_kept_and_does_not_fail_the_creation` |
| 破棄は組の query を 1 回ずつ消す。知らないハンドルでは何もしない | `a_set_is_created_with_its_target_counted_and_deleted_once`・`the_largest_set_has_4096_queries`・`a_handle_the_device_does_not_hold_destroys_nothing` |
| 送った命令が使っている組は、使った投入の完了を確かめるまで消さない（[gl-submit](gl-submit.md)）。破棄した組は、その間も新しい記録では使えない | `a_set_in_use_is_deleted_after_its_submission_completes` |
| 順番が取れない破棄は、次に順番を取ったときに消す | `without_the_turn_a_set_waits_for_the_next_creation` |
| device を落とすと、残っている組を全部消す | `dropping_the_device_deletes_every_set_that_is_left` |
| ロストの後の作成は、GL を呼ばずに `DeviceLost`。破棄はできる | `a_lost_device_creates_nothing_and_still_deletes` |
| 数は `query_set_counts` が、query ではなく組で答える。公開の計数器（`internal_counters`）には載せない | `a_set_is_created_with_its_target_counted_and_deleted_once` |

- `Timestamp` を使える context かは、作成では見ない
- 名前（ラベル）は GL へ送らない。query は使うまで GL の物でないため。途中の NUL は `InvalidArgument`
- 模擬は、ドライバーの動きを持たない。照らすのは呼び出しの列と引数

コマンドは `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl::device::query_sets`。

## 命令の記録

記録の間は GL を呼ばず、context の順番も取らない。試験は `backend_gl::device::query_sets::tests`。

| 事実 | 試験 |
| ---- | ---- |
| `begin_query` は遮蔽の問合せの開始、`end_query` は終了、`write_timestamp` は時刻の書き込みを、列の末尾に 1 つずつ足す。query を初期化する命令は足さない | `queries_are_recorded_by_their_set_and_index_without_calling_gl` |
| 命令は、組の識別子と添字を持つ。終了の命令の組は、始めた命令の組 | 同上 |
| 始められる遮蔽の問合せは、1 つの記録に同時に 1 つ。始まっている間の開始と、始まっていないときの終了は `InvalidArgument`。別の記録の問合せは終えられない | `one_occlusion_query_is_open_at_a_time_in_a_recording` |
| 照らす順は、記録中か（`InvalidArgument`）、ロスト（`DeviceLost`）、組の device（`DeviceMismatch`）、表に在る組か・種類・添字（`InvalidArgument`）。個数は、ハンドルではなく表のもの | `a_query_the_set_does_not_hold_is_not_recorded`・`a_destroyed_set_or_a_lost_device_records_nothing` |
| 断ると、列は変わらない | 上の行と同じ・`one_occlusion_query_is_open_at_a_time_in_a_recording` |
| 終えていない問合せが残る記録を含む投入は、順番を取る前に `InvalidArgument` | `a_submission_with_an_open_query_is_refused_before_the_turn` |

- 時刻を書ける context かは、記録でも見ない

コマンドは、上の節のものと同じ。

## 命令の実行

投入が、記録した順に GL へ送る。試験は `backend_gl::device::query_sets::tests` と `backend_gl::gl::tests`。

| 事実 | 試験 |
| ---- | ---- |
| 開始は `glBeginQuery`、終了は `glEndQuery` で、target は組を作ったときのもの。時刻は `glQueryCounter` に `GL_TIMESTAMP` を渡す | `a_submission_begins_ends_and_times_its_queries_in_order`・`driver_queries_are_begun_ended_and_timed` |
| 渡す名前は、命令の添字の query のもの | `a_submission_begins_ends_and_times_its_queries_in_order` |
| `glQueryCounter` の無い context（GLES）では、時刻の書き込みを含む投入は `Unsupported`。命令を 1 つも送らず、番号も組も使わない。遮蔽の問合せだけの投入は通る | `a_timestamp_without_its_function_is_refused_and_an_occlusion_query_is_not` |
| 破棄した組を使う投入は `InvalidArgument` で、命令を 1 つも送らない | `a_submission_with_a_released_set_is_refused_without_calling_gl` |
| 照らした後に別のスレッドが組を破棄しても、その投入は同じ query を使う | `a_set_destroyed_while_its_submission_runs_keeps_its_queries` |

- 結果の読み出しと書き込みは、下の「解決」

コマンドは、上の節のものと同じ。

## 解決

`resolve_query_set` は、組の結果を 1 件 8 バイトで、解決先の offset から添字の順に書く命令を記録する。試験は `backend_gl::device::query_sets::tests` と `backend_gl::gl::tests`。

| 事実 | 試験 |
| ---- | ---- |
| 記録の時点に照らし、断ると列は変わらない。GL は呼ばない。個数 0 は何も足さない | `a_resolve_is_refused_at_the_record_without_gl` |
| デスクトップの context で拡張 `GL_ARB_query_buffer_object`・`GL_AMD_query_buffer_object` のどちらかがあり、解決先が GL の buffer を持つときは、0 で作った一時の buffer に結果を書かせ、`glCopyBufferSubData` で解決先の範囲へ写して、一時の buffer を消す | `a_resolve_reads_only_written_queries_into_a_zeroed_buffer_and_copies_it` |
| 結果の書き込み先は、`GL_QUERY_BUFFER` に束縛できたと GL が答えたときだけ使う | `driver_query_results_are_written_only_while_the_buffer_is_bound`・`simulated_query_results_need_one_of_the_extensions` |
| ほかは結果を CPU 側へ読み（GLES は `glGetQueryObjectuiv` の値を 64 ビットに広げる）、`glBufferSubData` で解決先の範囲へ書く。GL の buffer を持たない解決先は CPU 側のメモリへ書く。読みは結果が出るまで戻らない | `a_resolve_without_the_extension_reads_the_results_and_updates_the_buffer`・`a_resolve_on_es_widens_the_32_bit_results`・`a_resolve_into_a_cpu_only_buffer_writes_its_memory_at_the_offset` |
| 書いていない query と、始めたままの query は読まない。その場所には 0 が入り、待たない | `a_resolve_of_nothing_written_copies_zeros_without_reading`・`a_query_begun_again_is_read_after_it_is_ended` |
| CPU 側へ読んで待つ間、問合せの組の錠は持たない。ほかのスレッドは問合せの記録と組の破棄ができ、query が GL から消えるのは読んだ後 | `a_resolve_waiting_for_a_result_leaves_the_query_sets_unlocked` |
| 解決先は、呼び出し側がその投入の印の `poll`・`poll_ex`・`wait_blocking` で完了を確かめるまで、後の投入・解決の記録・CPU 側への読み出しで `InvalidArgument`。`poll_device`・`wait_device` は確かめた状態にしない | `a_destination_is_used_only_after_the_caller_confirms_its_submission`・`only_wait_blocking_confirms_a_destination_among_the_waits`・`an_unconfirmed_destination_is_not_read_by_the_host`・`a_token_of_another_device_does_not_confirm_a_destination`・`a_copy_from_an_unconfirmed_destination_is_refused` |
| 同じ投入の中で、解決より後に解決先を使う記録は `InvalidArgument`。前の使用は断らない | `a_use_after_the_resolve_in_the_same_submission_is_refused` |
| 書けなかった解決を含む投入は失敗になり、解決先は解放まで確かめていないまま | `a_failed_resolve_keeps_the_destination_unconfirmed_until_it_is_freed` |
| 一時の buffer の確保で `GL_OUT_OF_MEMORY` を読んだ投入は `DeviceLost` で、解決先は確かめていないまま | `a_staging_buffer_without_memory_loses_the_device_and_confirms_nothing` |
| 確かめていない解決先が無い間、`poll`・`poll_ex` は台帳のためにバッファの表の錠を取らない | `a_poll_takes_the_buffer_table_lock_only_while_a_destination_is_unconfirmed` |

- 遮蔽の問合せの値は、GL の target が答える真偽（0 か 1）で、通った数ではない
- 本物の GL の context での結果は、この頁に無い

コマンドは、上の節のものと同じ。`wait_blocking` を呼ぶ試験は `native-blocking-wait` を足す。

## 完了の条件の確かめ（TASK-2695 の 5/5）

private spec 側の記録に従う（ポインタのみ）。
時点のコミット: `efa656bc661d8f6a52e10ab48bb9f94bb29377bd`。手元の確かめは、このコミットの作業木で、Linux で流した。

| 段 | PR | squash |
| -- | -- | ------ |
| 1/4 | #23222 | `cb4ed49f` |
| 2/4 | #23335 | `3edd1bef` |
| 3/4 | #23371 | `4e7ae725` |
| 4/5 | #23384 | `2e3e4129` |

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 段の squash が時点のコミットにある | 出力 (1) | 終了コードはどれも 0 |
| (2) | この段の差のファイル | 出力 (2) の 1 つ目 | 終了コード 0。3 件 |
| (3) | 差の `unsafe`・`allow`・`#[ignore` の行 | 出力 (2) の 2 つ目 | 終了コード 1。0 行 |
| (4) | 依存・CI・scripts・core の差 | 出力 (2) の 3 つ目 | 終了コード 0。出力は空 |
| (5) | 足した公開の項目の行 | 出力 (2) の 4 つ目 | 終了コード 1。0 行 |
| (6) | GL の関数と模擬の差 | 出力 (2) の 5 つ目 | 終了コード 0。出力は空 |
| (7) | 公開の口の実装 | 出力 (2) の 6 つ目 | 終了コード 1。出力は空 |
| (8) | 待たずに消す呼び出し | 出力 (2) の 7 つ目 | 終了コード 1。出力は空 |
| (9) | 足した行の項目 ID | 出力 (2) の 8 つ目 | 終了コード 1。0 行 |
| (10) | 試験 | 出力 (3) | どれも 0 failed |
| (11) | この頁の表の試験 | この頁の表の試験の名前を、出力 (3) の 1 つ目の出力と照らす | 25 個がすべて出力にあり、ok |
| (12) | 依存と CI の設定 | 4 つの squash の親との差と、時点のコミットの `make deps-check`（出力 (4)） | 差は無く、終了コード 0 |
| (13) | unsafe | 4 つの squash の親との差の `unsafe` を含む行と、個数の表の `gl.rs` の値（出力 (5)） | 足したのは 4/5 の 6 行だけ。block は 50 から 53、fn は 46 から 49 |
| (14) | CI | 4/5 の squash を含む main の push の run（出力 (6)） | success |

時点のコミットでは、`Device::query_sets()` は `None` で、公開の `submit` は `Unsupported`。`glQueryCounter` の無い context では、時刻の書き込みを含む投入は `Unsupported`。

出力 (1):

```text
$ for c in cb4ed49f 3edd1bef 4e7ae725 2e3e4129; do git merge-base --is-ancestor $c efa656bc; echo "$c exit=$?"; done
cb4ed49f exit=0
3edd1bef exit=0
4e7ae725 exit=0
2e3e4129 exit=0
```

出力 (2)（この段の差。`B` は分かれた元のコミット）:

```text
$ B=$(git merge-base HEAD origin/main); S=crates/contract/src/backend_gl
$ git diff --name-only "$B"; echo "exit=$?"
README.md
docs/gl-query-set.md
docs/repo-structure/docs-vulkan-metal-procedure.md
exit=0
$ git diff "$B" -- crates | grep '^+' | grep -v '^+++\|forbid(unsafe_code)' | grep -cE '\bunsafe\b|allow\(|#\[ignore'; echo "exit=$?"
0
exit=1
$ git diff --name-only "$B" -- '*.lock' '*.toml' .github scripts crates/core; echo "exit=$?"
exit=0
$ git diff "$B" -- crates/contract/src | grep '^+' | grep -cE '^\+ *pub (fn|struct|enum|trait|mod|use|const|type|static)'; echo "exit=$?"
0
exit=1
$ git diff --name-only "$B" -- $S/gl.rs $S/simulation.rs; echo "exit=$?"
exit=0
$ git grep -nE 'fn query_sets\(&self\)|impl QuerySetOps' -- $S crates/contract/src/backend_gl.rs; echo "exit=$?"
exit=1
$ git grep -nE 'delete_doomed\(gl\)' -- $S; echo "exit=$?"
exit=1
$ git diff "$B" -- docs README.md | grep '^+' | grep -cE 'GL-[0-9]+'; echo "exit=$?"
0
exit=1
```

出力 (3)（`running` と `test result:` の行。`finished in` から後は省く）:

```text
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib --test backend_gl_unsafe_count --test common_unsafe_count_samples
running 483 tests
test result: ok. 483 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
running 16 tests
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl,graphics,native-blocking-wait,sync-request,test-support --lib
running 574 tests
test result: ok. 574 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl,api-validation --lib
running 485 tests
test result: ok. 485 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

出力 (4):

```text
$ for c in cb4ed49f 3edd1bef 4e7ae725 2e3e4129; do echo "== $c"; git diff --stat $c^ $c -- Cargo.lock deps-approved.toml Cargo.toml '*/Cargo.toml' .github; done
== cb4ed49f
== 3edd1bef
== 4e7ae725
== 2e3e4129
$ make deps-check > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (5):

```text
$ for c in cb4ed49f 3edd1bef 4e7ae725 2e3e4129; do echo "$c +$(git diff -U0 $c^ $c -- crates | grep '^+' | grep -v -e '^+++ ' -e 'forbid(unsafe_code)' | grep -c unsafe) -$(git diff -U0 $c^ $c -- crates | grep '^-' | grep -v -e '^--- ' -e 'forbid(unsafe_code)' | grep -c unsafe)"; done
cb4ed49f +0 -0
3edd1bef +0 -0
4e7ae725 +0 -0
2e3e4129 +6 -0
$ git show 2e3e4129^:crates/contract/tests/backend_gl_unsafe_count.rs | grep -B1 -A3 'backend_gl/gl.rs'
    ExpectedFile {
        path: "src/backend_gl/gl.rs",
        source: include_str!("../src/backend_gl/gl.rs"),
        expected: UnsafeCounts {
            block: 50,
            func: 46,
$ git show 2e3e4129:crates/contract/tests/backend_gl_unsafe_count.rs | grep -B1 -A3 'backend_gl/gl.rs'
    ExpectedFile {
        path: "src/backend_gl/gl.rs",
        source: include_str!("../src/backend_gl/gl.rs"),
        expected: UnsafeCounts {
            block: 53,
            func: 49,
```

出力 (6):

```text
$ gh run view 52330799944 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
efa656bc661d8f6a52e10ab48bb9f94bb29377bd
make verify (fmt + clippy + test): success
make deny (cargo-deny): success
make verify + build-profiles (macos-latest): success
```

試験は模擬の関数だけを使う。本物の GL の context での結果は、この頁に無い。

## 関連

- [gl-backend-skeleton](gl-backend-skeleton.md)
- [gl-device](gl-device.md)
- [gl-buffer-create](gl-buffer-create.md)
- [gl-command-encoder](gl-command-encoder.md)
- [gl-submit](gl-submit.md)
