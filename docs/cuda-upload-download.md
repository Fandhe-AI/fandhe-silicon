# CUDA の背後実装の upload・download_blocking の用途と範囲の検査（TASK-342）の所在と本リポの現状

TASK-342 の作業のうち、CUDA の背後実装の `MemoryOps::upload`・`download_blocking`・`download_async` が行う用途と範囲の検査の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-342。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装 | `crates/contract/src/backend_cuda.rs` の 1 ファイル | `crates/contract/src/backend_cuda.rs` |
| 関数 | `access_range`・`CudaDevice::range`・`CudaDevice::read` | `grep -n 'fn access_range\|fn range\|fn read' crates/contract/src/backend_cuda.rs` |
| cfg | feature `backend-cuda` かつ `not(target_arch = "wasm32")` | `crates/contract/src/lib.rs` |
| 試験 | 同じファイルの `tests` module の `access_range_checks_the_usage_before_the_range`。device に触らない | `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda` |
| device の取得・確保 | [cuda-device-request.md](./cuda-device-request.md)（TASK-160） | 同頁 |
| 用途と操作の対応 | [buffer-usage-check.md](./buffer-usage-check.md)（TASK-1796） | 同頁 |

## 用途の検査（1/4）

操作ごとの役割と、確保のときの用途に要る値:

| 操作 | 役割 | 要る用途 |
| ---- | ---- | -------- |
| `upload` | `UploadDestination` | `UPLOAD` |
| `download_blocking`・`download_async` | `ReadbackSource` | `DOWNLOAD` |

`range` が照らす順:

| 順 | 照らすもの | 拒否の値 |
| -- | ---------- | -------- |
| 1 | 別の device のハンドル | `DeviceMismatch` |
| 2 | 払い出しの世代 | `InvalidArgument` |
| 3 | 表にあるか | `InvalidArgument` |
| 4 | 表に記録した用途が役割を満たすか（`access_range`） | `InvalidArgument` |
| 5 | 範囲（`validate_buffer_range`） | `InvalidArgument` |
| 6 | offset と長さが 4 の倍数か（`validate_copy_alignment`） | `InvalidArgument` |

- 用途の拒否は、範囲を見る前に返り、下位の API（`memcpy_htod`・`memcpy_dtoh`）を呼ばない。
- 文字列は `<操作の名前>: ` の後に共通の型の文字列が続く形。
- 長さ 0 の `upload` と読み戻しも、用途が足りなければ拒む。offset が 4 の倍数でなければ、長さ 0 でも拒む。
- 4 の倍数でない範囲は切り上げずに拒み、バッファの中身を変えない。`download_async` は、呼び出しの中で callback を 1 回だけ呼ぶ。
- `allocate` の大きさは 4 の倍数に限らない。4 の倍数でない大きさのバッファの残りの 1〜3 バイトは、`upload` と読み戻しでは届かない。
- 対応付け（`map_async`）の整列は、この検査ではなく `validate_map_alignment` で照らす（[buffer-map-ports.md](./buffer-map-ports.md)）。
- 判定に使うのは表に記録した用途で、ハンドルの `usage()` は使わない。
- device の要る既存の試験は、確保の用途を読み書きに足りる値へ替えた。`pool_device_tests` は `STORAGE | UPLOAD | DOWNLOAD`（`a_different_usage_is_not_reused` の 2 本目は `UPLOAD | DOWNLOAD`）、`teardown_device_tests::prepared()` は `STORAGE | UPLOAD`。

device に触らない試験:

| 試験 | 確かめること |
| ---- | ------------ |
| `access_range_checks_the_usage_before_the_range` | 用途が足りず範囲も外れる入力が用途の拒否になること、空の用途の長さ 0 の読み戻しが拒まれること、過申告の用途で範囲内なら通ること、`u64` があふれる入力が拒まれること |

## 境界の入力の試験（2/4）

`access_range` に device を使わずに値を入れる試験。確保長は 16 を使う。`crates/contract/src/backend_cuda.rs` の `tests` module にあり、前節の表の試験に加えて流れる。

| 試験 | 確かめること |
| ---- | ------------ |
| `access_range_accepts_the_required_bit_and_rejects_every_other_single_bit` | 2 つの役割それぞれで、要る 1 ビットだけと 14 値の和が通ること、空と要るビットを除く 13 値の 1 ビットだけが用途の拒否になること |
| `access_range_range_boundaries_with_a_sufficient_usage` | 用途が足りるとき、終端ちょうど・長さ 0 の終端・終端の 1 つ先・`u64` があふれる入力の通る・拒むが 2 つの役割で同じになること |
| `access_range_reports_the_usage_rejection_before_the_range` | 用途が足りず範囲も外れる入力が、2 つの役割とも操作の名前で始まる用途の拒否になること |
| `access_range_decides_by_the_recorded_usage_only` | ほかの引数を変えず記録した用途だけを替えると、結果が拒否と通るで替わること |
| `access_range_rejects_offsets_and_lengths_that_are_not_multiples_of_four` | offset か長さが 4 の倍数でない入力が整列の拒否になること（長さ 0 を含む）、4 の倍数の入力が通ること、確保長 17 で先頭の 16 バイトまで届くこと |
| `access_range_reports_the_usage_and_the_range_before_the_alignment` | 用途の不足と終端を越える範囲が、4 の倍数でない入力でも、整列より先に返ること |
| `access_range_leaves_the_alignment_of_a_mapping_to_the_caller` | 対応付けの 2 つの役割には、4 の倍数の検査を当てないこと |

確かめ方:

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda
```

## device の要る試験（3/4）

`crates/contract/src/backend_cuda.rs` の `transfer_device_tests` module にある（cfg は `test` かつ feature `native-blocking-wait`）。各試験に `#[ignore]` を付けており、既定では流れない。

| 試験 | 確かめること |
| ---- | ------------ |
| `upload_at_offsets_reads_back_through_download_blocking` | 長さと位置と書く長さの 6 組（終端まで書く組・1 MiB の組を含む）で、書いた内容が全体の読み戻しの該当の範囲に現れ、ほかは 0 のままであること |
| `download_blocking_returns_byte_len_bytes_of_the_written_contents` | 長さ 4097 の確保で、4 組の位置と長さの読み戻しが `byte_len` の長さで書いた内容の該当の範囲と一致すること |
| `upload_past_the_end_or_overflowing_is_rejected_and_leaves_the_contents_unchanged` | 終端ちょうどの upload は通り、終端を越える・`u64` があふれる 6 入力は `InvalidArgument` で、内容が変わらないこと |
| `download_blocking_past_the_end_is_rejected_and_in_range_windows_match` | 終端を越える 6 入力は `InvalidArgument`、範囲内の 4 つの窓（長さ 0 を含む）は書いた内容と一致すること |
| `overflowing_offset_plus_len_is_rejected_by_upload_and_download_blocking` | あふれる入力が upload で 2 つ、download_blocking で 3 つ `InvalidArgument` になり、内容が変わらないこと |
| `misaligned_ranges_are_rejected_and_leave_the_contents_unchanged` | 4 の倍数でない 4 組（offset だけ・長さだけ・両方・長さ 0）を `upload`・`download_blocking`・`download_async` が整列の `InvalidArgument` で拒み、毎回、内容が変わらないこと。`download_async` の callback が 1 回で、その後の正しい読みが通ること |
| `a_buffer_of_an_unaligned_size_transfers_up_to_the_last_multiple_of_four` | 4097 バイトを確保でき、先頭の 4096 バイトは読み書きでき、最後の 1 バイトを含む転送は `InvalidArgument` で、その 1 バイトが変わらないこと |
| `missing_usage_is_rejected_and_leaves_the_contents_unchanged` | 読み出しだけ・書き込みだけ・空の用途の確保で、足りない側の操作（長さ 0 を含む）が `InvalidArgument` になり、内容が変わらないこと |
| `the_recorded_usage_decides_even_if_the_handle_claims_more` | 表に記録した用途が `STORAGE` だけなら、読み書きを申告したハンドルの写しでも元のハンドルでも `InvalidArgument` になること |
| `download_async_without_download_usage_calls_back_once_with_invalid_argument` | `DOWNLOAD` の無い確保への `download_async` が、コールバックを 1 回だけ `InvalidArgument` で呼ぶこと |

確かめ方（device の要らない件数の確認。試験は `ignored` と数えられる）:

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait --lib backend_cuda
```

`33 ignored` の形で通る。`--features backend-cuda` だけの組は `19 ignored` のまま。device の要る試験の流し方:

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait --lib backend_cuda::transfer_device_tests -- --ignored
```

## 完了の条件の確かめ（4/4）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-342。ポインタのみ）。

時点のコミット: `d9266d9`

| # | 確かめ | コマンド | 結果 |
| - | ------ | -------- | ---- |
| 1 | 用途と範囲の検査の試験 | `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda` | 62 passed; 0 failed; 19 ignored、終了コード 0 |
| 2 | device の要る試験の宣言 | `cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait --lib backend_cuda` | 62 passed; 0 failed; 33 ignored、終了コード 0 |
| 3 | 既存の device の要る統合試験 | `cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait --test backend_cuda_device` | 0 passed; 0 failed; 12 ignored、終了コード 0 |
| 4 | 個数テスト | `cargo test -p fandhe-silicon-contract --test backend_cuda_unsafe_count` | 1 passed、終了コード 0 |
| 5 | 公開 API | `make public-api-sdk-check` | `sdk_type_refs_total=0`、終了コード 0 |
| 6 | 依存の検査 | `make deps-check`、`grep -c '^\[\[approval\]\]' deps-approved.toml` | 終了コード 0、件数 5 |
| 7 | CI | `gh run view 43166167083 --json conclusion,headSha,jobs`（main の push の run） | conclusion success、headSha `d9266d9035a4e79b41917667ad4d23d34e39b283`、`make verify (fmt + clippy + test)` success、`make verify + build-profiles (macos-latest)` success、`make deny (cargo-deny)` success |

(1) の出力。

```text
running 81 tests
test result: ok. 62 passed; 0 failed; 19 ignored; 0 measured; 13 filtered out; finished in 0.00s
```

(2) の出力。

```text
running 95 tests
test result: ok. 62 passed; 0 failed; 33 ignored; 0 measured; 13 filtered out; finished in 0.00s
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
record: commit=d9266d9035a4e79b41917667ad4d23d34e39b283 documents=10 public_items_total=13924 sdk_type_refs_total=0 sdk_other_refs_total=0 common_declared_deps=0 common_chip_deps=0
```

(6) の出力。

```text
[deps-check.sh] ok: all dependency requirements are pinned to =x.y.z and match deps-approved.toml
5
```

## 読み戻しの待ちの間の拒否（5/6）

`CudaDevice::read`（`download_blocking` の本体。`download_async` は `begin_async_read` で同じ検査と印を行い、待つ投入が無ければ `finish_read` で同じ流れを呼び出しの中で終え〔device の stream を同期するので、先に積まれた別のバッファの投入の完了も待つ〕、待つ投入があれば登録して戻る。範囲が空なら待つ投入の有無によらず登録せずその場で空の成功を返す〔TASK-344〕）は、検査と印を表の錠の中で済ませ、錠を放してから `memcpy_dtoh` と `synchronize` まで終える。`download_blocking` は錠を放した後、その時点で残る最も新しい投入の終わりを、driver の待ちに入らずに問い合わせで待ち、そのバッファを使う投入のうち呼んだ時点で終わっていなかったものの全部と、最後に使った投入の成否を確かめてから転送する（確保の全体を 1 回で書いて成功した `upload` は、書く前に分かっていた失敗を打ち消す。一部だけの `upload` は打ち消さない）。1 つでも失敗していれば、読まずに `BackendFailure`。その間、`poll`・ほかのバッファの `free`・記録先の作成と記録・ほかのバッファの `download_async` は読み戻しの終わりを待たない（TASK-344）。その読み戻しの間（範囲の照らしが通った後から、`download_blocking` は関数を出るまで、`download_async` は callback を配達するまで。登録した読み戻しは、駆動の点が device ごとの別の stream に積む転送で配達し、積んだ転送の終わりを確かめられたときだけ、固定した host の領域・領域の写し・stream を解放して印を外す。確かめられなければどれも落とさず、印も外さずに手放し、写しが残るのでそのバッファの解放・再利用・書き込みは止まったままになる。callback はどちらでも 1 回呼ぶ）、読んでいるバッファの識別子に印を残す。印は型 `ReadbackMarks`（識別子ごとの数）と、作るときに足して `Drop` で外す `ReadbackMark` で持ち、feature を問わない。

| 操作 | 読み戻しの待ちの間 |
| ---- | ------------------ |
| `upload`（同じバッファ） | `InvalidArgument` で拒む |
| `submit`・`submit_many`（そのバッファを記録した記録先） | `InvalidArgument` で拒む |
| `download_blocking`・`download_async` | 拒まない |
| `free` | 拒まない。読み戻しが領域の写しを持つ間は、解放を保留して戻る |
| `copy_buffer_to_buffer`・`clear_buffer`・`dispatch_ex` | 記録は拒まない。転送の終わりも待たない（その記録先の投入は拒む） |
| 別のバッファへの操作 | 拒まない |

- 拒否は表の錠を取る前に返り、下位の API を呼ばず、投入の番号を消費せず、バッファの内容と表を変えない。投入の拒否では記録先は破棄で閉じる。
- `upload` は、ハンドルがこの device の今の世代のときだけ印を見る。ほかのハンドルは今の経路のままで、別の device のハンドルは `DeviceMismatch` になる。
- `submit`・`submit_many` は、ロストでなく、`wait` が空で（`submit_many` は加えて `after` と記録先の数の検査が通るとき）だけ印を見る。ロストか、これらの検査に当たる入力は今の経路と今の拒否のままである。
- 錠の順は「表 → 印」だけで、印の錠を持ったまま CUDA の API を呼ばない。投入側は開いている記録先の表の錠を放してから印の錠を取る。

| 試験 | 確かめること |
| ---- | ------------ |
| `readback_marks_count_nested_readers_and_clear_on_drop` | 同じ識別子に印を 2 つ作ると数 2、1 つ破棄で 1、もう 1 つで項目が無くなり、印の無い識別子を外しても何も起きないこと。device に触らない |
| `readback_marks_report_only_marked_ids` | `first_marked` が印のある識別子だけを返し、無ければ `None` になること。device に触らない |
| `uploads_and_submits_using_a_buffer_under_download_blocking_are_rejected_and_change_nothing` | 門で止めた dispatch の出力を `download_blocking` で読んでいる間、`upload`・クリアとコピーの先を記録した記録先の `submit`・`submit_many` が `InvalidArgument` で、拒否は読み戻しの終わりを待たず、投入の回数が変わらないこと。読み戻しが終わると印は 0、内容は dispatch の値、`upload` は通ること。`#[ignore]` |
| `other_read_backs_of_a_buffer_under_download_blocking_are_not_rejected` | 同じ待ちの間の別の `download_blocking` と `download_async` が拒まれないこと。`download_blocking` は門を開けるまで戻らず、`download_async` は登録して戻り、`wait_blocking` の中で 1 回だけ同じ値を受け取ること。配達の後に印が 0 になること。`#[ignore]` |
| `other_operations_do_not_wait_for_a_download_blocking_in_progress` | `download_blocking` が書き手の投入の完了を待つ間も、`poll`・ほかのバッファの `free`・記録先の作成と記録・ほかのバッファの `download_async` が読み戻しの終わりを待たずに戻ること。`#[ignore]` |

device の要る 3 本は `test`・`native-blocking-wait`・`fault-injection` の module `readback_wait_device_tests` にある。

確かめ方。

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait,test-support --lib backend_cuda
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait,test-support --lib backend_cuda::readback_wait_device_tests -- --ignored
```

## 完了の条件の確かめ（6/6）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-342。ポインタのみ）。

時点のコミット: `e3ec8c93`。`docs/spec` の gitlink は `cde78db49d1c337fa259a155e2732faee18f492b`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 試験の宣言 | `readback_wait_device_tests` の module の中の `#[test]`・`#[ignore` の行の数（awk と `grep -c`） | `#[test]` が 2、`#[ignore` が 2 |
| 2 | 試験の名前 | 試験の名前ごとの `git grep -n "fn <名前>" -- crates` | 下の出力 |
| 3 | 試験の実行 | `cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait,test-support --lib <絞り>`（絞りは `readback_marks_`・`readback_wait_device_tests`）、`cargo test -p fandhe-silicon-contract --test backend_cuda_unsafe_count` | `2 passed; 0 failed; 0 ignored`、`0 passed; 0 failed; 2 ignored`、`1 passed; 0 failed; 0 ignored` |
| 4 | 依存 0・unsafe 0 | `git diff --stat 1c3d73b0..e3ec8c93 -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml crates/contract/tests/backend_cuda_unsafe_count.rs`、`make deps-check` | diff は出力なし、`make deps-check` は終了コード 0 |
| 5 | 消した行 | `git diff --numstat 1c3d73b0..e3ec8c93 -- crates/contract/src/backend_cuda.rs` | 追加 409、削除 0 |
| 6 | CI | `gh run view 47158838521 --json conclusion,headSha,jobs`（`e3ec8c93` の main の push の run）、`verify` のジョブのログの `readback_wait_device_tests`・`readback_marks` の行 | conclusion `success`、headSha `e3ec8c93914774150f162670592a983cf96bffd8`。`make verify (fmt + clippy + test)`・`make verify + build-profiles (macos-latest)`・`make deny (cargo-deny)` が `success`。ログの行は下の出力 |

(4)・(5) の `1c3d73b0` は、5/6 の 1 つ前のコミット。

(2) の出力。

```text
$ git grep -n "fn readback_marks_count_nested_readers_and_clear_on_drop" -- crates
crates/contract/src/backend_cuda.rs:6904:    fn readback_marks_count_nested_readers_and_clear_on_drop() {
$ git grep -n "fn readback_marks_report_only_marked_ids" -- crates
crates/contract/src/backend_cuda.rs:6919:    fn readback_marks_report_only_marked_ids() {
$ git grep -n "fn uploads_and_submits_using_a_buffer_under_download_blocking_are_rejected_and_change_nothing" -- crates
crates/contract/src/backend_cuda.rs:7759:    fn uploads_and_submits_using_a_buffer_under_download_blocking_are_rejected_and_change_nothing()
$ git grep -n "fn other_read_backs_of_a_buffer_under_download_blocking_are_not_rejected" -- crates
crates/contract/src/backend_cuda.rs:7833:    fn other_read_backs_of_a_buffer_under_download_blocking_are_not_rejected() {
```

(3) の出力。

```text
running 2 tests
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 335 filtered out; finished in 0.00s

running 2 tests
test result: ok. 0 passed; 0 failed; 2 ignored; 0 measured; 335 filtered out; finished in 0.00s

running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.04s
```

(6) の出力（`gh run view 47158838521 --job 144440295089 --log | grep -E 'readback_(wait_device_tests|marks)' | sed 's/^.*Z //' | sort | uniq -c`）。

```text
      2 test backend_cuda::readback_wait_device_tests::other_read_backs_of_a_buffer_under_download_blocking_are_not_rejected ... ignored, requires a CUDA device
      2 test backend_cuda::readback_wait_device_tests::uploads_and_submits_using_a_buffer_under_download_blocking_are_rejected_and_change_nothing ... ignored, requires a CUDA device
      6 test backend_cuda::tests::readback_marks_count_nested_readers_and_clear_on_drop ... ok
      6 test backend_cuda::tests::readback_marks_report_only_marked_ids ... ok
```

## 今の値の補い（base e301ebdd）

記録時点の節は書き換えない。以下は base `e301ebdd` に対するこの変更の後の、`upload`・`download_blocking`・`download_async` の写しと待ちの今の値。対象は `crates/contract/src/backend_cuda.rs` の `transfer_flow`（流れ）・`CudaDevice::confirm_transfer`（待ち直し）・`finish_transfer`（転送が触る自前のメモリの片づけ）・`upload_in_chunks`・`UploadStaging`・`CudaDevice::send_upload_chunk`（`upload` の写しと小分け）。

| 場合 | 前の値 → 今の値 | 照らす試験（device に触らない） |
| ---- | --------------- | ------------------------------- |
| 転送を積めて、その後の同期が成功する | 転送 1 回につき同期 1 回 → 同じ | `transfer_flow_does_not_confirm_when_the_transfer_and_its_wait_succeed` |
| 転送を積む呼び出しか同期が `Err` を返す、または panic する | そのまま戻る → 残っている前の失敗の記録を取り出してから stream をもう 1 度同期し、最初の失敗を返す | `transfer_flow_confirms_once_after_any_failure_and_keeps_the_first_result`・`confirmed_after_record_takes_the_record_before_the_wait` |
| 読み戻しの自前の書き込み先 | 積む呼び出しの `Err` では落とし、同期の `Err` と panic では落とさずに手放す → 待ち直しで終わりを確かめられたら落とし、確かめられなければ手放す | `finish_transfer_drops_the_held_memory_only_when_the_transfer_is_settled` |
| `upload` が下位の API に渡すメモリ | 呼ぶ側の `bytes` → 4 MiB（`UPLOAD_CHUNK_BYTES`）ごとの自前の写し。写しは送る前に 1 回だけ確保し（4 MiB か入力の長さの小さい方）、前の転送の同期が成功してから次の分に使い回す。転送と同期の回数は 4 MiB までは 1 回ずつ、超えると 4 MiB ごとに 1 回ずつ | `upload_in_chunks_sends_copies_that_add_up_to_the_input` |
| `upload` の途中の転送が失敗または panic する | 分けずに 1 回で送っていた → 残りを送らずに最初の失敗を返す。写しは、待ち直しで終わりを確かめられたら落とし、確かめられなければ手放す | `upload_in_chunks_stops_at_the_first_failure_and_keeps_an_unsettled_copy` |
| `upload` の写しを確保できない | 写しは無い → 1 つも送らずに `AllocationFailed`。`requested_bytes` は求めた写しの大きさ | `upload_in_chunks_sends_nothing_when_the_copy_cannot_be_allocated` |

- 転送を送る `send_upload_chunk` は写しの型（`UploadStaging`）だけを受ける。待ち直しも失敗して `upload` が戻ったとき、転送が続いていても読まれるのは手放した写しで、呼ぶ側の `bytes` ではない
- `upload` が転送の失敗で戻ったとき、宛先の範囲の中身は決まらない（前の小分けだけ書けていることがある）
- 下位の API の失敗と panic で返す値は、どの場合も前と同じ。待ち直しの成功で `Ok` にしない

device の要る試験は `transfer_confirm_device_tests` の 7 本で、`#[ignore = "requires a CUDA device"]`。

| 試験 | 確かめること |
| ---- | ------------ |
| `a_failed_upload_is_confirmed_and_returns_the_first_failure` | 呼ぶ前から残っている記録・積む呼び出しの結果・転送の後に残った記録の 3 通りの失敗で、`upload` が待ち直して最初の失敗を返す。積まれた転送の値は読み戻せて、次の `upload` が通る |
| `a_failed_read_back_is_confirmed_and_returns_the_first_failure` | 同じ 3 通りの失敗で、読み戻しが待ち直して最初の失敗を返し、次の読み戻しが通る |
| `a_sticky_first_failure_is_confirmed_and_loses_the_device` | 最初の失敗が sticky error なら、待ち直してから、移した後の世代の `DeviceLost` を返す |
| `a_failed_second_wait_keeps_the_first_failure` | 待ち直しも失敗したら最初の失敗を返す。待ち直しの失敗が sticky error のときだけロストへ移る |
| `an_upload_across_chunk_boundaries_reads_back_unchanged` | 4 MiB の境目をまたぐ長さと位置の `upload` が、読み戻しで同じ列になり、範囲の外は変わらない |
| `a_failure_in_the_second_chunk_sends_no_further_chunk` | 2 つ目の小分けの失敗で待ち直して最初の失敗を返し、3 つ目の範囲は変わらない。次の `upload` が通る |
| `a_failed_transfer_returns_only_after_the_stream_has_drained`（feature `fault-injection`） | 門で止めた投入の後の `upload`・読み戻しが失敗で戻った時点で、その投入まで終わっている |

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait,test-support --lib backend_cuda::transfer_confirm_device_tests
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/4 | 用途の検査 | #4443 |
| 2/4 | 境界の入力の試験 | #4444 |
| 3/4 | device の要る試験 | #4445 |
| 4/4 | 完了の条件の確かめ | #4446 |
| 5/6 | 読み戻しの待ちの間の拒否 | #20800 |
| 6/6 | 完了の条件の確かめ | #20801 |
