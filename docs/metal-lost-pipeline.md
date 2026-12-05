# Metal の背後実装のロストの後のパイプラインの生成とロストの理由（TASK-557）の所在と本リポの現状

TASK-557 の作業のうち、Metal の背後実装のロストの後のパイプラインの生成と、ロストの理由の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-557。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装のファイル | `crates/contract/src/backend_metal.rs` | 同左 |
| `create_pipeline` | `imp` の `impl ComputeOps for MetalDevice`。最初に `check_not_lost` を呼ぶ | `git grep -n -F "fn create_pipeline(" -- crates/contract/src/backend_metal.rs` |
| `compile_and_write_binary_archive`・`create_pipeline_from_archive_path`・`create_pipeline_checked_from_metallib`・`create_pipeline_checked_from_archive_path` | `imp` の `impl ArtifactHooks for MetalDevice`（feature `artifact-inspection`）。どれも最初に `check_not_lost` を呼ぶ | `git grep -n -e "fn compile_and_write_binary_archive(" -e "fn create_pipeline_from_archive_path(" -e "fn create_pipeline_checked_from_metallib(" -e "fn create_pipeline_checked_from_archive_path(" -- crates/contract/src/backend_metal.rs` |
| ロストの後の操作の拒否の部品 | [metal-device-lost](metal-device-lost.md)・[metal-device-loss-detection](metal-device-loss-detection.md) | 同左 |
| 検証の報告の受け口の登録 | [metal-on-complete](metal-on-complete.md) | 同左 |

## ロストの後のパイプラインの生成と device の要る試験（1/2）

どの試験も Metal の device に触るので `#[ignore]` を付け、通常の確認では走らず `ignored` と数えられる。

| 試験 | 呼ぶ口 | 試験が照らす値 |
| ---- | ------ | -------------- |
| `create_pipeline_after_a_simulated_loss_returns_device_lost_before_the_input_checks` | 具体型の device の `create_pipeline`・`create_pipeline_checked`・`create_pipeline_with_requirements` と、`Device::compute` から得た `create_pipeline` | ロストの前は、`CudaC` の入力が `ArtifactRejected { kind: "unsupported-input", .. }`、重複した slot が `InvalidArgument("duplicate slot in binding layout: 0")`。理由 `Unknown` の模擬のロストの後は、`Msl`・MSL でないソースの `Msl`・`MslSpecialized`・`MslWithOptions`・`CudaC`・`Wgsl`・重複した slot と、引数の宣言が合う `create_pipeline_checked`、要求の宣言が空の `create_pipeline_with_requirements` が `Err(DeviceLost { generation: generation() })`。2 回繰り返しても同じで、世代とパイプラインの表の件数・次の識別子は変わらない |
| `only_a_simulated_loss_given_the_reason_notifies_validation_error` | 具体型の device の `set_lost_callback`・`set_validation_callback`・`fault_hooks`・`submit`・`poll`・`create_pipeline` | 検証の報告を模す差し込みは `Err(UnsupportedExtensionDefault { op: "simulate_validation_report" })` で、世代は変わらず、通知は 0 件で、その後の `create_pipeline` は通る。理由に `Unknown`・`ValidationError("injected")` を指定した模擬のロストは、通知の列がその理由の 1 件で、世代が進む。試験のビルドだけの差し込みで投入に `DEVICE_LOSS_CODES` の値を持たせた検出のロストは、`poll` が `Lost`、通知の列が `Unknown` の 1 件で、世代が進む。どのロストでも、検証の報告の受け口に登録した関数は呼ばれず、届けた数と届けなかった数は 0 で、その後の `create_pipeline` は、重複した slot にも `Err(DeviceLost { generation: generation() })`。その呼び出しの後も、受け口に登録した関数は呼ばれず、2 つの数は 0 |
| `artifact_entries_after_a_simulated_loss_return_device_lost` | `Device::artifact_hooks` から得た `compile_and_write_binary_archive`・`create_pipeline_from_archive_path`・`create_pipeline_checked_from_metallib` | ロストの前は、相対パスの `compile_and_write_binary_archive`・`create_pipeline_from_archive_path` が `InvalidArgument("artifact path must be absolute")`、重複した slot の宣言の `create_pipeline_checked_from_metallib` が `InvalidArgument("duplicate slot in binding layout: 0")`。理由 `Unknown` の模擬のロストの後は、同じ入力が 3 つとも `Err(DeviceLost { generation: generation() })`。2 回繰り返しても同じで、世代とパイプラインの表の件数・次の識別子は変わらない。宣言つきの 4 つ目の口は `declared_archive_entry_after_a_simulated_loss_returns_device_lost` の行が見る |
| `declared_archive_entry_after_a_simulated_loss_returns_device_lost` | `Device::artifact_hooks` から得た `create_pipeline_checked_from_archive_path` | ロストの前は、相対パスの入力が `InvalidArgument("artifact path must be absolute")`、重複した slot の宣言の入力が `InvalidArgument("duplicate slot in binding layout: 0")`。理由 `Unknown` の模擬のロストの後は、同じ入力が 2 つとも `Err(DeviceLost { generation: generation() })`。2 回繰り返しても同じで、世代とパイプラインの表の件数・次の識別子は変わらない |

| 置き場 | cfg・feature |
| ------ | ------------ |
| `crates/contract/src/backend_metal.rs` の `imp::lost_pipeline_device_tests`（macOS だけ） | `test`・`fault-injection`。`artifact_entries_after_a_simulated_loss_return_device_lost`・`declared_archive_entry_after_a_simulated_loss_returns_device_lost` は `artifact-inspection` も |

## 確かめ方

macOS では次の 1 行で 3 本が `ignored` と数えられる（`imp` は macOS だけにあるので、ほかの OS では 0 本）。

```sh
cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection,artifact-inspection --lib backend_metal::imp::lost_pipeline_device_tests
```

macOS 以外では、型検査だけを次の 1 行で流す（`aarch64-apple-darwin` の target を入れてから流す。`rust-toolchain.toml` の `targets` には無い）。

```sh
cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --features backend-metal,fault-injection,artifact-inspection -- -D warnings
```

## 完了の条件の確かめ（2/2）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-557。ポインタのみ）。

時点のコミット: `8c2c05dd`。`docs/spec` の gitlink は `ef7ea9443e48c08d5aa63cd8ea72496d9ecee902`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | `8c2c05dd` の `backend_metal.rs` の `lost_pipeline_device_tests` に `grep -c` を当てる | 出力 (1) |
| (2) | 受け手の試験の名前 | `git grep -n` で 8 個の関数名を 1 つずつ引く | 出力 (2) |
| (3) | 照らしの所在 | `create_pipeline` の頭の行と、`git grep -n -F` で 5 つの字句を引く | 出力 (3) |
| (4) | device に触らない試験 | `cargo test -p fandhe-silicon-contract` の 3 つの実行 | 出力 (4) |
| (5) | macOS の型検査 | `--target aarch64-apple-darwin` の clippy の 6 組の終了コード | 出力 (5) |
| (6) | 依存 | 1/2 の squash の、親との依存のファイルの差と `make deps-check` の終了コード | 出力 (6) |
| (7) | unsafe | `136b8354^` と `8c2c05dd` の `backend_metal.rs` の `grep -c unsafe` と個数の試験 | 出力 (7) |
| (8) | CI | 1/2 のマージの後の main の push の run の `verify`・`verify-macos`・`deny` の conclusion と、`verify-macos` のログの `lost_pipeline_device_tests` の `ignored` の行 | 出力 (8) |

`136b8354^` は 1/2 の squash `136b8354` の親。(4) の 3 つの `cargo test` と (5) の `cargo clippy` と (6) の `make deps-check` と (7) の個数の試験の `cargo test` は作業木で流した。

出力 (1):

```text
$ git show 8c2c05dd:crates/contract/src/backend_metal.rs | awk '/^    mod lost_pipeline_device_tests \{$/{f=1} f{print} f&&/^    }$/{exit}' | grep -c '^[[:space:]]*#\[test\]'
3
$ git show 8c2c05dd:crates/contract/src/backend_metal.rs | awk '/^    mod lost_pipeline_device_tests \{$/{f=1} f{print} f&&/^    }$/{exit}' | grep -c '^[[:space:]]*#\[ignore'
3
```

出力 (2):

```text
$ git grep -n "fn create_pipeline_after_a_simulated_loss_returns_device_lost_before_the_input_checks(" 8c2c05dd -- crates
8c2c05dd:crates/contract/src/backend_metal.rs:13688:        fn create_pipeline_after_a_simulated_loss_returns_device_lost_before_the_input_checks() {
$ git grep -n "fn only_a_simulated_loss_given_the_reason_notifies_validation_error(" 8c2c05dd -- crates
8c2c05dd:crates/contract/src/backend_metal.rs:13786:        fn only_a_simulated_loss_given_the_reason_notifies_validation_error() {
$ git grep -n "fn artifact_entries_after_a_simulated_loss_return_device_lost(" 8c2c05dd -- crates
8c2c05dd:crates/contract/src/backend_metal.rs:13855:        fn artifact_entries_after_a_simulated_loss_return_device_lost() {
$ git grep -n "fn a_pending_completion_callback_gets_lost_once_after_the_loss(" 8c2c05dd -- crates
8c2c05dd:crates/contract/src/backend_metal.rs:10728:            fn a_pending_completion_callback_gets_lost_once_after_the_loss() {
$ git grep -n "fn the_notice_comes_before_the_pending_completion_callback(" 8c2c05dd -- crates
8c2c05dd:crates/contract/src/backend_metal.rs:13216:        fn the_notice_comes_before_the_pending_completion_callback() {
$ git grep -n "fn on_complete_after_the_loss_calls_lost_once_at_once(" 8c2c05dd -- crates
8c2c05dd:crates/contract/tests/backend_metal_device_lost.rs:245:fn on_complete_after_the_loss_calls_lost_once_at_once() {
$ git grep -n "fn a_callback_that_got_complete_before_the_loss_is_not_called_again(" 8c2c05dd -- crates
8c2c05dd:crates/contract/tests/backend_metal_device_lost.rs:275:fn a_callback_that_got_complete_before_the_loss_is_not_called_again() {
$ git grep -n "fn a_gated_pending_callback_gets_lost_once_through_the_public_device(" 8c2c05dd -- crates
8c2c05dd:crates/contract/tests/backend_metal_device_lost.rs:301:fn a_gated_pending_callback_gets_lost_once_through_the_public_device() {
```

出力 (3):

```text
$ git show 8c2c05dd:crates/contract/src/backend_metal.rs | awk '/^        fn create_pipeline\($/{f=1} f{print; n++} n==7{exit}'
        fn create_pipeline(
            &self,
            input: PipelineInput<'_>,
            layout: &BindingLayout,
        ) -> Result<PipelineHandle, ContractError> {
            self.check_not_lost()?;
            let function = self.compile_function(&input, layout)?;
$ git grep -n -F -e "fn create_pipeline_from_archive_path(" -e "fn create_pipeline_checked_from_metallib(" -e "fn compile_and_write_binary_archive(" -e "fn create_pipeline_checked(" -e "fn simulate_validation_report(" 8c2c05dd -- crates/contract/src/backend_metal.rs crates/core/src/execution/compute.rs crates/core/src/fault.rs
8c2c05dd:crates/contract/src/backend_metal.rs:6413:        fn compile_and_write_binary_archive(
8c2c05dd:crates/contract/src/backend_metal.rs:6455:        fn create_pipeline_from_archive_path(
8c2c05dd:crates/contract/src/backend_metal.rs:6508:        fn create_pipeline_checked_from_metallib(
8c2c05dd:crates/core/src/execution/compute.rs:298:    fn create_pipeline_checked(
8c2c05dd:crates/core/src/fault.rs:46:    fn simulate_validation_report(&self, detail: String) -> Result<(), ContractError> {
```

出力 (4):

```text
$ cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::lost_check_tests 2>&1 | grep -E '^(running|test result:)'
running 2 tests
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 214 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection --lib backend_metal::lost_state_tests 2>&1 | grep -E '^(running|test result:)'
running 11 tests
test result: ok. 11 passed; 0 failed; 0 ignored; 0 measured; 226 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-metal --test backend_metal_unsafe_count 2>&1 | grep -E '^(running|test result:)'
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
```

出力 (5):

```text
$ cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --features backend-metal -- -D warnings; echo "exit=$?"
exit=0
$ cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --features backend-metal,native-blocking-wait -- -D warnings; echo "exit=$?"
exit=0
$ cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --features backend-metal,fault-injection -- -D warnings; echo "exit=$?"
exit=0
$ cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --features backend-metal,fault-injection,native-blocking-wait -- -D warnings; echo "exit=$?"
exit=0
$ cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --features backend-metal,test-support,graphics -- -D warnings; echo "exit=$?"
exit=0
$ cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --features backend-metal,fault-injection,artifact-inspection -- -D warnings; echo "exit=$?"
exit=0
```

出力 (6):

```text
$ git diff --stat 136b8354^ 136b8354 -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml crates/contract/tests/backend_metal_unsafe_count.rs
$ make deps-check; echo "exit=$?"
[deps-check.sh] ok: all dependency requirements are pinned to =x.y.z and match deps-approved.toml
exit=0
```

出力 (7):

```text
$ git show 136b8354^:crates/contract/src/backend_metal.rs | grep -c unsafe
16
$ git show 8c2c05dd:crates/contract/src/backend_metal.rs | grep -c unsafe
16
$ cargo test -p fandhe-silicon-contract --features backend-metal --test backend_metal_unsafe_count 2>&1 | grep -E '^(running|test result:)'
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
```

出力 (8):

```text
$ gh run list --branch main --event push --commit 136b8354eb65a2a1f7a247ce2988f9ee6b92fff8 --workflow ci.yml --json databaseId --jq '.[].databaseId'
46776892937
$ gh run view 46776892937 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
136b8354eb65a2a1f7a247ce2988f9ee6b92fff8
make verify (fmt + clippy + test): success
make deny (cargo-deny): success
make verify + build-profiles (macos-latest): success
$ gh run view 46776892937 --job 143105061445 --log | grep -oE 'backend_metal::imp::lost_pipeline_device_tests::[a-z_]+ \.\.\. (ok|ignored, touches the Metal device; run only in a dedicated device session)' | sort | uniq -c
      2 backend_metal::imp::lost_pipeline_device_tests::artifact_entries_after_a_simulated_loss_return_device_lost ... ignored, touches the Metal device; run only in a dedicated device session
      3 backend_metal::imp::lost_pipeline_device_tests::create_pipeline_after_a_simulated_loss_returns_device_lost_before_the_input_checks ... ignored, touches the Metal device; run only in a dedicated device session
      3 backend_metal::imp::lost_pipeline_device_tests::only_a_simulated_loss_given_the_reason_notifies_validation_error ... ignored, touches the Metal device; run only in a dedicated device session
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/2 | ロストの後のパイプラインの生成を拒み、device の要る試験を足す | #15337 |
| 2/2 | 完了の条件の確かめ | #15338 |
