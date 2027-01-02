# 別 device の `SubmitToken` の試験（TASK-353）の所在と本リポの現状

TASK-353 の作業のうち、別の device が返した `SubmitToken` を受け側の device の 4 つの操作に渡した結果の試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-353。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 試験のファイル | `crates/contract/tests/backend_metal_foreign_token.rs` | 同左 |
| `[[test]]` の feature | `backend-metal`・`native-blocking-wait` | `crates/contract/Cargo.toml` |
| cfg | `target_os = "macos"`。macOS 以外では 0 件 | 下の「確かめ方」 |
| 試験のファイル（Vulkan） | `crates/contract/tests/backend_vulkan_foreign_token.rs` | 同左 |
| `[[test]]` の feature（Vulkan） | `backend-vulkan`・`native-blocking-wait` | `crates/contract/Cargo.toml` |
| cfg（Vulkan） | `not(target_arch = "wasm32")`。Apple の target では `backend-vulkan-portability` も要る（[vulkan-apple-build](vulkan-apple-build.md)） | 同左 |
| 試験のファイル（CUDA） | `crates/contract/tests/backend_cuda_foreign_token.rs` | 同左 |
| `[[test]]` の feature（CUDA） | `backend-cuda`・`native-blocking-wait` | `crates/contract/Cargo.toml` |
| cfg（CUDA） | `not(target_arch = "wasm32")` | 同左 |

## Metal の試験（1/6）

入口は `MetalDeviceProvider::request`（`Metal`・`ComputeOnly`・`ProductIndependent`）で作った 2 つの device（`first`・`second`）の `Device::queue()` の `poll`・`poll_ex`・`on_complete`・`wait_blocking`。どの試験にも `#[ignore]` が付く。

3 つの印を使う。

| 印 | 作り方 |
| -- | ------ |
| `own` | `first` に空の記録先を投入して得た印。`wait_blocking` で待ち済み |
| `natural` | `second` に空の記録先を投入して得た印 |
| `worst` | `SubmitToken::__backend_new(own.generation, own.sequence, natural.__backend_device_id())` で作った印 |

試験の前提として、`worst` は `own` と番号・世代が同じで、device の識別子だけが違う。

| 試験 | 入力 | 照らす値 |
| ---- | ---- | -------- |
| `poll_and_poll_ex_report_lost_for_a_foreign_token_with_the_same_sequence` | `first` の `poll`・`poll_ex` | `own` の `poll` は `Complete`。`natural`・`worst` の `poll` は `CompletionState::Lost`、`poll_ex` は `CompletionStateEx::Lost` |
| `on_complete_reports_lost_in_the_call_for_a_foreign_token` | `first` の `on_complete` に `natural`・`worst` | 戻った直後に、積んだ値がどちらも `[CompletionState::Lost]`。続けて `poll(own)` を呼んでも増えない |
| `wait_blocking_rejects_a_foreign_token_with_a_mismatch` | `first` の `wait_blocking` に `natural`・`worst`、`second` の `wait_blocking` に `natural` | `first` は `Err(ContractError::DeviceMismatch)`、`second` は `Ok(())` |
| `a_rejected_foreign_token_leaves_the_receiving_device_unchanged` | `natural`・`worst` で 4 つの操作を呼んだ後 | `first` の `poll(own)` が `Complete`、`wait_blocking(own, None)` が `Ok(())`、次の投入の `sequence` が `own.sequence + 1` |

## Vulkan の試験（2/6）

入口は `VulkanDeviceProvider::request`（`Vulkan`・`ComputeOnly`・`ProductIndependent`）で作った 2 つの device（`first`・`second`）の `Device::queue()` の `poll`・`poll_ex`・`on_complete`・`wait_blocking`。どの試験にも `#[ignore]` が付き、本体を別のスレッドで流して 30 秒で打ち切る。

印は Metal の節の `own`・`natural`・`worst` と同じ作り方で、試験の前提も同じ。

| 試験 | 入力 | 照らす値 |
| ---- | ---- | -------- |
| `poll_and_poll_ex_report_lost_for_a_foreign_token_with_the_same_sequence` | `first` の `poll`・`poll_ex` | `own` の `poll` は `Complete`。`natural`・`worst` の `poll` は `CompletionState::Lost`、`poll_ex` は `CompletionStateEx::Lost` |
| `on_complete_reports_lost_in_the_call_for_a_foreign_token` | `first` の `on_complete` に `natural`・`worst` | 戻った直後に、積んだ値がどちらも `[CompletionState::Lost]`。続けて `poll(own)` を呼んでも増えない |
| `wait_blocking_rejects_a_foreign_token_with_a_mismatch` | `first` の `wait_blocking` に `natural`・`worst`、`second` の `wait_blocking` に `natural` | `first` は `Err(ContractError::DeviceMismatch)`、`second` は `Ok(())` |
| `a_rejected_foreign_token_leaves_the_receiving_device_unchanged` | `natural`・`worst` で 4 つの操作を呼んだ後 | `first` の `poll(own)` が `Complete`、`wait_blocking(own, None)` が `Ok(())`、次の投入の `sequence` が `own.sequence + 1` |

## CUDA の試験（4/6）

入口は `CudaDeviceProvider::request`（`Cuda`・`ComputeOnly`・`ProductIndependent`）で作った 2 つの device（`first`・`second`）の `Device::queue()` の `poll`・`poll_ex`・`on_complete`・`wait_blocking`。どの試験にも `#[ignore]` が付き、本体を別のスレッドで流して 30 秒で打ち切る。

印は Metal の節の `own`・`natural`・`worst` と同じ作り方で、試験の前提も同じ。

| 試験 | 入力 | 照らす値 |
| ---- | ---- | -------- |
| `poll_and_poll_ex_report_lost_for_a_foreign_token_with_the_same_sequence` | `first` の `poll`・`poll_ex` | `own` の `poll` は `Complete`。`natural`・`worst` の `poll` は `CompletionState::Lost`、`poll_ex` は `CompletionStateEx::Lost` |
| `on_complete_reports_lost_in_the_call_for_a_foreign_token` | `first` の `on_complete` に `natural`・`worst` | 戻った直後に、積んだ値がどちらも `[CompletionState::Lost]`。続けて `poll(own)` を呼んでも増えない |
| `wait_blocking_rejects_a_foreign_token_with_a_mismatch` | `first` の `wait_blocking` に `natural`・`worst`、`second` の `wait_blocking` に `natural` | `first` は `Err(ContractError::DeviceMismatch)`、`second` は `Ok(())` |
| `a_rejected_foreign_token_leaves_the_receiving_device_unchanged` | `natural`・`worst` で 4 つの操作を呼んだ後 | `first` の `poll(own)` が `Complete`、`wait_blocking(own, None)` が `Ok(())`、次の投入の `sequence` が `own.sequence + 1` |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait --test backend_metal_foreign_token
cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --features backend-metal,native-blocking-wait -- -D warnings
cargo test -p fandhe-silicon-contract --features backend-vulkan,native-blocking-wait --test backend_vulkan_foreign_token
cargo clippy -p fandhe-silicon-contract --all-targets --features backend-vulkan,native-blocking-wait -- -D warnings
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait --test backend_cuda_foreign_token
cargo clippy -p fandhe-silicon-contract --all-targets --features backend-cuda,native-blocking-wait -- -D warnings
```

`--ignored` を付けない `cargo test` は、macOS 以外では `running 0 tests`。
Vulkan の試験は、`--ignored` を付けない `cargo test` では `4 ignored` になる。
CUDA の試験も、`--ignored` を付けない `cargo test` では `4 ignored` になる。

## 完了の条件の確かめ（5/6）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-353。ポインタのみ）。

時点のコミット: `baa576bb`。`docs/spec` の gitlink は `e6a53745ab803d3e0d7f080e21e784122c4cc8e1`。完全な SHA は `baa576bb6c6c0bc69e2d456dd9dcc06de36e9ee0`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 試験の宣言（Metal） | `grep -c '#\[test\]'`、`grep -c '^[[:space:]]*#\[ignore'`（どちらも `crates/contract/tests/backend_metal_foreign_token.rs`） | `#[test]` は 4、`#[ignore` は 4 |
| 1 | 試験の宣言（Vulkan） | 同じ 2 つの `grep -c`（`backend_vulkan_foreign_token.rs`） | `#[test]` は 4、`#[ignore` は 4 |
| 1 | 試験の宣言（CUDA） | 同じ 2 つの `grep -c`（`backend_cuda_foreign_token.rs`） | `#[test]` は 4、`#[ignore` は 4 |
| 2 | 試験の名前 | 下の (2) の `git grep` | 下の (2) の出力（12 行。3 つのファイルに 4 つずつ） |
| 3 | 型検査（Metal） | `cargo clippy -p fandhe-silicon-contract --all-targets --features backend-metal,native-blocking-wait -- -D warnings` | 終了コード 0 |
| 3 | 型検査（Vulkan） | `cargo clippy -p fandhe-silicon-contract --all-targets --features backend-vulkan,native-blocking-wait -- -D warnings` | 終了コード 0 |
| 3 | 型検査（CUDA） | `cargo clippy -p fandhe-silicon-contract --all-targets --features backend-cuda,native-blocking-wait -- -D warnings` | 終了コード 0 |
| 3 | 型検査（全 feature） | `cargo clippy -p fandhe-silicon-contract --all-targets --all-features -- -D warnings` | 終了コード 0 |
| 4 | 依存 0・unsafe 0 | 下の (4) の 3 つの `git diff --stat`、`make deps-check`、各背後実装の個数テスト | `git diff --stat` はどれも出力なし、`make deps-check` は終了コード 0、個数テスト 3 本は `1 passed` |
| 5 | main の push の CI | `gh run view 47574128146 --json conclusion,headSha,jobs`。run は `baa576bb` の main の push | conclusion `success`、headSha `baa576bb6c6c0bc69e2d456dd9dcc06de36e9ee0`。`make verify (fmt + clippy + test)`・`make verify + build-profiles (macos-latest)`・`make deny (cargo-deny)`・`ci-complete` が `success` |

(2) の出力（`git grep -n -e "fn poll_and_poll_ex_report_lost_for_a_foreign_token_with_the_same_sequence" -e "fn on_complete_reports_lost_in_the_call_for_a_foreign_token" -e "fn wait_blocking_rejects_a_foreign_token_with_a_mismatch" -e "fn a_rejected_foreign_token_leaves_the_receiving_device_unchanged" -- crates/contract`）。

```text
crates/contract/tests/backend_cuda_foreign_token.rs:91:fn poll_and_poll_ex_report_lost_for_a_foreign_token_with_the_same_sequence() {
crates/contract/tests/backend_cuda_foreign_token.rs:106:fn on_complete_reports_lost_in_the_call_for_a_foreign_token() {
crates/contract/tests/backend_cuda_foreign_token.rs:129:fn wait_blocking_rejects_a_foreign_token_with_a_mismatch() {
crates/contract/tests/backend_cuda_foreign_token.rs:147:fn a_rejected_foreign_token_leaves_the_receiving_device_unchanged() {
crates/contract/tests/backend_metal_foreign_token.rs:61:fn poll_and_poll_ex_report_lost_for_a_foreign_token_with_the_same_sequence() {
crates/contract/tests/backend_metal_foreign_token.rs:74:fn on_complete_reports_lost_in_the_call_for_a_foreign_token() {
crates/contract/tests/backend_metal_foreign_token.rs:95:fn wait_blocking_rejects_a_foreign_token_with_a_mismatch() {
crates/contract/tests/backend_metal_foreign_token.rs:111:fn a_rejected_foreign_token_leaves_the_receiving_device_unchanged() {
crates/contract/tests/backend_vulkan_foreign_token.rs:91:fn poll_and_poll_ex_report_lost_for_a_foreign_token_with_the_same_sequence() {
crates/contract/tests/backend_vulkan_foreign_token.rs:106:fn on_complete_reports_lost_in_the_call_for_a_foreign_token() {
crates/contract/tests/backend_vulkan_foreign_token.rs:129:fn wait_blocking_rejects_a_foreign_token_with_a_mismatch() {
crates/contract/tests/backend_vulkan_foreign_token.rs:147:fn a_rejected_foreign_token_leaves_the_receiving_device_unchanged() {
```

(4) の 3 つの `git diff --stat <c>^ <c> -- Cargo.lock deps-approved.toml crates/core crates/contract/src` の `<c>` は、1/6 の `beca022a`、2/6 の `1983b83b`、4/6 の `d0fe7aba`。個数テストは `cargo test -p fandhe-silicon-contract --features backend-<metal・vulkan・cuda>,native-blocking-wait --test backend_<metal・vulkan・cuda>_unsafe_count`。

(5) の `make verify (fmt + clippy + test)`（Linux）のログの、`backend_vulkan_foreign_token` と `backend_cuda_foreign_token` の部分。

```text
Running tests/backend_vulkan_foreign_token.rs
running 4 tests
test a_rejected_foreign_token_leaves_the_receiving_device_unchanged ... ignored, requires a Vulkan device
test on_complete_reports_lost_in_the_call_for_a_foreign_token ... ignored, requires a Vulkan device
test poll_and_poll_ex_report_lost_for_a_foreign_token_with_the_same_sequence ... ignored, requires a Vulkan device
test wait_blocking_rejects_a_foreign_token_with_a_mismatch ... ignored, requires a Vulkan device
test result: ok. 0 passed; 0 failed; 4 ignored; 0 measured; 0 filtered out; finished in 0.00s

Running tests/backend_cuda_foreign_token.rs
running 4 tests
test a_rejected_foreign_token_leaves_the_receiving_device_unchanged ... ignored, requires a CUDA device
test on_complete_reports_lost_in_the_call_for_a_foreign_token ... ignored, requires a CUDA device
test poll_and_poll_ex_report_lost_for_a_foreign_token_with_the_same_sequence ... ignored, requires a CUDA device
test wait_blocking_rejects_a_foreign_token_with_a_mismatch ... ignored, requires a CUDA device
test result: ok. 0 passed; 0 failed; 4 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

`make verify + build-profiles (macos-latest)` のログの、`backend_metal_foreign_token` の部分。

```text
Running tests/backend_metal_foreign_token.rs
running 4 tests
test a_rejected_foreign_token_leaves_the_receiving_device_unchanged ... ignored, touches the Metal device; run only in a dedicated device session
test on_complete_reports_lost_in_the_call_for_a_foreign_token ... ignored, touches the Metal device; run only in a dedicated device session
test poll_and_poll_ex_report_lost_for_a_foreign_token_with_the_same_sequence ... ignored, touches the Metal device; run only in a dedicated device session
test wait_blocking_rejects_a_foreign_token_with_a_mismatch ... ignored, touches the Metal device; run only in a dedicated device session
test result: ok. 0 passed; 0 failed; 4 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

## CMD-26 に当たる Metal の結果と戻り値の型（TASK-2937）

Metal の結果は `crates/contract/tests/backend_metal_foreign_token.rs` の 4 本が持つ。戻り値の型は `crates/core/tests/submit_poll_signature.rs` の 3 本が、device に触らずに固定する。

Metal の 4 本（照らす値は「Metal の試験（1/6）」の表のとおり）。

| 試験 | 照らす値 |
| ---- | -------- |
| `poll_and_poll_ex_report_lost_for_a_foreign_token_with_the_same_sequence` | `natural`・`worst` の `poll` は `CompletionState::Lost`、`poll_ex` は `CompletionStateEx::Lost` |
| `on_complete_reports_lost_in_the_call_for_a_foreign_token` | 戻った直後に、積んだ値がどちらも `[CompletionState::Lost]` |
| `wait_blocking_rejects_a_foreign_token_with_a_mismatch` | `first` は `Err(ContractError::DeviceMismatch)`、`second` は `Ok(())` |
| `a_rejected_foreign_token_leaves_the_receiving_device_unchanged` | `first` の `poll(own)` が `Complete`、次の投入の `sequence` が `own.sequence + 1` |

新しい 3 本（`Q = dyn CommandQueue` で関数ポインタの型に束ねる）。

| 試験 | 固定する型 |
| ---- | ---------- |
| `poll_and_poll_ex_return_completion_states_not_results` | `poll` は `fn(&Q, SubmitToken) -> CompletionState`、`poll_ex` は `fn(&Q, SubmitToken) -> CompletionStateEx` |
| `on_complete_returns_nothing_and_takes_a_completion_state_callback` | `fn(&Q, SubmitToken, Box<dyn FnOnce(CompletionState) + Send>)`（戻り値は `()`。wasm32 は callback に `Send` が付かない） |
| `wait_blocking_returns_a_result_for_contrast` | feature `native-blocking-wait` のとき `fn(&Q, SubmitToken, Option<std::time::Duration>) -> Result<(), ContractError>`。feature が無いビルドでは本体が空 |

3 本とも `#[ignore]` は付かず、feature なしで流れる。

```bash
cargo test -p fandhe-silicon-core --test submit_poll_signature
cargo test -p fandhe-silicon-core --features native-blocking-wait --test submit_poll_signature
```

どちらも `3 passed` になる。

## 完了の条件の確かめ（TASK-2937 の 2/2）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-2937。ポインタのみ）。

時点のコミット: `32b215ee`。`docs/spec` の gitlink は `c4ee3ed818c59c8c453ffd15c8642bbc4910c2cb`。完全な SHA は `32b215ee81a6842e00b2694d43ba412a856f3edd`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 試験の宣言 | `grep -c '#\[test\]'`、`grep -c '^[[:space:]]*#\[ignore'`（どちらも `crates/core/tests/submit_poll_signature.rs`） | `#[test]` は 3、`#[ignore` は 0 |
| 2 | 試験の名前 | 下の (2) の `git grep` | 下の (2) の出力（3 行） |
| 3 | 型検査 | `cargo clippy -p fandhe-silicon-core --all-targets --all-features -- -D warnings`、`cargo test -p fandhe-silicon-core --test submit_poll_signature`、`cargo test -p fandhe-silicon-core --features native-blocking-wait --test submit_poll_signature` | clippy は終了コード 0、test 2 つはどちらも `3 passed` |
| 4 | 依存 0・unsafe 0 | 下の (4) の `git diff --stat`、`git diff -U0 0c8664a7^ 0c8664a7 -- crates` の `unsafe` を含む行の数、`make deps-check` | `git diff --stat` は出力なし、`unsafe` を含む行は 0、`make deps-check` は終了コード 0 |
| 5 | main の push の CI | `gh run view 48414194255 --json conclusion,headSha,jobs`。`git merge-base --is-ancestor 0c8664a7 3fa8dfdc` | conclusion `success`、headSha `3fa8dfdc020876a8d59cf6535363acec071b84d9`。`git merge-base --is-ancestor` は終了コード 0。`make check (editorconfig-checker + shellcheck)`・`make verify (fmt + clippy + test)`・`make verify + build-profiles (macos-latest)`・`make deny (cargo-deny)`・`ci-complete` が `success` |

(2) の出力（`git grep -n -e "fn poll_and_poll_ex_return_completion_states_not_results" -e "fn on_complete_returns_nothing_and_takes_a_completion_state_callback" -e "fn wait_blocking_returns_a_result_for_contrast" -- crates/core/tests`）。

```text
crates/core/tests/submit_poll_signature.rs:39:fn poll_and_poll_ex_return_completion_states_not_results() {
crates/core/tests/submit_poll_signature.rs:45:fn on_complete_returns_nothing_and_takes_a_completion_state_callback() {
crates/core/tests/submit_poll_signature.rs:51:fn wait_blocking_returns_a_result_for_contrast() {
```

(4) の `git diff --stat 0c8664a7^ 0c8664a7 -- Cargo.lock deps-approved.toml crates/core/src crates/contract/src` の `0c8664a7`（完全な SHA は `0c8664a73e95072992e2e67ede9094608c5d8a9d`）は、1/2 の squash（#21973）。

## CMD-26 に当たる Vulkan の結果と戻り値の型（TASK-2938）

Vulkan の結果は `crates/contract/tests/backend_vulkan_foreign_token.rs` の 4 本が持つ。戻り値の型は `crates/core/tests/submit_poll_signature.rs` の 3 本が、device に触らずに固定する。

Vulkan の 4 本（照らす値は「Vulkan の試験（2/6）」の表のとおり）。

| 試験 | 照らす値 |
| ---- | -------- |
| `poll_and_poll_ex_report_lost_for_a_foreign_token_with_the_same_sequence` | `natural`・`worst` の `poll` は `CompletionState::Lost`、`poll_ex` は `CompletionStateEx::Lost` |
| `on_complete_reports_lost_in_the_call_for_a_foreign_token` | 戻った直後に、積んだ値がどちらも `[CompletionState::Lost]` |
| `wait_blocking_rejects_a_foreign_token_with_a_mismatch` | `first` は `Err(ContractError::DeviceMismatch)`、`second` は `Ok(())` |
| `a_rejected_foreign_token_leaves_the_receiving_device_unchanged` | `first` の `poll(own)` が `Complete`、次の投入の `sequence` が `own.sequence + 1` |

どれにも `#[ignore]`（理由 `requires a Vulkan device`）が付く。

device に触らない単体試験は `crates/contract/src/backend_vulkan.rs` の `the_owner_check_accepts_the_own_token_and_rejects_foreign_and_stale_ones`。持ち主の照らし `check_token_owner` は、自分の印に `Ok(())`、別 device の印に `ContractError::DeviceMismatch`、世代違いの印に `ContractError::DeviceLost { generation: 2 }` を返す。`poll` はこの照らしが通らない印に `CompletionState::Lost` を返し、`poll_ex` は `poll` の値を写すので `CompletionStateEx::Lost` になる。

戻り値の型の 3 本（`Q = dyn CommandQueue` で関数ポインタの型に束ねる）。

| 試験 | 固定する型 |
| ---- | ---------- |
| `poll_and_poll_ex_return_completion_states_not_results` | `poll` は `fn(&Q, SubmitToken) -> CompletionState`、`poll_ex` は `fn(&Q, SubmitToken) -> CompletionStateEx` |
| `on_complete_returns_nothing_and_takes_a_completion_state_callback` | `fn(&Q, SubmitToken, Box<dyn FnOnce(CompletionState) + Send>)`（戻り値は `()`。wasm32 は callback に `Send` が付かない） |
| `wait_blocking_returns_a_result_for_contrast` | feature `native-blocking-wait` のとき `fn(&Q, SubmitToken, Option<std::time::Duration>) -> Result<(), ContractError>`。feature が無いビルドでは本体が空 |

3 本とも `#[ignore]` は付かず、feature なしで流れる。

```bash
cargo test -p fandhe-silicon-core --test submit_poll_signature
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib the_owner_check_accepts_the_own_token_and_rejects_foreign_and_stale_ones
cargo test -p fandhe-silicon-contract --features backend-vulkan,native-blocking-wait --test backend_vulkan_foreign_token
```

3 つ目は `--ignored` を付けないと `4 ignored` になる。

## 完了の条件の確かめ（TASK-2938 の 2/2）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-2938。ポインタのみ）。

時点のコミット: `01b2e9c7`。`docs/spec` の gitlink は `c4ee3ed818c59c8c453ffd15c8642bbc4910c2cb`。完全な SHA は `01b2e9c70ef8aa0233d0ae46dbe22984920e8f27`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 試験の宣言 | `grep -c '#\[test\]'`、`grep -c '^[[:space:]]*#\[ignore'`（`crates/core/tests/submit_poll_signature.rs` と `crates/contract/tests/backend_vulkan_foreign_token.rs`） | `submit_poll_signature.rs` は `#[test]` が 3、`#[ignore` が 0。`backend_vulkan_foreign_token.rs` は `#[test]` が 4、`#[ignore` が 4 |
| 2 | 試験の名前 | 下の (2) の `git grep` | 下の (2) の出力（8 行） |
| 3 | 型検査 | `cargo clippy -p fandhe-silicon-core --all-targets --all-features -- -D warnings`、`cargo clippy -p fandhe-silicon-contract --all-targets --features backend-vulkan,native-blocking-wait -- -D warnings`、`cargo test -p fandhe-silicon-core --test submit_poll_signature`、`cargo test -p fandhe-silicon-contract --features backend-vulkan --lib the_owner_check_accepts_the_own_token_and_rejects_foreign_and_stale_ones`（`--ignored` は付けない） | clippy 2 つは終了コード 0、`submit_poll_signature` は `3 passed`、単体試験は `1 passed` |
| 4 | 依存 0・unsafe 0 | 下の (4) の `git diff --stat`、`git diff -U0 98c055e9^ 98c055e9 -- crates` の `unsafe` を含む行の数、`make deps-check` | `git diff --stat` は出力なし、`unsafe` を含む行は 0、`make deps-check` は終了コード 0 |
| 5 | main の push の CI | `gh run view 48430554474 --json conclusion,headSha,jobs`。`git merge-base --is-ancestor 98c055e9 c9cb6ec5` | conclusion `success`、headSha `c9cb6ec53c19bee62fc69d1b162e6e0438621376`。`git merge-base --is-ancestor` は終了コード 0。`make check (editorconfig-checker + shellcheck)`・`make verify (fmt + clippy + test)`・`make verify + build-profiles (macos-latest)`・`make deny (cargo-deny)`・`ci-complete` が `success` |

(2) の出力（`git grep -n -e "fn <試験の名前>" ... -- crates/contract/tests/backend_vulkan_foreign_token.rs crates/contract/src/backend_vulkan.rs crates/core/tests/submit_poll_signature.rs`）。

```text
crates/contract/src/backend_vulkan.rs:6485:    fn the_owner_check_accepts_the_own_token_and_rejects_foreign_and_stale_ones() {
crates/contract/tests/backend_vulkan_foreign_token.rs:91:fn poll_and_poll_ex_report_lost_for_a_foreign_token_with_the_same_sequence() {
crates/contract/tests/backend_vulkan_foreign_token.rs:106:fn on_complete_reports_lost_in_the_call_for_a_foreign_token() {
crates/contract/tests/backend_vulkan_foreign_token.rs:129:fn wait_blocking_rejects_a_foreign_token_with_a_mismatch() {
crates/contract/tests/backend_vulkan_foreign_token.rs:147:fn a_rejected_foreign_token_leaves_the_receiving_device_unchanged() {
crates/core/tests/submit_poll_signature.rs:39:fn poll_and_poll_ex_return_completion_states_not_results() {
crates/core/tests/submit_poll_signature.rs:45:fn on_complete_returns_nothing_and_takes_a_completion_state_callback() {
crates/core/tests/submit_poll_signature.rs:51:fn wait_blocking_returns_a_result_for_contrast() {
```

(4) の `git diff --stat 98c055e9^ 98c055e9 -- Cargo.lock deps-approved.toml crates` の `98c055e9`（完全な SHA は `98c055e9024c006fd8200e3643f14f411442e711`）は、1/2 の squash（#22008）。

## CMD-26 に当たる CUDA の結果と戻り値の型（TASK-2939）

CUDA の結果は `crates/contract/tests/backend_cuda_foreign_token.rs` の 4 本が持つ。戻り値の型は `crates/core/tests/submit_poll_signature.rs` の 3 本が、device に触らずに固定する。

CUDA の 4 本（照らす値は「CUDA の試験（4/6）」の表のとおり）。

| 試験 | 照らす値 |
| ---- | -------- |
| `poll_and_poll_ex_report_lost_for_a_foreign_token_with_the_same_sequence` | `natural`・`worst` の `poll` は `CompletionState::Lost`、`poll_ex` は `CompletionStateEx::Lost` |
| `on_complete_reports_lost_in_the_call_for_a_foreign_token` | 戻った直後に、積んだ値がどちらも `[CompletionState::Lost]` |
| `wait_blocking_rejects_a_foreign_token_with_a_mismatch` | `first` は `Err(ContractError::DeviceMismatch)`、`second` は `Ok(())` |
| `a_rejected_foreign_token_leaves_the_receiving_device_unchanged` | `first` の `poll(own)` が `Complete`、次の投入の `sequence` が `own.sequence + 1` |

どれにも `#[ignore]`（理由 `requires a CUDA device`）が付く。

device に触らない単体試験は `crates/contract/src/backend_cuda.rs` の `the_owner_check_rejects_foreign_and_stale_tokens`。持ち主の照らし `check_token_owner` は、自分の印に `Ok(())`、別 device の印に `ContractError::DeviceMismatch`、世代違いの印に `ContractError::DeviceLost { generation: 2 }` を返す。`poll` はこの照らしが通らない印に `CompletionState::Lost` を返し、`poll_ex` は `poll` の値を写すので `CompletionStateEx::Lost` になる。

戻り値の型の 3 本（`Q = dyn CommandQueue` で関数ポインタの型に束ねる）。

| 試験 | 固定する型 |
| ---- | ---------- |
| `poll_and_poll_ex_return_completion_states_not_results` | `poll` は `fn(&Q, SubmitToken) -> CompletionState`、`poll_ex` は `fn(&Q, SubmitToken) -> CompletionStateEx` |
| `on_complete_returns_nothing_and_takes_a_completion_state_callback` | `fn(&Q, SubmitToken, Box<dyn FnOnce(CompletionState) + Send>)`（戻り値は `()`。wasm32 は callback に `Send` が付かない） |
| `wait_blocking_returns_a_result_for_contrast` | feature `native-blocking-wait` のとき `fn(&Q, SubmitToken, Option<std::time::Duration>) -> Result<(), ContractError>`。feature が無いビルドでは本体が空 |

3 本とも `#[ignore]` は付かず、feature なしで流れる。

```bash
cargo test -p fandhe-silicon-core --test submit_poll_signature
cargo test -p fandhe-silicon-contract --features backend-cuda --lib the_owner_check_rejects_foreign_and_stale_tokens
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait --test backend_cuda_foreign_token
```

3 つ目は `--ignored` を付けないと `4 ignored` になる。

## 完了の条件の確かめ（TASK-2939 の 2/2）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-2939。ポインタのみ）。

時点のコミット: `4aac3be0`。`docs/spec` の gitlink は `c4ee3ed818c59c8c453ffd15c8642bbc4910c2cb`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 試験の宣言 | `grep -c '#\[test\]'`、`grep -c '^[[:space:]]*#\[ignore'`（`crates/core/tests/submit_poll_signature.rs` と `crates/contract/tests/backend_cuda_foreign_token.rs`） | `submit_poll_signature.rs` は `#[test]` が 3、`#[ignore` が 0。`backend_cuda_foreign_token.rs` は `#[test]` が 4、`#[ignore` が 4 |
| 2 | 試験の名前 | 下の (2) の `git grep` | 下の (2) の出力（8 行） |
| 3 | 型検査 | `cargo clippy -p fandhe-silicon-core --all-targets --all-features -- -D warnings`、`cargo clippy -p fandhe-silicon-contract --all-targets --features backend-cuda,native-blocking-wait -- -D warnings`、`cargo test -p fandhe-silicon-core --test submit_poll_signature`、`cargo test -p fandhe-silicon-contract --features backend-cuda --lib the_owner_check_rejects_foreign_and_stale_tokens`（`--ignored` は付けない） | clippy 2 つは終了コード 0、`submit_poll_signature` は `3 passed`、単体試験は `1 passed` |
| 4 | 依存 0・unsafe 0 | 下の (4) の `git diff --stat`、`git diff -U0 013279c5^ 013279c5 -- crates` の `unsafe` を含む行の数、`make deps-check` | `git diff --stat` は出力なし、`unsafe` を含む行は 0、`make deps-check` は終了コード 0 |
| 5 | main の push の CI | `gh run view 48447760961 --json conclusion,headSha,jobs`。`git merge-base --is-ancestor 013279c5 dd27fc19` | conclusion `success`、headSha `dd27fc194b1a61ba73c056d9c87fbb8c665b35ea`。`git merge-base --is-ancestor` は終了コード 0。`make check (editorconfig-checker + shellcheck)`・`make verify (fmt + clippy + test)`・`make verify + build-profiles (macos-latest)`・`make deny (cargo-deny)`・`ci-complete` が `success` |

(2) の出力（`git grep -n -e "fn <試験の名前>" ... -- crates/contract/tests/backend_cuda_foreign_token.rs crates/contract/src/backend_cuda.rs crates/core/tests/submit_poll_signature.rs`）。

```text
crates/contract/src/backend_cuda.rs:7145:    fn the_owner_check_rejects_foreign_and_stale_tokens() {
crates/contract/tests/backend_cuda_foreign_token.rs:91:fn poll_and_poll_ex_report_lost_for_a_foreign_token_with_the_same_sequence() {
crates/contract/tests/backend_cuda_foreign_token.rs:106:fn on_complete_reports_lost_in_the_call_for_a_foreign_token() {
crates/contract/tests/backend_cuda_foreign_token.rs:129:fn wait_blocking_rejects_a_foreign_token_with_a_mismatch() {
crates/contract/tests/backend_cuda_foreign_token.rs:147:fn a_rejected_foreign_token_leaves_the_receiving_device_unchanged() {
crates/core/tests/submit_poll_signature.rs:39:fn poll_and_poll_ex_return_completion_states_not_results() {
crates/core/tests/submit_poll_signature.rs:45:fn on_complete_returns_nothing_and_takes_a_completion_state_callback() {
crates/core/tests/submit_poll_signature.rs:51:fn wait_blocking_returns_a_result_for_contrast() {
```

(4) の `git diff --stat 013279c5^ 013279c5 -- Cargo.lock deps-approved.toml crates` の `013279c5`（完全な SHA は `013279c5e178593275476c2af46ded3d21e66394`）は、1/2 の squash（#22025）。
