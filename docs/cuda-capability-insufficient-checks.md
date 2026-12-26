# CUDA の背後実装の能力不足の模擬（TASK-178）の完了の条件の確かめ（5/5）

[cuda-capability-insufficient](cuda-capability-insufficient.md) から、5/5 の確かめの記録を原文のまま移した。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 完了の条件の確かめ（5/5）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-178。ポインタのみ）。

時点のコミット: `ed14c497`。`docs/spec` の gitlink は `c5d9a205aa7efcae51f49c325a41a5dbe0c6d3de`。

対応づけ: TASK-178（ポインタのみ）。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | 3/5 の前の `afd723cc` と `ed14c497` の 2 つのファイルに `grep -c` を当てる | 出力 (1) |
| (2) | 試験の名前 | `git grep -n` で 8 つの関数名を 1 つずつ引く | 出力 (2) |
| (3) | 上書きと当て直しの所在 | `git grep -n -F` で `fn create_pipeline_with_requirements(` と `check_requirements(self, pipeline.__backend_requirements())` を引く | 出力 (3) |
| (4) | device に触らない試験 | `cargo test -p fandhe-silicon-contract` の 5 つの実行 | 出力 (4) |
| (5) | 依存と crates の差 | `e57d7950^ ed14c497` の差 | 出力 (5) |
| (6) | CI | 4/5 のマージの後の main の push の run | 出力 (6) |

`e57d7950^` は 3/5 の squash `e57d7950` の親で、`afd723cc` と同じ。(4) の `cargo test` は作業木で流した。

出力 (1):

```text
$ git show afd723cc:crates/contract/src/backend_cuda.rs | grep -c '^[[:space:]]*#\[test\]'
245
$ git show ed14c497:crates/contract/src/backend_cuda.rs | grep -c '^[[:space:]]*#\[test\]'
252
$ git show afd723cc:crates/contract/src/backend_cuda.rs | grep -c '^[[:space:]]*#\[ignore'
104
$ git show ed14c497:crates/contract/src/backend_cuda.rs | grep -c '^[[:space:]]*#\[ignore'
109
$ git show afd723cc:crates/contract/tests/backend_cuda_capability_insufficient.rs | grep -c '^#\[test\]'
2
$ git show ed14c497:crates/contract/tests/backend_cuda_capability_insufficient.rs | grep -c '^#\[test\]'
3
$ git show ed14c497:crates/contract/tests/backend_cuda_capability_insufficient.rs | grep -c '^#\[ignore = "requires a CUDA device"\]'
3
$ git diff -U0 afd723cc ed14c497 -- crates | grep '^+' | grep -v '^+++ ' | grep '#\[ignore' | sed 's/^+ *//' | sort -u
#[ignore = "requires a CUDA device"]
```

出力 (2):

```text
$ git grep -n 'fn pipeline_request_checks_declarations_input_slots_then_capability(' ed14c497 -- crates/contract/src/backend_cuda.rs
ed14c497:crates/contract/src/backend_cuda.rs:5803:    fn pipeline_request_checks_declarations_input_slots_then_capability() {
$ git grep -n 'fn pipeline_request_names_the_cuda_table_values(' ed14c497 -- crates/contract/src/backend_cuda.rs
ed14c497:crates/contract/src/backend_cuda.rs:5852:    fn pipeline_request_names_the_cuda_table_values() {
$ git grep -n 'fn create_pipeline_with_requirements_returns_a_shortage_without_compiling(' ed14c497 -- crates/contract/src/backend_cuda.rs
ed14c497:crates/contract/src/backend_cuda.rs:12128:    fn create_pipeline_with_requirements_returns_a_shortage_without_compiling() {
$ git grep -n 'fn create_pipeline_with_requirements_creates_a_pipeline_holding_the_merged_requirements(' ed14c497 -- crates/contract/src/backend_cuda.rs
ed14c497:crates/contract/src/backend_cuda.rs:12199:    fn create_pipeline_with_requirements_creates_a_pipeline_holding_the_merged_requirements() {
$ git grep -n 'fn create_pipeline_with_requirements_after_the_loss_returns_device_lost_first(' ed14c497 -- crates/contract/src/backend_cuda.rs
ed14c497:crates/contract/src/backend_cuda.rs:12231:    fn create_pipeline_with_requirements_after_the_loss_returns_device_lost_first() {
$ git grep -n 'fn dispatch_ex_rechecks_the_pipeline_requirements_before_recording(' ed14c497 -- crates/contract/src/backend_cuda.rs
ed14c497:crates/contract/src/backend_cuda.rs:12448:    fn dispatch_ex_rechecks_the_pipeline_requirements_before_recording() {
$ git grep -n 'fn dispatch_checks_the_record_operands_before_the_pipeline_requirements(' ed14c497 -- crates/contract/src/backend_cuda.rs
ed14c497:crates/contract/src/backend_cuda.rs:12490:    fn dispatch_checks_the_record_operands_before_the_pipeline_requirements() {
$ git grep -n 'fn a_real_shortage_names_the_feature_and_both_levels_through_the_compute_port(' ed14c497 -- crates/contract/tests/backend_cuda_capability_insufficient.rs
ed14c497:crates/contract/tests/backend_cuda_capability_insufficient.rs:276:fn a_real_shortage_names_the_feature_and_both_levels_through_the_compute_port() {
```

出力 (3):

```text
$ git grep -n -F 'fn create_pipeline_with_requirements(' ed14c497 -- crates/contract/src/backend_cuda.rs
ed14c497:crates/contract/src/backend_cuda.rs:3931:    fn create_pipeline_with_requirements(
$ git grep -n -F 'check_requirements(self, pipeline.__backend_requirements())' ed14c497 -- crates/contract/src/backend_cuda.rs
ed14c497:crates/contract/src/backend_cuda.rs:4269:        check_requirements(self, pipeline.__backend_requirements())?;
```

出力 (4):

```text
$ cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --lib backend_cuda::tests::pipeline_request 2>&1 | grep -E '^(running|test result:)|\.\.\. ignored, requires a CUDA device$'
running 2 tests
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 205 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --lib backend_cuda::requirement_pipeline_device_tests 2>&1 | grep -E '^(running|test result:)|\.\.\. ignored, requires a CUDA device$'
running 3 tests
test backend_cuda::requirement_pipeline_device_tests::create_pipeline_with_requirements_after_the_loss_returns_device_lost_first ... ignored, requires a CUDA device
test backend_cuda::requirement_pipeline_device_tests::create_pipeline_with_requirements_creates_a_pipeline_holding_the_merged_requirements ... ignored, requires a CUDA device
test backend_cuda::requirement_pipeline_device_tests::create_pipeline_with_requirements_returns_a_shortage_without_compiling ... ignored, requires a CUDA device
test result: ok. 0 passed; 0 failed; 3 ignored; 0 measured; 204 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --lib backend_cuda::requirement_dispatch_device_tests 2>&1 | grep -E '^(running|test result:)|\.\.\. ignored, requires a CUDA device$'
running 2 tests
test backend_cuda::requirement_dispatch_device_tests::dispatch_checks_the_record_operands_before_the_pipeline_requirements ... ignored, requires a CUDA device
test backend_cuda::requirement_dispatch_device_tests::dispatch_ex_rechecks_the_pipeline_requirements_before_recording ... ignored, requires a CUDA device
test result: ok. 0 passed; 0 failed; 2 ignored; 0 measured; 205 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --test backend_cuda_capability_insufficient 2>&1 | grep -E '^(running|test result:)|\.\.\. ignored, requires a CUDA device$'
running 3 tests
test a_real_shortage_names_the_feature_and_both_levels_through_the_compute_port ... ignored, requires a CUDA device
test a_simulated_shortage_names_the_feature_and_both_levels_over_the_cuda_device ... ignored, requires a CUDA device
test the_simulated_shortage_is_distinct_from_the_other_failures_over_the_cuda_device ... ignored, requires a CUDA device
test result: ok. 0 passed; 0 failed; 3 ignored; 0 measured; 0 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --test backend_cuda_unsafe_count 2>&1 | grep -E '^(running|test result:)'
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.04s
```

出力 (5):

```text
$ git diff --stat e57d7950^ ed14c497 -- Cargo.lock deps-approved.toml ':(glob)**/Cargo.toml' crates/core
$ git diff --name-only e57d7950^ ed14c497 -- crates
crates/contract/src/backend_cuda.rs
crates/contract/tests/backend_cuda_capability_insufficient.rs
$ git show ed14c497:crates/contract/src/backend_cuda.rs | grep -c unsafe
8
$ git diff -U0 e57d7950^ ed14c497 -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe
0
```

出力 (6):

```text
$ gh run list --branch main --event push --commit ed14c4976d427298a9a4a39740bc8830bb3047ca --workflow ci.yml --json databaseId --jq '.[].databaseId'
46095998890
$ gh run view 46095998890 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
ed14c4976d427298a9a4a39740bc8830bb3047ca
make verify + build-profiles (macos-latest): success
make verify (fmt + clippy + test): success
make deny (cargo-deny): success
$ gh run view 46095998890 --json jobs --jq '.jobs[]|select(.name=="make verify (fmt + clippy + test)")|.databaseId'
140827343034
$ gh run view 46095998890 --job 140827343034 --log | grep -oE 'test (backend_cuda::tests::pipeline_request_checks_declarations_input_slots_then_capability|backend_cuda::tests::pipeline_request_names_the_cuda_table_values|backend_cuda::requirement_pipeline_device_tests::[a-z_]+|backend_cuda::requirement_dispatch_device_tests::[a-z_]+|a_real_shortage_names_the_feature_and_both_levels_through_the_compute_port) \.\.\. (ok|ignored, requires a CUDA device)' | sort | uniq -c
      2 test a_real_shortage_names_the_feature_and_both_levels_through_the_compute_port ... ignored, requires a CUDA device
      2 test backend_cuda::requirement_dispatch_device_tests::dispatch_checks_the_record_operands_before_the_pipeline_requirements ... ignored, requires a CUDA device
      2 test backend_cuda::requirement_dispatch_device_tests::dispatch_ex_rechecks_the_pipeline_requirements_before_recording ... ignored, requires a CUDA device
      2 test backend_cuda::requirement_pipeline_device_tests::create_pipeline_with_requirements_after_the_loss_returns_device_lost_first ... ignored, requires a CUDA device
      2 test backend_cuda::requirement_pipeline_device_tests::create_pipeline_with_requirements_creates_a_pipeline_holding_the_merged_requirements ... ignored, requires a CUDA device
      2 test backend_cuda::requirement_pipeline_device_tests::create_pipeline_with_requirements_returns_a_shortage_without_compiling ... ignored, requires a CUDA device
      6 test backend_cuda::tests::pipeline_request_checks_declarations_input_slots_then_capability ... ok
      6 test backend_cuda::tests::pipeline_request_names_the_cuda_table_values ... ok
```
