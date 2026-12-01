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
| 問合せの失敗 | `nvrtcVersion` が成功以外の結果コードを返した |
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
| 問合せの失敗 | `BackendFailure`（`op` は `nvrtcVersion`、`detail` は結果コードの名前） |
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

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | 版の問合せの保持と pipeline_cache_key の上書きを実装する | #13318 |
| 2/3 | キャッシュキーの device の要る試験を ignore 付きで足す | #13320 |
