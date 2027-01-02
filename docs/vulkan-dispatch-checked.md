# Vulkan の背後実装の `dispatch_checked` の宣言の照らしと `dispatch_ex` の呼び出しの数の試験（TASK-449）の所在と本リポの現状

TASK-449 の作業のうち、Vulkan の device の queue の上で `dispatch_checked` が `dispatch_ex` を呼ぶ回数を数える包みと、その試験の所在、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-449。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 既定の本体 | `crates/core/src/execution/submit.rs` の `CommandQueue::dispatch_checked`。宣言を照らし、通ったときだけ `dispatch_ex` を 1 回呼ぶ（[dispatch-checked-default](dispatch-checked-default.md)） | 同左 |
| 照らしの文言 | `crates/core/src/execution/dispatch_check.rs`（先頭は `C4:`〜`C8:`） | [dispatch-operand-check](dispatch-operand-check.md) |
| Vulkan の上限 | `crates/contract/src/backend_vulkan.rs` の `max_buffer_bytes`（`self.limits.max_buffer_bytes`）。`dispatch_checked` は上書きしない | 下の `the_vulkan_backend_does_not_override_dispatch_checked` |
| 試験 | `crates/contract/src/vulkan_dispatch_checked_device_tests.rs`（契約の crate の単体試験のビルドの中の module）。feature `backend-vulkan`・`native-blocking-wait` の組で有効になる（wasm32 を除く。Apple の target では `backend-vulkan-portability` も要る。[vulkan-apple-build](vulkan-apple-build.md)） | 下の「試験」 |
| ignore の理由 | device の要る試験は `requires a Vulkan device` | 同左 |

## 試験

数える包み `CountingQueue` は、内側の `&dyn CommandQueue` へ口を渡し、`dispatch_ex` だけ呼び出しを数えてから渡す。`dispatch_checked`・`check_bindings`・`dispatch_prechecked` は上書きしないので、数は、検査を通った `dispatch_checked` と、`dispatch_prechecked` の呼び出しの数になる。

| 試験 | 呼ぶ口 | 入力 | 照らす値 |
| ---- | ------ | ---- | -------- |
| `counting_queue_counts_dispatch_ex_reached_through_the_default_body` | 偽の queue を包んだ `dispatch_checked` | `F32` の shape `[0]`（拒否）・`[4]`（通る） | 拒否は包みの数 0・偽の数 0、通る宣言は 1・1、続けて 2 回通すと 2・2 |
| `the_vulkan_backend_does_not_override_dispatch_checked` | `backend_vulkan.rs` のソース | `fn dispatch_checked` の出現 | 0 回 |
| `operand_valid_declaration_reaches_dispatch_ex_exactly_once`（device の要る試験・ignore 付き） | `allocate`・包み越しの `dispatch_checked`・`free` | 16 バイトのバッファを slot 0 に束縛、`F32` の `[4]`（stride `[1]`・alignment 4） | 包みの数が 1、戻りが先頭 `C` と数字の `InvalidArgument` ではない。device の部分は別のスレッドで流して 60 秒で打ち切る |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan,native-blocking-wait --lib vulkan_dispatch_checked_device_tests
cargo clippy -p fandhe-silicon-contract --all-targets --features backend-vulkan,native-blocking-wait -- -D warnings
```

`--ignored` は付けない。device に触らない 2 件が通り、1 件が ignored になる。

## 容量不足の束縛の C4 と上限を超える宣言の C8（2/4）

16 バイトのバッファを slot 0 に束縛し、包み越しの `dispatch_checked` が `InvalidArgument` を全文で返し、包みの数が 0 のままであることを照らす。包まない queue で同じ引数を呼んだ戻りとも一致する。続けて `F32` の `[4]`（stride `[1]`・alignment 4）を通し、包みの数が 1 になる。いずれも device の要る試験で、ignore 属性付き。

| 試験 | 入力 | 照らす値 |
| ---- | ---- | -------- |
| `operand_c4_rejects_a_binding_smaller_than_the_declared_bytes` | `F32`・shape `[100]`・stride `[1]`・alignment 4 | `C4: slot 0: required bytes (400) exceed remaining buffer capacity (16)` |
| `operand_c8_rejects_a_declaration_one_byte_over_max_buffer_bytes` | `Bool`・shape `[max_buffer_bytes + 1]`・stride `[1]`・alignment 0 | `C8: slot 0: required bytes (<max+1>) exceed max_buffer_bytes (<max>)` |
| `operand_c8_accepts_a_declaration_of_exactly_max_buffer_bytes_and_c4_stops_it` | `Bool`・shape `[max_buffer_bytes]`・stride `[1]`・alignment 0 | C8 を通り、容量 16 バイトの束縛に対して先頭 `C4` で拒まれる（`C4: slot 0: required bytes (<max>) exceed remaining buffer capacity (16)`） |

`max_buffer_bytes` は包み越しの値で、包まない queue の値と等しいことも照らす。

確かめ方は上の「確かめ方」と同じコマンドで、device に触らない 2 件が通り、ignored が 4 件になる（`--ignored` は付けない）。

## 存在しないハンドルを束縛した M=0 の拒否と C5〜C8 のあふれ（3/4）

GEMM の宣言（`m=1`・`k=n=2`）を共通の入力にする。slot 0〜2 は `F32`（stride `[2, 1]`・alignment 4）で shape は `[1, 2]`・`[2, 2]`・`[1, 2]`、slot 3 は `U32`・shape `[3]`・stride `[1]`・alignment 0。パイプラインは `PipelineHandle::__backend_new(1, 1)` の値。slot 0 のハンドルは、64 バイトのバッファの世代・device の識別子・大きさ・用途を継ぎ、識別子だけを `u64::MAX` にして `BufferHandle::__backend_new` で作った存在しないハンドル。slot 1・2 は実のバッファ。定数は slot 3 に 12 バイト（`[1, 2, 2]` のネイティブ順）、dispatch の次元は `[1, 1, 1]`、スレッドは `[16, 16, 1]`。

違反の呼び出しは包み越しで、戻りの全文・包みの数 0・包まない queue の戻りとの一致を照らす。いずれも device の要る試験で、ignore 属性付き。

| 試験 | 入力 | 照らす値 |
| ---- | ---- | -------- |
| `operand_c8_rejects_a_zero_row_declaration_bound_to_a_missing_buffer_handle` | slot 0・2 の shape を `[0, 2]`、定数 `[0, 2, 2]` | `C8: slot 0: shape contains a zero-length dimension` |
| `operand_c5_rejects_a_misaligned_offset_bound_to_a_missing_buffer_handle` | slot 0 の束縛の offset 4、宣言の alignment 16 | `C5: slot 0: offset (4) is not a multiple of alignment (16)` |
| `operand_c6_rejects_a_constant_length_mismatch_with_a_missing_buffer_handle` | slot 3 の定数が 8 バイト・16 バイト（別々の呼び出し） | `C6: slot 3: constant byte length (8) differs from expected bytes (12)`・`(16)` の同形 |
| `operand_c7_rejects_undeclared_and_repeated_slots_with_a_missing_buffer_handle` | 宣言に無い slot 5 の束縛・slot 0 の束縛の重なり・宣言に無い slot 6 の定数・slot 3 の定数の重なり | `C7: slot 5: binding slot is not declared`・`C7: slot 0: binding slot is passed more than once`・`C7: slot 6: constant slot is not declared`・`C7: slot 3: constant slot is passed more than once` |
| `operand_c8_rejects_an_overflowing_size_bound_to_a_missing_buffer_handle` | slot 0 の shape `[u64::MAX, 2]` | `C8: slot 0: required byte size overflows u64` |

陽性対照として、各試験の最後に同じ存在しないハンドルを slot 0 に束縛した `m=1` の宣言を通す。共通の層の検査を通って包みの数が 1 になり、戻りは先頭 `C` と数字の `InvalidArgument` ではない（内側の `dispatch_ex` の戻りの文言は固定しない）。

出力の行は、試験ごとに次の形で標準出力へ出る。

```text
dispatch-checked op=<gemm-m0|c5|c6|c7|c8-overflow> code=<C5|C6|C7|C8> dispatch_ex_calls=0
```

確かめ方は上の「確かめ方」と同じコマンドで、device に触らない 2 件が通り、ignored が 9 件になる（`--ignored` は付けない）。

## 組を作る操作と使う操作（補い 1/1）

背後実装は `check_bindings`・`dispatch_prechecked` を上書きせず、既定の本体（[dispatch-prechecked-default](dispatch-prechecked-default.md)）を使う。`dispatch_prechecked` は、組を作った時点の容量・上限を照らし直さず、`dispatch_ex` を 1 回呼ぶ。いずれも device の要る試験で、ignore 属性付き。パイプラインは、何もしない compute の入口（slot 0〜2・`LocalSize` `[1, 1, 1]`）から `create_pipeline` で作る。

| 試験 | 入力 | 照らす値 |
| ---- | ---- | -------- |
| `prechecked_set_keeps_the_allocated_sizes_and_the_device_limit` | 16・64 バイトのバッファを、後ろの slot を先に並べて束縛する | 組が持つ容量は束縛の並びの順にバッファの大きさ、上限は `max_buffer_bytes()`、device の識別子はパイプラインのもの。包みの数 0 |
| `prechecked_rejections_equal_dispatch_checked_without_calling_dispatch_ex` | 違反の宣言 9 通り（容量の不足 3〔1 つは上限ちょうどの宣言〕・上限を 1 バイト超える・長さ 0・大きさのあふれ・offset の整列・定数の長さ・宣言に無い slot）。後ろの 5 通りは存在しないハンドルを束縛する | `check_bindings` と `dispatch_checked` の戻りが同じ全文の `InvalidArgument`。包まない queue も同じ。包みの数 0 |
| `prechecked_set_records_twice_and_completes` | 16・64 バイトのバッファと 8 バイトの定数の組を 1 回作り、`dispatch_prechecked` に 2 回渡す。続けて大きさ `[0, 1, 1]` で渡す | 1 回ごとに包みの数が 1 増える。大きさ 0 は `dispatch_ex` の `InvalidArgument`（`dispatch_dims contains zero`）が値のまま返る。投入して完了する |
| `prechecked_use_rejects_a_handle_size_that_differs_from_the_allocation` | 16 バイトの確保の識別子に、大きさ 8・64・`u64::MAX` を付けたハンドル | `check_bindings` は通り、`dispatch_prechecked` が `InvalidArgument`（`buffer handle size does not match the buffer length`）。同じ記録先に正しい組を続けて記録し、投入して完了する |
| `prechecked_use_rejects_a_pipeline_and_a_buffer_of_another_device` | 2 つ目の device のパイプラインの組と、2 つ目の device のバッファの組 | `check_bindings` は通り、`dispatch_prechecked` が `DeviceMismatch` |

device に触らない試験は 2 本を足す。`counting_queue_counts_dispatch_ex_reached_through_a_checked_set` は、偽の queue で上の表の 1・2 行目と同じ照らしを流し、組を 3 回渡すと `dispatch_ex` が 3 回呼ばれることを確かめる。`the_vulkan_backend_does_not_override_the_checked_set_operations` は、`backend_vulkan.rs` に 2 つの操作の上書きが無いことを確かめる。

確かめ方は上の「確かめ方」と同じコマンドで、device に触らない 4 件が通り、ignored が 14 件になる（`--ignored` は付けない）。

## 段

| 段 | Issue | 内容 |
| -- | ----- | ---- |
| 1/4 | #4830 | 数える包み・device に触らない試験・device の要る陽性対照 |
| 2/4 | #4831 | 容量不足の束縛の C4・上限を 1 バイト超える宣言の C8・上限ちょうどの宣言 |
| 3/4 | #4832 | 存在しないハンドルを束縛した M=0 の C8・C5・C6・C7・あふれの C8 と陽性対照 |
| 4/4 | #4835 | 完了の条件の確かめ |
| 補い 1/1 | #22975 | 組を作る操作と使う操作の試験 |

## 完了の条件の確かめ（4/4）

記録の正は private spec 側（`docs/spec/05-tasks.md` の TASK-449。ポインタのみ）。ここには本リポで確かめられる事実だけを書く。

時点のコミットは `fbd4212b2e278884e69863095a32aaf33dd0b792`（親 `df5d4a75817fad266bcbac0f2d05c37196dc7d88`）。1/4 は `41863a631a43c5e1c39cfa20012bbb2f71df28f1`（親 `e965bd572e4b44cd9f3322fe02680f545c8473cd`）、2/4 は `8ce8cd29abfed8a47cd9cde87be4346e43ceb467`（親 `d9247bc503a3c10a2f8af90fc6c28dd25d12ef40`）。

main の push の CI は `ci.yml` の run `48893432845`。headSha は時点のコミットと同じで、conclusion は `success`。Linux のジョブ（job `150368479607`、`make verify (fmt + clippy + test)`）の `make verify` の段が (3) の出力を持つ。この run は 1/4〜3/4 の試験をすべて含む。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | `operand_` の試験の名前 | `git grep -n "fn operand_" fbd4212b -- crates/contract/src/vulkan_dispatch_checked_device_tests.rs` | 9 行（1/4 の 1 本・2/4 の 3 本・3/4 の 5 本） |
| 2 | `#[ignore]` の件数 | `git grep -n 'ignore = "requires a Vulkan device"' fbd4212b -- <同じファイル>` | 9 行。どれも `operand_` の `fn` の行の 1 行前 |
| 3 | device の無い環境の実行（CI） | 上の run の Linux のジョブの `make verify` の段の行 | `operand_` の 9 本は `ignored, requires a Vulkan device`、`pure_tests` の 2 本は `ok` |
| 4 | 手元の実行 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,native-blocking-wait --lib vulkan_dispatch_checked_device_tests` | passed 2・failed 0・ignored 9 |
| 5 | unsafe | squash ごとに `git show -U0 --format= <commit> -- crates` の `+`・`-` の行で `unsafe` を含むものを数える。`git show --stat --format= <commit> -- crates/contract/tests/backend_vulkan_unsafe_count.rs crates/contract/src/backend_vulkan.rs crates/contract/src/backend_vulkan/` | 3 つとも 0 行・出力なし |
| 6 | 依存の記録 | `git show --stat --format= <commit> -- Cargo.toml Cargo.lock deps-approved.toml crates/contract/Cargo.toml` | 3 つとも出力なし |
| 7 | 変えたファイル | `git show --stat --format= <commit>` | 1/4 は 5 ファイル（`CLAUDE.md`・`README.md`・`crates/contract/src/lib.rs`・試験のファイル・この頁）、2/4・3/4 は 4 ファイル（`lib.rs` を除く） |
| 8 | main の push の CI | `gh run view 48893432845 --json conclusion,headSha,jobs` | `success`・headSha は時点のコミット・`skipped` の `PR title (Conventional Commits)` 以外のジョブは `success` |

device の要る試験は `--ignored` を付けていない。

(1)・(2) の出力は次のとおり（(1) は `fn` の行、(2) は `#[ignore]` の行。行番号の前のファイル名は省く）。

```text
331:    fn operand_valid_declaration_reaches_dispatch_ex_exactly_once() {
458:    fn operand_c4_rejects_a_binding_smaller_than_the_declared_bytes() {
494:    fn operand_c8_rejects_a_declaration_one_byte_over_max_buffer_bytes() {
539:    fn operand_c8_accepts_a_declaration_of_exactly_max_buffer_bytes_and_c4_stops_it() {
665:    fn operand_c8_rejects_a_zero_row_declaration_bound_to_a_missing_buffer_handle() {
696:    fn operand_c5_rejects_a_misaligned_offset_bound_to_a_missing_buffer_handle() {
728:    fn operand_c6_rejects_a_constant_length_mismatch_with_a_missing_buffer_handle() {
768:    fn operand_c7_rejects_undeclared_and_repeated_slots_with_a_missing_buffer_handle() {
837:    fn operand_c8_rejects_an_overflowing_size_bound_to_a_missing_buffer_handle() {
330, 457, 493, 538, 664, 695, 727, 767, 836 行目: #[ignore = "requires a Vulkan device"]
```

(3) の出力は、ログの前置き（ジョブ名・時刻）を除き、重複を除いて名前の順に並べたもの。ログでは各行が 2 回ずつ出る。

```text
vulkan_dispatch_checked_device_tests::device::operand_c4_rejects_a_binding_smaller_than_the_declared_bytes ... ignored, requires a Vulkan device
vulkan_dispatch_checked_device_tests::device::operand_c5_rejects_a_misaligned_offset_bound_to_a_missing_buffer_handle ... ignored, requires a Vulkan device
vulkan_dispatch_checked_device_tests::device::operand_c6_rejects_a_constant_length_mismatch_with_a_missing_buffer_handle ... ignored, requires a Vulkan device
vulkan_dispatch_checked_device_tests::device::operand_c7_rejects_undeclared_and_repeated_slots_with_a_missing_buffer_handle ... ignored, requires a Vulkan device
vulkan_dispatch_checked_device_tests::device::operand_c8_accepts_a_declaration_of_exactly_max_buffer_bytes_and_c4_stops_it ... ignored, requires a Vulkan device
vulkan_dispatch_checked_device_tests::device::operand_c8_rejects_a_declaration_one_byte_over_max_buffer_bytes ... ignored, requires a Vulkan device
vulkan_dispatch_checked_device_tests::device::operand_c8_rejects_a_zero_row_declaration_bound_to_a_missing_buffer_handle ... ignored, requires a Vulkan device
vulkan_dispatch_checked_device_tests::device::operand_c8_rejects_an_overflowing_size_bound_to_a_missing_buffer_handle ... ignored, requires a Vulkan device
vulkan_dispatch_checked_device_tests::device::operand_valid_declaration_reaches_dispatch_ex_exactly_once ... ignored, requires a Vulkan device
vulkan_dispatch_checked_device_tests::pure_tests::counting_queue_counts_dispatch_ex_reached_through_the_default_body ... ok
vulkan_dispatch_checked_device_tests::pure_tests::the_vulkan_backend_does_not_override_dispatch_checked ... ok
```

(5)・(6) は出力が空。(7) の出力はファイルの行だけ。
