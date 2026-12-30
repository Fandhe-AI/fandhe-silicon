# GL の背後実装のバッファの確保（TASK-2646）

対応は TASK-2646（private spec 側の記録に従う。ポインタのみ）。

## 確保の呼び方の選び

`crates/contract/src/backend_gl/buffer.rs` にある。`#![forbid(unsafe_code)]` で、公開の項目を持たず、GL を呼ばない。

| 項目 | 事実 | 試験（`backend_gl::buffer::tests`） |
| ---- | ---- | ---- |
| target | 用途に `INDEX` があれば `GL_ELEMENT_ARRAY_BUFFER`、無ければ `GL_ARRAY_BUFFER` | `only_an_index_usage_selects_the_element_array_target` |
| 拡張 | `GL_ARB_buffer_storage` か `GL_EXT_buffer_storage` があれば `glBufferStorage`、どちらも無いか一覧を読めなければ `glBufferData` | `either_extension_offers_the_storage_function` |
| `glBufferStorage` の旗 | `MAP_READ` は read、`MAP_WRITE` は write。どちらかがあれば persistent、さらに coherent を求められれば coherent。`QUERY_RESOLVE` は dynamic-storage | `storage_flags_follow_the_usage`・`storage_flags_are_always_accepted_by_the_function` |
| `glBufferData` の使い方の値 | `MAP_READ` があれば `GL_STREAM_READ`、無ければ `GL_DYNAMIC_DRAW` | `without_the_extension_the_usage_value_depends_on_map_read` |
| `glBufferStorage` なしの coherent | 選ばずに `None` を返す | `coherent_is_refused_without_the_extension` |
| 対応付けの旗 | `MAP_READ` は read、`MAP_WRITE` は write。persistent と coherent は `glBufferStorage` を使うときだけ、上の行と同じ条件で足す。`MAP_WRITE` があって coherent でなければ flush-explicit を足す。flush-explicit は `glBufferStorage` が受けない旗なので、確保には渡さない | `map_flags_follow_the_usage` |
| 大きさ | `i32` に収まらなければ `None` | `a_size_must_fit_in_i32` |

コマンドは `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl::buffer`。

## 確保と写しの GL の呼び出し

`crates/contract/src/backend_gl/gl.rs` の `Current` にある。どれも safe な関数で、失敗は `glGetError` にだけ出る。

| 関数 | 事実 | 試験（`backend_gl::gl::tests`） |
| ---- | ---- | ---- |
| `bind_buffer` | target へ束縛する。`None` は名前 0 で束縛を解く | `driver_buffers_are_allocated_without_contents_and_copied` |
| `allocate_buffer` | 中身のポインタに null を渡し、大きさだけを確保する。確保の方式は上の節の値による | 同上 |
| `copy_to_buffer` | `GL_COPY_READ_BUFFER` に束縛したバッファの先頭から、target に束縛したバッファへ写す | 同上 |
| `has_buffer_storage` | `glBufferStorage` の関数を持つか。持たないのに `glBufferStorage` の方式で確保すると、`allocate_buffer` は GL を呼ばずに `Err` を返す | `a_missing_storage_function_is_an_error_and_calls_no_gl_function` |

コマンドは `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl::gl`。

## 確保と解放

`crates/contract/src/backend_gl/device.rs` の `GlDevice` の `allocate`・`free`・`destroy` にある。利用者のビルドでは、この device は束ねた instance の GL の adapter から作る（[gl-device](gl-device.md)）。

| 項目 | 事実 | 試験（`backend_gl::device::tests`） |
| ---- | ---- | ---- |
| 確保 | 順番を取り、`glGetError` を読み切り、名前を作り、大きさだけを確保し、エラーを読み切り、全部のバイトに 0 を写し、もう 1 回エラーを読み切る。拡張の一覧は、最初の確保でだけ読む | `a_buffer_is_allocated_zeroed_counted_and_deleted_once`・`the_storage_function_is_used_with_the_extension` |
| 0 で埋める | device が持つ 256 KiB の 0 のバッファから、256 KiB ずつ写す。端数は最後の 1 回で写す | `every_byte_is_copied_from_the_zero_buffer_in_pieces` |
| 長さの拒否 | 0 と `i32` に収まらない長さは、GL を呼ばずに `InvalidArgument` | `a_length_gl_cannot_hold_is_rejected_before_any_call` |
| 確保の前から溜まっていたエラー | 確保は続け、エラーは context に取っておく。取り出すのは投入（[gl-submit](gl-submit.md)） | `earlier_errors_are_kept_and_do_not_fail_the_allocation` |
| 使い続けられないエラー | `GL_OUT_OF_MEMORY`・`GL_CONTEXT_LOST`・16 回読んでも無くならないエラーは `DeviceLost`。確保の前なら何も作らず、後なら作った物を消す | `a_fatal_earlier_error_makes_no_buffer_and_loses_the_device`・`running_out_of_memory_deletes_the_buffer_and_loses_the_device`・`a_fatal_later_error_deletes_the_buffer_and_loses_the_device` |
| 名前を作れないとき | エラーが無いか `GL_OUT_OF_MEMORY` なら `DeviceLost`。ほかのエラーなら下の行と同じ | `running_out_of_memory_deletes_the_buffer_and_loses_the_device`・`a_missing_name_with_another_error_is_that_error` |
| 確保を始めた後のほかのエラー | 作った物を消し、GL のエラーの名前を読んだ順に並べた `BackendFailure`。device は使い続けられる | `a_later_error_deletes_the_buffer_and_is_named`・`known_errors_have_their_gl_names` |
| メモリ不足の後の context | 同じ context の別の device の確保は、GL の関数を呼ばずに `DeviceLost`。新しい device も開けない | `running_out_of_memory_deletes_the_buffer_and_loses_the_device` |
| 解放 | `free` も `destroy` も、順番を取って 1 回だけ消す。別の device・表に無い・解放済みのハンドルでは何もしない | `a_buffer_is_allocated_zeroed_counted_and_deleted_once`・`releasing_a_handle_the_device_does_not_hold_changes_nothing` |
| 順番が来ないとき | 確保は `Timeout` で、ロストにしない。解放は受け付けて残し、次に順番を取った確保か解放か device の片付けで消す | `without_the_turn_an_allocation_times_out_and_a_release_waits_for_the_next_one`・`dropping_the_device_deletes_every_buffer_that_is_left` |
| 印を作れないとき | ロストになる。確保は `DeviceLost`、解放は残す | `a_missing_mark_loses_the_device_and_a_release_still_deletes_later` |
| ロストの後 | `allocate`・`allocate_transient`・`upload`・`download_async`（callback で受ける）・`download_blocking`・`copy_buffer_to_buffer`・`clear_buffer`・`submit`・`submit_many`・`wait_blocking`（`download_blocking` と `wait_blocking` は feature `native-blocking-wait`）・`dispatch_ex`・`submit_with_residency_sets`（集合あり）・常駐の集合の作成と足す・外す・反映・`set_residency_priority`・`set_residency_limit`・`set_memory_limit`・`release_cached_memory`・`allocate_placed`・`is_write_combined`・`prefetch_buffer`・`advise_buffer`・`discard_buffer`・`discard_and_prefetch_buffer`・`create_heap`・`place_buffer`・`heap_max_available`・`heap_purgeable_state`・`buffer_requirements`・`dedicated_requirement`・`map_async`（callback で受ける）・`unmap`・`mapped_range`・`mapped_range_mut` は GL を呼ばずに `DeviceLost`（`take_memory_events` は `Unsupported`）、投入の印の問合せは `Lost`。世代は 1 回だけ変わる。前の世代のハンドルも解放できる | 同上 |
| 記録中の命令 | 公開の `copy_buffer_to_buffer`・`clear_buffer`（[gl-buffer-transfer](gl-buffer-transfer.md)）と内側の `set_bind_group`（[gl-bind-group](gl-bind-group.md)）が記録する命令は解放を遅らせないので、記録中の記録先があっても、解放は待たずに消す。解放した物を使う投入は `InvalidArgument` | `a_release_does_not_wait_for_an_open_recording`・`device::transfers` の `a_submission_with_a_released_buffer_is_refused`・`a_submission_with_a_released_copy_operand_is_refused`・`device::bind_groups` の `a_submission_with_a_set_group_is_refused_without_calling_gl` |
| 数え上げ | 確保と解放を数え、割り当ての報告に載せる（[device-resource-report](device-resource-report.md)）。失敗した確保は数えない | 確保と解放の行の試験 |
| メモリの報告 | 数えた量は、GL から消していないバッファの確保の長さの和と、その最大。再利用の空きと上限は無く、heap の一覧は空。ロストの後も同じ値を返す | `a_buffer_is_allocated_zeroed_counted_and_deleted_once`・`a_missing_mark_loses_the_device_and_a_release_still_deletes_later` |

- `allocate` に coherent を求める引数は無いので、上の「coherent」の断りは確保からは起きない
- 送った命令が使っているバッファの解放は [gl-submit](gl-submit.md)
- device を落とすときに順番が来なければ、バッファは context が終わるまで残る
- 模擬は、ドライバーの動きとバッファの中身を持たない。照らすのは呼び出しの列と引数

コマンドは `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl::device`。

## CPU 側のメモリと読み戻し

`crates/contract/src/backend_gl/device.rs` の `allocate` と `device/readback.rs` にある（TASK-2647 のポインタ）。`glBufferStorage` を使えない context で、上の確保の動きが変わる。

| 用途（拡張が無いとき） | GL の buffer | CPU 側のメモリ（0） |
| ---- | ---- | ---- |
| `MAP_READ` も `MAP_WRITE` も無い | 作る | 持たない |
| `MAP_READ` を含み `MAP_WRITE` を含まない | 作る | 持つ |
| `MAP_WRITE` を含む | 作らない（GL の確保の呼び出しとエラーの読みも無い） | 持つ |

拡張がある context は、どの用途も GL の buffer を作り、CPU 側のメモリを持たない。

| 項目 | 事実 | 試験（`backend_gl::device::readback::tests`） |
| ---- | ---- | ---- |
| 確保の分かれ方 | 上の表のとおり。割り当ての報告には、どれも要求した長さで載る | `the_extensions_and_the_usage_decide_where_the_contents_live` |
| CPU 側のメモリを取れないとき | GL の物を作る前に `AllocationFailed`。device は使い続けられる | `a_length_the_host_cannot_hold_is_an_allocation_failure`（メモリを取る関数の試験） |
| 中身の渡し方 | `read_back` が、そろったときだけ全体を渡す。GL の buffer が無ければ GL を呼ばない | `a_buffer_without_a_gl_name_reaches_no_gl_function_but_the_mark` |
| 読み方 | デスクトップの GL は `glGetBufferSubData`、GLES は `glMapBufferRange`（read）で写して `glUnmapBuffer` | `each_context_reads_the_whole_buffer_its_own_way`・`gl::tests::driver_reads_fill_the_slice_through_both_paths` |
| 使う投入の完了を確かめていないとき | 順番を持たずに区切って待ち、終わってから読む。待ちの上限を超えれば `Timeout` で読まない | `a_read_waits_for_the_submission_that_uses_the_buffer`・`a_read_of_an_unfinished_submission_times_out_without_reading` |
| 待った後に同じバッファが投入されていたとき | `Timeout` で読まない | `a_submission_made_after_the_wait_stops_the_read` |
| 使った投入が失敗したとき | その投入の `BackendFailure` を返し、読まない | `a_buffer_written_by_a_failed_submission_is_not_read` |
| 読み戻しの GL のエラー | 読みの前後で読み切る。後のエラーがあれば中身を渡さない。続けられないエラーは `DeviceLost`、ほかは `BackendFailure` | `a_failed_read_hands_out_nothing_and_the_next_one_reads_again`・`a_lost_context_hands_out_neither_old_nor_unfilled_bytes` |
| `glGetBufferSubData` が無いとき | 読みの後のエラーがあれば上の行と同じ。無ければ `Unsupported` | `without_the_read_function_the_errors_decide_the_result` |
| 対応付けの null と `glUnmapBuffer` の偽 | `DeviceLost`。中身は渡さない | `a_null_map_or_a_corrupted_unmap_loses_the_device` |
| GL の buffer を持たないバッファ | 投入で束縛せず、破棄と device の片付けで GL の buffer を消さない | `a_buffer_without_a_gl_name_reaches_no_gl_function_but_the_mark` |
| GL の buffer を持たないバッファの使い方 | `require_gl_buffer` が `Unsupported` を返す | `only_a_buffer_with_a_gl_name_is_a_binding_or_draw_buffer` |
| 持っていないハンドルと CPU 側のメモリの無いバッファ | `InvalidArgument` と `Unsupported`。GL を呼ばない | `a_handle_without_cpu_memory_or_not_held_reads_nothing` |

- `require_gl_buffer` を呼ぶのは、束縛の組の作成（公開の口を含む）と設定（[gl-bind-group](gl-bind-group.md)）だけ。index・vertex・間接引数を記録する操作は無い
- 長さ 0 では GL を呼ばない（`gl::tests::driver_reads_of_nothing_or_without_the_function_call_no_gl`）
- CPU 側のメモリの内容を GL へ書く操作は、GL の buffer を持たないバッファを元にした `copy_buffer_to_buffer` だけ（[gl-buffer-transfer](gl-buffer-transfer.md)）。CPU 側のメモリの対応付けは [gl-buffer-map](gl-buffer-map.md)
- `read_back` は公開の操作から呼ばない。`require_gl_buffer` と `read_back` の試験は模擬の口だけを使う

## 完了の条件の確かめ（TASK-2646 の 5/5）

private spec 側の記録に従う（ポインタのみ）。
時点のコミット: `efa07de5667e5abbe12eeafe91b754003ecb0370`。手元の確かめは、このコミットにこの頁の変更を当てた作業木で流した。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 1/5〜4/5 の squash と PR | squash ごとに `git merge-base --is-ancestor <squash> <時点のコミット>` | `5824171c`（#23174）・`f3026153`（#23255）・`61531d3a`（#23269）・`0e3fb690`（#23281）。どれも終了コード 0 |
| 2 | `backend-gl` だけの組の単体試験と `unsafe` の個数の試験（手元） | `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib --test backend_gl_unsafe_count --test common_unsafe_count_samples` | 終了コード 0。`--lib` は 278 passed、`backend_gl_unsafe_count` は 1 passed、`common_unsafe_count_samples` は 16 passed。どれも 0 failed |
| 3 | この頁の 3 つの表の試験（手元） | 2 の出力にある試験の名前との照らし | 名前は 26 個（`buffer` 8・`gl` 2・`device` 16）。すべて出力にあり、ok |
| 4 | main の push の CI | `gh run view 52089751965 --json status,conclusion,headSha` と `git merge-base --is-ancestor 0e3fb690 0e3fb690a6d2680321c7627575776634d3274fac` | run `52089751965`（headSha `0e3fb690a6d2680321c7627575776634d3274fac`）は completed / success。祖先の確かめは終了コード 0 |

試験は模擬の口だけを使う。本物の GL の context での結果は、この頁に無い。

## 完了の条件の確かめ（TASK-2647 の 6/6）

private spec 側の記録に従う（ポインタのみ）。
時点のコミット: `efa656bc661d8f6a52e10ab48bb9f94bb29377bd`。手元の確かめは、このコミットの作業木で、Linux で流した。

| 段 | PR | squash |
| -- | -- | ------ |
| 2/6 | #23358 | `f0d86c25` |
| 3/6 | #23385 | `efa656bc` |

1/6・4/6・5/6 の PR は無い。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 段の squash が時点のコミットにある | 出力 (1) | 終了コードはどれも 0 |
| (2) | 試験 | 出力 (2) の 3 つの feature の組 | どれも 0 failed |
| (3) | CPU 側のメモリと読み戻しの試験 | この頁の「CPU 側のメモリと読み戻し」の試験の名前を、出力 (2) の 1 つ目の出力と照らす | 16 個がすべて出力にあり、ok |
| (4) | 依存と CI の設定 | 2 つの squash の親との差と、時点のコミットの `make deps-check` | 差は無く、終了コード 0 |
| (5) | unsafe | 2 つの squash の親との差の `unsafe` を含む行と、個数の表の `gl.rs` の値 | 足したのは 3/6 の 9 行だけ。block は 53 から 58、fn は 49 から 53 |
| (6) | 呼ぶ所と、利用者のビルドから届かないこと | 出力 (5) と、出力 (2) の `build_backends::tests::gl_is_never_enabled` | 試験の外で呼ぶのは、束縛の組の `require_gl_buffer` だけ。`read_back` を呼ぶのは試験だけ。試験は ok |
| (7) | CI | 時点のコミットの main の push の run（出力 (6)） | success |

出力 (1):

```text
$ for c in f0d86c25 efa656bc; do git merge-base --is-ancestor $c efa656bc; echo "$c exit=$?"; done
f0d86c25 exit=0
efa656bc exit=0
```

出力 (2)（`running` と `test result:` の行。`finished in` から後は省く）:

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

出力 (3):

```text
$ for c in f0d86c25 efa656bc; do echo "== $c"; git diff --stat $c^ $c -- Cargo.lock deps-approved.toml Cargo.toml '*/Cargo.toml' .github; done
== f0d86c25
== efa656bc
$ make deps-check > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (4):

```text
$ for c in f0d86c25 efa656bc; do echo "$c +$(git diff -U0 $c^ $c -- crates | grep '^+' | grep -v -e '^+++ ' -e 'forbid(unsafe_code)' | grep -c unsafe) -$(git diff -U0 $c^ $c -- crates | grep '^-' | grep -v -e '^--- ' -e 'forbid(unsafe_code)' | grep -c unsafe)"; done
f0d86c25 +0 -0
efa656bc +9 -0
$ git show efa656bc^:crates/contract/tests/backend_gl_unsafe_count.rs | grep -B1 -A3 'backend_gl/gl.rs'
    ExpectedFile {
        path: "src/backend_gl/gl.rs",
        source: include_str!("../src/backend_gl/gl.rs"),
        expected: UnsafeCounts {
            block: 53,
            func: 49,
$ git show efa656bc:crates/contract/tests/backend_gl_unsafe_count.rs | grep -B1 -A3 'backend_gl/gl.rs'
    ExpectedFile {
        path: "src/backend_gl/gl.rs",
        source: include_str!("../src/backend_gl/gl.rs"),
        expected: UnsafeCounts {
            block: 58,
            func: 53,
```

出力 (5)（2 つ目は、`readback.rs` の試験より前の行で呼ぶ所の数）:

```text
$ git grep -nE '\.(read_back|require_gl_buffer)\(' efa656bc -- crates/contract/src/backend_gl ':!crates/contract/src/backend_gl/device/readback.rs'
efa656bc:crates/contract/src/backend_gl/device/bind_groups.rs:112:                        self.require_gl_buffer(buffer.buffer, "create_bind_group")?;
$ git show efa656bc:crates/contract/src/backend_gl/device/readback.rs | awk '/^#\[cfg\(test\)\]/{exit} {print}' | grep -cE '\.(read_back|require_gl_buffer)\('
0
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

試験は模擬の口だけを使う。本物の GL の context での結果は、この頁に無い。

## 関連

- [gl-backend-skeleton](gl-backend-skeleton.md)
- [gl-device](gl-device.md)
- [device-resource-report](device-resource-report.md)
