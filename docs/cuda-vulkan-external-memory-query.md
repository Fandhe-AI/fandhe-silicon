# CUDA の背後実装の Vulkan 専用の外部メモリの機能の問合せの値（TASK-1227）の所在と本リポの現状

TASK-1227 の作業のうち、CUDA の背後実装の `Capabilities::query`・`query_ex` が Vulkan 専用の外部メモリの 3 機能に返す値の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1227。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 表の行 | `crates/contract/src/backend_cuda.rs` の `CUDA_FEATURE_TABLE` の 3 行。規則は `CudaRule::NoApi`、`source` は `CUDA Driver API reference` | `grep -n 'CudaRule::NoApi' crates/contract/src/backend_cuda.rs` |
| 返す値 | 同じファイルの `NO_API_QUERY` | 同左 |
| 規則の当て方 | 同じファイルの `evaluate`（`cuda_capability_of` から呼ばれる） | 同左 |
| device に触らない試験 | `backend_cuda.rs` の `vulkan_only_feature_tests` module の 4 本 | 下の「確かめ方」 |
| device の要る試験 | `backend_cuda.rs` の `vulkan_only_feature_device_tests` module の 3 本 | 下の「device の要る試験（2/3）」 |

## 外部メモリの 3 機能の行（1/3）

`cuda_capability_of`（`CudaDevice` の `query`・`query_ex` が呼ぶ）は、次の 3 つの鍵に、device を作る時点で捕捉した compute capability とホストメモリのマップの可否の属性を読まずに答える。

| 鍵 | level | 理由 | 根拠 |
| -- | ----- | ---- | ---- |
| `FEATURE_VULKAN_EXTERNAL_MEMORY_FD` | `Unsupported` | `NoApi` | なし |
| `FEATURE_VULKAN_EXTERNAL_MEMORY_WIN32` | `Unsupported` | `NoApi` | なし |
| `FEATURE_VULKAN_EXTERNAL_MEMORY_DMA_BUF` | `Unsupported` | `NoApi` | なし |

`evaluate` は、compute capability が `MIN_COMPUTE_CAPABILITY`（7.5）より低い device でも、`NoApi` の規則の行に同じ値を返す。`NoApi` のほかの表の 6 行は、鍵と規則が変わらず、7.5 より低い device では `Unsupported`・`NotSupported`・`RuntimeApi` を返す。

### device に触らない試験

| 試験 | 照らす値 |
| ---- | -------- |
| `vulkan_only_feature_tests::the_three_keys_have_no_api_rows` | 3 つの鍵ごとに、表の行が 1 つで、規則が `CudaRule::NoApi` |
| `vulkan_only_feature_tests::the_three_keys_are_no_api_for_every_snapshot` | 3 つの鍵 × compute capability 1.0・5.3・7.4・7.5・9.0・99.9 × 属性（不明・偽・真）で、`cuda_capability_of` が `Unsupported`・`NoApi`・根拠なし |
| `vulkan_only_feature_tests::the_other_six_rows_keep_their_keys_and_rules` | `NoApi` のほかの行の（鍵, 規則）の並びが、`FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX`（7.0 以上）・`FEATURE_SHADER_F16`（5.3 以上）・`FEATURE_SUBGROUP`（5.0 以上）・`FEATURE_SUBGROUP_BARRIER`（7.0 以上）・`FEATURE_SHADER_FLOAT32_ATOMIC`（2.0 以上）・`FEATURE_MAPPABLE_PRIMARY_BUFFERS`（属性） |
| `vulkan_only_feature_tests::the_other_rows_are_not_supported_below_7_5` | `NoApi` のほかの 6 行 × compute capability 1.0・5.3・7.0・7.4 × 属性（不明・偽・真）で、`cuda_capability_of` が `Unsupported`・`NotSupported`・`RuntimeApi` |

### 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::vulkan_only_feature_tests
cargo test -p fandhe-silicon-contract --features backend-cuda,test-support --lib backend_cuda::tests
```

1 本目は `4 passed; 0 failed; 0 ignored` になる。2 本目は能力の表の既存の試験（`keys_without_a_row_are_unlisted`・`table_passes_the_common_checks` を含む）を流し、`0 failed` になる。

## device の要る試験（2/3）

どれも `#[ignore = "requires a CUDA device"]` が付く。`CudaDeviceProvider::request`（`ComputeOnly`・`ProductIndependent`）で開いた device で、`query_ex` が `Unsupported`・`NoApi`・根拠なし、`query` が `Unsupported` であることを照らし、`query: feature=<鍵> level=<段階> reason=<理由> evidence=<根拠>` の 1 行を標準出力に出す。

| 試験 | 鍵 |
| ---- | -- |
| `vulkan_only_feature_device_tests::external_memory_fd_is_no_api_over_the_device` | `FEATURE_VULKAN_EXTERNAL_MEMORY_FD` |
| `vulkan_only_feature_device_tests::external_memory_win32_is_no_api_over_the_device` | `FEATURE_VULKAN_EXTERNAL_MEMORY_WIN32` |
| `vulkan_only_feature_device_tests::external_memory_dma_buf_is_no_api_over_the_device` | `FEATURE_VULKAN_EXTERNAL_MEMORY_DMA_BUF` |

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::vulkan_only_feature_device_tests
```

`0 passed; 0 failed; 3 ignored` になる。

## 完了の条件の確かめ（3/3）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1227。ポインタのみ）。

時点のコミット: `5a5368f7`。`docs/spec` の gitlink は `65e105d83a3d045f75ef0249555130d4ac13f27d`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | `5a5368f7` の `backend_cuda.rs` の `vulkan_only_feature_tests` と `vulkan_only_feature_device_tests` に `grep -c` を当てる | 出力 (1) |
| (2) | 受け手の試験の名前 | `git grep -n` で 7 個の関数名を 1 つずつ引く | 出力 (2) |
| (3) | 表の行と値の所在 | `git grep -n` で `CudaRule::NoApi`・`NO_API_QUERY`・`CUDA_FEATURE_TABLE` を引く | 出力 (3) |
| (4) | device に触らない試験 | `cargo test -p fandhe-silicon-contract` の 3 つの実行 | 出力 (4) |
| (5) | 依存 | 1/3 と 2/3 の squash の、それぞれの親との差と `make deps-check` の終了コード | 出力 (5) |
| (6) | unsafe | 1/3 と 2/3 の squash の、それぞれの親との差の `grep -c unsafe`、`5a5368f7` の `backend_cuda.rs` の `grep -c unsafe` と個数の試験 | 出力 (6) |
| (7) | CI | 2/3 のマージの後の main の push の run | 出力 (7) |

`66ad06c6^` は 1/3 の squash `66ad06c6` の親、`5a5368f7^` は 2/3 の squash `5a5368f7` の親。(4) の 3 つの `cargo test` と (5) の `make deps-check` と (6) の個数の試験の `cargo test` は作業木で流した。(4) は出力の行を `sort` で並べる。

出力 (1):

```text
$ git show 5a5368f7:crates/contract/src/backend_cuda.rs | awk '/^mod vulkan_only_feature_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[test\]'
4
$ git show 5a5368f7:crates/contract/src/backend_cuda.rs | awk '/^mod vulkan_only_feature_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[ignore'
0
$ git show 5a5368f7:crates/contract/src/backend_cuda.rs | awk '/^mod vulkan_only_feature_device_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[test\]'
3
$ git show 5a5368f7:crates/contract/src/backend_cuda.rs | awk '/^mod vulkan_only_feature_device_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[ignore'
3
```

出力 (2):

```text
$ git grep -n "fn the_three_keys_have_no_api_rows(" 5a5368f7 -- crates
5a5368f7:crates/contract/src/backend_cuda.rs:14729:    fn the_three_keys_have_no_api_rows() {
$ git grep -n "fn the_three_keys_are_no_api_for_every_snapshot(" 5a5368f7 -- crates
5a5368f7:crates/contract/src/backend_cuda.rs:14742:    fn the_three_keys_are_no_api_for_every_snapshot() {
$ git grep -n "fn the_other_six_rows_keep_their_keys_and_rules(" 5a5368f7 -- crates
5a5368f7:crates/contract/src/backend_cuda.rs:14767:    fn the_other_six_rows_keep_their_keys_and_rules() {
$ git grep -n "fn the_other_rows_are_not_supported_below_7_5(" 5a5368f7 -- crates
5a5368f7:crates/contract/src/backend_cuda.rs:14804:    fn the_other_rows_are_not_supported_below_7_5() {
$ git grep -n "fn external_memory_fd_is_no_api_over_the_device(" 5a5368f7 -- crates
5a5368f7:crates/contract/src/backend_cuda.rs:14870:    fn external_memory_fd_is_no_api_over_the_device() {
$ git grep -n "fn external_memory_win32_is_no_api_over_the_device(" 5a5368f7 -- crates
5a5368f7:crates/contract/src/backend_cuda.rs:14878:    fn external_memory_win32_is_no_api_over_the_device() {
$ git grep -n "fn external_memory_dma_buf_is_no_api_over_the_device(" 5a5368f7 -- crates
5a5368f7:crates/contract/src/backend_cuda.rs:14886:    fn external_memory_dma_buf_is_no_api_over_the_device() {
```

出力 (3):

```text
$ git grep -n "CudaRule::NoApi\|const NO_API_QUERY\|static CUDA_FEATURE_TABLE" 5a5368f7 -- crates/contract/src/backend_cuda.rs
5a5368f7:crates/contract/src/backend_cuda.rs:802:const NO_API_QUERY: CapabilityQuery = CapabilityQuery {
5a5368f7:crates/contract/src/backend_cuda.rs:809:static CUDA_FEATURE_TABLE: [FeatureRow<CudaRule>; 9] = [
5a5368f7:crates/contract/src/backend_cuda.rs:842:        rule: CudaRule::NoApi,
5a5368f7:crates/contract/src/backend_cuda.rs:847:        rule: CudaRule::NoApi,
5a5368f7:crates/contract/src/backend_cuda.rs:852:        rule: CudaRule::NoApi,
5a5368f7:crates/contract/src/backend_cuda.rs:886:    if *rule == CudaRule::NoApi {
5a5368f7:crates/contract/src/backend_cuda.rs:893:        CudaRule::NoApi => NO_API_QUERY,
5a5368f7:crates/contract/src/backend_cuda.rs:14736:            assert_eq!(rows, vec![CudaRule::NoApi], "{key:?}");
5a5368f7:crates/contract/src/backend_cuda.rs:14770:            .filter(|row| row.rule != CudaRule::NoApi)
5a5368f7:crates/contract/src/backend_cuda.rs:14812:            .filter(|row| row.rule != CudaRule::NoApi)
```

出力 (4):

```text
$ cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::vulkan_only_feature_tests 2>&1 | grep -E '^(running|test result:)|(the_three_keys_have_no_api_rows|the_three_keys_are_no_api_for_every_snapshot|the_other_six_rows_keep_their_keys_and_rules|the_other_rows_are_not_supported_below_7_5) \.\.\. ok$' | sort
running 4 tests
test backend_cuda::vulkan_only_feature_tests::the_other_rows_are_not_supported_below_7_5 ... ok
test backend_cuda::vulkan_only_feature_tests::the_other_six_rows_keep_their_keys_and_rules ... ok
test backend_cuda::vulkan_only_feature_tests::the_three_keys_are_no_api_for_every_snapshot ... ok
test backend_cuda::vulkan_only_feature_tests::the_three_keys_have_no_api_rows ... ok
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 180 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::vulkan_only_feature_device_tests 2>&1 | grep -E '^(running|test result:)|\.\.\. ignored, requires a CUDA device$' | sort
running 3 tests
test backend_cuda::vulkan_only_feature_device_tests::external_memory_dma_buf_is_no_api_over_the_device ... ignored, requires a CUDA device
test backend_cuda::vulkan_only_feature_device_tests::external_memory_fd_is_no_api_over_the_device ... ignored, requires a CUDA device
test backend_cuda::vulkan_only_feature_device_tests::external_memory_win32_is_no_api_over_the_device ... ignored, requires a CUDA device
test result: ok. 0 passed; 0 failed; 3 ignored; 0 measured; 181 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda,test-support --lib backend_cuda::tests 2>&1 | grep -E '^(running|test result:)'
running 66 tests
test result: ok. 66 passed; 0 failed; 0 ignored; 0 measured; 119 filtered out; finished in 0.00s
```

出力 (5):

```text
$ git diff --stat 66ad06c6^ 66ad06c6 -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml
$ git diff --stat 5a5368f7^ 5a5368f7 -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml
$ make deps-check > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (6):

```text
$ git diff -U0 66ad06c6^ 66ad06c6 -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe
0
$ git diff -U0 5a5368f7^ 5a5368f7 -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe
0
$ git show 5a5368f7:crates/contract/src/backend_cuda.rs | grep -c unsafe
10
$ cargo test -p fandhe-silicon-contract --features backend-cuda --test backend_cuda_unsafe_count 2>&1 | grep -E '^(running|test result:)'
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.06s
```

出力 (7):

```text
$ gh run list --branch main --event push --commit 5a5368f7963745886124b98f51776cbc34ad457d --workflow ci.yml --json databaseId --jq '.[].databaseId'
46696568275
$ gh run view 46696568275 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
5a5368f7963745886124b98f51776cbc34ad457d
make verify (fmt + clippy + test): success
make deny (cargo-deny): success
make verify + build-profiles (macos-latest): success
$ gh run view 46696568275 --json jobs --jq '.jobs[]|select(.name=="make verify (fmt + clippy + test)")|.databaseId'
142818098115
$ gh run view 46696568275 --job 142818098115 --log | grep -oE 'test [a-z_:]*(external_memory_fd_is_no_api_over_the_device|external_memory_win32_is_no_api_over_the_device|external_memory_dma_buf_is_no_api_over_the_device) \.\.\. (ok|ignored, requires a CUDA device)' | sort | uniq -c
      6 test backend_cuda::vulkan_only_feature_device_tests::external_memory_dma_buf_is_no_api_over_the_device ... ignored, requires a CUDA device
      6 test backend_cuda::vulkan_only_feature_device_tests::external_memory_fd_is_no_api_over_the_device ... ignored, requires a CUDA device
      6 test backend_cuda::vulkan_only_feature_device_tests::external_memory_win32_is_no_api_over_the_device ... ignored, requires a CUDA device
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | 外部メモリの 3 機能に NoApi の行を足す | #14492 |
| 2/3 | 外部メモリの 3 機能の device の要る試験を足す | #14494 |
| 3/3 | 完了の条件の確かめ | #14495 |

## 今の値の補い（base 1f797625）

記録時点の表と既存の節は書き換えない。以下は base `1f797625` に資料を根拠にする `FEATURE_IMMEDIATES` の行を足した後の今の値（TASK-146。[cuda-vendor-table-query](cuda-vendor-table-query.md)）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「device に触らない試験」の `the_other_six_rows_keep_their_keys_and_rules` | 6 行 → `FEATURE_IMMEDIATES` を足した 7 行を照らし、試験の名前は `the_other_seven_rows_keep_their_keys_and_rules` | `grep -n 'fn the_other_seven_rows_keep_their_keys_and_rules' crates/contract/src/backend_cuda.rs` |
| 同じ表の `the_other_rows_are_not_supported_below_7_5` と、「外部メモリの 3 機能の行（1/3）」の「`NoApi` のほかの表の 6 行」 | 6 行 → 7 行（7.5 より低い device で `Unsupported`・`NotSupported`・`RuntimeApi` を返すのは同じ） | `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::vulkan_only_feature_tests` |

## 表示の時刻の行

`cuda_capability_of` は、次の鍵にも、捕捉した compute capability と属性を読まずに答える。feature `graphics` の有無でも値は変わらない。

| 鍵 | level | 理由 | 根拠 |
| -- | ----- | ---- | ---- |
| `FEATURE_VULKAN_GOOGLE_DISPLAY_TIMING` | `Unsupported` | `ProvidedBySameGpu { backend: BackendKind::Vulkan }` | なし |

表の行は `CUDA_FEATURE_TABLE` の 1 行で、規則は `CudaRule::ProvidedByVulkan`、返す値は `PROVIDED_BY_VULKAN_QUERY`。外部メモリの 3 機能は `NoApi` のまま。
理由の値 `ProvidedBySameGpu` は `crates/core/src/error.rs` の `UnsupportedReason` にある（[contract-error-types](contract-error-types.md)）。

### 表示の時刻の試験

| 試験 | 照らす値 |
| ---- | -------- |
| `vulkan_only_feature_tests::the_display_timing_key_has_the_only_provided_by_vulkan_row` | `CudaRule::ProvidedByVulkan` の行が 6 つで、鍵が表の並びで `FEATURE_VULKAN_GOOGLE_DISPLAY_TIMING` と 5 つのラスタライズ・ブレンドの鍵（[cuda-raster-blend-feature-query](cuda-raster-blend-feature-query.md)）。表示の時刻の鍵の行は 1 つ |
| `vulkan_only_feature_tests::only_the_display_timing_key_is_provided_by_vulkan_for_every_snapshot` | 4 つの鍵の一覧（機能・downlevel・上限・テクスチャの形式）× compute capability 1.0・5.3・7.4・7.5・9.0・99.9 × 属性（不明・偽・真）で、`ProvidedBySameGpu` を返す鍵が表示の時刻と 5 つのラスタライズ・ブレンドの鍵の 6 つだけで、値が上の表のとおり |
| `vulkan_only_feature_device_tests::google_display_timing_is_provided_by_vulkan_over_the_device` | device の要る試験（`#[ignore = "requires a CUDA device"]`）。開いた device の `query_ex` が上の表のとおりで、`query` が `Unsupported`。`query:` の 1 行を標準出力に出す |

### 表示の時刻の確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::vulkan_only_feature
```

`6 passed; 0 failed; 4 ignored` になる。

## 今の値の補い（base 1dcd7241）

記録時点の表と既存の節は書き換えない。以下は base `1dcd7241` に非対応の理由の値 `ProvidedBySameGpu` を足した後の今の値（TASK-1227。[contract-error-types](contract-error-types.md)）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「所在」の device に触らない試験と device の要る試験 | 4 本・3 本 → 6 本・4 本 | `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::vulkan_only_feature` |
| 「`NoApi` のほかの表の」で始まる行（`the_other_seven_rows_keep_their_keys_and_rules`・`the_other_rows_are_not_supported_below_7_5`） | `NoApi` のほかの 7 行 → `NoApi`・`ProvidedByVulkan` のほかの 7 行（鍵と規則は同じ） | `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::vulkan_only_feature_tests` |
| device の要る試験の共通の関数 | `assert_no_api_over_the_device` → 理由を引数で受ける `assert_unsupported_over_the_device`。外部メモリの 3 本が照らす値は同じ | `grep -n 'fn assert_unsupported_over_the_device' crates/contract/src/backend_cuda.rs` |

## 今の値の補い（base 6b71d17e）

記録時点の表と既存の節は書き換えない。以下は base `6b71d17e` で、能力の表に `FEATURE_SUBGROUP_VERTEX` の行がある今の値（[cuda-subgroup-feature-query](cuda-subgroup-feature-query.md)）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「`NoApi` のほかの表の」で始まる行（`the_other_seven_rows_keep_their_keys_and_rules`・`the_other_rows_are_not_supported_below_7_5`） | `NoApi`・`ProvidedByVulkan` のほかの 7 行 → 8 行（`FEATURE_SUBGROUP_VERTEX` を含む。鍵と規則は上の表のとおり。試験の名前は `seven` のまま） | `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::vulkan_only_feature_tests` |

## 今の値の補い（base ef3fa140）

記録時点の表と既存の節は書き換えない。以下は base `ef3fa140` で、能力の表に `FEATURE_MEMORY_DECORATION_COHERENT` の `CudaRule::NoApi` の行がある今の値（TASK-1170。[cuda-shader-misc-feature-query](cuda-shader-misc-feature-query.md)）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「所在」の「表の行」の「`CudaRule::NoApi` の 3 行」 | `CudaRule::NoApi` の行は 3 行 → 4 行（外部メモリの 3 鍵の行は 3 行のまま。残る 1 行は `FEATURE_MEMORY_DECORATION_COHERENT`） | `grep -c 'rule: CudaRule::NoApi' crates/contract/src/backend_cuda.rs` |
