# CUDA の背後実装の dispatch の宣言の照らしの device の要る試験（TASK-459）の所在と本リポの現状

TASK-459 の作業のうち、CUDA の device の上で `CommandQueue::dispatch_checked` の既定の本体が容量の足りない束縛・上限を超える宣言・存在しないバッファのハンドルを束縛した違反の宣言を拒む試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-459。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 |
| ---- | ---- |
| 既定の本体 | `crates/core/src/execution/submit.rs` の `CommandQueue::dispatch_checked`。CUDA の背後実装は上書きしない（[dispatch-checked-default.md](dispatch-checked-default.md)・[dispatch-operand-check.md](dispatch-operand-check.md)） |
| 文言 | `C4: slot {slot}: required bytes ({req}) exceed remaining buffer capacity ({remaining})`・`C8: slot {slot}: required bytes ({req}) exceed max_buffer_bytes ({max})` |
| 文言（2/3） | `C8: slot {slot}: shape contains a zero-length dimension`・`C8: slot {slot}: required byte size overflows u64`・`C7: slot {slot}: binding slot is not declared`・`C7: slot {slot}: binding slot is passed more than once`・`C7: slot {slot}: constant slot is not declared`・`C7: slot {slot}: constant slot is passed more than once`・`C5: slot {slot}: offset ({o}) is not a multiple of alignment ({a})`・`C6: slot {slot}: constant byte length ({len}) differs from expected bytes ({req})`。内側の `dispatch_ex` の拒否は `dispatch_ex: unknown buffer handle` |
| CUDA の上限 | `crates/contract/src/backend_cuda.rs` の `max_buffer_bytes` |
| 試験のファイル | `crates/contract/src/cuda_dispatch_checked_device_tests.rs` の `device` module |
| feature | `backend-cuda`・`native-blocking-wait`・`test-support` |
| `#[ignore]` | `requires a CUDA device` |

関連: [cuda-dispatch-checked.md](cuda-dispatch-checked.md)。

## 試験（1/3）

どの試験も、正しい GEMM の宣言で作ったパイプラインと、slot 0 が 16 バイトの束縛を使う。違反の宣言は `dispatch_checked` にだけ渡す。

| 試験 | 呼ぶ口 | 入力 | 照らす値 |
| ---- | ------ | ---- | -------- |
| `operand_c4_rejects_a_binding_smaller_than_the_declared_bytes` | `create_pipeline_checked`（`CudaC` の GEMM）・`allocate`・包み越しと包まない `dispatch_checked`・`submit`・`wait_blocking`（10 秒まで）・`free` | slot 0 の宣言を `F32` の `[100]`（400 バイト）にする | `InvalidArgument` の全文 `C4: slot 0: required bytes (400) exceed remaining buffer capacity (16)`、`dispatch_ex` の数 0、包まない queue の戻りと等しい。陽性対照は数 1 と完了 |
| `operand_c8_rejects_a_declaration_one_byte_over_max_buffer_bytes` | 同上 | slot 0 の宣言を `Bool` の `[max_buffer_bytes + 1]` にする | `InvalidArgument` の全文 `C8: slot 0: required bytes (max_buffer_bytes + 1) exceed max_buffer_bytes (max_buffer_bytes)`、数 0。陽性対照は数 1 と完了 |
| `operand_c8_accepts_a_declaration_of_exactly_max_buffer_bytes_and_c4_stops_it` | 同上 | slot 0 の宣言を `Bool` の `[max_buffer_bytes]` にする | `InvalidArgument` の全文 `C4: slot 0: required bytes (max_buffer_bytes) exceed remaining buffer capacity (16)`、数 0。上限ちょうどの宣言は C8 を通り、容量 16 バイトの束縛のため C4 で止まる。陽性対照は数 1 と完了 |

## 試験（2/3）

どの試験も、正しい GEMM の宣言で作ったパイプラインと、slot 0 に束縛した存在しないハンドルを使う。そのハンドルは、64 バイトの `buffers[0]` の世代・device の識別子・大きさ・用途を継ぎ、識別子だけを `u64::MAX` にして `BufferHandle::__backend_new` で作る。

| 試験 | 呼ぶ口 | 入力 | 照らす値 |
| ---- | ------ | ---- | -------- |
| `operand_c8_rejects_a_zero_row_declaration_bound_to_a_missing_buffer_handle` | 包み越しと包まない `dispatch_checked` | slot 0 と slot 2 の宣言の行数を 0 にする | `InvalidArgument` の全文 `C8: slot 0: shape contains a zero-length dimension`、`dispatch_ex` の数 0、包まない queue の戻りと等しい |
| `operand_c5_rejects_a_misaligned_offset_bound_to_a_missing_buffer_handle` | 同上 | slot 0 の offset 4、宣言の alignment 16 | 全文 `C5: slot 0: offset (4) is not a multiple of alignment (16)`、数 0 |
| `operand_c6_rejects_a_constant_length_mismatch_with_a_missing_buffer_handle` | 同上 | 定数が 8 バイトの場合と 16 バイトの場合 | 全文 `C6: slot 3: constant byte length (8) differs from expected bytes (12)` と `(16)` の同形、数 0 |
| `operand_c7_rejects_undeclared_and_repeated_slots_with_a_missing_buffer_handle` | 同上 | 宣言に無い束縛の slot 5・束縛の slot 0 の重複・宣言に無い定数の slot 6・定数の slot 3 の重複 | それぞれ `C7: slot 5: binding slot is not declared`・`C7: slot 0: binding slot is passed more than once`・`C7: slot 6: constant slot is not declared`・`C7: slot 3: constant slot is passed more than once`、数 0 |
| `operand_c8_rejects_an_overflowing_size_bound_to_a_missing_buffer_handle` | 同上 | slot 0 の宣言の次元に `u64::MAX` を含める | 全文 `C8: slot 0: required byte size overflows u64`、数 0 |

各試験の末尾の陽性対照は、同じ存在しないハンドルを束縛した行数 1 の宣言を `dispatch_checked` へ渡す。共通の層を通って `dispatch_ex` が 1 回呼ばれ、内側が `InvalidArgument` の全文 `dispatch_ex: unknown buffer handle` で拒み、包まない queue の戻りと等しい。投入はしない。

## 組を作る操作と使う操作（補い 1/1）

背後実装は `check_bindings`・`dispatch_prechecked` を上書きせず、既定の本体（[dispatch-prechecked-default](dispatch-prechecked-default.md)）を使う。`dispatch_prechecked` は、組を作った時点の容量・上限を照らし直さず、`dispatch_ex` を 1 回呼ぶ。いずれも device の要る試験で、ignore 属性付き。パイプラインとバッファは上と同じ GEMM のもの（slot 0〜2 が 16・16・8 バイト）で、`a = [1, 2]`・`b = [[1, 2], [3, 4]]` を書いてから使う。

| 試験 | 入力 | 照らす値 |
| ---- | ---- | -------- |
| `prechecked_set_keeps_the_allocated_sizes_and_the_device_limit` | 16・8 バイトのバッファを、後ろの slot を先に並べて束縛する | 組が持つ容量は束縛の並びの順にバッファの大きさ、上限は `max_buffer_bytes()`、device の識別子はパイプラインのもの。包みの数 0 |
| `prechecked_rejections_equal_dispatch_checked_without_calling_dispatch_ex` | 違反の宣言 9 通り（容量の不足 3〔1 つは上限ちょうどの宣言〕・上限を 1 バイト超える・長さ 0・大きさのあふれ・offset の整列・定数の長さ・宣言に無い slot）。後ろの 5 通りは存在しないハンドルを束縛する | `check_bindings` と `dispatch_checked` の戻りが同じ全文の `InvalidArgument`。包まない queue も同じ。包みの数 0 |
| `prechecked_set_records_twice_and_completes` | 行数 1 の GEMM の組を 1 回作り、`dispatch_prechecked` に 2 回渡す。続けて大きさ `[0, 1, 1]` で渡す | 1 回ごとに包みの数が 1 増える。大きさ 0 は `dispatch_ex` の `InvalidArgument`（`dispatch_dims contains zero`）が値のまま返る。投入して完了する。slot 2 の中身は `[7, 10]` |
| `prechecked_use_rejects_a_handle_size_that_differs_from_the_allocation` | 16 バイトの確保の識別子に、大きさ 8・64・`u64::MAX` を付けたハンドル | `check_bindings` は通り、`dispatch_prechecked` が `InvalidArgument`（`dispatch_ex: buffer handle size does not match the buffer length`）。同じ記録先に正しい組を続けて記録し、投入して完了する |
| `prechecked_use_rejects_a_pipeline_and_a_buffer_of_another_device` | 2 つ目の device のパイプラインの組と、2 つ目の device のバッファの組 | `check_bindings` は通り、`dispatch_prechecked` が `DeviceMismatch` |

device に触らない試験は 2 本を足す。`counting_queue_counts_dispatch_ex_reached_through_a_checked_set` は、偽の queue で上の表の 1・2 行目と同じ照らしを流し、組を 3 回渡すと `dispatch_ex` が 3 回呼ばれることを確かめる。`the_cuda_backend_does_not_override_the_checked_set_operations` は、`backend_cuda.rs` に 2 つの操作の上書きが無いことを確かめる。

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib cuda_dispatch_checked_device_tests
cargo clippy -p fandhe-silicon-contract --all-targets --features backend-cuda,native-blocking-wait,test-support -- -D warnings
```

device に触らない 4 件が通り、19 件が ignored になる。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | 容量不足の C4 と上限の C8 の試験 | #4861 |
| 2/3 | 存在しないハンドルを束縛した M=0 と C5〜C8 のあふれの試験 | #4862 |
| 3/3 | 完了の条件の確かめ | #4863 |
| 補い 1/1 | 組を作る操作と使う操作の試験 | #22976 |

## 完了の条件の確かめ（3/3）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-459。ポインタのみ）。

時点のコミットは `b9a9a55754556f8c1305d02435d5a49995861fa3`（2/3 のマージ。親は `db9e9169310d2cc0926e50fd3f2d326f79dc3ba6`）。1/3 のマージは `d35891d49b0f3b63ee028ac3b3c05de2eb74a839`（親は `70b9b26184b0eb9793ff8c4dfdd67e5f776f19f4`）。
2/3 の commit の main の push の CI（run `47696677673`）は全体が `success` で、Linux のジョブ（`make verify (fmt + clippy + test)`、job `146231249797`）の `make verify` の段が (3) の出力を持つ。この run は 1/3 と 2/3 の試験を両方含む。
試験の名前と件数は `git grep` で `b9a9a557` から、差は `git show` で commit ごとに引いた。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | `operand_` の試験の名前 | `git grep -n "fn operand_" b9a9a557 -- crates/contract/src/cuda_dispatch_checked_device_tests.rs` | 8 行。1/3 の 3 本と 2/3 の 5 本 |
| 2 | `#[ignore]` の件数 | `git grep -n 'ignore = "requires a CUDA device"' b9a9a557 -- <同じファイル>` | ファイル全体で 13 行。`operand_` の 8 本は、どれも `fn` の行の直前の行に付く |
| 3 | device の無い環境の実行 | 上の run の Linux のジョブの `make verify` の段の `cuda_dispatch_checked_device_tests` の行 | `operand_` の 8 本は `ignored, requires a CUDA device`、`pure_tests` の 2 本は `ok` |
| 4 | unsafe | commit ごとに `git show -U0 --format= <commit> -- crates` の `+`・`-` の行で `unsafe` を含むものを数える。`git show --stat --format= <commit> -- crates/contract/tests/backend_cuda_unsafe_count.rs` | 1/3・2/3 とも 0 行。個数の試験のファイルの差は出力なし |
| 5 | 依存の記録 | `git show --stat --format= <commit> -- Cargo.lock deps-approved.toml` | 1/3・2/3 とも出力なし |
| 6 | 製品のコードの差 | `git show --stat --format= <commit>` | 1/3・2/3 とも `crates/contract/src/cuda_dispatch_checked_device_tests.rs` と `docs/cuda-dispatch-operand-check.md` の 2 ファイルだけ |
| 7 | main の push の CI | `gh run view 47696677673 --json conclusion,headSha,jobs` | `conclusion` は `success`、`headSha` は `b9a9a55754556f8c1305d02435d5a49995861fa3`。`PR title (Conventional Commits)` の `skipped` 以外のジョブは `success` |

device の要る試験は `--ignored` を付けていない。

(1) の出力。

```text
b9a9a557:crates/contract/src/cuda_dispatch_checked_device_tests.rs:772:    fn operand_c4_rejects_a_binding_smaller_than_the_declared_bytes() {
b9a9a557:crates/contract/src/cuda_dispatch_checked_device_tests.rs:804:    fn operand_c8_rejects_a_declaration_one_byte_over_max_buffer_bytes() {
b9a9a557:crates/contract/src/cuda_dispatch_checked_device_tests.rs:845:    fn operand_c8_accepts_a_declaration_of_exactly_max_buffer_bytes_and_c4_stops_it() {
b9a9a557:crates/contract/src/cuda_dispatch_checked_device_tests.rs:940:    fn operand_c8_rejects_a_zero_row_declaration_bound_to_a_missing_buffer_handle() {
b9a9a557:crates/contract/src/cuda_dispatch_checked_device_tests.rs:971:    fn operand_c5_rejects_a_misaligned_offset_bound_to_a_missing_buffer_handle() {
b9a9a557:crates/contract/src/cuda_dispatch_checked_device_tests.rs:1003:    fn operand_c6_rejects_a_constant_length_mismatch_with_a_missing_buffer_handle() {
b9a9a557:crates/contract/src/cuda_dispatch_checked_device_tests.rs:1043:    fn operand_c7_rejects_undeclared_and_repeated_slots_with_a_missing_buffer_handle() {
b9a9a557:crates/contract/src/cuda_dispatch_checked_device_tests.rs:1112:    fn operand_c8_rejects_an_overflowing_size_bound_to_a_missing_buffer_handle() {
```

(2) の出力。

```text
b9a9a557:crates/contract/src/cuda_dispatch_checked_device_tests.rs:375:    #[ignore = "requires a CUDA device"]
b9a9a557:crates/contract/src/cuda_dispatch_checked_device_tests.rs:587:    #[ignore = "requires a CUDA device"]
b9a9a557:crates/contract/src/cuda_dispatch_checked_device_tests.rs:622:    #[ignore = "requires a CUDA device"]
b9a9a557:crates/contract/src/cuda_dispatch_checked_device_tests.rs:665:    #[ignore = "requires a CUDA device"]
b9a9a557:crates/contract/src/cuda_dispatch_checked_device_tests.rs:737:    #[ignore = "requires a CUDA device"]
b9a9a557:crates/contract/src/cuda_dispatch_checked_device_tests.rs:771:    #[ignore = "requires a CUDA device"]
b9a9a557:crates/contract/src/cuda_dispatch_checked_device_tests.rs:803:    #[ignore = "requires a CUDA device"]
b9a9a557:crates/contract/src/cuda_dispatch_checked_device_tests.rs:844:    #[ignore = "requires a CUDA device"]
b9a9a557:crates/contract/src/cuda_dispatch_checked_device_tests.rs:939:    #[ignore = "requires a CUDA device"]
b9a9a557:crates/contract/src/cuda_dispatch_checked_device_tests.rs:970:    #[ignore = "requires a CUDA device"]
b9a9a557:crates/contract/src/cuda_dispatch_checked_device_tests.rs:1002:    #[ignore = "requires a CUDA device"]
b9a9a557:crates/contract/src/cuda_dispatch_checked_device_tests.rs:1042:    #[ignore = "requires a CUDA device"]
b9a9a557:crates/contract/src/cuda_dispatch_checked_device_tests.rs:1111:    #[ignore = "requires a CUDA device"]
```

(3) の出力（CI のログの時刻とジョブ名の前置きは省き、`cuda_dispatch_checked_device_tests` の行だけを名前の順に並べた）。

```text
test cuda_dispatch_checked_device_tests::device::operand_c4_rejects_a_binding_smaller_than_the_declared_bytes ... ignored, requires a CUDA device
test cuda_dispatch_checked_device_tests::device::operand_c5_rejects_a_misaligned_offset_bound_to_a_missing_buffer_handle ... ignored, requires a CUDA device
test cuda_dispatch_checked_device_tests::device::operand_c6_rejects_a_constant_length_mismatch_with_a_missing_buffer_handle ... ignored, requires a CUDA device
test cuda_dispatch_checked_device_tests::device::operand_c7_rejects_undeclared_and_repeated_slots_with_a_missing_buffer_handle ... ignored, requires a CUDA device
test cuda_dispatch_checked_device_tests::device::operand_c8_accepts_a_declaration_of_exactly_max_buffer_bytes_and_c4_stops_it ... ignored, requires a CUDA device
test cuda_dispatch_checked_device_tests::device::operand_c8_rejects_a_declaration_one_byte_over_max_buffer_bytes ... ignored, requires a CUDA device
test cuda_dispatch_checked_device_tests::device::operand_c8_rejects_a_zero_row_declaration_bound_to_a_missing_buffer_handle ... ignored, requires a CUDA device
test cuda_dispatch_checked_device_tests::device::operand_c8_rejects_an_overflowing_size_bound_to_a_missing_buffer_handle ... ignored, requires a CUDA device
test cuda_dispatch_checked_device_tests::pure_tests::counting_queue_counts_dispatch_ex_reached_through_the_default_body ... ok
test cuda_dispatch_checked_device_tests::pure_tests::the_cuda_backend_does_not_override_dispatch_checked ... ok
```

(4)・(5) の出力はどちらも空。(6) の出力は 2 ファイルの行だけ。
