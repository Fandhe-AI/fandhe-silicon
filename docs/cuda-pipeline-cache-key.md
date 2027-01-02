# CUDA の背後実装のパイプラインのキャッシュキー（TASK-538）の所在と本リポの現状

TASK-538 の作業のうち、CUDA の背後実装の `pipeline_cache_key` と、device の作成で読む版の値の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-538。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| キーを組み立てる関数 | `crates/contract/src/backend_cuda.rs` の非公開の関数 `cuda_cache_key`。device にも CUDA の API にも触らない | 同左 |
| 上書き | `impl ComputeOps for CudaDevice` の `pipeline_cache_key`。`CudaDevice` の欄 `compute_capability`・`driver_version`・`nvrtc_version` を `cuda_cache_key` に渡す | 同左 |
| 版の値の読み取り | `open_device` が `read_driver_version`・`read_nvrtc_version` を呼び、`CudaDevice` の欄 `driver_version`・`nvrtc_version` に保持する | 同左 |
| 差し込みの provider | feature `fault-injection` の裏の `CudaDriverVersionFailsProvider`・`CudaNvrtcMissingProvider`・`CudaNvrtcVersionFailsProvider` | 同左 |
| device に触らない試験 | `backend_cuda.rs` の `tests` module の 8 本と、`crates/contract/tests/backend_cuda_cache_key.rs` の 2 本 | 下の「確かめ方」 |
| `[[test]]` の feature | `backend-cuda`・`fault-injection` | `crates/contract/Cargo.toml` |

## 版の問合せの保持とキーの組み立て（1/3）

### 版の値

- `read_driver_version` は、`cuDriverGetVersion` の問合せの失敗と問合せの閉包の panic を `DeviceUnavailable` に写す。文字列は `cuDriverGetVersion: ` で始まり、panic のときは `cuDriverGetVersion: driver call panicked`。
- `read_nvrtc_version` は、NVRTC のライブラリが読めないときは `nvrtcVersion` を呼ばない。結果は次の 4 つのどれかで返し、`Err` を返さない。

| 保持する結果 | 条件 |
| ------------ | ---- |
| 版（major・minor） | 問合せが成功した |
| ライブラリが無い | NVRTC のライブラリが読めない。`nvrtcVersion` を呼ばない |
| 問合せの失敗 | `nvrtcVersion` が成功以外の結果コードを返したか、`nvrtcVersion` を引けない |
| 呼び出しの panic | `nvrtcVersion` の呼び出しが panic した |

### キーの欄

`CudaC` と `Ptx` でキーを返す。パイプラインは作らない。

| 欄 | `CudaC` | `Ptx` |
| -- | ------- | ----- |
| `source_hash` | ソースのバイト列の `sha256_u64` | 同左 |
| `compiler_id` | `"nvrtc"` | `"cuda-driver-jit"` |
| `compiler_version` | `nvrtc <major>.<minor>` の `sha256_u64` | `driver_version` の欄と同じ値 |
| `target` | `"cuda-ptx"` | `"cuda-ptx"` |
| `options_hash` | NVRTC に渡すオプションの列（`--gpu-architecture=compute_<major><minor>`）を改行でつないだ文字列の `sha256_u64` | 空の文字列の `sha256_u64` |
| `bounds_checked` | 引数の値 | 同左 |
| `specialization_hash` | `entry=<入口名>` の `sha256_u64` | 同左 |
| `driver_version` | `cuDriverGetVersion` の値の 10 進の文字列の `sha256_u64` の `Some` | 同左 |

`None` を返すのは、`CudaC`・`Ptx` のほかの入力と、NVRTC の版を保持していない device の `CudaC` と、compute capability が負の値で NVRTC のオプションが作れないときの `CudaC`。

### NVRTC の版を保持していない device の `CudaC` の生成

`nvrtc_version_gate` が保持した結果を次の値に写す。`CudaC` の入力だけが通る `CudaDevice::compile_with_nvrtc` が、`compile_cuda_c` の前に呼ぶ。

| 保持した結果 | 返す値 |
| ------------ | ------ |
| ライブラリが無い | `Unsupported`（`op` は `create_pipeline`） |
| 問合せの失敗 | `BackendFailure`（`op` は `nvrtcVersion`、`detail` は結果コードの名前。名前の無い値は `unknown NVRTC status N`、引けないときは `nvrtcVersion is not loadable`） |
| 呼び出しの panic | `BackendFailure`（`op` は `nvrtcVersion`、`detail` は `call panicked`） |

### device に触らない試験

書式に依る欄（`compiler_version`・`options_hash`・`specialization_hash`・`driver_version` など）の期待の値は、試験の中の 16 進の定数で固定する。

| 試験 | 照らす値 |
| ---- | -------- |
| `tests::cuda_c_key_is_built_from_the_held_materials` | `CudaC` のキーの 8 つの欄が上の表の値 |
| `tests::ptx_key_depends_only_on_the_driver_version` | `Ptx` のキーの 8 つの欄が上の表の値。NVRTC の版の結果を替えても同じキー |
| `tests::changing_one_material_changes_only_its_field` | ソース・入口名・compute capability・NVRTC の版・driver の版・`bounds_checked` を 1 つずつ替えると、対応する欄だけが変わる |
| `tests::ptx_changing_one_material_changes_only_its_field` | `Ptx` のソース・入口名・`bounds_checked` を 1 つずつ替えると対応する欄だけが変わり、driver の版を替えると `compiler_version`・`driver_version` の 2 つの欄だけが変わる |
| `tests::keys_are_none_without_the_materials_or_for_other_inputs` | NVRTC の版を保持していない 3 つの結果と負の compute capability の `CudaC`、`CudaC`・`Ptx` のほかの入力が `None` |
| `tests::nvrtc_version_gate_maps_the_held_result` | 保持した結果ごとの、上の生成の表の値 |
| `tests::read_nvrtc_version_keeps_failures_without_failing` | ライブラリが無いときは問合せの閉包を呼ばない。失敗と panic を保持する結果に写す |
| `tests::driver_version_failure_is_device_unavailable` | 問合せの失敗が `cuDriverGetVersion: ` で始まる `DeviceUnavailable`。閉包の panic が `cuDriverGetVersion: driver call panicked` の `DeviceUnavailable` |
| `backend_cuda_cache_key.rs` の `driver_version_failure_is_an_initialization_failure` | `CudaDriverVersionFailsProvider` の `request` が、`cuDriverGetVersion: ` で始まる `DeviceUnavailable` で、失敗の種類が初期化 |
| `backend_cuda_cache_key.rs` の `version_providers_check_the_request_first` | 3 つの provider が、`Metal` の要求に `InvalidCombination` を返す |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::tests
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --test backend_cuda_cache_key
cargo test -p fandhe-silicon-contract --features backend-cuda --test backend_cuda_unsafe_count
```

## device の要る試験（2/3）

どれも `#[ignore = "requires a CUDA device"]` が付き、本体を別のスレッドで流して 30 秒で打ち切る。
版の値の期待は、device を作った後に `cuDriverGetVersion` と `nvrtcVersion` を問い合わせ直した値から作る。

| 試験 | 入口 | 照らす値 |
| ---- | ---- | -------- |
| `backend_cuda.rs` の `cache_key_device_tests::keys_follow_the_held_versions_and_are_stable` | `open_device` で作った device | 保持した driver の版が `cuDriverGetVersion` を呼び直した値と等しく、保持した NVRTC の結果が問い合わせ直した結果と等しく、版を持つ。`CudaC` のキーの `driver_version` が呼び直した値の 10 進の文字列の `sha256_u64` の `Some`、`compiler_version` が `nvrtc <major>.<minor>` の `sha256_u64`。`CudaC` のキーが保持した値から `cuda_cache_key` で組み立てた値と等しく、2 回呼んでも同じ。`CudaC` のパイプラインが作れる。`Ptx` のキーの `compiler_version` が `driver_version` の欄と同じ値で、`driver_version` の欄が `CudaC` のキーと同じ。2 つのキーを 1 行ずつ出す |
| `backend_cuda_cache_key.rs` の `nvrtc_missing_gives_no_cuda_c_key_and_unsupported` | `CudaNvrtcMissingProvider::request` | `CudaC` のキーが `None`、`Ptx` のキーが `Some`、`CudaC` の `create_pipeline` が `op` が `create_pipeline` の `Unsupported` |
| `backend_cuda_cache_key.rs` の `nvrtc_version_failure_gives_no_cuda_c_key_and_backend_failure` | `CudaNvrtcVersionFailsProvider::request` | `CudaC` のキーが `None`、`Ptx` のキーが `Some`、`CudaC` の `create_pipeline` が `op` が `nvrtcVersion`・`detail` が `NVRTC_ERROR_INTERNAL_ERROR` の `BackendFailure` |

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::cache_key_device_tests
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --test backend_cuda_cache_key
```

1 本目は `0 passed; 0 failed; 1 ignored`、2 本目は `2 passed; 0 failed; 2 ignored` になる。

## 完了の条件の確かめ（3/3）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-538。ポインタのみ）。

時点のコミット: `522cb6de`。`docs/spec` の gitlink は `65e105d83a3d045f75ef0249555130d4ac13f27d`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | `522cb6de` の `backend_cuda_cache_key.rs` と `backend_cuda.rs` の `cache_key_device_tests` に `grep -c` を当てる | 出力 (1) |
| (2) | 受け手の試験の名前 | `git grep -n` で 13 個の関数名を 1 つずつ引く | 出力 (2) |
| (3) | 上書きの所在 | `git grep -n` で 2 つの関数名を引く | 出力 (3) |
| (4) | device に触らない試験 | `cargo test -p fandhe-silicon-contract` の 3 つの実行 | 出力 (4) |
| (5) | 依存と `[[test]]` の節 | `332a2778^ 522cb6de` の差と `make deps-check` の終了コード | 出力 (5) |
| (6) | unsafe | `332a2778^` と `522cb6de` の `backend_cuda.rs` の `grep -c unsafe` と個数の試験 | 出力 (6) |
| (7) | CI | 2/3 のマージの後の main の push の run | 出力 (7) |

`332a2778^` は 1/3 の squash `332a2778` の親。(4) と (5) の `make deps-check` と (6) の個数の試験の `cargo test` は作業木で流した。

出力 (1):

```text
$ git show 522cb6de:crates/contract/tests/backend_cuda_cache_key.rs | grep -c '^#\[test\]'
4
$ git show 522cb6de:crates/contract/tests/backend_cuda_cache_key.rs | grep -c '^#\[ignore'
2
$ git show 522cb6de:crates/contract/src/backend_cuda.rs | awk '/^mod cache_key_device_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[test\]'
1
$ git show 522cb6de:crates/contract/src/backend_cuda.rs | awk '/^mod cache_key_device_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[ignore'
1
```

出力 (2):

```text
$ git grep -n "fn cuda_c_key_is_built_from_the_held_materials(" 522cb6de -- crates
522cb6de:crates/contract/src/backend_cuda.rs:5758:    fn cuda_c_key_is_built_from_the_held_materials() {
$ git grep -n "fn ptx_key_depends_only_on_the_driver_version(" 522cb6de -- crates
522cb6de:crates/contract/src/backend_cuda.rs:5778:    fn ptx_key_depends_only_on_the_driver_version() {
$ git grep -n "fn changing_one_material_changes_only_its_field(" 522cb6de -- crates
522cb6de:crates/contract/src/backend_cuda.rs:5810:    fn changing_one_material_changes_only_its_field() {
$ git grep -n "fn ptx_changing_one_material_changes_only_its_field(" 522cb6de -- crates
522cb6de:crates/contract/src/backend_cuda.rs:5882:    fn ptx_changing_one_material_changes_only_its_field() {
$ git grep -n "fn keys_are_none_without_the_materials_or_for_other_inputs(" 522cb6de -- crates
522cb6de:crates/contract/src/backend_cuda.rs:5941:    fn keys_are_none_without_the_materials_or_for_other_inputs() {
$ git grep -n "fn nvrtc_version_gate_maps_the_held_result(" 522cb6de -- crates
522cb6de:crates/contract/src/backend_cuda.rs:5985:    fn nvrtc_version_gate_maps_the_held_result() {
$ git grep -n "fn read_nvrtc_version_keeps_failures_without_failing(" 522cb6de -- crates
522cb6de:crates/contract/src/backend_cuda.rs:6015:    fn read_nvrtc_version_keeps_failures_without_failing() {
$ git grep -n "fn driver_version_failure_is_device_unavailable(" 522cb6de -- crates
522cb6de:crates/contract/src/backend_cuda.rs:6040:    fn driver_version_failure_is_device_unavailable() {
$ git grep -n "fn driver_version_failure_is_an_initialization_failure(" 522cb6de -- crates
522cb6de:crates/contract/tests/backend_cuda_cache_key.rs:77:fn driver_version_failure_is_an_initialization_failure() {
$ git grep -n "fn version_providers_check_the_request_first(" 522cb6de -- crates
522cb6de:crates/contract/tests/backend_cuda_cache_key.rs:92:fn version_providers_check_the_request_first() {
$ git grep -n "fn keys_follow_the_held_versions_and_are_stable(" 522cb6de -- crates
522cb6de:crates/contract/src/backend_cuda.rs:14295:    fn keys_follow_the_held_versions_and_are_stable() {
$ git grep -n "fn nvrtc_missing_gives_no_cuda_c_key_and_unsupported(" 522cb6de -- crates
522cb6de:crates/contract/tests/backend_cuda_cache_key.rs:127:fn nvrtc_missing_gives_no_cuda_c_key_and_unsupported() {
$ git grep -n "fn nvrtc_version_failure_gives_no_cuda_c_key_and_backend_failure(" 522cb6de -- crates
522cb6de:crates/contract/tests/backend_cuda_cache_key.rs:150:fn nvrtc_version_failure_gives_no_cuda_c_key_and_backend_failure() {
```

出力 (3):

```text
$ git grep -n "fn pipeline_cache_key" 522cb6de -- crates/contract/src/backend_cuda.rs
522cb6de:crates/contract/src/backend_cuda.rs:4161:    fn pipeline_cache_key(
$ git grep -n "fn cuda_cache_key" 522cb6de -- crates/contract/src/backend_cuda.rs
522cb6de:crates/contract/src/backend_cuda.rs:1271:fn cuda_cache_key(
```

出力 (4):

```text
$ cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::tests 2>&1 | grep -E '^(running|test result:)|(cuda_c_key_is_built_from_the_held_materials|ptx_key_depends_only_on_the_driver_version|changing_one_material_changes_only_its_field|ptx_changing_one_material_changes_only_its_field|keys_are_none_without_the_materials_or_for_other_inputs|nvrtc_version_gate_maps_the_held_result|read_nvrtc_version_keeps_failures_without_failing|driver_version_failure_is_device_unavailable) \.\.\. ok$'
running 65 tests
test backend_cuda::tests::driver_version_failure_is_device_unavailable ... ok
test backend_cuda::tests::cuda_c_key_is_built_from_the_held_materials ... ok
test backend_cuda::tests::changing_one_material_changes_only_its_field ... ok
test backend_cuda::tests::nvrtc_version_gate_maps_the_held_result ... ok
test backend_cuda::tests::ptx_changing_one_material_changes_only_its_field ... ok
test backend_cuda::tests::read_nvrtc_version_keeps_failures_without_failing ... ok
test backend_cuda::tests::keys_are_none_without_the_materials_or_for_other_inputs ... ok
test backend_cuda::tests::ptx_key_depends_only_on_the_driver_version ... ok
test result: ok. 65 passed; 0 failed; 0 ignored; 0 measured; 103 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --test backend_cuda_cache_key 2>&1 | grep -E '^(running|test result:)|\.\.\. (ok|ignored, requires a CUDA device)$'
running 4 tests
test nvrtc_missing_gives_no_cuda_c_key_and_unsupported ... ignored, requires a CUDA device
test nvrtc_version_failure_gives_no_cuda_c_key_and_backend_failure ... ignored, requires a CUDA device
test driver_version_failure_is_an_initialization_failure ... ok
test version_providers_check_the_request_first ... ok
test result: ok. 2 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::cache_key_device_tests 2>&1 | grep -E '^(running|test result:)|\.\.\. ignored, requires a CUDA device$'
running 1 test
test backend_cuda::cache_key_device_tests::keys_follow_the_held_versions_and_are_stable ... ignored, requires a CUDA device
test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 167 filtered out; finished in 0.00s
```

出力 (5):

```text
$ git diff --stat 332a2778^ 522cb6de -- Cargo.lock deps-approved.toml Cargo.toml
$ git diff -U0 332a2778^ 522cb6de -- crates/contract/Cargo.toml | grep '^[-+]' | grep -v -e '^+++ ' -e '^--- '
+[[test]]
+name = "backend_cuda_cache_key"
+required-features = ["backend-cuda", "fault-injection"]
+
$ make deps-check > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (6):

```text
$ git show 332a2778^:crates/contract/src/backend_cuda.rs | grep -c unsafe
8
$ git show 522cb6de:crates/contract/src/backend_cuda.rs | grep -c unsafe
10
$ cargo test -p fandhe-silicon-contract --features backend-cuda --test backend_cuda_unsafe_count 2>&1 | grep -E '^(running|test result:)'
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.04s
```

出力 (7):

```text
$ gh run list --branch main --event push --commit 522cb6de401e50c1c0a1c50ccb89d4276d93ae46 --workflow ci.yml --json databaseId --jq '.[].databaseId'
46590820407
$ gh run view 46590820407 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
522cb6de401e50c1c0a1c50ccb89d4276d93ae46
make deny (cargo-deny): success
make verify (fmt + clippy + test): success
make verify + build-profiles (macos-latest): success
$ gh run view 46590820407 --json jobs --jq '.jobs[]|select(.name=="make verify (fmt + clippy + test)")|.databaseId'
142448117018
$ gh run view 46590820407 --job 142448117018 --log | grep -oE 'test [a-z_:]*(keys_follow_the_held_versions_and_are_stable|nvrtc_missing_gives_no_cuda_c_key_and_unsupported|nvrtc_version_failure_gives_no_cuda_c_key_and_backend_failure) \.\.\. (ok|ignored, requires a CUDA device)' | sort | uniq -c
      6 test backend_cuda::cache_key_device_tests::keys_follow_the_held_versions_and_are_stable ... ignored, requires a CUDA device
      2 test nvrtc_missing_gives_no_cuda_c_key_and_unsupported ... ignored, requires a CUDA device
      2 test nvrtc_version_failure_gives_no_cuda_c_key_and_backend_failure ... ignored, requires a CUDA device
```

## `Ptx` の `options_hash`（4/4）

1/3 の節の「キーの欄」の表の `Ptx` の `options_hash` の行と、試験の表の `tests::ptx_key_depends_only_on_the_driver_version`・`tests::ptx_changing_one_material_changes_only_its_field` の行、2/3 の節の `keys_follow_the_held_versions_and_are_stable` の行は記録時点の値で、書き換えない。今の値は次のとおり。

| 欄 | `Ptx` |
| -- | ----- |
| `options_hash` | compute capability を `sm=<major>.<minor>`（10 進の整数を `.` でつなぐ）にした文字列の `sha256_u64` |

`CudaC` の欄と、`Ptx` のほかの欄は 1/3 の節の表のまま。

| 試験 | 照らす値 |
| ---- | -------- |
| `tests::ptx_key_is_built_from_the_held_materials` | `Ptx` のキーの 8 つの欄が 1/3 の節の表とこの節の表の値（compute capability `(12, 1)` の `options_hash` は `sm=12.1` の `sha256_u64`）。NVRTC の版の結果を替えても同じキー |
| `tests::ptx_changing_one_material_changes_only_its_field` | `Ptx` のソース・入口名・compute capability・`bounds_checked` を 1 つずつ替えると対応する欄だけが変わり（compute capability `(8, 6)` の `options_hash` は `sm=8.6` の `sha256_u64`）、driver の版を替えると `compiler_version`・`driver_version` の 2 つの欄だけが変わる |
| `cache_key_device_tests::keys_follow_the_held_versions_and_are_stable` | 2/3 の節の表の値に加えて、保持した compute capability が context から問い合わせ直した値と等しく、`Ptx` のキーの `options_hash` が問い合わせ直した値の `sm=<major>.<minor>` の `sha256_u64` |

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::tests
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::cache_key_device_tests
```

2 本目は `0 passed; 0 failed; 1 ignored` になる。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | 版の問合せの保持と pipeline_cache_key の上書きを実装する | #13318 |
| 2/3 | キャッシュキーの device の要る試験を ignore 付きで足す | #13320 |
| 3/3 | 完了の条件の確かめ | #13321 |
| 4/4 | Ptx の入力のキャッシュキーの options_hash に compute capability を入れる | #19858 |
