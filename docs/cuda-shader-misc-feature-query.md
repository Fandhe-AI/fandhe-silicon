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

## 完了の条件の確かめ（6/6）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1170。ポインタのみ）。内容・理由・経緯は本書に置かない。

時点のコミット: `65381e64`（5/6 の squash。ほかの 4 つを祖先に持つ）。参照はすべてこのコミットに固定する。

| 段 | squash | PR |
| -- | ------ | -- |
| 1/6 | `a69abb51be43a36964896d325fdbdd9aaa5d3364` | #22290 |
| 2/6 | `f7f6efc40d2650bc67d2be58338cbcb7711b242d` | #22291 |
| 3/6 | `b74a002735e62bb0b88e98ed7387b5069567e482` | #22293 |
| 4/6 | `b8d4d3c652bf60c65cd43fe93b05beebb0dd176b` | #22294 |
| 5/6 | `65381e64002fb26ddac2dd5d41ad72c00be8a901` | #22295 |

| # | 確かめる項目 | 方法 | 出力 |
| - | ------------ | ---- | ---- |
| (1) | 足した行 | `git grep -n` で表の宣言・6 つの鍵の行・2 つの試験の module の宣言・`lib.rs` の宣言を引く | 出力 (1) |
| (2) | 試験の名前 | `git grep -n` で 12 個の関数名を 1 つずつ引く（1/6 の 3 個、2/6 の 3 個、4/6 の 4 個、5/6 の 2 個） | 出力 (2) |
| (3) | 試験の宣言の数 | 4 つの module のそれぞれの行頭の `#[test]` と `#[ignore` を数える | 出力 (3) |
| (4) | 依存と unsafe | 5 つの squash のそれぞれの親との差 | 出力 (4) |
| (5) | CI | 5/6 の squash を headSha とする main の push の run | 出力 (5) |

(3) は行頭の属性の行だけを数える。行頭を限らないと `//!` のコメントの言及まで当たる。(4) は各段の squash とその親の差で測る。

出力 (1):

```text
$ git grep -n 'static CUDA_FEATURE_TABLE\|feature: FEATURE_SHADER_EARLY_DEPTH_TEST\|feature: FEATURE_SHADER_BARYCENTRICS\|feature: FEATURE_SHADER_PER_VERTEX\|feature: FEATURE_PRIMITIVE_INDEX\|feature: FEATURE_SHADER_DRAW_INDEX\|feature: FEATURE_MEMORY_DECORATION_VOLATILE\|^mod shader_misc_render_feature_tests\|^mod volatile_feature_tests' 65381e64 -- crates/contract/src/backend_cuda.rs
65381e64:crates/contract/src/backend_cuda.rs:949:static CUDA_FEATURE_TABLE: [FeatureRow<CudaRule>; 23] = [
65381e64:crates/contract/src/backend_cuda.rs:1042:        feature: FEATURE_SHADER_EARLY_DEPTH_TEST,
65381e64:crates/contract/src/backend_cuda.rs:1047:        feature: FEATURE_SHADER_BARYCENTRICS,
65381e64:crates/contract/src/backend_cuda.rs:1052:        feature: FEATURE_SHADER_PER_VERTEX,
65381e64:crates/contract/src/backend_cuda.rs:1057:        feature: FEATURE_PRIMITIVE_INDEX,
65381e64:crates/contract/src/backend_cuda.rs:1062:        feature: FEATURE_SHADER_DRAW_INDEX,
65381e64:crates/contract/src/backend_cuda.rs:1068:        feature: FEATURE_MEMORY_DECORATION_VOLATILE,
65381e64:crates/contract/src/backend_cuda.rs:28485:mod shader_misc_render_feature_tests {
65381e64:crates/contract/src/backend_cuda.rs:28569:mod volatile_feature_tests {
$ git grep -n '^mod cuda_shader_misc_device_tests' 65381e64 -- crates/contract/src/lib.rs
65381e64:crates/contract/src/lib.rs:245:mod cuda_shader_misc_device_tests;
```

出力 (2):

```text
$ git grep -n "fn the_five_render_keys_have_provided_by_vulkan_rows(" 65381e64 -- crates/contract/src/backend_cuda.rs
65381e64:crates/contract/src/backend_cuda.rs:28502:    fn the_five_render_keys_have_provided_by_vulkan_rows() {
$ git grep -n "fn the_five_render_keys_are_provided_by_vulkan_for_every_snapshot(" 65381e64 -- crates/contract/src/backend_cuda.rs
65381e64:crates/contract/src/backend_cuda.rs:28520:    fn the_five_render_keys_are_provided_by_vulkan_for_every_snapshot() {
$ git grep -n "fn the_five_render_keys_differ_from_the_unlisted_value(" 65381e64 -- crates/contract/src/backend_cuda.rs
65381e64:crates/contract/src/backend_cuda.rs:28548:    fn the_five_render_keys_differ_from_the_unlisted_value() {
$ git grep -n "fn the_volatile_key_has_one_vendor_table_row_with_filled_sources(" 65381e64 -- crates/contract/src/backend_cuda.rs
65381e64:crates/contract/src/backend_cuda.rs:28586:    fn the_volatile_key_has_one_vendor_table_row_with_filled_sources() {
$ git grep -n "fn the_volatile_value_is_s1_from_the_vendor_table_at_7_5_and_above(" 65381e64 -- crates/contract/src/backend_cuda.rs
65381e64:crates/contract/src/backend_cuda.rs:28607:    fn the_volatile_value_is_s1_from_the_vendor_table_at_7_5_and_above() {
$ git grep -n "fn the_volatile_value_is_not_supported_below_7_5(" 65381e64 -- crates/contract/src/backend_cuda.rs
65381e64:crates/contract/src/backend_cuda.rs:28625:    fn the_volatile_value_is_not_supported_below_7_5() {
$ git grep -n "fn a_kernel_with_volatile_accesses_matches_the_cpu_reference(" 65381e64 -- crates/contract/src/cuda_shader_misc_device_tests.rs
65381e64:crates/contract/src/cuda_shader_misc_device_tests.rs:210:    fn a_kernel_with_volatile_accesses_matches_the_cpu_reference() {
$ git grep -n "fn kernel_source_declares_one_entry_without_headers_and_uses_volatile(" 65381e64 -- crates/contract/src/cuda_shader_misc_device_tests.rs
65381e64:crates/contract/src/cuda_shader_misc_device_tests.rs:41:    fn kernel_source_declares_one_entry_without_headers_and_uses_volatile() {
$ git grep -n "fn cpu_reference_doubles_each_word_with_wrapping(" 65381e64 -- crates/contract/src/cuda_shader_misc_device_tests.rs
65381e64:crates/contract/src/cuda_shader_misc_device_tests.rs:51:    fn cpu_reference_doubles_each_word_with_wrapping() {
$ git grep -n "fn input_values_have_len_words_and_end_with_u32_max(" 65381e64 -- crates/contract/src/cuda_shader_misc_device_tests.rs
65381e64:crates/contract/src/cuda_shader_misc_device_tests.rs:60:    fn input_values_have_len_words_and_end_with_u32_max() {
$ git grep -n "fn the_five_render_keys_are_provided_by_vulkan_over_the_device(" 65381e64 -- crates/contract/src/cuda_shader_misc_device_tests.rs
65381e64:crates/contract/src/cuda_shader_misc_device_tests.rs:252:    fn the_five_render_keys_are_provided_by_vulkan_over_the_device() {
$ git grep -n "fn the_volatile_value_is_s1_by_vendor_table_over_the_device(" 65381e64 -- crates/contract/src/cuda_shader_misc_device_tests.rs
65381e64:crates/contract/src/cuda_shader_misc_device_tests.rs:268:    fn the_volatile_value_is_s1_by_vendor_table_over_the_device() {
```

出力 (3):

```text
$ git show 65381e64:crates/contract/src/backend_cuda.rs | awk '/^mod shader_misc_render_feature_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[test\]'
3
$ git show 65381e64:crates/contract/src/backend_cuda.rs | awk '/^mod shader_misc_render_feature_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[ignore'
0
$ git show 65381e64:crates/contract/src/backend_cuda.rs | awk '/^mod volatile_feature_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[test\]'
3
$ git show 65381e64:crates/contract/src/backend_cuda.rs | awk '/^mod volatile_feature_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[ignore'
0
$ git show 65381e64:crates/contract/src/cuda_shader_misc_device_tests.rs | awk '/^mod pure_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[test\]'
3
$ git show 65381e64:crates/contract/src/cuda_shader_misc_device_tests.rs | awk '/^mod pure_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[ignore'
0
$ git show 65381e64:crates/contract/src/cuda_shader_misc_device_tests.rs | awk '/^mod device \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[test\]'
3
$ git show 65381e64:crates/contract/src/cuda_shader_misc_device_tests.rs | awk '/^mod device \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[ignore'
3
```

出力 (4):

```text
$ git diff --name-only a69abb51^ a69abb51 -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml
$ git diff -U0 a69abb51^ a69abb51 -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe
0
$ git diff --name-only f7f6efc4^ f7f6efc4 -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml
$ git diff -U0 f7f6efc4^ f7f6efc4 -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe
0
$ git diff --name-only b74a0027^ b74a0027 -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml
$ git diff -U0 b74a0027^ b74a0027 -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe
0
$ git diff --name-only b8d4d3c6^ b8d4d3c6 -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml
$ git diff -U0 b8d4d3c6^ b8d4d3c6 -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe
0
$ git diff --name-only 65381e64^ 65381e64 -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml
$ git diff -U0 65381e64^ 65381e64 -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe
0
```

出力 (5):

```text
$ gh run view 49430776424 --json conclusion,event,headBranch,headSha,jobs --jq '.conclusion, .event, .headBranch, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)|^ci-complete"))|"\(.name): \(.conclusion)")'
success
push
main
65381e64002fb26ddac2dd5d41ad72c00be8a901
make verify (fmt + clippy + test): success
make deny (cargo-deny): success
make verify + build-profiles (macos-latest): success
ci-complete: success
```

## 段

| 段 | Issue |
| -- | ----- |
| 1/6 | #17963 |
| 2/6 | #17964 |
| 3/6 | #17965 |
| 4/6 | #17966 |
| 5/6 | #17967 |
| 6/6 | #17968 |

## 今の値の補い（`FEATURE_MEMORY_DECORATION_COHERENT` の行・7/7）

記録時点の節は書き換えない。以下は能力の表に `FEATURE_MEMORY_DECORATION_COHERENT` の行を足した今の値（TASK-1170。記録の正は private spec 側にある。ポインタのみ）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「所在」の「表の行」 | 末尾の 6 行の後に `FEATURE_MEMORY_DECORATION_COHERENT` の 1 行（`CudaRule::NoApi`・`CUDA Driver API reference`）がある。表は 23 行 → 24 行 | `grep -n 'static CUDA_FEATURE_TABLE' crates/contract/src/backend_cuda.rs` |
| 「device に触らない試験」 | 下の 6 本の module を足した。`raster_blend_feature_tests::the_five_rows_follow_the_existing_rows` の長さの断言は 23 → 24 | 下の「確かめ方」 |

### 返す値

| 鍵 | 条件 | level | 理由 | 根拠 |
| -- | ---- | ----- | ---- | ---- |
| `FEATURE_MEMORY_DECORATION_COHERENT` | compute capability・属性・probe の結果によらない | `Unsupported` | `NoApi` | なし |

`query_ex` は上の値、`query` は `Unsupported` を返す。行の無い鍵の値（`UNLISTED_FEATURE_QUERY`）とは等しくない。ほかの 6 つの鍵の値は変わらない。

### device に触らない試験

`backend_cuda.rs` の `memory_decoration_coherent_feature_tests` module。

| 試験 | 照らす値 |
| ---- | -------- |
| `the_coherent_key_has_one_no_api_row` | 鍵の行が 1 つで、規則 `NoApi`・`source` が `CUDA Driver API reference` |
| `the_coherent_value_is_no_api_for_every_snapshot` | compute capability と属性の全組で `NO_API_QUERY`（level・理由・根拠を欄ごとに） |
| `the_coherent_value_is_no_api_through_query_ex_and_query_for_every_probe` | probe の 3 通りで `query_ex` の本体が `NO_API_QUERY`、`query` の本体が `Unsupported` |
| `the_coherent_value_differs_from_the_unlisted_value` | `UNLISTED_FEATURE_QUERY` と等しくない |
| `the_other_six_shader_misc_keys_keep_their_values` | 描画系 5 鍵と `FEATURE_MEMORY_DECORATION_VOLATILE` の行と値が変わらない |
| `the_coherent_row_follows_the_existing_rows` | 表が 24 行で末尾がこの鍵。`NoApi` の行の鍵が表の順に 4 つ |

### 確かめ方

```text
$ cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::memory_decoration_coherent_feature_tests
test result: ok. 6 passed; 0 failed; 0 ignored
```

### 段

| 段 | Issue |
| -- | ----- |
| 7/7 | #22297 |
