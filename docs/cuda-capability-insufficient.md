# CUDA の背後実装の能力不足の模擬（TASK-178）の所在と本リポの現状

TASK-178 の作業のうち、CUDA の背後実装の device に故障の差し込みのデコレータを被せ、能力不足の模擬が返す値とほかの失敗との区別を公開の口から照らす試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-178。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| デコレータ | `crates/core/src/fault/decorator.rs` の `FaultInjecting`・`FaultScript` | `git grep -n "pub struct FaultInjecting" -- crates/core/src/fault/decorator.rs` |
| 能力の問合せ | [cuda-capability-query](cuda-capability-query.md) | 同左 |
| 模擬のロスト | [cuda-simulated-device-lost](cuda-simulated-device-lost.md) | 同左 |
| 初期化の失敗の差し込み | [cuda-device-request](cuda-device-request.md) | 同左 |
| 試験 | `crates/contract/tests/backend_cuda_capability_insufficient.rs` | 下の「device の要る試験（1/2）」 |

## device の要る試験（1/2）

公開の口（`Device` の能力の問合せ・`Device::compute`・`Device::queue`・`Device::memory`・`Device::fault_hooks`）と、デコレータの `create_pipeline_with`・`poll_ex_with`・`query`・`query_ex` を呼ぶ統合の試験。どの試験も本体を別のスレッドで流し、30 秒で打ち切る。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `a_simulated_shortage_names_the_feature_and_both_levels_over_the_cuda_device` | `feature:SHADER_FLOAT32_ATOMIC` を `S2` で要る筋書き `CapabilityInsufficient` と、筋書き `PassThrough` のデコレータを同じ device に被せ、問合せとパイプラインの生成を呼ぶ | device の問合せは実測の `S2` または `S3`（probe が通らない環境は `S2`）で、模擬の前後で変わらない。筋書き `CapabilityInsufficient` の問合せは `Unsupported`（`query_ex` の理由は `NotSupported`、根拠は無し）で、`feature:EXPERIMENTAL_MESH_SHADER` の `query_ex` は device の値と同じ。生成は内側を 0 回呼び、`CapabilityInsufficient { feature: feature:SHADER_FLOAT32_ATOMIC, required: S2, actual: Unsupported }` を返し、種類は `Capability`。筋書き `PassThrough` の生成は前後とも `Ok` |
| `the_simulated_shortage_is_distinct_from_the_other_failures_over_the_cuda_device` | 同じ device で、能力不足の模擬の生成、空の投入の印への筋書き `RuntimeError`・`CompletionUnknown` の `poll_ex`、模擬のロストの後の `allocate`・`poll_ex` を呼び、初期化の失敗の差し込みの `request` を呼ぶ | 能力不足は上と同じ値。`poll_ex` は `RuntimeError`・`Unknown`、ロストの後の `allocate` は `DeviceLost { generation }`（device の世代）、`poll_ex` は `Lost`。能力不足・初期化の失敗・ロストの 3 つの値は互いに異なり、種類は順に `Capability`・`Initialization`・`DeviceLost`・`Runtime`・`CompletionUnknown` で互いに異なる |

| 項目 | 値 |
| ---- | -- |
| ファイル | `crates/contract/tests/backend_cuda_capability_insufficient.rs` |
| `required-features` | `backend-cuda`・`fault-injection`（`crates/contract/Cargo.toml` の `[[test]]`） |
| `#[ignore]` | `requires a CUDA device` |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --test backend_cuda_capability_insufficient
```

2 件が `ignored` と数えられる。

## 完了の条件の確かめ（2/2）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-178。ポインタのみ）。

時点のコミット: `7402ec0d`。`docs/spec` の gitlink は `ac56f928301ffca0c15d857b56302916a3cce0fb`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | `7402ec0d` の `crates/contract/tests/backend_cuda_capability_insufficient.rs` に `grep -c` を当てる | 出力 (1) |
| (2) | 受け手の試験の名前 | `git grep -n` で 2 つの関数名を 1 つずつ引く | 出力 (2) |
| (3) | デコレータの所在 | `git grep -n -F` で `create_pipeline_with` の頭と `Capabilities` の実装の頭を引く | 出力 (3) |
| (4) | device に触らない試験 | `cargo test -p fandhe-silicon-contract` と `cargo test -p fandhe-silicon-core` の 4 つの実行 | 出力 (4) |
| (5) | 依存と crates の差 | `7402ec0d^ 7402ec0d` の差 | 出力 (5) |
| (6) | CI | 1/2 のマージの後の main の push の run | 出力 (6) |

`7402ec0d^` は 1/2 の squash `7402ec0d` の親。(4) の `cargo test` は作業木で流した。

出力 (1):

```text
$ git show 7402ec0d:crates/contract/tests/backend_cuda_capability_insufficient.rs | grep -c '^[[:space:]]*#\[test\]'
2
$ git show 7402ec0d:crates/contract/tests/backend_cuda_capability_insufficient.rs | grep -c '^[[:space:]]*#\[ignore'
2
```

出力 (2):

```text
$ git grep -n "fn a_simulated_shortage_names_the_feature_and_both_levels_over_the_cuda_device(" 7402ec0d -- crates/contract/tests/backend_cuda_capability_insufficient.rs
7402ec0d:crates/contract/tests/backend_cuda_capability_insufficient.rs:127:fn a_simulated_shortage_names_the_feature_and_both_levels_over_the_cuda_device() {
$ git grep -n "fn the_simulated_shortage_is_distinct_from_the_other_failures_over_the_cuda_device(" 7402ec0d -- crates/contract/tests/backend_cuda_capability_insufficient.rs
7402ec0d:crates/contract/tests/backend_cuda_capability_insufficient.rs:180:fn the_simulated_shortage_is_distinct_from_the_other_failures_over_the_cuda_device() {
```

出力 (3):

```text
$ git grep -n -F 'pub fn create_pipeline_with<T, F>(&self, call_inner: F) -> Result<T, ContractError>' 7402ec0d -- crates/core/src/fault/decorator.rs
7402ec0d:crates/core/src/fault/decorator.rs:212:    pub fn create_pipeline_with<T, F>(&self, call_inner: F) -> Result<T, ContractError>
$ git grep -n -F 'impl<D: Capabilities> Capabilities for FaultInjecting<D> {' 7402ec0d -- crates/core/src/fault/decorator.rs
7402ec0d:crates/core/src/fault/decorator.rs:237:impl<D: Capabilities> Capabilities for FaultInjecting<D> {
```

出力 (4):

```text
$ cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --test backend_cuda_capability_insufficient 2>&1 | grep -E '^(running|test result:)|\.\.\. ignored, requires a CUDA device$'
running 2 tests
test a_simulated_shortage_names_the_feature_and_both_levels_over_the_cuda_device ... ignored, requires a CUDA device
test the_simulated_shortage_is_distinct_from_the_other_failures_over_the_cuda_device ... ignored, requires a CUDA device
test result: ok. 0 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --test backend_cuda_fault 2>&1 | grep -E '^(running|test result:)'
running 4 tests
test result: ok. 3 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-core --features fault-injection --test failure_class_contract 2>&1 | grep -E '^(running|test result:)'
running 13 tests
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda --test backend_cuda_unsafe_count 2>&1 | grep -E '^(running|test result:)'
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s
```

出力 (5):

```text
$ git diff --stat 7402ec0d^ 7402ec0d -- Cargo.lock deps-approved.toml Cargo.toml crates/core crates/contract/src crates/contract/tests/backend_cuda_unsafe_count.rs
$ git diff -U0 7402ec0d^ 7402ec0d -- crates/contract/Cargo.toml | grep '^[-+]' | grep -v -e '^+++ ' -e '^--- '
+[[test]]
+name = "backend_cuda_capability_insufficient"
+required-features = ["backend-cuda", "fault-injection"]
+
$ git diff --name-only 7402ec0d^ 7402ec0d -- crates
crates/contract/Cargo.toml
crates/contract/tests/backend_cuda_capability_insufficient.rs
```

出力 (6):

```text
$ gh run list --branch main --event push --commit 7402ec0df6aebad29cff2589d1b7cf8b538b9e17 --workflow ci.yml --json databaseId --jq '.[].databaseId'
44919390754
$ gh run view 44919390754 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
7402ec0df6aebad29cff2589d1b7cf8b538b9e17
make verify + build-profiles (macos-latest): success
make verify (fmt + clippy + test): success
make deny (cargo-deny): success
$ gh run view 44919390754 --json jobs --jq '.jobs[]|select(.name=="make verify (fmt + clippy + test)")|.databaseId'
136891919110
$ gh run view 44919390754 --job 136891919110 --log | grep -oE 'test (a_simulated_shortage_names_the_feature_and_both_levels_over_the_cuda_device|the_simulated_shortage_is_distinct_from_the_other_failures_over_the_cuda_device) \.\.\. (ok|ignored, requires a CUDA device)' | sort | uniq -c
      2 test a_simulated_shortage_names_the_feature_and_both_levels_over_the_cuda_device ... ignored, requires a CUDA device
      2 test the_simulated_shortage_is_distinct_from_the_other_failures_over_the_cuda_device ... ignored, requires a CUDA device
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/2 | 能力不足の模擬の device の要る試験を ignore 付きで足す | #3782 |
| 2/2 | 完了の条件の確かめ | #3783 |

## パイプラインの生成の能力の要求の照らし（3/5）

記録時点の表と既存の節は書き換えない。CUDA の `ComputeOps` は `create_pipeline_with_requirements` を上書きし、宣言をまとめた要求を CUDA の能力の表に照らしてからパイプラインを作る（TASK-178）。

### 照らす順

| 順 | 照らすもの | 外れたときの値 |
| -- | ---------- | -------------- |
| 1 | ロスト | 呼んだ時点の世代の `DeviceLost { generation }` |
| 2 | 宣言の段階（`S1`〜`S6` の外） | `InvalidArgument` |
| 3 | 入力の分類 | `ArtifactRejected` など |
| 4 | `layout.slots` の重複 | `InvalidArgument` |
| 5 | 能力 | 最初の不足 1 件の `CapabilityInsufficient { feature, required, actual }` |
| 6 | NUL のバイトと NVRTC | 既存の値 |

- 通れば、同じ機能の宣言は高い段階の 1 件にまとめられ、作ったパイプラインの印がその列を持つ。空の宣言の印の列は空で、能力を問い合わせない。
- 能力の不足は下位の API（NVRTC・モジュールの読み込み）を呼ばずに返り、パイプラインの表を変えない。
- `create_pipeline` の照らす順は変わらない。

### 試験

| 試験 | 照らす値 |
| ---- | -------- |
| `pipeline_request_checks_declarations_input_slots_then_capability` | 順 2〜5 の外れ方と、問合せが能力の段でだけ呼ばれること |
| `pipeline_request_names_the_cuda_table_values` | 表の値（`Unsupported`・`S2`・`S0`）での不足の名指し、最初の 1 件で止まること、同じ機能の宣言のまとめ |
| `create_pipeline_with_requirements_returns_a_shortage_without_compiling`（device の要る試験） | 不足が下位の API に入らず表を変えないこと。`compute()` と `create_pipeline_checked_with_requirements` からも同じ |
| `create_pipeline_with_requirements_creates_a_pipeline_holding_the_merged_requirements`（device の要る試験） | 満たす宣言の生成と、印が持つまとめた列 |
| `create_pipeline_with_requirements_after_the_loss_returns_device_lost_first`（device の要る試験） | ロストの後はどの誤りよりも先に `DeviceLost` |
| `a_real_shortage_names_the_feature_and_both_levels_through_the_compute_port`（device の要る試験） | 公開の口での不足の名指しと、ロスト・初期化の失敗との区別 |

### 確かめ方

```text
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --lib backend_cuda::tests::pipeline_request
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --lib backend_cuda::requirement_pipeline_device_tests
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --test backend_cuda_capability_insufficient
```

期待は 2 passed、3 ignored、3 ignored。

## dispatch の記録の当て直し（4/5）

記録時点の表と既存の節は書き換えない。CUDA の `CommandQueue::dispatch_ex` は、記録の前の照らしを全部終えた後で、渡されたパイプラインの印が持つ要求の列をこの device の能力の問合せに当て直し、通ったときだけ記録先に積む（TASK-178）。

### 照らす順

| 順 | 照らすもの | 外れたときの値 |
| -- | ---------- | -------------- |
| 1 | ロスト | 呼んだ時点の世代の `DeviceLost { generation }` |
| 2 | 記録先 | `InvalidArgument`（開いていない記録先） |
| 3 | パイプラインの device と表 | `DeviceMismatch`、表に無ければ `InvalidArgument` |
| 4 | 束縛のバッファ | 既存の値 |
| 5 | `dispatch_dims` | `InvalidArgument`（0 の次元など） |
| 6 | slot・定数・共有メモリ | 既存の値 |
| 7 | パイプラインの印の要求の当て直し | 最初の不足 1 件の `CapabilityInsufficient { feature, required, actual }` |

- 拒否は記録先を変えず、記録の件数も増えない。
- `dispatch` と `dispatch_checked` は既定の本体から `dispatch_ex` に届くので、どちらも同じ当て直しを通る。`dispatch_checked` は先頭の引数の宣言の検査の後に届く。
- 要求の列が空の印は、能力を問い合わせない。

### 試験

| 試験 | 照らす値 |
| ---- | -------- |
| `dispatch_ex_rechecks_the_pipeline_requirements_before_recording`（device の要る試験） | 満たす印は 3 つの口で 1・2・3 件と記録され、不足する印は 3 つの口とも 2 回繰り返して `CapabilityInsufficient { FEATURE_EXPERIMENTAL_MESH_SHADER, S1, Unsupported }` で、件数は 3 のまま |
| `dispatch_checks_the_record_operands_before_the_pipeline_requirements`（device の要る試験） | 不足する印でも、開いていない記録先・0 の次元・空の定数・宣言の無い束縛の slot の値が先に返ること。ロストの後は世代つきの `DeviceLost` が先に返ること。どの場合も件数は前と同じ |

### 確かめ方

```text
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --lib backend_cuda::requirement_dispatch_device_tests
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --test backend_cuda_unsafe_count
```

期待は 2 ignored、1 passed。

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

## 段（3/5〜5/5）

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 3/5 | パイプラインの生成で能力の要求を照らしてから作る | #8529 |
| 4/5 | dispatch の記録でパイプラインの要求を当て直す | #8530 |
| 5/5 | 完了の条件の確かめ | #8531 |

## 今の値の補い（base 7cb3d6eb）

3/5 の節の試験の表と既存の節は書き換えない。以下は base `7cb3d6eb` のコードと試験の事実（TASK-178）。

| 表の行 | 今の値 |
| ------ | ------ |
| `pipeline_request_names_the_cuda_table_values` の最初の 1 件で止まる照らし | `feature`・`required`・`actual` の全部を `assert_eq!` で照らす（`feature` が `FEATURE_EXPERIMENTAL_MESH_SHADER`、`required` が `S1`、`actual` が `Unsupported`） |

測ったコマンド: `cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --lib pipeline_request_`（2 本 ok）

## device が持たない機能を使う入力の生成（6/7）

`crates/contract/src/backend_cuda.rs` の `#[cfg(test)] mod foreign_feature_device_tests`（feature `backend-cuda`）。2 本とも `#[ignore = "requires a CUDA device"]` が付き、本体を別のスレッドで流して 30 秒で打ち切る。空の配置の `create_pipeline` を呼ぶところまでで、返ったパイプラインは使わない。device の `compute_capability` の major が、PTX の試験では 9 以下、CUDA C の試験では 9 のときに、前提の `assert` の文字列で失敗する。

| 試験 | 入力の target と命令 | 照らす値 |
| ---- | -------------------- | -------- |
| `ptx_that_uses_a_feature_of_another_generation_is_not_created` | `Ptx`。`.version 8.0`・`.target sm_90a` の `wgmma.fence.sync.aligned;`（`ptx-other-target`）と、device 自身の NVRTC の PTX から写した `.version`・`.target` の行の `wgmma.fence.sync.aligned;`（`ptx-own-target`）。対の入力は `.target sm_90`（`.version 8.0`）と device 自身の行の `membar.cta;` | 2 つとも `Err`（種類・コード・文は照らさない）。表の件数と次の識別子、`is_lost()` が呼ぶ前と同じ。対の入力は呼ぶ前も後も `Ok` |
| `cuda_c_that_uses_a_feature_of_another_generation_is_not_created` | `CudaC`。`asm volatile("wgmma.fence.sync.aligned;")` を持つ空のカーネル `probe`（`cuda-c`）。対の入力は `membar.cta;` | `Err`。表の件数と次の識別子、`is_lost()` が呼ぶ前と同じ。対の入力は呼ぶ前も後も `Ok` |

`attempt` は 1 回ごとに次の形の 1 行を標準出力へ出す。

```text
foreign-feature: input=<name> result=<created か rejected> nvrtc-calls=<差> driver-calls=<差> error=<{:?} の字句。created なら none>
```

`nvrtc-calls` は device の NVRTC の呼び出し口に入った回数の差、`driver-calls` は `pipeline_driver_calls` の差。

確かめ方: `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::foreign_feature_device_tests` が `0 passed; 0 failed; 2 ignored` になる。

## 完了の条件の確かめ（7/7）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-178。ポインタのみ）。

時点のコミット: `c367659e`。`docs/spec` の gitlink は `7290a4bd0a2243adf858529c85b7fd03ab1a46e0`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | `c367659e` の `crates/contract/src/backend_cuda.rs` の `foreign_feature_device_tests` に `grep -c` を当てる | 出力 (1) |
| (2) | 試験の名前 | `git grep -n` で 2 本の名前を 1 つずつ引く | 出力 (2) |
| (3) | コードの所在 | `git grep -n -F` で宣言と呼び出しの行を引く | 出力 (3) |
| (4) | device に触らない試験と unsafe の個数テスト | `cargo test -p fandhe-silicon-contract` の 2 つの実行 | 出力 (4) |
| (5) | 依存と unsafe の差 | `1f961987^ c367659e` の差、`1f961987` の差の unsafe の行の数、`make deps-check` | 出力 (5) |
| (6) | 製品の部の差 | `1f961987^ 1f961987` の差のファイル・行数・差の塊 | 出力 (6) |
| (7) | CI | 6/7 のマージの後の main の push の run | 出力 (7) |

`1f961987` は 6/7 の squash。(4) の `cargo test` と (5) の `make deps-check` は作業木で流した。

出力 (1):

```text
$ git show c367659e:crates/contract/src/backend_cuda.rs | awk '/^mod foreign_feature_device_tests \{$/{f=1} f{print} f&&/^}$/{f=0}' | grep -c '^[[:space:]]*#\[test\]'
2
$ git show c367659e:crates/contract/src/backend_cuda.rs | awk '/^mod foreign_feature_device_tests \{$/{f=1} f{print} f&&/^}$/{f=0}' | grep -c '^[[:space:]]*#\[ignore'
2
```

出力 (2):

```text
$ git grep -n "fn ptx_that_uses_a_feature_of_another_generation_is_not_created(" c367659e -- crates/contract/src/backend_cuda.rs
c367659e:crates/contract/src/backend_cuda.rs:14629:    fn ptx_that_uses_a_feature_of_another_generation_is_not_created() {
$ git grep -n "fn cuda_c_that_uses_a_feature_of_another_generation_is_not_created(" c367659e -- crates/contract/src/backend_cuda.rs
c367659e:crates/contract/src/backend_cuda.rs:14671:    fn cuda_c_that_uses_a_feature_of_another_generation_is_not_created() {
```

出力 (3):

```text
$ git grep -n -F 'const FENCE: &str =' c367659e -- crates/contract/src/backend_cuda.rs
c367659e:crates/contract/src/backend_cuda.rs:14498:    const FENCE: &str = "wgmma.fence.sync.aligned;";
$ git grep -n -F 'const PLAIN: &str =' c367659e -- crates/contract/src/backend_cuda.rs
c367659e:crates/contract/src/backend_cuda.rs:14500:    const PLAIN: &str = "membar.cta;";
$ git grep -n -F 'foreign-feature: input={name} result={}' c367659e -- crates/contract/src/backend_cuda.rs
c367659e:crates/contract/src/backend_cuda.rs:14594:            "foreign-feature: input={name} result={} nvrtc-calls={} driver-calls={} error={}",
```

出力 (4):

```text
$ cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::foreign_feature_device_tests 2>&1 | grep -E '^test result:|\.\.\. ignored, requires a CUDA device$'
test backend_cuda::foreign_feature_device_tests::cuda_c_that_uses_a_feature_of_another_generation_is_not_created ... ignored, requires a CUDA device
test backend_cuda::foreign_feature_device_tests::ptx_that_uses_a_feature_of_another_generation_is_not_created ... ignored, requires a CUDA device
test result: ok. 0 passed; 0 failed; 2 ignored; 0 measured; 214 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda --test backend_cuda_unsafe_count 2>&1 | grep -E '^test result:|\.\.\. ignored, requires a CUDA device$'
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
```

出力 (5):

```text
$ git diff --stat 1f961987^ c367659e -- Cargo.lock deps-approved.toml Cargo.toml crates/core crates/contract/Cargo.toml
$ git diff -U0 1f961987^ 1f961987 -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c 'unsafe' || true
0
$ make deps-check 2>&1 | tail -1
[deps-check.sh] ok: all dependency requirements are pinned to =x.y.z and match deps-approved.toml
```

出力 (6):

```text
$ git diff --name-only 1f961987^ 1f961987 -- crates
crates/contract/src/backend_cuda.rs
$ git diff --numstat 1f961987^ 1f961987 -- crates | tr '\t' ' '
208 0 crates/contract/src/backend_cuda.rs
$ git diff -U0 1f961987^ 1f961987 -- crates/contract/src/backend_cuda.rs | grep -E '^(@@|.mod )' | cut -d' ' -f1-4
@@ -14280,0 +14281,208 @@
+mod foreign_feature_device_tests {
```

出力 (7):

```text
$ gh run list --branch main --event push --commit c367659ed6479321fcdca0ff9d8375bc6a756f36 --workflow ci.yml --json databaseId --jq '.[].databaseId'
47234654128
$ gh run view 47234654128 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
c367659ed6479321fcdca0ff9d8375bc6a756f36
make verify (fmt + clippy + test): success
make deny (cargo-deny): success
make verify + build-profiles (macos-latest): success
$ gh run view 47234654128 --json jobs --jq '.jobs[]|select(.name=="make verify (fmt + clippy + test)")|.databaseId'
144710656434
$ gh run view 47234654128 --job 144710656434 --log | grep -oE 'test backend_cuda::foreign_feature_device_tests::[a-z0-9_]+ \.\.\. (ok|ignored, requires a CUDA device)' | sort | uniq -c
      6 test backend_cuda::foreign_feature_device_tests::cuda_c_that_uses_a_feature_of_another_generation_is_not_created ... ignored, requires a CUDA device
      6 test backend_cuda::foreign_feature_device_tests::ptx_that_uses_a_feature_of_another_generation_is_not_created ... ignored, requires a CUDA device
```

## 段（6/7・7/7）

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 6/7 | device が持たない機能を使う入力の生成の試験を ignore 付きで足す | #21546 |
| 7/7 | 完了の条件の確かめ | #21557 |
