# Vulkan の背後実装の upload・download_blocking の範囲とあふれの検査（TASK-329）の所在と本リポの現状

TASK-329 の作業のうち、Vulkan の背後実装の `upload`・`download_blocking` が使う用途と範囲の検査の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-329。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装 | `crates/contract/src/backend_vulkan.rs` の 1 ファイル | `crates/contract/src/backend_vulkan.rs` |
| 関数 | `access_range`・`VulkanDevice::entry_mut`・`upload`・`download_blocking` | `grep -n 'fn access_range\|fn entry_mut\|fn upload\|fn download_blocking' crates/contract/src/backend_vulkan.rs` |
| cfg | feature `backend-vulkan` かつ `not(target_arch = "wasm32")`。`download_blocking` は feature `native-blocking-wait` の下。Apple の target では `backend-vulkan-portability` も要る（[vulkan-apple-build](vulkan-apple-build.md)） | `crates/contract/src/lib.rs` |
| 試験 | 同じファイルの `tests` module の 5 本。device に触らない | `cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::tests::access_range` |
| 確保・ゼロ化 | [vulkan-buffer-pool.md](./vulkan-buffer-pool.md)（TASK-327） | 同頁 |
| 用途と操作の対応 | [buffer-usage-check.md](./buffer-usage-check.md)（TASK-1796） | 同頁 |

## 境界の入力の試験（1/3）

`access_range` は、記録した用途に操作の役割が要るビットが立っているかを先に照らし、次に範囲を照らす。

| 操作 | 役割 | 要る用途 |
| ---- | ---- | -------- |
| `upload` | `UploadDestination` | `UPLOAD` |
| `download_blocking` | `ReadbackSource` | `DOWNLOAD` |

確保長を 16 とした試験と確かめること。

| 試験 | 確かめること |
| ---- | ------------ |
| `access_range_checks_the_usage_before_the_range` | 用途を範囲より先に照らし、確保長ちょうどまで通し、範囲の超過と `u64` のあふれを拒む |
| `access_range_accepts_the_required_bit_and_rejects_every_other_single_bit` | 2 つの役割で、要る 1 ビットだけと 14 値の和の申告は `Ok((0, 16))`。空の申告と、要るビットを除く 13 値の 1 ビットだけの申告は、操作の名前で始まり `UPLOAD`・`DOWNLOAD` を含む用途の拒否 |
| `access_range_range_boundaries_with_a_sufficient_usage` | 用途が足りるとき、`(8, 8)`・`(0, 16)`・`(16, 0)` は `Ok` で `(8, 16)`・`(0, 16)`・`(16, 16)`。`(8, 9)`・`(17, 0)`・`(u64::MAX, 1)`・`(1, u64::MAX)`・`(u64::MAX - 7, 16)` は `InvalidArgument`。2 つの役割で同じ |
| `access_range_reports_the_usage_rejection_before_the_range` | 用途が `STORAGE` だけで範囲も外れる `(17, 1)`・`(u64::MAX, 1)` は 2 つの役割とも用途の拒否。用途が足りれば同じ入力は `InvalidArgument` |
| `access_range_decides_by_the_recorded_usage_only` | 同じ範囲 `(4, 8)` で、記録の用途だけを替えると、用途の拒否と `Ok((4, 12))` が替わる |

## 確かめ方

```text
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::tests::access_range
```

`test result: ok. 5 passed` の形で通る。

## device の要る試験（2/3）

`upload`・`download_blocking` を公開の口だけで呼ぶ統合試験。どれも `#[ignore = "requires a Vulkan device"]` 付き。

| 項目 | 事実 |
| ---- | ---- |
| ファイル | `crates/contract/tests/backend_vulkan_transfer.rs` |
| `required-features` | `backend-vulkan`・`native-blocking-wait` |
| `#[ignore]` の字句 | `requires a Vulkan device` |
| 流し方 | 本体は別のスレッドで流し、30 秒で打ち切る。device は試験ごとに 1 つ作る |

| 試験 | 確かめること |
| ---- | ------------ |
| `upload_at_offsets_reads_back_through_download_blocking` | 長さ・位置・書く長さの 6 組 `(1, 0, 1)`・`(4097, 0, 300)`・`(4097, 5, 300)`・`(4097, 3797, 300)`・`(1 MiB, 0, 4096)`・`(1 MiB, 4099, 4096)` で、全体の読み戻しの書いた範囲が書いた値で、ほかは 0 |
| `download_blocking_returns_byte_len_bytes_of_the_written_contents` | 長さ 4097 に全体を書き、`(0, 0)`・`(0, 1)`・`(5, 7)`・`(0, 4097)` の読み戻しの長さが `byte_len` に等しく、中身が書いた列の同じ範囲と一致 |
| `upload_past_the_end_or_overflowing_is_rejected_and_leaves_the_contents_unchanged` | 長さ 16 で、終端ちょうど（位置 8・8 バイト）の `upload` は通る。`(8, 9 バイト)`・`(17, 0 バイト)`・`(u64::MAX, 1 バイト)`・`(u64::MAX - 7, 16 バイト)` は `InvalidArgument` で、全体の読み戻しは通った書き込みの後の内容のまま |
| `download_blocking_past_the_end_is_rejected_and_in_range_windows_match` | 長さ 4097 で、`(4090, 8)`・`(0, 4098)`・`(4098, 0)` は `InvalidArgument`。`(0, 4097)`・`(1, 4096)`・`(4096, 1)`・`(2048, 0)` は書いた列の同じ範囲と一致 |
| `overflowing_offset_plus_len_is_rejected_by_upload_and_download_blocking` | 長さ 16 で、`upload` の `(u64::MAX, 1 バイト)`・`(u64::MAX - 7, 16 バイト)` と、`download_blocking` の `(u64::MAX, 1)`・`(1, u64::MAX)`・`(u64::MAX - 7, 16)` が `InvalidArgument`。内容は変わらない |
| `missing_usage_is_rejected_and_leaves_the_contents_unchanged` | `STORAGE \| DOWNLOAD` の確保への `upload`（長さ 1 と 0）、`STORAGE \| UPLOAD` の確保に書いた後の `download_blocking`（長さ 1 と 0）、空の用途の確保への `upload`・`download_blocking` が `InvalidArgument`。全バイトは 0 のまま |
| `the_recorded_usage_decides_even_if_the_handle_claims_more` | `STORAGE` だけで確保したハンドルについて、用途だけ `STORAGE \| UPLOAD \| DOWNLOAD` に替えた写しでも、元のハンドルでも、`upload`・`download_blocking` が `InvalidArgument` |

device を使わずに数えるとき。

```text
cargo test -p fandhe-silicon-contract --features backend-vulkan,native-blocking-wait --test backend_vulkan_transfer
```

`test result: ok. 0 passed; 0 failed; 7 ignored` の形で通る。device の要る試験を流すとき。

```text
cargo test -p fandhe-silicon-contract --features backend-vulkan,native-blocking-wait --test backend_vulkan_transfer -- --ignored
```

## 完了の条件の確かめ（3/3）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-329。ポインタのみ）。

時点のコミット: `482bd02`

| # | 確かめ | コマンド | 結果 |
| - | ------ | -------- | ---- |
| 1 | 境界の入力の試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::tests::access_range` | 5 passed; 0 failed; 0 ignored、終了コード 0 |
| 2 | device の要る試験の宣言 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,native-blocking-wait --test backend_vulkan_transfer` | 0 passed; 0 failed; 7 ignored、終了コード 0 |
| 3 | 試験の名前 | `git grep -n` で 11 本の名前を `backend_vulkan.rs` と `backend_vulkan_transfer.rs` から 1 つずつ引く | 11 行（`backend_vulkan.rs` 4 行・`backend_vulkan_transfer.rs` 7 行） |
| 4 | 個数テスト | `cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count` | 1 passed、終了コード 0 |
| 5 | 依存の検査 | `make deps-check`、`grep -c '^\[\[approval\]\]' deps-approved.toml` | 終了コード 0、件数 6 |
| 6 | CI | `gh run view 46274652556 --json conclusion,headSha,jobs`（main の push の run） | conclusion success、headSha `482bd023fa99f8e82b1ed3ec188549f75eea8731`、`make verify (fmt + clippy + test)` success、`make verify + build-profiles (macos-latest)` success、`make deny (cargo-deny)` success |

(1) の出力。

```text
running 5 tests
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 65 filtered out; finished in 0.00s
```

(2) の出力。

```text
running 7 tests
test result: ok. 0 passed; 0 failed; 7 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

(3) の出力。

```text
crates/contract/src/backend_vulkan.rs:2989:    fn access_range_accepts_the_required_bit_and_rejects_every_other_single_bit() {
crates/contract/src/backend_vulkan.rs:3011:    fn access_range_range_boundaries_with_a_sufficient_usage() {
crates/contract/src/backend_vulkan.rs:3043:    fn access_range_reports_the_usage_rejection_before_the_range() {
crates/contract/src/backend_vulkan.rs:3061:    fn access_range_decides_by_the_recorded_usage_only() {
crates/contract/tests/backend_vulkan_transfer.rs:98:fn upload_at_offsets_reads_back_through_download_blocking() {
crates/contract/tests/backend_vulkan_transfer.rs:133:fn download_blocking_returns_byte_len_bytes_of_the_written_contents() {
crates/contract/tests/backend_vulkan_transfer.rs:157:fn upload_past_the_end_or_overflowing_is_rejected_and_leaves_the_contents_unchanged() {
crates/contract/tests/backend_vulkan_transfer.rs:190:fn download_blocking_past_the_end_is_rejected_and_in_range_windows_match() {
crates/contract/tests/backend_vulkan_transfer.rs:222:fn overflowing_offset_plus_len_is_rejected_by_upload_and_download_blocking() {
crates/contract/tests/backend_vulkan_transfer.rs:252:fn missing_usage_is_rejected_and_leaves_the_contents_unchanged() {
crates/contract/tests/backend_vulkan_transfer.rs:287:fn the_recorded_usage_decides_even_if_the_handle_claims_more() {
```

(4) の出力。

```text
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s
```

(5) の出力。

```text
[deps-check.sh] ok: all dependency requirements are pinned to =x.y.z and match deps-approved.toml
6
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | 境界の入力の試験 | #4383 |
| 2/3 | device の要る試験 | #4384 |
| 3/3 | 完了の条件の確かめ | #4385 |

## 今の値の補い（base fc164b7）

上の節の値のうち、TASK-618 の 1/3 で変わったもの。上の節の表の行は作成時の記録のまま書き換えず、現行の値はこの節だけに書く。所在の詳細は [vulkan-copy-clear](vulkan-copy-clear.md)。

| 節と値 | 今の値 | 確かめ方 |
| ------ | ------ | -------- |
| 「境界の入力の試験（1/3）」の照らす順（用途、次に範囲） | `upload` は `host_access_range` で、用途、コピー・クリアで使った投入が終わっていないこと（`InvalidArgument("buffer is in use by an unfinished submission")`。待たない）、範囲の順に照らす。`download_blocking` は用途と範囲を `access_range` で照らした後、下の節のとおり投入を待つ | `grep -n 'fn host_access_range\|fn read_after_wait' crates/contract/src/backend_vulkan.rs crates/contract/src/backend_vulkan/readback.rs` |

## `download_blocking` の待ち

`crates/contract/src/backend_vulkan/readback.rs` の `read_after_wait`・`HeldRead` と、`backend_vulkan.rs` の `wait_for_uses`・`wait_fence`。

| 場面 | 動き |
| ---- | ---- |
| ロスト・ハンドル・確かめていない解決先・用途・範囲の誤り | 待たずにそのエラー |
| 長さ 0 | 待たずに空 |
| そのバッファを使った投入が残っている | 全部終わるまで待ってから読む。待つ間はバッファ・投入済み・パイプラインの表の錠を持たない |
| 呼び出しが戻るまでの、そのバッファを使う投入・`upload` | `InvalidArgument`。ほかの読み戻しと、ほかのバッファの操作は拒まない |
| 待つ間に `free` した | 内容を渡さず `InvalidArgument` |
| バッファを最後に使った投入が、呼ぶ前に失敗して終わっていた | 待たずに `DeviceLost` |
| 待ちの失敗の印の付いた投入で、完了を確かめていない | 待たずに `InvalidArgument("buffer is in use by an unfinished submission")` |
| 印の付いた投入の完了を確かめた後 | 待たずに `BackendFailure`（`op` は `download_blocking`） |
| この呼び出しの待ちが `VK_ERROR_DEVICE_LOST` を返した・待つ間に device を失った | 内容を渡さず `DeviceLost` |
| この呼び出しの待ちが、ほかの失敗を返した | `BackendFailure`。`wait_blocking` と同じく、その投入に印を付ける |
| 待った後も完了を確かめられない投入が残る | 内容を渡さず `BackendFailure` |

ロストへ移らない呼び出しは、完了の callback と `download_async` の配達を中で呼ばず、次の駆動で呼ぶ。この呼び出しの待ちに期限は無い。`VulkanDevice` は `Sync` でないので、待つ間の拒否の試験は、`read_after_wait` の待ちを差し替えて同じスレッドから操作を呼ぶ。

試験は `backend_vulkan::readback::blocking_read_device_tests` と、`a_failed_wait_inside_a_blocking_read_marks_the_submission`・`a_blocking_read_of_an_unconfirmed_use_gives_no_bytes`（どれも `#[ignore = "requires a Vulkan device"]`。feature `native-blocking-wait` と `fault-injection` が要る）。
