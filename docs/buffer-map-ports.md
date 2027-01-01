# バッファの対応付けの操作

TASK-2959。private spec の本文は写さない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 所在

| 物 | 場所 |
| -- | ---- |
| 4 つの操作 | `crates/core/src/memory/ops.rs` の `MemoryOps` の `map_async`・`unmap`・`mapped_range`・`mapped_range_mut` |
| 向きと整列の検査 | `crates/core/src/memory/alignment.rs` の `MapMode`・`validate_map_alignment` |
| 対応付けの状態と貸し出しの数え | `crates/contract/src/map_ledger.rs`（crate の中だけ。`unsafe` なし） |
| CUDA が CPU に貸す写し | `crates/contract/src/backend_cuda/buffer_map.rs` の `BufferMaps`（crate の中だけ） |
| ビューの型 | `crates/core/src/memory/mapped_range.rs`（[mapped-range](mapped-range.md)） |
| device を包む型の転送 | `crates/core/src/scoped_device.rs`・`crates/core/src/validation_layer/ops.rs` |

## 操作の形

| 操作 | ハンドルの受け方 | 返し |
| ---- | ---------------- | ---- |
| `map_async` | 共有の借用 | コールバックを 1 回呼ぶ。native では `Send` を求め、wasm32 では求めない |
| `unmap` | 排他の借用 | `Result<(), ContractError>` |
| `mapped_range` | 共有の借用 | `MappedRange`。device の借用も持つ |
| `mapped_range_mut` | 排他の借用 | `MappedRangeMut`。device の借用も持つ |

- 4 つとも必須で、既定の本体と feature の条件は無い。
- 範囲・束縛の値・ビューが生きている間の `unmap` と `mapped_range_mut`、ビューが生きている間の `free` と device の `destroy` は、コンパイルが通らない。rustdoc の `compile_fail`（`E0499`・`E0502`・`E0505`）と、通る例の対で確かめる。

## 実装ごとの返し

| 実装 | 返し |
| ---- | ---- |
| Vulkan の背後実装 | ロスト済みなら `DeviceLost`、違えば `Unsupported`（`op` は操作の名前）。引数は照らさない。`map_async` は呼び出しの中でコールバックに渡す |
| Metal の背後実装 | 下の「Metal の背後実装の動き」の節のとおり |
| CUDA の背後実装 | 下の「CUDA の背後実装の動き」の節のとおり |
| GL の背後実装 | [gl-buffer-map](gl-buffer-map.md) のとおり |
| 試験用の device（`StubDevice`） | 下の「試験用の device の動き」の節のとおり |
| `ScopedDevice`（`__backend_scoped` の包み） | 引数を変えずに中の device へ渡す。記録つきなら 1 行を書く。`map_async` の行は結果が届いた時点で書き、`write` は書き込みの向きなら 1 |
| `ValidationLayer` | 引数を変えずに中の device へ渡す。`map_async` だけ、渡す前に用途を照らす（読み出しは `MAP_READ`、書き込みは `MAP_WRITE`）。食い違えばコールバックに `ValidationFailed` を渡し、中の device を呼ばない |

`FEATURE_MAPPABLE_PRIMARY_BUFFERS` の問合せの値（[metal-capability-query](metal-capability-query.md)・[cuda-capability-query](cuda-capability-query.md)）は device の性質から決まり、Metal と CUDA では `S2` になる device がある。Metal と CUDA は、この値が `Unsupported` でも `S0` でもない device で対応付けを持ち、`S0` と `Unsupported` の device では 4 つの操作が `Unsupported` を返す。

## Metal の背後実装の動き

`crates/contract/src/backend_metal.rs`。照らす順は、ロスト・能力・別の device・ハンドル・操作ごとの条件。

| 項目 | 動き |
| ---- | ---- |
| 対応付けられるバッファ | shared の storage のもの。取り込んだバッファ（`buffer_from_native`）は `map_async` が `Unsupported` |
| `map_async` の完了 | そのバッファを使う投入が終わっていなければ、`download_async` と同じ駆動の点で 1 回渡す。終わっていれば呼び出しの中で渡す。待った投入が失敗なら `BackendFailure`、ロストなら `DeviceLost` で、対応付けは残らない。最後に使った投入が呼ぶ前に失敗して終わっていても `BackendFailure`（後の投入がそのバッファを使っているか、確保の全体を書く `upload` が成功した後は見ない） |
| `map_async` の拒否 | 読み戻しが待っている間と、確かめていない解決先は `InvalidArgument` |
| 対応付けの待ちの間と対応付け中 | `upload`・`download_*`・`map_async` と、そのバッファを使う記録と投入が `InvalidArgument` |
| ビュー | バッファの共有のメモリをそのまま指す。読み取り用は同時に複数、書き込み用は 1 つだけ |
| `unmap` | 待ちの間は取り消して、コールバックに `InvalidArgument` を渡す。書いた内容は、解除の後の投入と `download_*` で読める |
| ビューを貸している間の `free`・`destroy` | 受ける。実体は、ビューが全部戻り、使った投入が終わった後の回収で手放す。待つ間は `pending_release_count` に数える |
| 落とさないビュー | 解除は拒まれ、実体は device を落とした後も解放しない |

## CUDA の背後実装の動き

`crates/contract/src/backend_cuda/buffer_map_ops.rs`。照らす順は、ロスト・能力・別の device・ハンドル・操作ごとの条件。

| 項目 | 動き |
| ---- | ---- |
| 貸すメモリ | 対応付けた範囲を写した host のメモリ。device のメモリは貸さない。写しは対応付け 1 つにつき 1 つで、長さは対応付けた範囲と同じ。写しを確保できなければ `map_async` が `AllocationFailed` |
| `map_async` の完了 | そのバッファを使う投入が終わっていなければ（呼んだ時点で終わっていなかった投入の全部と、最後に使った投入の成否を見る。呼ぶ前に終わって失敗した投入は、後の投入が使っていれば見ない。最後に使った投入が失敗していれば、対応付けの向きによらず `BackendFailure`。ただし、失敗の後に確保の全体を 1 回で書く `upload` が成功していれば見ない。`wait_blocking` の待ちが失敗した投入は例外で、全体の `upload` が成功した後も `BackendFailure`）、写しまで終えてから、`download_async` と同じ駆動の点で 1 回渡す。終わっていれば、写しまで呼び出しの中で終えて渡す（`download_async` と同じく、先に積んだほかのバッファの仕事の完了も待つ）。待った投入が失敗なら `BackendFailure`、ロストなら `DeviceLost` で、対応付けは残らない |
| `map_async` の拒否 | 読み戻しが待っている間は `InvalidArgument` |
| 対応付けの待ちの間と対応付け中 | `upload`・`download_*`・`map_async` と、そのバッファを使う記録と投入が `InvalidArgument` |
| ビュー | 写しを指す。読み取り用は同時に複数、書き込み用は 1 つだけ |
| `unmap` | 待ちの間は取り消して、コールバックに `InvalidArgument` を渡す。戻った時点で、取り消した対応付けの読み戻しは終わっていて、そのバッファは `upload` と投入に使える（投入の完了のコールバックの中から呼んでも同じ。読み出しの転送の終わりを確かめられなかったときは、使えないまま）。書き込みの向きでは、写しを `upload` と同じ流れで device のメモリへ戻し、終わるまで待つ。戻せなければその失敗を返し、対応付けと写しは残る |
| ビューを貸している間の `free`・`destroy` | 受ける。写しとバッファの実体は、ビューが全部戻り、使った投入が終わった後の回収で手放す。待つ間は `pending_release_count` に数える |
| 落とさないビュー | 解除は拒まれ、写しは device を落とした後も解放しない |

## 試験用の device の動き

`crates/core/src/stub_device.rs`。照らす順と拒む条件は、4 つの操作の rustdoc のとおり。

| 項目 | 動き |
| ---- | ---- |
| `map_async` | 呼び出しの中で済ませ、錠を放してからコールバックを 1 回呼ぶ |
| ビューの位置 | バッファの先頭から数える。部分範囲の対応付けでも同じ |
| 読み取り用のビュー | 対応付けた範囲の写しを貸す。写しは対応付け 1 回につき 1 つで、同じ対応付けのビューが共有し、device を落とすときに解放する |
| 書き込み用のビュー | 0 で埋めた新しい置き場を貸す。書いた値はバッファの中身に入らない。置き場は取得ごとに、その長さだけプロセスの終わりまで残る |
| 書き込み用のビューを貸したことがあるバッファ | `download_*` と読み出しの向きの `map_async` が `Unsupported`。範囲・4 の倍数・状態の照らしが先。`upload` で上書きしても変わらず、`free`・`destroy` まで続く。長さ 0 のビューも同じ |
| 対応付け中 | `upload`・`download_*`・`map_async` と、そのバッファを問合せの解決先に使う投入が `InvalidArgument` |
| 確かめていない解決先 | `map_async` が `InvalidArgument`（`upload` と同じ） |
| 貸し出し中の `free`・`destroy` | 受けて、表から外す。後から落としたビューは何も変えない。`pending_release_count` は `None` のまま |
| 能力の問合せ | `FEATURE_MAPPABLE_PRIMARY_BUFFERS` は、プロファイルによらず `S2`・理由なし・根拠なし |

## `STRICT_WEBGPU_COMPLIANCE` を持たせた device

旗は 4 つの操作を拒まない。確保の `allocate` と `allocate_transient` は、WebGPU が認めない用途の併用を、中の device を呼ばずに `Unsupported`（`op` は呼んだ操作の名前）で拒む。旗が無ければ、併用を制限しない。

| 用途 | 併用できる用途 |
| ---- | -------------- |
| `MAP_READ` | `UPLOAD` だけ |
| `MAP_WRITE` | `DOWNLOAD` だけ |

判定は `crates/core/src/scoped_device/gate.rs`。`FEATURE_MAPPABLE_PRIMARY_BUFFERS` の問合せは旗の下で `Unsupported` になるが、上の表の用途のバッファは対応付けの操作に渡せる。

## 試験

| 試験 | 確かめること |
| ---- | ------------ |
| `crates/core/tests/memory_map_ports.rs` | 包む 2 つの型で、引数・返しの値・ビューの中身・失敗の値が変わらない |
| `crates/core/tests/stub_device_map.rs` | 上の節の動きと、4 つの操作の拒む条件と順 |
| `crates/core/tests/scoped_device_strict.rs` の `strict_accepts_only_the_four_mapping_usages_webgpu_has` | 対応付けの用途を含む用途の組の全部で、旗の下で通るのが 4 組だけであることと、旗が無ければ全部通ること |
| `crates/core/src/stub_device.rs` の単体試験 `a_write_area_that_cannot_be_reserved_is_an_allocation_failure` | 書き込み用のビューの置き場を取る関数が、取れない長さで `AllocationFailed` を返すこと |
| `crates/core/tests/stub_device_map.rs` の `strict_devices_map_the_buffers_they_accept` | 旗の下で、通る 4 組のバッファを対応付けられること |
| `crates/core/tests/device_trace_ops.rs` の `a_mapping_line_carries_the_direction_and_the_range` | 記録の行の字句 |
| `crates/core/tests/validation_layer_checks.rs` の `map_async_checks_the_usage_of_its_direction`・`a_loss_reported_by_unmap_or_a_view_stops_the_checks` | 用途の照らしと、`DeviceLost` を受けた後に照らしが止まること |
| `crates/contract/tests/memory_map_ports_source.rs` | Vulkan の背後実装の本体が上の表の形であることと、Metal がメモリを貸す前と、Metal と CUDA がバッファに触れる所で照らすこと（ソースを読む。device は開かない） |
| `crates/contract/src/map_ledger.rs` の単体試験 | 対応付けの状態と貸し出しの数え（device は開かない） |
| `crates/contract/src/backend_metal.rs` の単体試験 `a_held_release_stays_until_the_view_returns` | 残す判定が真の手放しの項目は、使った投入が終わっていても外れないこと（device は開かない） |
| `crates/contract/src/backend_cuda/buffer_map.rs` の単体試験 | 写しの位置と中身、貸している間に写しが置き換わらず消えないこと、取り消しが 1 回だけであること（device は開かない） |
| `crates/contract/src/backend_cuda/buffer_map_ops.rs` の単体試験 | 取り消した待ちのコールバックに届く値が `map_async` の名前で、ロストはそのまま届くこと、巻き戻しの途中ではそのコールバックの panic が外へ出ないこと（device は開かない） |
| `crates/contract/src/backend_metal/imp/buffer_map_device_tests.rs` | Metal の上の節の動き（Metal の device が要る。`#[ignore]`） |
| `crates/contract/src/backend_cuda/buffer_map_device_tests.rs` | CUDA の上の節の動き（CUDA の device が要る。`#[ignore]`） |
| `crates/contract/src/backend_cuda/encoder_handoff_device_tests.rs` の `a_mapping_requested_after_submit_` で始まる 2 本 | CUDA で、カーネルの `submit`・`submit_many` の直後に求めた対応付けが、投入の完了の後に 1 回済むこと（[表](./cuda-command-submit.md)。CUDA の device が要る。`#[ignore]`） |
| `crates/contract/src/backend_cuda.rs` の `reads_after_a_failed_last_use_fail_until_a_later_use_succeeds` | CUDA で、最後に使った投入が失敗して終わったバッファの `map_async` が、どちらの向きでも `BackendFailure` になること（CUDA の device が要る。`#[ignore]`） |
| `crates/contract/src/backend_cuda.rs` の単体試験 `a_whole_upload_does_not_hide_a_wait_failure` | CUDA で、待ちの失敗が全体の `upload` で打ち消されないこと（device は開かない） |
| `crates/contract/src/backend_gl/device.rs` の単体試験 | GL の背後実装の、ロストの後の返しが `DeviceLost` であること。模擬の GL を使う |
| `crates/contract/src/backend_gl/device/views.rs` の単体試験 | GL の公開の操作での対応付け・ビュー・解除と、ほかの用途を含むバッファの拒み。模擬の GL を使う |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --all-features --test memory_map_ports --test stub_device_map --test device_trace_ops --test scoped_device_strict --test validation_layer_checks
cargo test -p fandhe-silicon-core --all-features --lib stub_device
cargo test -p fandhe-silicon-contract --test memory_map_ports_source
cargo test -p fandhe-silicon-contract --features backend-metal --lib map_ledger
cargo test -p fandhe-silicon-contract --features backend-metal --lib a_held_release_stays_until_the_view_returns
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::buffer_map
cargo test -p fandhe-silicon-contract --features backend-cuda --lib a_whole_upload_does_not_hide_a_wait_failure
cargo test -p fandhe-silicon-contract --features backend-metal --lib buffer_map_device_tests -- --ignored --test-threads=1
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,fault-injection --lib buffer_map_device_tests -- --ignored --test-threads=1
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,fault-injection --lib a_mapping_requested_after_submit -- --ignored --test-threads=1
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,fault-injection --lib reads_after_a_failed_last_use -- --ignored --test-threads=1
cargo test -p fandhe-silicon-contract --features backend-gl --lib backend_gl::device
cargo test -p fandhe-silicon-contract --features backend-gl,api-validation --lib backend_gl::device::views
cargo test -p fandhe-silicon-core --all-features --doc memory::ops
make doctest-error-code-check
```

## 完了の条件の確かめ（4/4）

時点のコミット: 手元で流した (1)〜(4) は `3527541a`、(6) の CI の run の headSha は `73f2d0a3`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験用の device の返しと検査の順 | `--test stub_device_map` を流す | 17 passed・0 failed・終了コード 0（出力 (1)） |
| (2) | 包む型と旗 | `memory_map_ports`・`device_trace_ops`・`scoped_device_strict`・`validation_layer_checks` を流す | 順に 2・18・14・28 passed、0 failed・終了コード 0（出力 (2)） |
| (3) | 範囲・束縛の値・ビューが生きている間の呼び出しが断られること | `--doc memory::ops` と `make doctest-error-code-check` | doctest は 4 passed と `compile fail` の 19 passed、0 failed。どちらのコマンドも終了コード 0（出力 (3)） |
| (4) | 3 つの背後実装の返しの形（ソースを読む試験） | `--test memory_map_ports_source` を流す | 2 passed・0 failed・終了コード 0（出力 (4)） |
| (5) | unsafe と依存の差 | 1/4（`c211c0b5`）・2/4（`0e686d2c`）・3/4（`0091c8bc`）の squash の差 | `unsafe` の行は 3 つとも 0。依存・`.github` のファイルで差があるのは 2/4 の `crates/core/Cargo.toml` の `[[test]]` の 1 項目と空行の 4 行だけで、依存と feature の記述は同じ（出力 (5)） |
| (6) | main の push の CI | `0091c8bc` を含む main の push の run と、ubuntu・macOS のジョブのログ | run `52239071358` は success。(1) と (4) の試験の 19 本は両方のログで `ok`（出力 (6)） |

出力 (1):

```text
$ cargo test -p fandhe-silicon-core --all-features --test stub_device_map
running 17 tests
test a_write_view_reports_its_length_and_narrows_its_range ... ok
test a_buffer_is_released_while_a_view_is_alive_and_the_late_return_is_ignored ... ok
test a_read_view_returns_the_bytes_at_its_offset_from_the_start_of_the_buffer ... ok
test strict_devices_map_the_buffers_they_accept ... ok
test only_one_write_view_is_lent_even_through_a_copied_handle ... ok
test other_operations_are_rejected_while_the_buffer_is_mapped ... ok
test the_callback_can_call_the_device ... ok
test the_capability_query_reports_the_mapping_for_every_profile ... ok
test a_view_is_rejected_outside_the_mapping_of_its_direction ... ok
test views_work_through_the_wrappers ... ok
test unmap_is_accepted_when_nothing_is_mapped_and_rejected_while_a_view_is_alive ... ok
test a_buffer_that_lent_a_write_view_cannot_be_read_again ... ok
test map_async_checks_the_handle_then_the_usage_the_range_the_alignment_and_the_state ... ok
test a_new_mapping_reads_the_contents_written_after_the_last_one ... ok
test a_mapped_resolve_destination_and_an_unconfirmed_one_are_rejected ... ok
test a_view_dropped_on_another_thread_is_returned ... ok
test a_device_with_many_mappings_is_dropped_on_a_small_stack ... ok
test result: ok. 17 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

出力 (2)。`test result:` の行の前に、試験のファイル名を添える。

```text
$ cargo test -p fandhe-silicon-core --all-features --test memory_map_ports --test device_trace_ops --test scoped_device_strict --test validation_layer_checks
device_trace_ops: test result: ok. 18 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
memory_map_ports: test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
scoped_device_strict: test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
validation_layer_checks: test result: ok. 28 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

出力 (3)。`make` の出力は最後の行だけを載せる。

```text
$ cargo test -p fandhe-silicon-core --all-features --doc memory::ops
running 4 tests
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 561 filtered out
running 19 tests
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 229 filtered out
$ make doctest-error-code-check
[doctest-error-code-check.sh] doctest error codes ok
```

出力 (4):

```text
$ cargo test -p fandhe-silicon-contract --test memory_map_ports_source
running 2 tests
test every_backend_checks_its_loss_before_it_rejects ... ok
test every_backend_rejects_the_mapping_operations_by_name ... ok
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

出力 (5)。`grep -c` は 0 件のとき終了コード 1 を返す。`--name-only` のコマンドは、`0e686d2c` のときだけファイル名を出力する。

```text
$ git show -U0 --format= c211c0b5 -- '*.rs' | grep '^[+-]' | grep -v -e '^+++' -e '^---' | grep -c '\bunsafe\b'
0
$ git show --name-only --format= c211c0b5 -- '*Cargo.toml' '*Cargo.lock' deps-approved.toml deny.toml .github
$ git show -U0 --format= 0e686d2c -- '*.rs' | grep '^[+-]' | grep -v -e '^+++' -e '^---' | grep -c '\bunsafe\b'
0
$ git show --name-only --format= 0e686d2c -- '*Cargo.toml' '*Cargo.lock' deps-approved.toml deny.toml .github
crates/core/Cargo.toml
$ git show -U0 --format= 0091c8bc -- '*.rs' | grep '^[+-]' | grep -v -e '^+++' -e '^---' | grep -c '\bunsafe\b'
0
$ git show --name-only --format= 0091c8bc -- '*Cargo.toml' '*Cargo.lock' deps-approved.toml deny.toml .github
$ git show -U0 --format= 0e686d2c -- crates/core/Cargo.toml
diff --git a/crates/core/Cargo.toml b/crates/core/Cargo.toml
index 772c3982..1840fe5d 100644
--- a/crates/core/Cargo.toml
+++ b/crates/core/Cargo.toml
@@ -334,0 +335,4 @@ required-features = ["test-support"]
+[[test]]
+name = "stub_device_map"
+required-features = ["test-support"]
+
```

出力 (6)。ログは試験の行だけを引き、行頭の時刻を外して数える（件数の前の空白は詰めて載せる）。`161547529573` は `make verify (fmt + clippy + test)`、`161547751495` は `make verify + build-profiles (macos-latest)`。

```text
$ gh run view 52239071358 -R Fandhe-AI/fandhe-silicon --json headSha,conclusion,event,headBranch
{"conclusion":"success","event":"push","headBranch":"main","headSha":"73f2d0a338368bf9dde10b85308d2b1b94068c44"}
$ git merge-base --is-ancestor 0091c8bc 73f2d0a338368bf9dde10b85308d2b1b94068c44; echo $?
0
$ gh api --allow-escape-sequences repos/Fandhe-AI/fandhe-silicon/actions/jobs/161547529573/logs  # 19 本の行を sort | uniq -c
1 test a_buffer_is_released_while_a_view_is_alive_and_the_late_return_is_ignored ... ok
1 test a_buffer_that_lent_a_write_view_cannot_be_read_again ... ok
1 test a_device_with_many_mappings_is_dropped_on_a_small_stack ... ok
1 test a_mapped_resolve_destination_and_an_unconfirmed_one_are_rejected ... ok
1 test a_new_mapping_reads_the_contents_written_after_the_last_one ... ok
1 test a_read_view_returns_the_bytes_at_its_offset_from_the_start_of_the_buffer ... ok
1 test a_view_dropped_on_another_thread_is_returned ... ok
1 test a_view_is_rejected_outside_the_mapping_of_its_direction ... ok
1 test a_write_view_reports_its_length_and_narrows_its_range ... ok
1 test every_backend_checks_its_loss_before_it_rejects ... ok
1 test every_backend_rejects_the_mapping_operations_by_name ... ok
1 test map_async_checks_the_handle_then_the_usage_the_range_the_alignment_and_the_state ... ok
1 test only_one_write_view_is_lent_even_through_a_copied_handle ... ok
1 test other_operations_are_rejected_while_the_buffer_is_mapped ... ok
1 test strict_devices_map_the_buffers_they_accept ... ok
1 test the_callback_can_call_the_device ... ok
1 test the_capability_query_reports_the_mapping_for_every_profile ... ok
1 test unmap_is_accepted_when_nothing_is_mapped_and_rejected_while_a_view_is_alive ... ok
1 test views_work_through_the_wrappers ... ok
$ gh api --allow-escape-sequences repos/Fandhe-AI/fandhe-silicon/actions/jobs/161547751495/logs  # 19 本の行を sort | uniq -c
3 test a_buffer_is_released_while_a_view_is_alive_and_the_late_return_is_ignored ... ok
3 test a_buffer_that_lent_a_write_view_cannot_be_read_again ... ok
3 test a_device_with_many_mappings_is_dropped_on_a_small_stack ... ok
3 test a_mapped_resolve_destination_and_an_unconfirmed_one_are_rejected ... ok
3 test a_new_mapping_reads_the_contents_written_after_the_last_one ... ok
3 test a_read_view_returns_the_bytes_at_its_offset_from_the_start_of_the_buffer ... ok
3 test a_view_dropped_on_another_thread_is_returned ... ok
3 test a_view_is_rejected_outside_the_mapping_of_its_direction ... ok
3 test a_write_view_reports_its_length_and_narrows_its_range ... ok
28 test every_backend_checks_its_loss_before_it_rejects ... ok
28 test every_backend_rejects_the_mapping_operations_by_name ... ok
3 test map_async_checks_the_handle_then_the_usage_the_range_the_alignment_and_the_state ... ok
3 test only_one_write_view_is_lent_even_through_a_copied_handle ... ok
3 test other_operations_are_rejected_while_the_buffer_is_mapped ... ok
3 test strict_devices_map_the_buffers_they_accept ... ok
3 test the_callback_can_call_the_device ... ok
3 test the_capability_query_reports_the_mapping_for_every_profile ... ok
3 test unmap_is_accepted_when_nothing_is_mapped_and_rejected_while_a_view_is_alive ... ok
3 test views_work_through_the_wrappers ... ok
```
