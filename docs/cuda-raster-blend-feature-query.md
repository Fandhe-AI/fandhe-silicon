# CUDA の背後実装のラスタライズ・ブレンドの 5 機能の問合せの値（TASK-1193）の所在と本リポの現状

TASK-1193 の作業のうち、CUDA の背後実装の `Capabilities::query`・`query_ex` がラスタライズ・ブレンドの 5 機能に返す値の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1193。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 表の行 | `crates/contract/src/backend_cuda.rs` の `CUDA_FEATURE_TABLE` の末尾の 5 行。規則は `CudaRule::ProvidedByVulkan`、`source` は `CUDA Driver API reference` | `grep -n 'CudaRule::ProvidedByVulkan' crates/contract/src/backend_cuda.rs` |
| 返す値 | 同じファイルの `PROVIDED_BY_VULKAN_QUERY` | 同左 |
| 規則の当て方 | 同じファイルの `evaluate`（`cuda_capability_of` から呼ばれる） | 同左 |
| device に触らない試験 | `backend_cuda.rs` の `raster_blend_feature_tests` module の 3 本 | 下の「確かめ方」 |
| device の要る試験 | `backend_cuda.rs` の `raster_blend_feature_device_tests` module の 5 本 | 下の「device の要る試験（2/3）」 |

## 5 機能の行（1/3）

`cuda_capability_of`（`CudaDevice` の `query`・`query_ex` が呼ぶ）は、次の 5 つの鍵に、device を作る時点で捕捉した compute capability とホストメモリのマップの可否の属性を読まずに答える。

| 鍵 | level | 理由 | 根拠 |
| -- | ----- | ---- | ---- |
| `FEATURE_POLYGON_MODE_LINE` | `Unsupported` | `ProvidedBySameGpu { backend: Vulkan }` | なし |
| `FEATURE_POLYGON_MODE_POINT` | `Unsupported` | `ProvidedBySameGpu { backend: Vulkan }` | なし |
| `FEATURE_CONSERVATIVE_RASTERIZATION` | `Unsupported` | `ProvidedBySameGpu { backend: Vulkan }` | なし |
| `FEATURE_DEPTH_CLIP_CONTROL` | `Unsupported` | `ProvidedBySameGpu { backend: Vulkan }` | なし |
| `FEATURE_DUAL_SOURCE_BLENDING` | `Unsupported` | `ProvidedBySameGpu { backend: Vulkan }` | なし |

表に行の無かった頃は、5 つの鍵は理由 `UnknownFeature` を返していた。段階と根拠は変わらない。

## device に触らない試験

| 試験 | 照らす値 |
| ---- | -------- |
| `raster_blend_feature_tests::the_five_keys_have_one_provided_by_vulkan_row_each` | 5 つの鍵ごとに、表の行が 1 つで、（規則, `source`）が（`CudaRule::ProvidedByVulkan`, `CUDA Driver API reference`） |
| `raster_blend_feature_tests::the_five_keys_are_provided_by_vulkan_for_every_snapshot` | 5 つの鍵 × compute capability 1.0・5.3・7.4・7.5・9.0・99.9 × 属性（不明・偽・真）で、`cuda_capability_of` が上の表の値 |
| `raster_blend_feature_tests::the_five_rows_follow_the_existing_rows` | 表の長さが 17 で、13 行目以降（添字 12 以降）の鍵が上の表の並び |
| `vulkan_only_feature_tests::the_display_timing_key_has_the_only_provided_by_vulkan_row` | `ProvidedByVulkan` の行が 6 つで、鍵が表示の時刻と上の 5 つ（表の並び）。名前は表示の時刻の試験のまま |
| `vulkan_only_feature_tests::only_the_display_timing_key_is_provided_by_vulkan_for_every_snapshot` | 4 つの鍵の一覧で、`ProvidedBySameGpu` を返す鍵が表示の時刻と上の 5 つの 6 つだけ |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::raster_blend_feature_tests
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::vulkan_only_feature
cargo test -p fandhe-silicon-contract --features backend-cuda,test-support --lib backend_cuda::tests
```

1 本目は `3 passed; 0 failed; 0 ignored`。2 本目は `0 failed`。3 本目は能力の表の既存の試験（`keys_without_a_row_are_unlisted`・`table_passes_the_common_checks` を含む）を流し、`0 failed`。

## device の要る試験（2/3）

どれも `#[ignore = "requires a CUDA device"]` が付く。`CudaDeviceProvider::request`（`ComputeOnly`・`ProductIndependent`）で開いた device で、`query_ex` が `Unsupported`・`ProvidedBySameGpu { backend: Vulkan }`・根拠なし、`query` が `Unsupported` であることを照らし、`query: feature=<鍵> level=<段階> reason=<理由> evidence=<根拠>` の 1 行を標準出力に出す。

| 試験 | 鍵 |
| ---- | -- |
| `raster_blend_feature_device_tests::polygon_mode_line_is_provided_by_vulkan_over_the_device` | `FEATURE_POLYGON_MODE_LINE` |
| `raster_blend_feature_device_tests::polygon_mode_point_is_provided_by_vulkan_over_the_device` | `FEATURE_POLYGON_MODE_POINT` |
| `raster_blend_feature_device_tests::conservative_rasterization_is_provided_by_vulkan_over_the_device` | `FEATURE_CONSERVATIVE_RASTERIZATION` |
| `raster_blend_feature_device_tests::depth_clip_control_is_provided_by_vulkan_over_the_device` | `FEATURE_DEPTH_CLIP_CONTROL` |
| `raster_blend_feature_device_tests::dual_source_blending_is_provided_by_vulkan_over_the_device` | `FEATURE_DUAL_SOURCE_BLENDING` |

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::raster_blend_feature_device_tests
```

`0 passed; 0 failed; 5 ignored` になる。

## 完了の条件の確かめ（3/3）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1193。ポインタのみ）。

時点のコミット: `c030f1e3`。`docs/spec` の gitlink は `a4ea366e695df5511521cca2a0a9667062d22102`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | `c030f1e3` の `backend_cuda.rs` の `raster_blend_feature_tests` と `raster_blend_feature_device_tests` に `grep -c` を当てる | 出力 (1) |
| (2) | 試験の名前 | `git grep -n` で 10 個の関数名を 1 つずつ引く（8 個は 1/3 と 2/3 で足した試験、2 個は期待を直した既存の試験） | 出力 (2) |
| (3) | 表の行と値の所在 | `git grep -n` で `CudaRule::ProvidedByVulkan`・`PROVIDED_BY_VULKAN_QUERY`・`CUDA_FEATURE_TABLE` を引く | 出力 (3) |
| (4) | device に触らない試験 | `cargo test -p fandhe-silicon-contract` の 4 つの実行 | 出力 (4) |
| (5) | 依存 | 1/3 と 2/3 の squash の、それぞれの親との差と `make deps-check` の終了コード | 出力 (5) |
| (6) | unsafe | 1/3 と 2/3 の squash の、それぞれの親との差の `grep -c unsafe`、`c030f1e3` の `backend_cuda.rs` の `grep -c unsafe` と個数の試験 | 出力 (6) |
| (7) | CI | 2/3 のマージの後の main の push の run | 出力 (7) |

`c35d4737^` は 1/3 の squash `c35d4737` の親、`c030f1e3^` は 2/3 の squash `c030f1e3` の親。(4) の 4 つの `cargo test` と (5) の `make deps-check` と (6) の個数の試験の `cargo test` は作業木で流した。作業木の `crates/contract/src/backend_cuda.rs` は `c030f1e3` と同じ内容。(4) は `--ignored` を付けずに流し、出力の行を `sort` で並べる。(7) は、`c030f1e3` の push の run が後続の push に取り消されたため、`c030f1e3` を祖先に持つ次の push の run を使う。

出力 (1):

```text
$ git show c030f1e3:crates/contract/src/backend_cuda.rs | awk '/^mod raster_blend_feature_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[test\]'
3
$ git show c030f1e3:crates/contract/src/backend_cuda.rs | awk '/^mod raster_blend_feature_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[ignore'
0
$ git show c030f1e3:crates/contract/src/backend_cuda.rs | awk '/^mod raster_blend_feature_device_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[test\]'
5
$ git show c030f1e3:crates/contract/src/backend_cuda.rs | awk '/^mod raster_blend_feature_device_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[ignore'
5
```

出力 (2):

```text
$ git grep -n "fn the_five_keys_have_one_provided_by_vulkan_row_each(" c030f1e3 -- crates
c030f1e3:crates/contract/src/backend_cuda.rs:19787:    fn the_five_keys_have_one_provided_by_vulkan_row_each() {
$ git grep -n "fn the_five_keys_are_provided_by_vulkan_for_every_snapshot(" c030f1e3 -- crates
c030f1e3:crates/contract/src/backend_cuda.rs:19805:    fn the_five_keys_are_provided_by_vulkan_for_every_snapshot() {
$ git grep -n "fn the_five_rows_follow_the_existing_rows(" c030f1e3 -- crates
c030f1e3:crates/contract/src/backend_cuda.rs:19833:    fn the_five_rows_follow_the_existing_rows() {
$ git grep -n "fn the_display_timing_key_has_the_only_provided_by_vulkan_row(" c030f1e3 -- crates
c030f1e3:crates/contract/src/backend_cuda.rs:18059:    fn the_display_timing_key_has_the_only_provided_by_vulkan_row() {
$ git grep -n "fn only_the_display_timing_key_is_provided_by_vulkan_for_every_snapshot(" c030f1e3 -- crates
c030f1e3:crates/contract/src/backend_cuda.rs:18088:    fn only_the_display_timing_key_is_provided_by_vulkan_for_every_snapshot() {
$ git grep -n "fn polygon_mode_line_is_provided_by_vulkan_over_the_device(" c030f1e3 -- crates
c030f1e3:crates/contract/src/backend_cuda.rs:19880:    fn polygon_mode_line_is_provided_by_vulkan_over_the_device() {
$ git grep -n "fn polygon_mode_point_is_provided_by_vulkan_over_the_device(" c030f1e3 -- crates
c030f1e3:crates/contract/src/backend_cuda.rs:19888:    fn polygon_mode_point_is_provided_by_vulkan_over_the_device() {
$ git grep -n "fn conservative_rasterization_is_provided_by_vulkan_over_the_device(" c030f1e3 -- crates
c030f1e3:crates/contract/src/backend_cuda.rs:19896:    fn conservative_rasterization_is_provided_by_vulkan_over_the_device() {
$ git grep -n "fn depth_clip_control_is_provided_by_vulkan_over_the_device(" c030f1e3 -- crates
c030f1e3:crates/contract/src/backend_cuda.rs:19904:    fn depth_clip_control_is_provided_by_vulkan_over_the_device() {
$ git grep -n "fn dual_source_blending_is_provided_by_vulkan_over_the_device(" c030f1e3 -- crates
c030f1e3:crates/contract/src/backend_cuda.rs:19912:    fn dual_source_blending_is_provided_by_vulkan_over_the_device() {
```

出力 (3):

```text
$ git grep -n "CudaRule::ProvidedByVulkan\|const PROVIDED_BY_VULKAN_QUERY\|static CUDA_FEATURE_TABLE" c030f1e3 -- crates/contract/src/backend_cuda.rs
c030f1e3:crates/contract/src/backend_cuda.rs:873:const PROVIDED_BY_VULKAN_QUERY: CapabilityQuery = CapabilityQuery {
c030f1e3:crates/contract/src/backend_cuda.rs:891:static CUDA_FEATURE_TABLE: [FeatureRow<CudaRule>; 16] = [
c030f1e3:crates/contract/src/backend_cuda.rs:939:        rule: CudaRule::ProvidedByVulkan,
c030f1e3:crates/contract/src/backend_cuda.rs:955:        rule: CudaRule::ProvidedByVulkan,
c030f1e3:crates/contract/src/backend_cuda.rs:960:        rule: CudaRule::ProvidedByVulkan,
c030f1e3:crates/contract/src/backend_cuda.rs:965:        rule: CudaRule::ProvidedByVulkan,
c030f1e3:crates/contract/src/backend_cuda.rs:970:        rule: CudaRule::ProvidedByVulkan,
c030f1e3:crates/contract/src/backend_cuda.rs:975:        rule: CudaRule::ProvidedByVulkan,
c030f1e3:crates/contract/src/backend_cuda.rs:1036:    if *rule == CudaRule::ProvidedByVulkan {
c030f1e3:crates/contract/src/backend_cuda.rs:1044:        CudaRule::ProvidedByVulkan => PROVIDED_BY_VULKAN_QUERY,
c030f1e3:crates/contract/src/backend_cuda.rs:18016:        matches!(rule, CudaRule::NoApi | CudaRule::ProvidedByVulkan)
c030f1e3:crates/contract/src/backend_cuda.rs:18062:            .filter(|row| row.rule == CudaRule::ProvidedByVulkan)
c030f1e3:crates/contract/src/backend_cuda.rs:19796:                vec![(CudaRule::ProvidedByVulkan, "CUDA Driver API reference")],
```

出力 (4):

```text
$ cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::raster_blend_feature_tests 2>&1 | grep -E '^(running|test result:)|\.\.\. ok$' | sort
running 3 tests
test backend_cuda::raster_blend_feature_tests::the_five_keys_are_provided_by_vulkan_for_every_snapshot ... ok
test backend_cuda::raster_blend_feature_tests::the_five_keys_have_one_provided_by_vulkan_row_each ... ok
test backend_cuda::raster_blend_feature_tests::the_five_rows_follow_the_existing_rows ... ok
test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 262 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::raster_blend_feature_device_tests 2>&1 | grep -E '^(running|test result:)|\.\.\. ignored, requires a CUDA device$' | sort
running 5 tests
test backend_cuda::raster_blend_feature_device_tests::conservative_rasterization_is_provided_by_vulkan_over_the_device ... ignored, requires a CUDA device
test backend_cuda::raster_blend_feature_device_tests::depth_clip_control_is_provided_by_vulkan_over_the_device ... ignored, requires a CUDA device
test backend_cuda::raster_blend_feature_device_tests::dual_source_blending_is_provided_by_vulkan_over_the_device ... ignored, requires a CUDA device
test backend_cuda::raster_blend_feature_device_tests::polygon_mode_line_is_provided_by_vulkan_over_the_device ... ignored, requires a CUDA device
test backend_cuda::raster_blend_feature_device_tests::polygon_mode_point_is_provided_by_vulkan_over_the_device ... ignored, requires a CUDA device
test result: ok. 0 passed; 0 failed; 5 ignored; 0 measured; 260 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::vulkan_only_feature 2>&1 | grep -E '^(running|test result:)'
running 10 tests
test result: ok. 6 passed; 0 failed; 4 ignored; 0 measured; 255 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda,test-support --lib backend_cuda::tests 2>&1 | grep -E '^(running|test result:)'
running 70 tests
test result: ok. 70 passed; 0 failed; 0 ignored; 0 measured; 232 filtered out; finished in 0.01s
```

出力 (5):

```text
$ git diff --stat c35d4737^ c35d4737 -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml
$ git diff --stat c030f1e3^ c030f1e3 -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml
$ make deps-check > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (6):

```text
$ git diff -U0 c35d4737^ c35d4737 -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe
0
$ git diff -U0 c030f1e3^ c030f1e3 -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe
0
$ git show c030f1e3:crates/contract/src/backend_cuda.rs | grep -c unsafe
10
$ cargo test -p fandhe-silicon-contract --features backend-cuda --test backend_cuda_unsafe_count 2>&1 | grep -E '^(running|test result:)'
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.11s
```

出力 (7):

```text
$ gh run list --branch main --event push --commit c030f1e3c1655911fa3c3bd1f17017de3c16309d --workflow ci.yml --json databaseId,conclusion --jq '.[]|"\(.databaseId) \(.conclusion)"'
47825748511 cancelled
$ git merge-base --is-ancestor c030f1e3 cfc7ef9a; echo "exit=$?"
exit=0
$ gh run view 47831464461 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
cfc7ef9a20344e5226b52df7f917c00d581f7bb4
make deny (cargo-deny): success
make verify (fmt + clippy + test): success
make verify + build-profiles (macos-latest): success
make verify + build-profiles (macos-latest): success
$ gh run view 47831464461 --json jobs --jq '.jobs[]|select(.name=="make verify (fmt + clippy + test)")|.databaseId'
146671453411
$ gh run view --job 146671453411 --log | grep -oE 'raster_blend_feature_(device_)?tests::[a-z_0-9]+ \.\.\. (ok|ignored, requires a CUDA device)' | sort | uniq -c
      6 raster_blend_feature_device_tests::conservative_rasterization_is_provided_by_vulkan_over_the_device ... ignored, requires a CUDA device
      6 raster_blend_feature_device_tests::depth_clip_control_is_provided_by_vulkan_over_the_device ... ignored, requires a CUDA device
      6 raster_blend_feature_device_tests::dual_source_blending_is_provided_by_vulkan_over_the_device ... ignored, requires a CUDA device
      6 raster_blend_feature_device_tests::polygon_mode_line_is_provided_by_vulkan_over_the_device ... ignored, requires a CUDA device
      6 raster_blend_feature_device_tests::polygon_mode_point_is_provided_by_vulkan_over_the_device ... ignored, requires a CUDA device
      6 raster_blend_feature_tests::the_five_keys_are_provided_by_vulkan_for_every_snapshot ... ok
      6 raster_blend_feature_tests::the_five_keys_have_one_provided_by_vulkan_row_each ... ok
      6 raster_blend_feature_tests::the_five_rows_follow_the_existing_rows ... ok
```

## 段

| 段 | Issue |
| -- | ----- |
| 1/3 | #6489 |
| 2/3 | #6490 |
| 3/3 | #6492 |
