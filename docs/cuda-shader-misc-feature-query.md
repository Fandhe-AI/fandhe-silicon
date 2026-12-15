# CUDA の背後実装の shader-misc の 6 機能の問合せの値（TASK-1170）の所在と本リポの現状

TASK-1170 の作業のうち、CUDA の背後実装の `Capabilities::query`・`query_ex` が shader-misc の 6 機能に返す値の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1170。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 表の行 | `crates/contract/src/backend_cuda.rs` の `CUDA_FEATURE_TABLE` の末尾の 6 行 | `grep -n 'CudaRule::ProvidedByVulkan\|CudaRule::VendorTable' crates/contract/src/backend_cuda.rs` |
| 返す値 | 同じファイルの `PROVIDED_BY_VULKAN_QUERY`・`VENDOR_TABLE_QUERY`・`runtime_decided`・`MIN_COMPUTE_CAPABILITY` | `grep -n 'PROVIDED_BY_VULKAN_QUERY\|VENDOR_TABLE_QUERY\|MIN_COMPUTE_CAPABILITY' crates/contract/src/backend_cuda.rs` |
| 規則の当て方 | 同じファイルの `evaluate`（`cuda_capability_of` から呼ばれる） | `grep -n 'fn evaluate\|fn cuda_capability_of' crates/contract/src/backend_cuda.rs` |
| device に触らない試験 | `backend_cuda.rs` の `shader_misc_render_feature_tests` module の 3 本と `volatile_feature_tests` module の 3 本 | 下の「確かめ方」 |
| device の要る試験 | `cuda_shader_misc_device_tests.rs` の `device` module | 下の「6 機能の問合せの値を device で読む試験（5/6）」 |

## 6 機能の行（1/6〜3/6）

`CUDA_FEATURE_TABLE` の末尾の 6 行は次のとおり。

| 鍵 | 規則 | `source` |
| -- | ---- | -------- |
| `FEATURE_SHADER_EARLY_DEPTH_TEST` | `CudaRule::ProvidedByVulkan` | `CUDA Driver API reference` |
| `FEATURE_SHADER_BARYCENTRICS` | `CudaRule::ProvidedByVulkan` | `CUDA Driver API reference` |
| `FEATURE_SHADER_PER_VERTEX` | `CudaRule::ProvidedByVulkan` | `CUDA Driver API reference` |
| `FEATURE_PRIMITIVE_INDEX` | `CudaRule::ProvidedByVulkan` | `CUDA Driver API reference` |
| `FEATURE_SHADER_DRAW_INDEX` | `CudaRule::ProvidedByVulkan` | `CUDA Driver API reference` |
| `FEATURE_MEMORY_DECORATION_VOLATILE` | `CudaRule::VendorTable`（資料 `PTX ISA`・版 `9.5`・節 `8 Memory Consistency Model`） | `PTX ISA 9.5: 8 Memory Consistency Model` |

`VendorTable` の行の資料の欄の扱いは [cuda-vendor-table-query](cuda-vendor-table-query.md) に置く。

`cuda_capability_of`（`CudaDevice` の `query`・`query_ex` が呼ぶ）が返す値は次のとおり。

| 鍵 | 条件 | level | 理由 | 根拠 |
| -- | ---- | ----- | ---- | ---- |
| 描画系の 5 鍵 | compute capability・属性によらない | `Unsupported` | `ProvidedBySameGpu { backend: Vulkan }` | なし |
| `FEATURE_MEMORY_DECORATION_VOLATILE` | compute capability が 7.5 以上 | `S1` | なし | `StaticVendorTable` |
| `FEATURE_MEMORY_DECORATION_VOLATILE` | compute capability が 7.5 より低い | `Unsupported` | `NotSupported` | `RuntimeApi` |

描画系の 5 鍵の値は、表に行の無い鍵の値（`UNLISTED_FEATURE_QUERY`）と等しくない。`FEATURE_MEMORY_DECORATION_VOLATILE` の値はホストメモリのマップの属性の値によらない。

## device に触らない試験

| 試験 | 照らす値 |
| ---- | -------- |
| `shader_misc_render_feature_tests::the_five_render_keys_have_provided_by_vulkan_rows` | 描画系の 5 鍵ごとに、表の行が 1 つで、（規則, `source`）が（`CudaRule::ProvidedByVulkan`, `CUDA Driver API reference`） |
| `shader_misc_render_feature_tests::the_five_render_keys_are_provided_by_vulkan_for_every_snapshot` | 5 鍵 × compute capability 1.0・5.3・7.4・7.5・9.0・99.9 × 属性（不明・偽・真）で、`cuda_capability_of` が上の表の値 |
| `shader_misc_render_feature_tests::the_five_render_keys_differ_from_the_unlisted_value` | 同じ組で、値が `UNLISTED_FEATURE_QUERY` と等しくない |
| `volatile_feature_tests::the_volatile_key_has_one_vendor_table_row_with_filled_sources` | `FEATURE_MEMORY_DECORATION_VOLATILE` の行が 1 つで `VendorTable`、3 つの欄と `source` が空でなく、`source` が `<document> <version>: <section>` |
| `volatile_feature_tests::the_volatile_value_is_s1_from_the_vendor_table_at_7_5_and_above` | compute capability 7.5・8.0・9.0・99.9 × 属性 3 通りで `VENDOR_TABLE_QUERY` |
| `volatile_feature_tests::the_volatile_value_is_not_supported_below_7_5` | compute capability 1.0・5.3・7.0・7.4 × 属性 3 通りで `runtime_decided(false)` |
| `vulkan_only_feature_tests::the_display_timing_key_has_the_only_provided_by_vulkan_row` | `ProvidedByVulkan` の行が 11 で、鍵が表の並び（表示の時刻・ラスタライズ・ブレンドの 5 鍵・描画系の 5 鍵）。名前は表示の時刻の試験のまま |
| `vulkan_only_feature_tests::only_the_display_timing_key_is_provided_by_vulkan_for_every_snapshot` | `ProvidedBySameGpu` を返す鍵が同じ 11 個だけ |
| `vulkan_only_feature_tests::the_other_seven_rows_keep_their_keys_and_rules` | `NoApi`・`ProvidedByVulkan` 以外の行の末尾が `FEATURE_MEMORY_DECORATION_VOLATILE` の `VendorTable` の行 |
| `vendor_table_tests::only_vendor_rows_return_s1_and_the_static_vendor_table` | `S1`・`StaticVendorTable` を返す鍵が `FEATURE_IMMEDIATES` と `FEATURE_MEMORY_DECORATION_VOLATILE` の 2 つだけ |
| `vendor_table_tests::the_source_of_a_vendor_row_joins_document_version_and_section` | `VendorTable` の行が 2 つ |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::shader_misc_render_feature_tests
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::volatile_feature_tests
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::vulkan_only_feature
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::vendor_table_tests
```

1 本目と 2 本目は `3 passed; 0 failed; 0 ignored`。3 本目は `6 passed; 0 failed; 4 ignored`（`ignored` は別の機能の device の要る試験）。4 本目は `5 passed; 0 failed; 0 ignored`。

## volatile のカーネルを実行する device の要る試験（4/6）

`crates/contract/src/cuda_shader_misc_device_tests.rs` に置く。純粋な試験は `pure_tests`、device の試験は `device` module。契約の crate の単体試験のビルドにだけ入り、cfg は `lib.rs` の宣言に従う。

カーネルは入口 `volatile_double`（`CudaC`）。`volatile` のポインタで入力を 2 回読み、出力へ 2 回書く。1 block に 1 要素で、グリッドは `[64, 1, 1]`。

| 試験 | 入力 | 期待 |
| ---- | ---- | ---- |
| `cuda_shader_misc_device_tests::device::a_kernel_with_volatile_accesses_matches_the_cpu_reference` | 64 語の入力（`input_values()`）を slot 0、出力を slot 1 に束縛 | 出力が `cpu_reference(&input_values())` と `u32` のビットで一致し、入力は変わらない |
| `cuda_shader_misc_device_tests::pure_tests::kernel_source_declares_one_entry_without_headers_and_uses_volatile` | カーネルのソース | 入口の宣言が 1・`extern "C"` が 1・`#include` が 0・`volatile` の修飾が 2 以上 |
| `cuda_shader_misc_device_tests::pure_tests::cpu_reference_doubles_each_word_with_wrapping` | `[3, u32::MAX, 0x8000_0000]`・空 | `[6, 0xFFFF_FFFE, 0]`・空 |
| `cuda_shader_misc_device_tests::pure_tests::input_values_have_len_words_and_end_with_u32_max` | `input_values()` | 長さ 64・最後が `u32::MAX`・2 番目が 2654435761 |

device の試験は `#[ignore]` 付きで、理由の文は `requires a CUDA device`。

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib cuda_shader_misc_device_tests
```

device の無い環境では `3 passed; 0 failed; 3 ignored`。

## 6 機能の問合せの値を device で読む試験（5/6）

`cuda_shader_misc_device_tests.rs` の `device` module に置く。`CudaDeviceProvider` の `request`（`ComputeOnly`・`ProductIndependent`）で開いた device の `query_ex`・`query` を 6 つの鍵に当てる。compute capability は `diagnostics().adapter_name` の末尾の `compute_capability=<major>.<minor>` から読む。

| 試験 | 照らす鍵 | 期待 |
| ---- | -------- | ---- |
| `cuda_shader_misc_device_tests::device::the_five_render_keys_are_provided_by_vulkan_over_the_device` | 描画系の 5 鍵 | compute capability によらず、`query_ex` が `Unsupported`・`ProvidedBySameGpu { backend: Vulkan }`・根拠なし、`query` が `Unsupported` |
| `cuda_shader_misc_device_tests::device::the_volatile_value_is_s1_by_vendor_table_over_the_device` | `FEATURE_MEMORY_DECORATION_VOLATILE` | 7.5 以上は `query_ex` が `S1`・理由なし・`StaticVendorTable`、`query` が `S1`。7.5 より低いと `query_ex` が `Unsupported`・`NotSupported`・`RuntimeApi`、`query` が `Unsupported` |

値は 1 鍵につき 1 行、標準出力に出す。

```text
query: feature=<鍵の文字列> level=<level> reason=<理由> evidence=<根拠>
```

`#[ignore]` の理由の文は `requires a CUDA device`。確かめ方は 4/6 の節と同じコマンドで、device の無い環境では `3 passed; 0 failed; 3 ignored`。

## 段

| 段 | Issue |
| -- | ----- |
| 1/6 | #17963 |
| 2/6 | #17964 |
| 3/6 | #17965 |
| 4/6 | #17966 |
| 5/6 | #17967 |
