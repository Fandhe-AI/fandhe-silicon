# CUDA の背後実装の宣言とカーネルの仮引数の照らし（TASK-458）の所在と本リポの現状

TASK-458 の作業のうち、CUDA の背後実装の `create_pipeline_checked`・`create_pipeline_checked_with_requirements` が、引数の宣言とカーネルの仮引数の数・大きさを照らす（C2）部分の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-458。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 口 | `crates/contract/src/backend_cuda.rs` の `CudaDevice` の `ComputeOps::create_pipeline_checked`・`create_pipeline_checked_with_requirements`（どちらも上書き） | `grep -n 'fn create_pipeline_checked' crates/contract/src/backend_cuda.rs` |
| 共通の本体 | `CudaDevice` の非公開のメソッド `create_pipeline_requiring`。C2 の入口の `op` と宣言を `Option` で受ける | 同左 |
| 版の照らし | 非公開の関数 `c2_gate`。`kernel_param_info_gate` と同じ下限で照らす | 同左 |
| 数と大きさの照らし | 非公開の関数 `check_declared_params`。device にも CUDA の API にも触らない | 同左 |
| 仮引数の並び | `CudaDevice` の非公開のメソッド `kernel_params`（[cuda-kernel-params](cuda-kernel-params.md)） | 同左 |
| device に触らない試験 | `backend_cuda.rs` の `declared_param_tests` module の 11 本 | 下の「確かめ方」 |
| device の要る試験 | `backend_cuda.rs` の `declared_param_device_tests` module の 5 本 | 下の「device の要る試験（2/3）」 |
| `Ptx` の入力の device の要る試験 | `backend_cuda.rs` の `declared_param_device_tests` module の 2 本 | 下の「`Ptx` の入力の C1・C3 の拒否の device の要る試験（4/4）」 |

## 宣言と仮引数の数・大きさの照らし（1/3）

### 照らす順

`create_pipeline_checked` と `create_pipeline_checked_with_requirements` は、まず `validate_declared_operands(declared, layout)`（先頭が `C1:`・`C3:` の `InvalidArgument`）で宣言を照らす。通れば、`create_pipeline`（`create_pipeline_checked_with_requirements` は `create_pipeline_with_requirements`）と同じ照らしに、次の 2 つを足す。

- 保持した driver の版（`c2_gate`）。NVRTC を呼ぶ前に照らす。
- 仮引数の数と大きさ（`kernel_params` の並びを `check_declared_params` に渡す）。関数を取得した後、パイプラインの表に登録する前に照らす。

通れば、パイプラインの表に登録してハンドルを返す。

### 版の照らし

| 保持した driver の版 | 返す値 |
| -------------------- | ------ |
| 12040 より小さい（0 と負の値を含む） | `Unsupported`。`op` は、`create_pipeline_checked` からは `create_pipeline_checked(C2)`、`create_pipeline_checked_with_requirements` からは `create_pipeline_checked_with_requirements(C2)` |
| 12040 以上 | 次の照らしへ進む |

### 仮引数の数と大きさ

- `check_declared_params` は、宣言を `slot` の昇順に並べ（同じ `slot` の宣言は渡された順を保つ）、その位置を仮引数の番号とする。
- 宣言の件数と仮引数の数が違えば `InvalidArgument`（`C2: the kernel takes <仮引数の数> parameters but the declaration has <宣言の件数>`）。
- 各仮引数の大きさが 8（`BUFFER_PARAM_BYTES`。`CUdeviceptr` のバイト数）か、宣言から求めたバイト数（`required_bytes`）と等しければ通す。
- どちらとも違えば `InvalidArgument`（`C2: slot <slot>: kernel parameter <番号> takes <大きさ> bytes, which is neither the declared <n> bytes nor the 8 bytes of a buffer`）。バイト数が `u64` をあふれる宣言では、`declared <n> bytes` の代わりに `declared size (overflows u64)`。
- 仮引数の位置（`offset`）と型は照らさない。宣言の種類（バッファか定数か）も照らさず、どの宣言にも 8 と宣言から求めたバイト数の 2 つを当てる。

### device に触らない試験

| 試験 | 照らす値 |
| ---- | -------- |
| `declared_param_tests::a_buffer_param_is_eight_bytes` | `BUFFER_PARAM_BYTES` が 8 |
| `declared_param_tests::the_three_kernels_match_their_declarations` | `gemm_main`（(0, 8)・(8, 8)・(16, 8)・(24, 4)・(28, 4)・(32, 4)）・`elementwise_relu_main`（(0, 8)・(8, 8)・(16, 4)）・`topk_partial_main`（(0, 8)・(8, 8)・(16, 8)・(24, 4)・(28, 4)）の並びが、バッファを `F32`・`U32` の配列、定数を `U32` の 1 要素とした宣言で `Ok(())` |
| `declared_param_tests::the_entry_test_declarations_pass_c1_and_c3` | 3 つのカーネルに合う宣言・`m` を 8 バイトにした宣言・`elementwise_relu_main` より 1 件少ない宣言が、slot を 0 から件数だけ並べた配置で `validate_declared_operands` に `Ok(())`（宣言の stride は `shape` と同じ次元数） |
| `declared_param_tests::param_offsets_are_not_compared` | 位置だけが違う並び（(0, 8)・(0, 8)・(64, 4)）で `Ok(())` |
| `declared_param_tests::an_eight_byte_m_is_rejected` | `gemm_main` の slot 3 を `U32` の 2 要素で宣言すると `C2: slot 3: kernel parameter 3 takes 4 bytes, which is neither the declared 8 bytes nor the 8 bytes of a buffer` |
| `declared_param_tests::a_count_mismatch_is_rejected` | 3 つの仮引数に宣言 2 件・4 件、0 の仮引数に宣言 1 件で、件数の `C2:` の文言。0 の仮引数に宣言 0 件で `Ok(())` |
| `declared_param_tests::declarations_are_ordered_by_slot` | slot 7・3・5 の順に渡した宣言が `Ok(())`。slot 0 を定数にした宣言は slot 2 で `declared 64 bytes` の `C2:` の文言 |
| `declared_param_tests::duplicate_slots_keep_the_given_order` | 同じ slot 1 の 2 件を、`U32` の 1 要素を先に渡すと番号 1 で `declared 16 bytes` の `C2:` の文言、`F32` の 4 要素を先に渡すと `Ok(())` |
| `declared_param_tests::a_constant_matches_its_declared_bytes` | 大きさ 2・1・12 の仮引数が `F16` の 1 要素・`Bool` の 0 次元・`U32` の 3 要素で `Ok(())`。大きさ 16 の仮引数が `F32` の 2 要素で `declared 8 bytes` の `C2:` の文言 |
| `declared_param_tests::an_overflowing_declaration_matches_only_a_buffer` | `F32` の `[u64::MAX, 2]` の宣言が、大きさ 8 で `Ok(())`、大きさ 4 で `declared size (overflows u64)` の `C2:` の文言 |
| `declared_param_tests::the_c2_gate_names_the_entry` | 2 つの `op` で、12039・0・-1 が `Unsupported`（その `op`）、12040・13000 が `Ok(())`。2 つの `op` の字句 |

### 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::declared_param_tests
cargo test -p fandhe-silicon-contract --features backend-cuda --test backend_cuda_unsafe_count
```

1 本目は `11 passed; 0 failed; 0 ignored` になる。

## device の要る試験（2/3）

どれも `#[ignore = "requires a CUDA device"]` が付き、本体を別のスレッドで流して 30 秒で打ち切る。`CudaC` の入力で、slot を 0 から宣言の件数だけ並べた配置を渡す。宣言は「device に触らない試験」と同じ組み立ての関数で作り、その宣言が `validate_declared_operands` を通ることは `the_entry_test_declarations_pass_c1_and_c3` が確かめる。

「照らす順」の 2 つの位置のうち、driver の版を NVRTC を呼ぶ前に照らすことは `an_old_driver_is_unsupported_before_compiling`（NVRTC の呼び出し口に入った回数が変わらない）が、仮引数の数と大きさを表に登録する前に照らすことは C2 で拒む 3 本（表の数が変わらない）が確かめる。

| 試験 | 照らす値 |
| ---- | -------- |
| `declared_param_device_tests::the_three_kernels_pass_the_checked_entry` | `gemm_main`・`elementwise_relu_main`・`topk_partial_main` を、「device に触らない試験」の `the_three_kernels_match_their_declarations` と同じ宣言で `create_pipeline_checked` に渡すと、ハンドルの device の識別子がその device で、パイプラインの表が 1 つずつ増える |
| `declared_param_device_tests::an_eight_byte_m_is_rejected_and_adds_no_pipeline` | `gemm_main` の slot 3 を `U32` の 2 要素で宣言すると、`create_pipeline_checked` が `C2: slot 3: kernel parameter 3 takes 4 bytes, which is neither the declared 8 bytes nor the 8 bytes of a buffer` の `InvalidArgument` を返し、表の数が変わらない |
| `declared_param_device_tests::the_entry_with_requirements_also_rejects_an_eight_byte_m` | 同じ宣言と空の要求で、`create_pipeline_checked_with_requirements` が同じ `InvalidArgument` を返し、表の数が変わらない |
| `declared_param_device_tests::a_declaration_shorter_than_the_kernel_is_rejected` | `elementwise_relu_main` に slot 2 つの配置と宣言 2 件を渡すと、`C2: the kernel takes 3 parameters but the declaration has 2` の `InvalidArgument` を返し、表の数が変わらない |
| `declared_param_device_tests::an_old_driver_is_unsupported_before_compiling` | 開いた device の保持した driver の版を 12039 にすると、2 つの入口が `Unsupported`（`op` は `create_pipeline_checked(C2)`・`create_pipeline_checked_with_requirements(C2)`）を返し、表の数と、NVRTC の呼び出し口に入った回数・下位の呼び出しの前に数えた回数が変わらない |

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::declared_param_device_tests
```

`0 passed; 0 failed; 5 ignored` になる。

## 完了の条件の確かめ（3/3）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-458。ポインタのみ）。

時点のコミット: `136b8354`。`docs/spec` の gitlink は `ef7ea9443e48c08d5aa63cd8ea72496d9ecee902`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | `136b8354` の `backend_cuda.rs` の `declared_param_tests` と `declared_param_device_tests` に `grep -c` を当てる | 出力 (1) |
| (2) | 受け手の試験の名前 | `git grep -n` で 16 個の関数名を 1 つずつ引く | 出力 (2) |
| (3) | 口と照らしの所在 | `git grep -n` で `backend_cuda.rs` の関数と定数の名前を引く | 出力 (3) |
| (4) | device に触らない試験 | `cargo test -p fandhe-silicon-contract` の 3 つの実行 | 出力 (4) |
| (5) | 依存 | 1/3 と 2/3 の squash の、それぞれの親との差と `make deps-check` の終了コード | 出力 (5) |
| (6) | unsafe | `dafbaa32^`・`dafbaa32`・`64845a45^`・`64845a45` の差と、`backend_cuda.rs` の `grep -c unsafe` と個数の試験 | 出力 (6) |
| (7) | CI | 2/3 の squash を祖先に持つ main の push の run | 出力 (7) |

`dafbaa32` は 1/3 の squash、`64845a45` は 2/3 の squash。(4) の 3 つの `cargo test` と (5) の `make deps-check` と (6) の個数の試験の `cargo test` は作業木で流した。(4) は出力の行を `sort` で並べる。

出力 (1):

```text
$ git show 136b8354:crates/contract/src/backend_cuda.rs | awk '/^mod declared_param_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[test\]'
11
$ git show 136b8354:crates/contract/src/backend_cuda.rs | awk '/^mod declared_param_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[ignore'
0
$ git show 136b8354:crates/contract/src/backend_cuda.rs | awk '/^mod declared_param_device_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[test\]'
5
$ git show 136b8354:crates/contract/src/backend_cuda.rs | awk '/^mod declared_param_device_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[ignore'
5
```

出力 (2):

```text
$ git grep -n "fn a_buffer_param_is_eight_bytes(" 136b8354 -- crates
136b8354:crates/contract/src/backend_cuda.rs:15108:    fn a_buffer_param_is_eight_bytes() {
$ git grep -n "fn the_three_kernels_match_their_declarations(" 136b8354 -- crates
136b8354:crates/contract/src/backend_cuda.rs:15114:    fn the_three_kernels_match_their_declarations() {
$ git grep -n "fn the_entry_test_declarations_pass_c1_and_c3(" 136b8354 -- crates
136b8354:crates/contract/src/backend_cuda.rs:15132:    fn the_entry_test_declarations_pass_c1_and_c3() {
$ git grep -n "fn param_offsets_are_not_compared(" 136b8354 -- crates
136b8354:crates/contract/src/backend_cuda.rs:15150:    fn param_offsets_are_not_compared() {
$ git grep -n "fn an_eight_byte_m_is_rejected(" 136b8354 -- crates
136b8354:crates/contract/src/backend_cuda.rs:15157:    fn an_eight_byte_m_is_rejected() {
$ git grep -n "fn a_count_mismatch_is_rejected(" 136b8354 -- crates
136b8354:crates/contract/src/backend_cuda.rs:15168:    fn a_count_mismatch_is_rejected() {
$ git grep -n "fn declarations_are_ordered_by_slot(" 136b8354 -- crates
136b8354:crates/contract/src/backend_cuda.rs:15193:    fn declarations_are_ordered_by_slot() {
$ git grep -n "fn duplicate_slots_keep_the_given_order(" 136b8354 -- crates
136b8354:crates/contract/src/backend_cuda.rs:15215:    fn duplicate_slots_keep_the_given_order() {
$ git grep -n "fn a_constant_matches_its_declared_bytes(" 136b8354 -- crates
136b8354:crates/contract/src/backend_cuda.rs:15230:    fn a_constant_matches_its_declared_bytes() {
$ git grep -n "fn an_overflowing_declaration_matches_only_a_buffer(" 136b8354 -- crates
136b8354:crates/contract/src/backend_cuda.rs:15253:    fn an_overflowing_declaration_matches_only_a_buffer() {
$ git grep -n "fn the_c2_gate_names_the_entry(" 136b8354 -- crates
136b8354:crates/contract/src/backend_cuda.rs:15266:    fn the_c2_gate_names_the_entry() {
$ git grep -n "fn the_three_kernels_pass_the_checked_entry(" 136b8354 -- crates
136b8354:crates/contract/src/backend_cuda.rs:15374:    fn the_three_kernels_pass_the_checked_entry() {
$ git grep -n "fn an_eight_byte_m_is_rejected_and_adds_no_pipeline(" 136b8354 -- crates
136b8354:crates/contract/src/backend_cuda.rs:15402:    fn an_eight_byte_m_is_rejected_and_adds_no_pipeline() {
$ git grep -n "fn the_entry_with_requirements_also_rejects_an_eight_byte_m(" 136b8354 -- crates
136b8354:crates/contract/src/backend_cuda.rs:15419:    fn the_entry_with_requirements_also_rejects_an_eight_byte_m() {
$ git grep -n "fn a_declaration_shorter_than_the_kernel_is_rejected(" 136b8354 -- crates
136b8354:crates/contract/src/backend_cuda.rs:15441:    fn a_declaration_shorter_than_the_kernel_is_rejected() {
$ git grep -n "fn an_old_driver_is_unsupported_before_compiling(" 136b8354 -- crates
136b8354:crates/contract/src/backend_cuda.rs:15465:    fn an_old_driver_is_unsupported_before_compiling() {
```

出力 (3):

```text
$ git grep -n "fn create_pipeline_checked\|fn check_declared_params\|fn c2_gate\|const C2_OP_CHECKED\|const BUFFER_PARAM_BYTES\|check_declared_params(declared" 136b8354 -- crates/contract/src/backend_cuda.rs
136b8354:crates/contract/src/backend_cuda.rs:2286:const BUFFER_PARAM_BYTES: usize = std::mem::size_of::<cudarc::driver::sys::CUdeviceptr>();
136b8354:crates/contract/src/backend_cuda.rs:2289:const C2_OP_CHECKED: &str = "create_pipeline_checked(C2)";
136b8354:crates/contract/src/backend_cuda.rs:2292:const C2_OP_CHECKED_WITH_REQUIREMENTS: &str = "create_pipeline_checked_with_requirements(C2)";
136b8354:crates/contract/src/backend_cuda.rs:2296:fn c2_gate(op: &'static str, driver_version: i32) -> Result<(), ContractError> {
136b8354:crates/contract/src/backend_cuda.rs:2308:fn check_declared_params(
136b8354:crates/contract/src/backend_cuda.rs:4313:    fn create_pipeline_checked(
136b8354:crates/contract/src/backend_cuda.rs:4326:    fn create_pipeline_checked_with_requirements(
136b8354:crates/contract/src/backend_cuda.rs:4410:            check_declared_params(declared, &self.kernel_params(&function)?)?;
```

出力 (4):

```text
$ cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::declared_param_tests 2>&1 | grep -E '^(running|test result:)|(a_buffer_param_is_eight_bytes|the_three_kernels_match_their_declarations|the_entry_test_declarations_pass_c1_and_c3|param_offsets_are_not_compared|an_eight_byte_m_is_rejected|a_count_mismatch_is_rejected|declarations_are_ordered_by_slot|duplicate_slots_keep_the_given_order|a_constant_matches_its_declared_bytes|an_overflowing_declaration_matches_only_a_buffer|the_c2_gate_names_the_entry) \.\.\. ok$' | sort
running 11 tests
test backend_cuda::declared_param_tests::a_buffer_param_is_eight_bytes ... ok
test backend_cuda::declared_param_tests::a_constant_matches_its_declared_bytes ... ok
test backend_cuda::declared_param_tests::a_count_mismatch_is_rejected ... ok
test backend_cuda::declared_param_tests::an_eight_byte_m_is_rejected ... ok
test backend_cuda::declared_param_tests::an_overflowing_declaration_matches_only_a_buffer ... ok
test backend_cuda::declared_param_tests::declarations_are_ordered_by_slot ... ok
test backend_cuda::declared_param_tests::duplicate_slots_keep_the_given_order ... ok
test backend_cuda::declared_param_tests::param_offsets_are_not_compared ... ok
test backend_cuda::declared_param_tests::the_c2_gate_names_the_entry ... ok
test backend_cuda::declared_param_tests::the_entry_test_declarations_pass_c1_and_c3 ... ok
test backend_cuda::declared_param_tests::the_three_kernels_match_their_declarations ... ok
test result: ok. 11 passed; 0 failed; 0 ignored; 0 measured; 189 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::declared_param_device_tests 2>&1 | grep -E '^(running|test result:)|\.\.\. ignored, requires a CUDA device$' | sort
running 5 tests
test backend_cuda::declared_param_device_tests::a_declaration_shorter_than_the_kernel_is_rejected ... ignored, requires a CUDA device
test backend_cuda::declared_param_device_tests::an_eight_byte_m_is_rejected_and_adds_no_pipeline ... ignored, requires a CUDA device
test backend_cuda::declared_param_device_tests::an_old_driver_is_unsupported_before_compiling ... ignored, requires a CUDA device
test backend_cuda::declared_param_device_tests::the_entry_with_requirements_also_rejects_an_eight_byte_m ... ignored, requires a CUDA device
test backend_cuda::declared_param_device_tests::the_three_kernels_pass_the_checked_entry ... ignored, requires a CUDA device
test result: ok. 0 passed; 0 failed; 5 ignored; 0 measured; 195 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::kernel_param_tests 2>&1 | grep -E '^(running|test result:)|(the_device_entry_takes_a_function_and_returns_the_params|the_gate_passes_from_driver_12040|params_are_collected_up_to_the_first_missing_index|a_query_failure_stops_and_is_returned_as_is|a_kernel_past_the_query_limit_is_a_backend_failure) \.\.\. ok$' | sort
running 5 tests
test backend_cuda::kernel_param_tests::a_kernel_past_the_query_limit_is_a_backend_failure ... ok
test backend_cuda::kernel_param_tests::a_query_failure_stops_and_is_returned_as_is ... ok
test backend_cuda::kernel_param_tests::params_are_collected_up_to_the_first_missing_index ... ok
test backend_cuda::kernel_param_tests::the_device_entry_takes_a_function_and_returns_the_params ... ok
test backend_cuda::kernel_param_tests::the_gate_passes_from_driver_12040 ... ok
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 195 filtered out; finished in 0.00s
```

出力 (5):

```text
$ git diff --stat dafbaa32^ dafbaa32 -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml
$ git diff --stat 64845a45^ 64845a45 -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml
$ make deps-check > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (6):

```text
$ git diff -U0 dafbaa32^ dafbaa32 -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe
0
$ git diff -U0 64845a45^ 64845a45 -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe
0
$ git show HEAD:crates/contract/src/backend_cuda.rs | grep -c unsafe
10
$ cargo test -p fandhe-silicon-contract --features backend-cuda --test backend_cuda_unsafe_count 2>&1 | grep -E '^(running|test result:)'
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.04s
```

出力 (7):

```text
$ gh run view 46776892937 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
136b8354eb65a2a1f7a247ce2988f9ee6b92fff8
make verify (fmt + clippy + test): success
make deny (cargo-deny): success
make verify + build-profiles (macos-latest): success
$ git merge-base --is-ancestor 64845a45782ca1fc9fd32640f8e32f31815936a8 136b8354eb65a2a1f7a247ce2988f9ee6b92fff8 && echo ancestor
ancestor
$ gh run view 46776892937 --json jobs --jq '.jobs[]|select(.name=="make verify (fmt + clippy + test)")|.databaseId'
143104805151
$ gh run view 46776892937 --job 143104805151 --log | grep -oE 'test [a-z_:]*(the_three_kernels_pass_the_checked_entry|an_eight_byte_m_is_rejected_and_adds_no_pipeline|the_entry_with_requirements_also_rejects_an_eight_byte_m|a_declaration_shorter_than_the_kernel_is_rejected|an_old_driver_is_unsupported_before_compiling) \.\.\. (ok|ignored, requires a CUDA device)' | sort | uniq -c
      6 test backend_cuda::declared_param_device_tests::a_declaration_shorter_than_the_kernel_is_rejected ... ignored, requires a CUDA device
      6 test backend_cuda::declared_param_device_tests::an_eight_byte_m_is_rejected_and_adds_no_pipeline ... ignored, requires a CUDA device
      6 test backend_cuda::declared_param_device_tests::an_old_driver_is_unsupported_before_compiling ... ignored, requires a CUDA device
      6 test backend_cuda::declared_param_device_tests::the_entry_with_requirements_also_rejects_an_eight_byte_m ... ignored, requires a CUDA device
      6 test backend_cuda::declared_param_device_tests::the_three_kernels_pass_the_checked_entry ... ignored, requires a CUDA device
```

## `Ptx` の入力の C1・C3 の拒否の device の要る試験（4/4）

どちらも `declared_param_device_tests` module にあり、`#[ignore = "requires a CUDA device"]` が付き、本体を別のスレッドで流して 30 秒で打ち切る。`elementwise_relu_main` の CUDA C を `compile_cuda_c` で PTX のテキストにし（device の NVRTC の呼び出し口を通らない）、`Ptx` の入力で `create_pipeline_checked` に渡す。宣言は「device に触らない試験」の `elementwise_relu_main` に合う宣言の組み立ての関数で作る。

| 試験 | 照らす値 |
| ---- | -------- |
| `declared_param_device_tests::a_ptx_input_with_a_count_mismatch_is_rejected_before_loading` | slot 2 つの配置と宣言 3 件を渡すと、`C1: declared count (3) differs from BindingLayout.slots count (2)` の `InvalidArgument` を返し、表の数と、NVRTC の呼び出し口に入った回数・下位の呼び出しの前に数えた回数が変わらない |
| `declared_param_device_tests::a_ptx_input_with_a_dimension_mismatch_is_rejected_before_loading` | slot 3 つの配置と、宣言 3 件のうち slot 0 の stride だけを 2 次元にした宣言を渡すと、`C3: slot 0: shape has 1 dimensions but stride has 2` の `InvalidArgument` を返し、表の数と 2 つの回数が変わらない |

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::declared_param_device_tests
```

`0 passed; 0 failed; 7 ignored` になる（「device の要る試験（2/3）」の 5 本と、この 2 本）。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | 宣言と仮引数の数・大きさを照らす C2 を create_pipeline_checked に足す | #15332 |
| 2/3 | C2 の device の要る試験を足す | #15333 |
| 3/3 | 完了の条件の確かめ | #15334 |
| 4/4 | `Ptx` の入力の C1・C3 の拒否の device の要る試験を足す | #18834 |
