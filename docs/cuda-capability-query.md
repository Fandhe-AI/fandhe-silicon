# CUDA の背後実装の能力の問合せ（TASK-175）の所在と本リポの現状

TASK-175 の作業のうち、CUDA の背後実装の `Capabilities::query`・`query_ex` が答える能力の表と問合せの所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-175。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装 | `crates/contract/src/backend_cuda.rs` の 1 ファイル | `crates/contract/src/backend_cuda.rs` |
| 部品 | `CapabilitySnapshot`・`CudaRule`・`MIN_COMPUTE_CAPABILITY`・`CUDA_FEATURE_TABLE`・`cuda_capability_of` | `grep -n 'CapabilitySnapshot\|CUDA_FEATURE_TABLE\|cuda_capability_of' crates/contract/src/backend_cuda.rs` |
| cfg | feature `backend-cuda` かつ `not(target_arch = "wasm32")` | `crates/contract/src/lib.rs` |
| 試験 | 同じファイルの `tests` module。device に触らない | `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda` |

device に触る試験は `crates/contract/tests/backend_cuda_capability.rs`（feature `backend-cuda`・`test-support`、`#[ignore]` 付き。下の 3/4 の節）。

## 能力の表と問合せ（1/4）

device を作る時点（`request`）で、compute capability とホストメモリのマップの可否の属性（`CU_DEVICE_ATTRIBUTE_CAN_MAP_HOST_MEMORY`）を 1 回だけ捕捉する。
`query`・`query_ex` は捕捉した値・能力の表・`request` の中の probe の結果から答え、下位の API を呼ばない。属性の読み取りの失敗は `request` を失敗させない。

表は次の 6 行:

| 鍵 | 規則 | `source` |
| -- | ---- | -------- |
| `FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX` | compute capability 7.0 以上 | CUDA C++ Programming Guide: Warp Matrix Functions |
| `FEATURE_SHADER_F16` | 5.3 以上 | CUDA C++ Programming Guide: Feature Support per Compute Capability |
| `FEATURE_SUBGROUP` | 5.0 以上 | CUDA C++ Programming Guide: Warp Shuffle Functions |
| `FEATURE_SUBGROUP_BARRIER` | 7.0 以上 | CUDA C++ Programming Guide: Independent Thread Scheduling |
| `FEATURE_SHADER_FLOAT32_ATOMIC` | 2.0 以上 | CUDA C++ Programming Guide: atomicAdd() |
| `FEATURE_MAPPABLE_PRIMARY_BUFFERS` | 属性の値 | CUDA Driver API: CU_DEVICE_ATTRIBUTE_CAN_MAP_HOST_MEMORY |

`FEATURE_MAPPABLE_PRIMARY_BUFFERS` が `S2` の device では、バッファの対応付けの 4 つの操作を使える。`S0` と `Unsupported` の device では、4 つとも `Unsupported` を返す（[buffer-map-ports](buffer-map-ports.md)）。

返す値:

| 入力 | level | 理由 | 根拠 |
| ---- | ----- | ---- | ---- |
| compute capability が `MIN_COMPUTE_CAPABILITY`（7.5）より低い（どの行も。属性の読み取りの結果によらない） | `Unsupported` | `NotSupported` | `RuntimeApi` |
| 閾値の行で、下限以上 | `S2` | なし | `RuntimeApi` |
| 閾値の行で、下限未満 | `Unsupported` | `NotSupported` | `RuntimeApi` |
| 属性の値が 1 | `S2` | なし | `RuntimeApi` |
| 属性の値が 0 | `Unsupported` | `NotSupported` | `RuntimeApi` |
| 属性の値が 1・0 以外、または読み取りの失敗 | `S0` | なし | なし |
| 表に行の無い鍵 | `Unsupported` | `UnknownFeature` | なし（core の `UNLISTED_FEATURE_QUERY`） |

`cuda_capability_of`（表）には `S3` 以上を返す分岐は無い。device の `query`・`query_ex` は登録の 3 鍵で probe が通ったときだけ `S3` を返す（[cuda-capability-probe](cuda-capability-probe.md)）。

試験（device に触らない）:

| 試験 | 確かめること |
| ---- | ------------ |
| `threshold_rows_follow_the_compute_capability` | 閾値の 5 行が 7.5・9.0 で `S2`、7.4 で `Unsupported` |
| `a_rule_below_its_threshold_is_not_supported` | 8.0 以上の規則が 7.5 で `Unsupported`、8.0 で `S2` |
| `mappable_follows_the_attribute_and_is_s0_when_unread` | 属性の 1・0・読み取りの失敗・ほかの値の写しと、7.4 では属性が不明でも `Unsupported` |

確かめ方: `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda`

## 能力の表の共通の規則の検査（2/4）

device に触らない試験で、同じファイルの `tests` module にある。

| 試験 | 入力 | 確かめること |
| ---- | ---- | ------------ |
| `no_key_returns_s3_or_above` | 鍵の一覧のすべての鍵 × compute capability 1.0・5.3・7.4・7.5・9.0・99.9 × 属性（不明・偽・真） | level が `S0`・`S2`・`Unsupported` のどれか |
| `keys_without_a_row_are_unlisted` | 表に行の無い鍵 | `UNLISTED_FEATURE_QUERY` と等しい |
| `table_passes_the_common_checks` | 表と鍵の一覧。5.3・7.4・7.5・9.0 × 属性 3 つ | 表の鍵が一覧にあり重ならない（`check_table_keys`）。一覧のすべての鍵の値が共通の規則を通る（`check_table_queries`） |

`table_passes_the_common_checks` は feature `test-support` を付けたときだけコンパイル・実行される。付けないときは 2 本が走る。

確かめ方: `cargo test -p fandhe-silicon-contract --features backend-cuda,test-support --lib backend_cuda`

## device の要る試験（3/4）

`crates/contract/tests/backend_cuda_capability.rs` に置く。`required-features` は `backend-cuda` と `test-support`。
どの試験も `#[ignore]` 付きで、既定では流れない。2 本は `requires a CUDA device`、`probe_rows_return_s3_when_the_probe_passes` は NVRTC が使え compute capability 7.5 以上の device を要る（`requires a CUDA device with NVRTC and compute capability 7.5 or later`）。

| 試験 | 確かめること |
| ---- | ------------ |
| `rows_follow_the_compute_capability_and_the_attribute` | 閾値の 5 鍵が、`adapter_name` から読んだ compute capability が 7.5 以上なら、`FEATURE_SUBGROUP`・`FEATURE_SUBGROUP_BARRIER`・`FEATURE_SHADER_FLOAT32_ATOMIC` は `S3`・理由なし・`ProbeCompile`（NVRTC が読める device）か、NVRTC が使えない環境の `S2`・`RuntimeApi`、`FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX`・`FEATURE_SHADER_F16` は `S2`。未満ならどれも `Unsupported`。`S2` と `Unsupported` の根拠は `RuntimeApi`。`FEATURE_MAPPABLE_PRIMARY_BUFFERS` は「`S2`・理由なし」か「`Unsupported`・`NotSupported`」のどちらかで、根拠は `RuntimeApi`。ホストメモリ属性の取得に失敗した device では、この鍵だけ `S0`（理由・根拠なし）も許容する |
| `probe_rows_return_s3_when_the_probe_passes` | NVRTC が使え compute capability 7.5 以上の device で、`FEATURE_SUBGROUP`・`FEATURE_SUBGROUP_BARRIER`・`FEATURE_SHADER_FLOAT32_ATOMIC` の `query_ex` が `S3`・`ProbeCompile` の値で、`query` も `S3`。probe が通らない環境では `S2` のままなので失敗する |
| `every_key_passes_the_common_rules_without_s0` | 鍵の一覧のすべての鍵で `check_query_ex` が通り、`query` と `query_ex` の level が等しく、level が `S0` でない。鍵ごとに 1 行を標準出力に出す |

確かめ方（device を使わない）: `cargo test -p fandhe-silicon-contract --features backend-cuda,test-support --test backend_cuda_capability` が `0 passed; 0 failed; 3 ignored` で終わること。

## 完了の条件の確かめ（4/4）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-175。ポインタのみ）。

時点のコミット: `49185a2`
`docs/spec` の gitlink: `f50c86bf8919b4ee68e62948491886fb25c9ae12`（`git ls-tree origin/main docs/spec`）

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | `query`・`query_ex` が捕捉した値と表から答える | `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda`（`threshold_rows_follow_the_compute_capability`・`a_rule_below_its_threshold_is_not_supported`・`mappable_follows_the_attribute_and_is_s0_when_unread` を含む） | 44 passed; 0 failed; 11 ignored、終了コード 0 |
| 2 | 属性の読み取りの失敗で `S0`、真で `S2`・偽で `Unsupported` | 同じコマンドの `backend_cuda::tests::mappable_follows_the_attribute_and_is_s0_when_unread` | `ok` |
| 3 | `S3` 以上を返さない | 同じコマンドの `backend_cuda::tests::no_key_returns_s3_or_above`、`grep -c 'CapabilityLevel::S[3-6]' crates/contract/src/backend_cuda.rs` | `ok`、grep の件数 0 |
| 4 | 共通の規則の検査を表が通る | `cargo test -p fandhe-silicon-contract --features backend-cuda,test-support --lib backend_cuda`（`table_passes_the_common_checks` を含む） | 45 passed; 0 failed; 11 ignored、終了コード 0 |
| 5 | device の要る試験の宣言 | `cargo test -p fandhe-silicon-contract --features backend-cuda,test-support --test backend_cuda_capability` | 0 passed; 0 failed; 2 ignored、終了コード 0 |
| 6 | unsafe・依存 | `cargo test -p fandhe-silicon-contract --test backend_cuda_unsafe_count`、`git diff 8e32db0 origin/main --stat -- Cargo.toml crates/contract/Cargo.toml Cargo.lock deps-approved.toml`、`make deps-check`、`grep -c '^\[\[approval\]\]' deps-approved.toml` | 1 passed、差分は `crates/contract/Cargo.toml` の 4 行（`[[test]]` の 1 ブロック）だけ、`deps-check` は終了コード 0、件数 5 |
| 7 | 公開 API | `make public-api-check`、`make public-api-sdk-check`、`make public-name-check` | 3 つとも終了コード 0。`wgpu_type_refs_total=0`、`sdk_type_refs_total=0`、`name_hits_total=0` |
| 8 | CI で流れる場所 | `grep -n 'all-features' scripts/verify.sh`、`grep -n 'backend-cuda' scripts/build-profiles.sh`、`gh run view 42495199336 --json conclusion,headSha,jobs`（main の push の run） | `verify.sh` が `cargo test --workspace --all-features` を流す。`build-profiles.sh` に `backend-cuda`・`backend-cuda,test-support` の組がある。conclusion success、headSha `49185a2513f3ac9e2299c3ad9eaa3463b84ba558`、`make verify (fmt + clippy + test)` success、`make verify + build-profiles (macos-latest)` success、`make deny (cargo-deny)` success |

(1)・(2)・(3) の出力。

```text
running 55 tests
test backend_cuda::tests::a_rule_below_its_threshold_is_not_supported ... ok
test backend_cuda::tests::no_key_returns_s3_or_above ... ok
test backend_cuda::tests::mappable_follows_the_attribute_and_is_s0_when_unread ... ok
test backend_cuda::tests::threshold_rows_follow_the_compute_capability ... ok
test result: ok. 44 passed; 0 failed; 11 ignored; 0 measured; 13 filtered out; finished in 0.00s
```

(4) の出力。

```text
running 56 tests
test backend_cuda::tests::no_key_returns_s3_or_above ... ok
test backend_cuda::tests::table_passes_the_common_checks ... ok
test result: ok. 45 passed; 0 failed; 11 ignored; 0 measured; 13 filtered out; finished in 0.00s
```

(5) の出力。

```text
running 2 tests
test result: ok. 0 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

(6) の出力。

```text
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
[deps-check.sh] ok: all dependency requirements are pinned to =x.y.z and match deps-approved.toml
5
```

(7) の出力。

```text
record: commit=49185a2513f3ac9e2299c3ad9eaa3463b84ba558 documents=10 public_items_total=16071 wgpu_type_refs_total=0 wgpu_other_refs_total=0
record: commit=49185a2513f3ac9e2299c3ad9eaa3463b84ba558 documents=10 public_items_total=13838 sdk_type_refs_total=0 sdk_other_refs_total=0 common_declared_deps=0 common_chip_deps=0
record: commit=49185a2513f3ac9e2299c3ad9eaa3463b84ba558 documents=10 public_items_total=13838 name_hits_total=0 sources=1 source_hits_total=0 field_specs=1 field_hits_total=0
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/4 | 能力の判定の材料を捕捉して能力の表から問合せに答える | #3762 |
| 2/4 | 能力の表を共通の規則の検査に通す試験を足す | #3763 |
| 3/4 | device の要る能力の問合せの試験を ignore 付きで足す | #3764 |
| 4/4 | 完了の条件の確かめ | #3765 |

## 今の値の補い（base 1417dc5）

記録時点の表と既存の節は書き換えない。以下は base `1417dc5` で観測した今の値（実行環境は GPU なしの Linux）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「完了の条件の確かめ（4/4）」の (1)〜(3) の出力（`--features backend-cuda --lib backend_cuda`） | `running 55 tests`・`44 passed; 0 failed; 11 ignored; 0 measured; 13 filtered out` → `running 61 tests`・`50 passed; 0 failed; 11 ignored; 0 measured; 13 filtered out` | `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda` |
| (4) の行と出力（`--features backend-cuda,test-support --lib backend_cuda`） | `running 56 tests`・`45 passed; 0 failed; 11 ignored; 0 measured; 13 filtered out` → `running 62 tests`・`51 passed; 0 failed; 11 ignored; 0 measured; 13 filtered out` | `cargo test -p fandhe-silicon-contract --features backend-cuda,test-support --lib backend_cuda` |

## 今の値の補い（base 70ab958）

記録時点の表と既存の節は書き換えない。以下は base `70ab958` で観測した今の値（実行環境は GPU なしの Linux）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「完了の条件の確かめ（4/4）」の (1)〜(3) の出力（`--features backend-cuda --lib backend_cuda`） | `running 61 tests`・`50 passed; 0 failed; 11 ignored` → `running 76 tests`・`57 passed; 0 failed; 19 ignored; 0 measured; 13 filtered out` | `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda` |
| (4) の行と出力（`--features backend-cuda,test-support --lib backend_cuda`） | `running 62 tests`・`51 passed; 0 failed; 11 ignored` → `running 77 tests`・`58 passed; 0 failed; 19 ignored; 0 measured; 13 filtered out` | `cargo test -p fandhe-silicon-contract --features backend-cuda,test-support --lib backend_cuda` |

## 今の値の補い（base 2de25555）

記録時点の表と既存の節は書き換えない。以下は base `2de25555` に能力の表の `NoApi` の規則の 3 行を足した後の今の値（TASK-1227。[cuda-vulkan-external-memory-query](cuda-vulkan-external-memory-query.md)）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「能力の表と問合せ（1/4）」の「表は次の 6 行」 | 6 行 → 9 行（`FEATURE_VULKAN_EXTERNAL_MEMORY_FD`・`FEATURE_VULKAN_EXTERNAL_MEMORY_WIN32`・`FEATURE_VULKAN_EXTERNAL_MEMORY_DMA_BUF` の 3 行を足した。規則は `CudaRule::NoApi`、`source` は `CUDA Driver API reference`） | `grep -n 'static CUDA_FEATURE_TABLE' crates/contract/src/backend_cuda.rs` |
| 同じ節の「返す値」の表の 1 行目（`MIN_COMPUTE_CAPABILITY` より低い。どの行も） | どの行も → `NoApi` の規則の行を除く行。`NoApi` の規則の行は、compute capability と属性の捕捉によらず `Unsupported`・`NoApi`・根拠なし | `grep -n 'CudaRule::NoApi =>' crates/contract/src/backend_cuda.rs` |

## 今の値の補い（base 1f797625）

記録時点の表と既存の節は書き換えない。以下は base `1f797625` に資料を根拠にする `FEATURE_IMMEDIATES` の行を足した後の今の値（TASK-146。[cuda-vendor-table-query](cuda-vendor-table-query.md)）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「能力の表と問合せ（1/4）」の「表は次の 6 行」 | 9 行 → 10 行（`FEATURE_IMMEDIATES` の 1 行を足した。規則は `CudaRule::VendorTable`、`source` は `CUDA C++ Programming Guide 12.6: 14.5.10.3 Function Parameters`） | `grep -n 'static CUDA_FEATURE_TABLE' crates/contract/src/backend_cuda.rs` |
| 同じ節の「返す値」の表 | `VendorTable` の規則の行は、compute capability が `MIN_COMPUTE_CAPABILITY`（7.5）以上なら `S1`・理由なし・`StaticVendorTable`。7.5 より低ければ、表の 1 行目の値のまま | `grep -n 'CudaRule::VendorTable(_) =>' crates/contract/src/backend_cuda.rs` |
| 「能力の表の共通の規則の検査（2/4）」の `no_key_returns_s3_or_above` | level が `S0`・`S2`・`Unsupported` のどれか → `S0`・`S1`・`S2`・`Unsupported` のどれか | `grep -n -A 16 'fn no_key_returns_s3_or_above' crates/contract/src/backend_cuda.rs` |

## 今の値の補い（base 1dcd7241）

記録時点の表と既存の節は書き換えない。以下は base `1dcd7241` に非対応の理由の値 `ProvidedBySameGpu` を足した後の今の値（TASK-1227。[cuda-vulkan-external-memory-query](cuda-vulkan-external-memory-query.md)）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「能力の表と問合せ（1/4）」の「表は次の 6 行」 | 10 行 → 11 行（`FEATURE_VULKAN_GOOGLE_DISPLAY_TIMING` の 1 行を足した。規則は `CudaRule::ProvidedByVulkan`、`source` は `CUDA Driver API reference`） | `grep -n 'static CUDA_FEATURE_TABLE' crates/contract/src/backend_cuda.rs` |
| 同じ節の「返す値」の表 | `ProvidedByVulkan` の規則の行は、compute capability と属性の捕捉によらず `Unsupported`・`ProvidedBySameGpu { backend: Vulkan }`・根拠なし。表の 1 行目（`MIN_COMPUTE_CAPABILITY` より低い）は、`NoApi` と `ProvidedByVulkan` の規則の行を除く | `grep -n 'CudaRule::ProvidedByVulkan =>' crates/contract/src/backend_cuda.rs` |

## 今の値の補い（base 70e0edd8）

記録時点の表と既存の節は書き換えない。以下は base `70e0edd8` に能力の表の `ProvidedByVulkan` の規則の 5 行を足した後の今の値（TASK-1193。[cuda-raster-blend-feature-query](cuda-raster-blend-feature-query.md)）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「能力の表と問合せ（1/4）」の「表は次の 6 行」 | 11 行 → 16 行（`FEATURE_POLYGON_MODE_LINE`・`FEATURE_POLYGON_MODE_POINT`・`FEATURE_CONSERVATIVE_RASTERIZATION`・`FEATURE_DEPTH_CLIP_CONTROL`・`FEATURE_DUAL_SOURCE_BLENDING` の 5 行を足した。規則は `CudaRule::ProvidedByVulkan`、`source` は `CUDA Driver API reference`） | `grep -n 'static CUDA_FEATURE_TABLE' crates/contract/src/backend_cuda.rs` |
| 同じ節の「表に行の無い鍵」 | 5 つの鍵は行のある鍵になり、理由が `UnknownFeature` → `ProvidedBySameGpu { backend: Vulkan }` | `grep -n 'FEATURE_POLYGON_MODE_LINE' crates/contract/src/backend_cuda.rs` |

## 今の値の補い（base 0619894）

記録時点の表と既存の節は書き換えない。以下は base `0619894` で観測した今の値（実行環境は GPU なしの Linux）。TASK-155・TASK-184 の追加分を含む（[cuda-capability-probe](cuda-capability-probe.md)）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「device の要る試験（3/4）」の試験の表と `#[ignore]` の本数 | 3 本 → 5 本（`unregistered_keys_do_not_return_s3_over_the_device`・`webgpu_ports_return_the_unsupported_value_over_the_device` を足した。どちらも `requires a CUDA device`） | `grep -c '^#\[ignore' crates/contract/tests/backend_cuda_capability.rs` |
| 同じ節の確かめ方の出力 | `0 passed; 0 failed; 3 ignored` → `0 passed; 0 failed; 5 ignored` | `cargo test -p fandhe-silicon-contract --features backend-cuda,test-support --test backend_cuda_capability` |
| 「完了の条件の確かめ（4/4）」の (5) の出力 | `0 passed; 0 failed; 2 ignored` → `0 passed; 0 failed; 5 ignored` | 同上 |
| 「完了の条件の確かめ（4/4）」の (1)〜(3) の出力（`--features backend-cuda --lib backend_cuda`） | `running 76 tests`・`57 passed; 0 failed; 19 ignored` → `running 319 tests`・`248 passed; 0 failed; 71 ignored; 0 measured; 13 filtered out`（`probe_device_tests` の `#[ignore]` 5 本を含む） | `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda` |
| (4) の行と出力（`--features backend-cuda,test-support --lib backend_cuda`） | `running 77 tests`・`58 passed; 0 failed; 19 ignored` → `running 323 tests`・`252 passed; 0 failed; 71 ignored; 0 measured; 48 filtered out` | `cargo test -p fandhe-silicon-contract --features backend-cuda,test-support --lib backend_cuda` |

## 今の値の補い（base 743844ce）

記録時点の表と既存の節は書き換えない。以下は base `743844ce` で、能力の表に `FEATURE_SUBGROUP_VERTEX` の行がある今の値（TASK-1135。[cuda-subgroup-feature-query](cuda-subgroup-feature-query.md)）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「能力の表と問合せ（1/4）」の「表は次の 6 行」 | 16 行 → 17 行（`FEATURE_SUBGROUP_VERTEX` の 1 行が `FEATURE_SUBGROUP_BARRIER` の行の次にある。規則は 5.0 以上、`source` は `CUDA C++ Programming Guide: Warp Shuffle Functions`） | `grep -n 'static CUDA_FEATURE_TABLE\|FEATURE_SUBGROUP_VERTEX,' crates/contract/src/backend_cuda.rs` |
| 同じ節の「表に行の無い鍵」 | `FEATURE_SUBGROUP_VERTEX` は行のある鍵になり、`Unsupported`・`UnknownFeature`・根拠なし → 7.5 以上で `S2`・理由なし・`RuntimeApi`、7.5 より低いと `Unsupported`・`NotSupported`・`RuntimeApi` | `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::subgroup_vertex_feature_tests` |
| 同じ節の「登録の 3 鍵」 | 登録の表は 3 行のまま。`FEATURE_SUBGROUP_VERTEX` は登録の表に無く、probe が全部通っても `S2` | `grep -n 'const CUDA_PROBE_TABLE' crates/contract/src/backend_cuda.rs` |

## 今の値の補い（base f7f6efc4）

記録時点の表と既存の節は書き換えない。以下は base `f7f6efc4` で、能力の表に shader-misc の 6 機能の行がある今の値（TASK-1170。[cuda-shader-misc-feature-query](cuda-shader-misc-feature-query.md)）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「能力の表と問合せ（1/4）」の「表は次の 6 行」 | 17 行 → 23 行（描画系 5 鍵の `CudaRule::ProvidedByVulkan`・`CUDA Driver API reference` の 5 行と、`FEATURE_MEMORY_DECORATION_VOLATILE` の `CudaRule::VendorTable`・`PTX ISA 9.5: 8 Memory Consistency Model` の 1 行を末尾に足した） | `grep -n 'static CUDA_FEATURE_TABLE' crates/contract/src/backend_cuda.rs` |
| 同じ節の「表に行の無い鍵」 | 6 つの鍵は行のある鍵になり、`Unsupported`・`UnknownFeature`・根拠なし → 描画系 5 鍵は `Unsupported`・`ProvidedBySameGpu { backend: Vulkan }`・根拠なし、`FEATURE_MEMORY_DECORATION_VOLATILE` は 7.5 以上で `S1`・理由なし・`StaticVendorTable`、7.5 より低いと `Unsupported`・`NotSupported`・`RuntimeApi` | `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::shader_misc_render_feature_tests` と `... backend_cuda::volatile_feature_tests` |

## 今の値の補い（base ef3fa140）

記録時点の表と既存の節は書き換えない。以下は base `ef3fa140` で、能力の表に `FEATURE_MEMORY_DECORATION_COHERENT` の行がある今の値（TASK-1170。[cuda-shader-misc-feature-query](cuda-shader-misc-feature-query.md)）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「今の値の補い（base f7f6efc4）」の「23 行」 | `CUDA_FEATURE_TABLE` の行は 23 行 → 24 行（`FEATURE_MEMORY_DECORATION_COHERENT` の `CudaRule::NoApi` の 1 行を末尾に足した） | `awk '/static CUDA_FEATURE_TABLE/{p=1} p&&/feature: FEATURE_/{n++} p&&/^\];/{print n; exit}' crates/contract/src/backend_cuda.rs` |

## 今の値の補い（base 46adb51c）

記録時点の表と既存の節は書き換えない。以下は base `46adb51c` に、1 組のスレッドの上限の 4 つの値の鍵の答えを足した今の値（TASK-1261）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| `limit:max_compute_invocations_per_workgroup` の `query_value`・`query_ex`・`query` | `UNLISTED_LIMIT_VALUE_QUERY`（`query`・`query_ex` は `UnknownFeature`） → `S2`・`RuntimeApi`・属性 `CU_DEVICE_ATTRIBUTE_MAX_THREADS_PER_BLOCK` の値 | `cargo test -p fandhe-silicon-contract --no-default-features --features backend-cuda --lib workgroup_limit_tests` |
| `limit:max_compute_workgroup_size_x`・`_y`・`_z` の同じ 3 つの口 | 同じ前の値 → `S2`・`RuntimeApi`・属性 `CU_DEVICE_ATTRIBUTE_MAX_BLOCK_DIM_X`・`_Y`・`_Z` の値 | 同上 |
| `request` が断る条件 | 4 つの属性のどれかが読めないか 0 以下のとき、属性の名前を入れた `DeviceUnavailable` | 同上 |
| device の要る試験 | `workgroup_limits_follow_an_independent_query`（`#[ignore]`、`requires a CUDA device`）を足した | `cargo test -p fandhe-silicon-contract --no-default-features --features backend-cuda --lib workgroup_limits_follow_an_independent_query -- --ignored --nocapture` |

## 今の値の補い（TASK-2064）

記録時点の表と既存の節は書き換えない。以下は、共有メモリの上限の値の鍵の答えを足した後の今の値（照らしとの関係は [launch-attributes](launch-attributes.md)）。

| 鍵 | 前の値 → 今の値 | 測ったコマンド |
| -- | --------------- | -------------- |
| `limit:max_compute_workgroup_storage_size`（`query_value`・`query_ex`・`query`） | `UNLISTED_LIMIT_VALUE_QUERY`（`query`・`query_ex` は `UnknownFeature`） → `S2`・`RuntimeApi`・属性 `CU_DEVICE_ATTRIBUTE_MAX_SHARED_MEMORY_PER_BLOCK` の値 | `cargo test -p fandhe-silicon-contract --features backend-cuda --lib storage_size` |
| `request` が断る条件 | この属性を読めないか 0 以下のときも、属性の名前を入れた `DeviceUnavailable` | `cargo test -p fandhe-silicon-contract --features backend-cuda --lib a_bad_default_limit` |

## 今の値の補い（TASK-1826）

記録時点の表と既存の節は書き換えない。以下は、常駐の 6 つの鍵の答えを足した後の今の値（[cuda-residency](cuda-residency.md)）。

| 鍵 | 前の値 → 今の値 | 測ったコマンド |
| -- | --------------- | -------------- |
| `xlimit:max_residency_sets_per_queue`・`xlimit:max_residency_sets_per_command_buffer`（`query_value`・`query_ex`・`query`） | `UNLISTED_LIMIT_VALUE_QUERY`（`query`・`query_ex` は `UnknownFeature`） → `Unsupported`・`NoApi`・根拠なし・値なし | `cargo test -p fandhe-silicon-contract --features backend-cuda --lib residency_tests` |
| `cap:RESIDENCY_SET`・`cap:RESIDENCY_LIMIT`・`cap:RESIDENCY_PRIORITY`・`cap:PAGEABLE_DEVICE_MEMORY`（`query_ex`・`query`） | `UNLISTED_FEATURE_QUERY`（`UnknownFeature`） → `Unsupported`・`NoApi`・根拠なし | 同上 |

## 今の値の補い（TASK-146）

記録時点の表と既存の節は書き換えない。以下は、`FEATURE_IMMEDIATES` の行の出典の節の番号を 3 つ組までの書き方に直した後の今の値（[cuda-vendor-table-query](cuda-vendor-table-query.md)）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| `FEATURE_IMMEDIATES` の行の `source` | `CUDA C++ Programming Guide 12.6: 14.5.10.3 Function Parameters` → `CUDA C++ Programming Guide 12.6: 14.5.10, Function Parameters`。規則と、問合せが返す段階・根拠は変わらない | `grep -n '14.5.10, Function Parameters' crates/contract/src/backend_cuda.rs` |
