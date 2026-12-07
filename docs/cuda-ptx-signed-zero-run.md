# CUDA の `Ptx` の経路の -0.0 の追加入力（TASK-981）の所在と本リポの現状

TASK-981 の作業のうち、`Ptx` の経路で部分 Top-k の -0.0 を含む追加入力 4 件を流す試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-981。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| `Ptx` の経路の試験の土台 | [cuda-ptx-run](cuda-ptx-run.md) | 同左 |
| 追加入力 4 件 | `fandhe_silicon_core::parity::case_inputs::additional_topk_inputs` | 下の「試験（1/2）」 |
| 試験 | `crates/contract/src/cuda_ptx_device_tests.rs` | 下の「試験（1/2）」 |

| 項目 | 値 |
| ---- | -- |
| ファイル | `crates/contract/src/cuda_ptx_device_tests.rs` |
| feature | `backend-cuda`・`native-blocking-wait`・`test-support` |
| `#[ignore]` | `requires a CUDA device` |

## 試験（1/2）

追加入力 1 件を `CaseInput::TopK` に写す関数 `additional_case_input` は、スコアをビット列のまま写すので -0.0 の符号を保ち、`k` も元と同じにする。

device に触らない試験（`pure_tests`）:

| 試験 | 照らす値 |
| ---- | -------- |
| `additional_case_inputs_keep_the_four_signed_zero_inputs` | 4 件の名前が順に `signed_zero_adjacent`・`signed_zero_separated`・`signed_zero_cut_at_k`・`signed_zero_repeated`。写した後のスコアのビット列と `k` が元と同じで、`k` は 1 以上スコアの長さ以下。-0.0 の要素は符号が負のまま |

device の要る試験（`device`）。本体を別のスレッドで流して 30 秒で打ち切り、1 回の投入の完了を 10 秒まで待つ:

| 試験 | 呼ぶ口 | 出す行 | 一致の条件 |
| ---- | ------ | ------ | ---------- |
| `ptx_pipelines_order_signed_zero_topk_inputs` | `Device::compute` の `create_pipeline`（`Ptx`）・`Device::queue` の `dispatch_ex`・`submit`・`wait_blocking`・`poll`・`Device::memory` の `download_blocking` | 入力ごとに `output case=<名前> len=<要素数> sha256=<64 桁> bytes=<16 進>`、流せなかった入力は `case=<名前> run failed: step=… kind=…`、最後に `cases matched=<n>/4` | 入力ごとに、手で計算した期待の並びと `compare_topk` で一致し、出力のバイト列も期待と同じ。4 件そろったときだけ一致 |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib cuda_ptx_device_tests::pure_tests
```

## 完了の条件の確かめ（2/2）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-981。ポインタのみ）。

時点のコミット: `82eda4fd`。`docs/spec` の gitlink は `a4ea366e695df5511521cca2a0a9667062d22102`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言の数 | `82eda4fd^` と `82eda4fd` の `crates/contract/src/cuda_ptx_device_tests.rs` に `grep -c` を当てる | 出力 (1) |
| (2) | 関数と試験の名前 | `git grep -n` で 3 つの関数名を 1 つずつ引く | 出力 (2) |
| (3) | `#[ignore]` の文言 | `git show` の出力に `grep -n -F` を当てる | 出力 (3) |
| (4) | 試験の実行 | `cargo test -p fandhe-silicon-contract` の `--lib cuda_ptx_device_tests` | 出力 (4) |
| (5) | 依存と crates の差 | `82eda4fd^ 82eda4fd` の差 | 出力 (5) |
| (6) | CI | `82eda4fd` を祖先に持つ main の push の run | 出力 (6) |

`82eda4fd^` は 1/2 の squash `82eda4fd` の親。(4) の `cargo test` は作業木で流した（`--ignored` は付けない）。

出力 (1):

```text
$ git show 82eda4fd^:crates/contract/src/cuda_ptx_device_tests.rs | grep -c '^[[:space:]]*#\[test\]'
10
$ git show 82eda4fd^:crates/contract/src/cuda_ptx_device_tests.rs | grep -c '^[[:space:]]*#\[ignore'
2
$ git show 82eda4fd:crates/contract/src/cuda_ptx_device_tests.rs | grep -c '^[[:space:]]*#\[test\]'
12
$ git show 82eda4fd:crates/contract/src/cuda_ptx_device_tests.rs | grep -c '^[[:space:]]*#\[ignore'
3
```

出力 (2):

```text
$ git grep -n "fn additional_case_input(" 82eda4fd -- crates/contract/src/cuda_ptx_device_tests.rs
82eda4fd:crates/contract/src/cuda_ptx_device_tests.rs:186:fn additional_case_input(input: &TopKInput) -> CaseInput {
$ git grep -n "fn additional_case_inputs_keep_the_four_signed_zero_inputs(" 82eda4fd -- crates/contract/src/cuda_ptx_device_tests.rs
82eda4fd:crates/contract/src/cuda_ptx_device_tests.rs:323:    fn additional_case_inputs_keep_the_four_signed_zero_inputs() {
$ git grep -n "fn ptx_pipelines_order_signed_zero_topk_inputs(" 82eda4fd -- crates/contract/src/cuda_ptx_device_tests.rs
82eda4fd:crates/contract/src/cuda_ptx_device_tests.rs:875:    fn ptx_pipelines_order_signed_zero_topk_inputs() {
```

出力 (3):

```text
$ git show 82eda4fd:crates/contract/src/cuda_ptx_device_tests.rs | grep -n -F '#[ignore = "requires a CUDA device"]'
797:    #[ignore = "requires a CUDA device"]
825:    #[ignore = "requires a CUDA device"]
874:    #[ignore = "requires a CUDA device"]
```

出力 (4):

```text
$ cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib cuda_ptx_device_tests 2>&1 | grep -E '^(running|test .*ignored|test result)'
running 12 tests
test cuda_ptx_device_tests::device::nvrtc_ptx_text_runs_the_17_cases_and_prints_the_outputs ... ignored, requires a CUDA device
test cuda_ptx_device_tests::device::ptx_pipelines_order_signed_zero_topk_inputs ... ignored, requires a CUDA device
test cuda_ptx_device_tests::device::ptx_pipelines_run_the_17_cases_and_match_the_reference ... ignored, requires a CUDA device
test result: ok. 9 passed; 0 failed; 3 ignored; 0 measured; 402 filtered out; finished in 0.00s
```

出力 (5):

```text
$ git diff --stat 82eda4fd^ 82eda4fd -- Cargo.lock deps-approved.toml Cargo.toml crates/core crates/contract/Cargo.toml crates/contract/src/backend_cuda.rs crates/contract/tests
$ git diff --name-only 82eda4fd^ 82eda4fd -- crates
crates/contract/src/cuda_ptx_device_tests.rs
```

出力 (6):

```text
$ gh run list --branch main --event push --commit 82eda4fd0b827e0c353c97d93013566922bedb40 --workflow ci.yml --json databaseId,conclusion --jq '.[]|"\(.databaseId) \(.conclusion)"'
47856425779 cancelled
$ git merge-base --is-ancestor 82eda4fd 0970f0ecceadd17ee4ed1b1db60e508f1a9cf6cd; echo $?
0
$ gh run view 47880266884 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
0970f0ecceadd17ee4ed1b1db60e508f1a9cf6cd
make verify (fmt + clippy + test): success
make deny (cargo-deny): success
make verify + build-profiles (macos-latest): success
$ gh run view 47880266884 --json jobs --jq '[.jobs[].name|select(test("(?i)cuda"))]|length'
0
$ gh run view 47880266884 --job 146843080443 --log | grep -oE 'test cuda_ptx_device_tests::(device::ptx_pipelines_order_signed_zero_topk_inputs|pure_tests::additional_case_inputs_keep_the_four_signed_zero_inputs) \.\.\. (ok|ignored, requires a CUDA device)' | sort | uniq -c
      2 test cuda_ptx_device_tests::device::ptx_pipelines_order_signed_zero_topk_inputs ... ignored, requires a CUDA device
      2 test cuda_ptx_device_tests::pure_tests::additional_case_inputs_keep_the_four_signed_zero_inputs ... ok
```
