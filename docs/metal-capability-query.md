# Metal の背後実装の能力の問合せ（TASK-173）の所在と本リポの現状

TASK-173 の作業のうち、Metal の背後実装の `Capabilities::query`・`query_ex` が答える能力の表と問合せの所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。書式は [cuda-capability-query](cuda-capability-query.md)（TASK-175）に合わせる。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-173。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装 | `crates/contract/src/backend_metal.rs` の 1 ファイル | `crates/contract/src/backend_metal.rs` |
| 規則の型 | `MetalCapabilitySnapshot`・`NotMet`・`MetalRule` | `grep -n 'struct MetalCapabilitySnapshot\|enum NotMet\|enum MetalRule' crates/contract/src/backend_metal.rs` |
| 表 | `METAL_FEATURE_TABLE`（8 行） | `grep -n 'METAL_FEATURE_TABLE' crates/contract/src/backend_metal.rs` |
| 純粋な関数 | `metal_runtime_decided`・`not_met`・`metal_evaluate`・`metal_capability_of`（macOS 以外でもビルドされる） | `grep -n 'fn metal_runtime_decided\|fn not_met\|fn metal_evaluate\|fn metal_capability_of' crates/contract/src/backend_metal.rs` |
| 捕捉の関数 | `imp` module の `capture_capabilities`（`MetalDevice::new` が 1 回呼ぶ） | `grep -n 'fn capture_capabilities' crates/contract/src/backend_metal.rs` |
| 差し込みの欄 | `imp` module の `Faults::capability_capture_fails`（非公開） | `grep -n 'capability_capture_fails' crates/contract/src/backend_metal.rs` |
| cfg | feature `backend-metal`。捕捉は macOS だけ | `crates/contract/src/lib.rs` |
| 試験 | `backend_metal::capability_tests`。device に触らない | `cargo test -p fandhe-silicon-contract --all-features --lib backend_metal::capability_tests` |

## 能力の表と問合せ（1/3）

device を作るときに、Apple の GPU family（`MTLGPUFamily::Apple9` から `Apple1` の順に `supportsFamily` を問い、最初に真になった世代）を 1 回だけ捕捉する。
`query`・`query_ex` は捕捉した値と能力の表と、作るときに保った probe の結果と台帳だけから答え、下位の API を呼ばない。

表は次の 8 行:

| 鍵 | `min` | `below` | `without_apple` |
| -- | ----- | ------- | --------------- |
| `FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX` | 7 | `NotSupported` | `Unlisted` |
| `FEATURE_SHADER_F16` | 1 | `Unlisted` | `Unlisted` |
| `FEATURE_SUBGROUP` | 7 | `Unlisted` | `Unlisted` |
| `FEATURE_SUBGROUP_BARRIER` | 4 | `Unlisted` | `Unlisted` |
| `FEATURE_SHADER_FLOAT32_ATOMIC` | 7 | `Unlisted` | `Unlisted` |
| `FEATURE_MAPPABLE_PRIMARY_BUFFERS` | 1 | `NotSupported` | `NotSupported` |
| `FEATURE_TEXTURE_COMPRESSION_ASTC_HDR` | 6 | `NotSupported` | `Unlisted` |
| `FEATURE_VULKAN_EXTERNAL_MEMORY_FD` | `NoApi`（捕捉した値を読まない。根拠 `RuntimeApi`） | | |

`NotSupported` は `Unsupported`・`NotSupported`・`RuntimeApi` の値、`Unlisted` は core の `UNLISTED_FEATURE_QUERY` と同じ値を返す。

バッファの対応付けの 4 つの操作は、`FEATURE_MAPPABLE_PRIMARY_BUFFERS` が `Unsupported` でも `S0` でもない device で使える（[buffer-map-ports](buffer-map-ports.md)）。

返す値:

| 入力 | level | 理由 | 根拠 |
| ---- | ----- | ---- | ---- |
| family の行で、世代が `min` 以上 | `S2` | なし | `RuntimeApi` |
| family の行で、Apple の family を持ち世代が `min` 未満 | `below` の値 | `below` の値 | `below` の値 |
| family の行で、Apple の family を持たない | `without_apple` の値 | `without_apple` の値 | `without_apple` の値 |
| family の行で、捕捉の失敗 | `S0` | なし | なし |
| `NoApi` の行（捕捉の失敗を含むどの入力でも） | `Unsupported` | `NoApi` | `RuntimeApi` |
| 表に行の無い鍵（捕捉の失敗を含むどの入力でも） | `Unsupported` | `UnknownFeature` | なし（`UNLISTED_FEATURE_QUERY`） |

`metal_capability_of` に `S3` 以上を返す分岐は無い。device の `query`・`query_ex` はこの値に probe の結果と台帳の規則を重ねる（[metal-capability-probe](metal-capability-probe.md)・[metal-capability-ledger](metal-capability-ledger.md)）。

試験（device に触らない）:

| 試験 | 確かめること |
| ---- | ------------ |
| `family_rows_follow_the_family_and_are_s0_when_not_captured` | family の各行が、世代 9 と `min` で `S2`、`min` 未満で `below`、Apple の family なしで `without_apple`、捕捉の失敗で `S0` |
| `no_api_row_returns_no_api` | `NoApi` の行が、5 つの捕捉の値のどれでも `Unsupported`・`NoApi`・`RuntimeApi` |
| `no_key_returns_s3_or_above` | 全鍵 × 5 つの捕捉の値で、段階が `S0`・`S2`・`Unsupported` のどれか |
| `keys_without_a_row_are_unlisted` | 行の無い全鍵が、5 つの捕捉の値のどれでも `UNLISTED_FEATURE_QUERY` |
| `three_keys_have_no_row` | `FEATURE_EXPERIMENTAL_MESH_SHADER`・`FEATURE_TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES`・`FEATURE_MULTI_DRAW_INDIRECT_COUNT` に行が無く、世代 9 で `UNLISTED_FEATURE_QUERY` |
| `table_passes_the_common_checks`（feature `test-support`） | 全鍵 × 4 つの捕捉の値（失敗・family なし・世代 1・世代 9）が core の `check_query` を通る |

確かめ方: `cargo test -p fandhe-silicon-contract --all-features --lib backend_metal::capability_tests`

```text
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 377 filtered out
```

## device の要る試験（2/3）

`crates/contract/tests/backend_metal_capability.rs`（`required-features` は `backend-metal` と `test-support`）と、`crates/contract/src/backend_metal.rs` の `imp` module の `capability_device_tests`（feature の条件なし）に置く。
どの試験も `#[ignore = "touches the Metal device; run only in a dedicated device session"]` 付きで、既定では流れない。

| 試験 | 確かめること |
| ---- | ------------ |
| `selected_features_return_the_expected_values` | 11 機能が定数の期待どおり。`FEATURE_SHADER_F16`・`FEATURE_SUBGROUP`・`FEATURE_SHADER_FLOAT32_ATOMIC` が `S4`・理由なし・`ImplementationLedger`、`FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX`・`FEATURE_SUBGROUP_BARRIER`・`FEATURE_MAPPABLE_PRIMARY_BUFFERS`・`FEATURE_TEXTURE_COMPRESSION_ASTC_HDR` が `S2`・理由なし・`RuntimeApi`、`FEATURE_VULKAN_EXTERNAL_MEMORY_FD` が `Unsupported`・`NoApi`・`RuntimeApi`、`FEATURE_TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES`・`FEATURE_MULTI_DRAW_INDIRECT_COUNT`・`FEATURE_EXPERIMENTAL_MESH_SHADER` が `UNLISTED_FEATURE_QUERY`。`query` の段階が `query_ex` と等しい。鍵ごとに `query:` の行を標準出力に出す |
| `every_key_passes_the_common_rules_without_s0` | 鍵の一覧のすべての鍵で `check_query_ex` が通り、段階が `S0` でなく、`query` と `query_ex` の段階が等しい |
| `capture_failure_gives_s0_and_not_unsupported` | 捕捉の失敗を差し込んだ device で、`FEATURE_SHADER_F16` が `S0`・理由なし・根拠なし、`FEATURE_VULKAN_EXTERNAL_MEMORY_FD` が `Unsupported`・`NoApi`・`RuntimeApi`、表に行の無い鍵が `UNLISTED_FEATURE_QUERY` |
| `request_captures_the_apple_family` | 捕捉の関数が Apple の family の世代を取り出す（`is_some()`）。`apple_family=` の行を標準出力に出す |

確かめ方（device を使わない。macOS 以外では 0 件）: `cargo test -p fandhe-silicon-contract --all-features --test backend_metal_capability`

```text
running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

## 完了の条件の確かめ（3/3）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-173。ポインタのみ）。

時点のコミット: `eaa7a56`

| # | 確かめ | コマンド | 結果 |
| - | ------ | -------- | ---- |
| 1 | 単体の試験（`--all-features`） | `cargo test -p fandhe-silicon-contract --all-features --lib backend_metal::capability_tests` | 下の (1) の行、終了コード 0 |
| 2 | 単体の試験（`backend-metal` だけ） | `cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::capability_tests` | 下の (2) の行、終了コード 0 |
| 3 | device の要る試験のファイル | `cargo test -p fandhe-silicon-contract --all-features --test backend_metal_capability` | 下の (3) の行、終了コード 0 |
| 4 | macOS の型検査 | `cargo clippy --target aarch64-apple-darwin -p fandhe-silicon-contract --all-targets --features backend-metal -- -D warnings`、同じコマンドの `--features backend-metal,test-support`、同じコマンドの `--all-features` | 3 つとも終了コード 0 |
| 5 | device の要る試験の本数 | `grep -cE '^\s*#\[ignore' crates/contract/src/backend_metal.rs`、`grep -cE '^\s*#\[ignore' crates/contract/tests/backend_metal_capability.rs` | 下の表 |
| 6 | 依存 | `make deps-check`、`git diff --stat 2e4bee0 HEAD -- Cargo.lock deps-approved.toml` | `make deps-check` は終了コード 0。差分は 0 行 |
| 7 | unsafe の個数の試験 | `cargo test -p fandhe-silicon-contract --all-features --test backend_metal_unsafe_count` | 下の (7) の行、終了コード 0 |

(1)

```text
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 377 filtered out
```

(2)

```text
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 167 filtered out
```

(3)

```text
running 0 tests
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

(7)

```text
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

(5) の行頭の `#[ignore` の数:

| ファイル | 数 |
| -------- | -- |
| `crates/contract/src/backend_metal.rs` | 98 |
| `crates/contract/tests/backend_metal_capability.rs` | 2 |

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | 能力の判定の材料を捕捉して能力の表から問合せに答える | #3746 |
| 2/3 | 能力の問合せの device の要る試験を ignore 付きで足す | #3747 |
| 3/3 | 完了の条件の確かめ | #3748 |

## 今の値の補い（base c5c2151）

`feature:SURFACE` は 8 行の表の外の 1 行の表 `METAL_SURFACE_TABLE` で答え、`Unsupported`・`NotSupported`・根拠なしを返す。詳しくは `docs/capability-query-list.md` の「Metal の表示先の鍵の行（2/4）」。

## 今の値の補い（base ebafd36d）

記録時点の表と既存の節は書き換えない。以下は base `ebafd36d` に Vulkan 専用の機能の行を足した後の今の値（TASK-1226。[metal-vulkan-only-feature-query](metal-vulkan-only-feature-query.md)）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「所在」の表と「能力の表と問合せ（1/3）」の「表は次の 8 行」 | 8 行 → 11 行（`FEATURE_VULKAN_EXTERNAL_MEMORY_WIN32`・`FEATURE_VULKAN_EXTERNAL_MEMORY_DMA_BUF`・`FEATURE_VULKAN_GOOGLE_DISPLAY_TIMING` の 3 行を足した。規則は `MetalRule::NoApi`） | `grep -n 'static METAL_FEATURE_TABLE' crates/contract/src/backend_metal.rs` |
| 同じ節の 2 つの表の `NoApi` の行と、`no_api_row_returns_no_api` の行 | 根拠 `RuntimeApi` → 根拠なし | `grep -n -A 4 'MetalRule::NoApi =>' crates/contract/src/backend_metal.rs` |
| 「device の要る試験（2/3）」の `selected_features_return_the_expected_values` と `capture_failure_gives_s0_and_not_unsupported` | `FEATURE_VULKAN_EXTERNAL_MEMORY_FD` の期待が `Unsupported`・`NoApi`・`RuntimeApi` → `Unsupported`・`NoApi`・根拠なし | `grep -n -A 4 'const NO_API' crates/contract/tests/backend_metal_capability.rs` |

## 今の値の補い（base ac9dec9b）

記録時点の表と既存の節は書き換えない。以下は base `ac9dec9b` の今の値。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「所在」の表と「能力の表と問合せ（1/3）」の表の行数 | 11 行 → 13 行（`FEATURE_POLYGON_MODE_POINT`・`FEATURE_CONSERVATIVE_RASTERIZATION` の 2 行を足した。規則は `MetalRule::NoApi`・根拠なし。TASK-1190。[metal-raster-feature-query](metal-raster-feature-query.md)） | `grep -n 'static METAL_FEATURE_TABLE' crates/contract/src/backend_metal.rs` |

## 今の値の補い（base f43f41b6）

記録時点の表と既存の節は書き換えない。以下は base `f43f41b6` の今の値。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「所在」の表と「能力の表と問合せ（1/3）」の表の行数 | 13 行 → 14 行（`FEATURE_POLYGON_MODE_LINE` の 1 行を足した。規則は `MetalRule::VendorTable` で、捕捉した値を読まない。TASK-1189。[metal-polygon-line-query](metal-polygon-line-query.md)） | `grep -n 'static METAL_FEATURE_TABLE' crates/contract/src/backend_metal.rs` |
| `capability_tests::s3_is_returned_only_for_probed_keys_when_s2_holds` の、probe なし・全不通過の期待 | この鍵だけ `S1`・`StaticVendorTable` の完全一致に分かれた（ほかの鍵は変わらない） | `grep -n -A 12 'fn s3_is_returned_only_for_probed_keys_when_s2_holds' crates/contract/src/backend_metal.rs` |

## 今の値の補い（base c11c5493）

記録時点の表と既存の節は書き換えない。以下は base `c11c5493` の今の値。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「所在」の表の「表」の行 | `METAL_FEATURE_TABLE` は 14 行のまま。別の表 `METAL_COMPUTE_EXTENSION_TABLE`（16 行・規則はどれも `MetalRule::NoApi`。TASK-2051）が加わった | `grep -n 'static METAL_COMPUTE_EXTENSION_TABLE' crates/contract/src/backend_metal.rs` |
| 「表に行の無い鍵」の行 | 当たるのは、`METAL_COMPUTE_EXTENSION_TABLE` を含むどの表にも行の無い鍵 | `grep -n -B 2 'METAL_SURFACE_TABLE$' crates/contract/src/backend_metal.rs` |

## 今の値の補い（base 03ae1ba9）

記録時点の表と既存の節は書き換えない。以下は base `03ae1ba9` の今の値。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「所在」の表の「表」の行の行数 | `METAL_FEATURE_TABLE` は 14 行 → 15 行（`FEATURE_TEXTURE_ATOMIC` の 1 行を足した。規則は `MetalRule::AppleFamilyAndMsl`。TASK-1951。[metal-texture-atomic](metal-texture-atomic.md)） | `grep -n 'static METAL_FEATURE_TABLE' crates/contract/src/backend_metal.rs` |
| 「所在」の表の「規則の型」の行 | `MetalCapabilitySnapshot` に欄 `msl_version` が加わった | `grep -n 'msl_version: Option' crates/contract/src/backend_metal.rs` |
| `FEATURE_TEXTURE_ATOMIC` の値 | `Unsupported`・`UnknownFeature` → 捕捉した値で決まる値（値が変わった鍵はこの鍵だけ） | `cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::msl_version_tests` |

## 今の値の補い（base e0c2a0a8）

`MetalDevice`・`SharedMetalDevice` が答える値の鍵の追加分（TASK-1259）。x・y・z は `MetalDevice` の欄 `workgroup_size` の値で、`request` が device を作るときに入れる。

| 値の鍵 | 前の `query_value` の答え | 今の答えの値 | 段階・根拠 |
| --- | --- | --- | --- |
| `limit:max_compute_invocations_per_workgroup` | `UNLISTED_LIMIT_VALUE_QUERY` | Apple の GPU family の世代が 2・3 なら 512、4 以上なら 1024 | `S1`・`StaticVendorTable` |
| `limit:max_compute_workgroup_size_x` | 同上 | `maxThreadsPerThreadgroup.width` | `S2`・`RuntimeApi` |
| `limit:max_compute_workgroup_size_y` | 同上 | `maxThreadsPerThreadgroup.height` | 同上 |
| `limit:max_compute_workgroup_size_z` | 同上 | `maxThreadsPerThreadgroup.depth` | 同上 |

- 4 つの鍵の綴りの `query_ex` と `query` も、`metal_workgroup_limit_of` の答えから返る。
- 総数の鍵は、`workgroup_invocations_of` が `None` を返すとき `UNLISTED_LIMIT_VALUE_QUERY`、欄 `capabilities` が `None` のとき `capture_failed`。
- `workgroup_size_of` は `u32` に写せない軸と 0 の軸に、軸の名前を含む `DeviceUnavailable` を返し、`request` はそのエラーをそのまま返す。
- ほかの値の鍵は `UNLISTED_LIMIT_VALUE_QUERY`。

| 確かめること | 試験 |
| --- | --- |
| 世代ごとの総数、x・y・z の写し、捕捉と大きさの無いときの `capture_failed`、残りの 53 件が `None` | `values_follow_the_generation_and_the_read_size` |
| 軸の 0 と `u32` に写せない値が `DeviceUnavailable` になる | `sizes_are_checked` |
| 2 つの持ち方の device の 4 つの答えが独立に読んだ上限に沿い、`query_ex` とも等しい（device が要る） | `workgroup_limits_follow_an_independent_query` |

device の要らない 2 本を流すコマンド。

```bash
cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal --lib workgroup_limit_tests
```

device の要る 1 本を流すコマンド（macOS）。

```bash
cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal --lib workgroup_limits_follow_an_independent_query -- --ignored
```

## 今の値の補い（base ec8c26b2）

記録時点の表と既存の節は書き換えない。以下は base `ec8c26b2` に `FEATURE_SUBGROUP_BARRIER` の下限の直しを足した後の今の値（TASK-185）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「能力の表と問合せ（1/3）」の表の `FEATURE_SUBGROUP_BARRIER` の `min` | 4 → 7（`FEATURE_SUBGROUP` と同じ。`below`・`without_apple` は変わらない） | `grep -n -A 3 'feature: FEATURE_SUBGROUP_BARRIER,' crates/contract/src/backend_metal.rs` |
| `FEATURE_SUBGROUP_BARRIER` の値（世代が 4〜6） | `S2`・`RuntimeApi` → `UNLISTED_FEATURE_QUERY` と同じ値 | `cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::family_answer_tests` |

## 今の値の補い（TASK-1824）

記録時点の表と既存の節は書き換えない。以下は、常駐の 5 つの鍵の答えを足した後の今の値（[metal-residency](metal-residency.md)）。

| 鍵 | 前の値 → 今の値 | 測ったコマンド |
| -- | --------------- | -------------- |
| `cap:RESIDENCY_SET`・`cap:RESIDENCY_LIMIT`・`cap:RESIDENCY_PRIORITY`・`cap:PAGEABLE_DEVICE_MEMORY` | `UNLISTED_FEATURE_QUERY` → `metal_residency_query` の答え | `cargo test -p fandhe-silicon-contract --features backend-metal --lib residency_rule_tests` |
| `xlimit:max_residency_sets_per_command_buffer` | `UNLISTED_LIMIT_VALUE_QUERY` → `metal_residency_limit_of` の答え | 同上 |

## 今の値の補い（base 3ce692b5）

記録時点の表と既存の節は書き換えない。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「所在」の表の「表」の行の行数 | `METAL_FEATURE_TABLE` は 15 行 → 16 行（`SHADER_LOG` の 1 行を足した。規則は `MetalRule::AppleFamilyAndMsl`。TASK-1567。[shader-log-capability](shader-log-capability.md)） | `grep -n 'static METAL_FEATURE_TABLE' crates/contract/src/backend_metal.rs` |

## 今の値の補い（TASK-1166）

記録時点の表と既存の節は書き換えない。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「所在」の表の「表」の行の行数 | `METAL_FEATURE_TABLE` は 16 行 → 17 行（`FEATURE_SHADER_EARLY_DEPTH_TEST` の 1 行を足した。規則は `MetalRule::VendorTable`） | `grep -n 'static METAL_FEATURE_TABLE' crates/contract/src/backend_metal.rs` |
| `FEATURE_SHADER_EARLY_DEPTH_TEST` の値 | `UNLISTED_FEATURE_QUERY` → `S1`・理由なし・`StaticVendorTable`（捕捉の失敗でも同じ） | `cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::shader_misc_feature_tests` |
| `capability_tests::s3_is_returned_only_for_probed_keys_when_s2_holds` の、probe なし・全不通過で `S1`・`StaticVendorTable` の完全一致を期待する鍵 | `FEATURE_POLYGON_MODE_LINE` の 1 つ → `FEATURE_SHADER_EARLY_DEPTH_TEST` を足した 2 つ | `cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::capability_tests` |
| 「所在」の表の「表」の行の行数（重心座標の行を足した後） | `METAL_FEATURE_TABLE` は 17 行 → 18 行（`FEATURE_SHADER_BARYCENTRICS` の 1 行を足した。規則は `MetalRule::AppleFamilyAndMsl`） | `grep -n 'static METAL_FEATURE_TABLE' crates/contract/src/backend_metal.rs` |
| `FEATURE_SHADER_BARYCENTRICS` の値 | `UNLISTED_FEATURE_QUERY` → Apple の GPU family の世代 7 以上かつ MSL 2.3 以上は `S2`・`RuntimeApi`、ほかは `Unsupported`・`NotSupported`・`RuntimeApi`、捕捉の失敗は `S0` | `cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::shader_misc_feature_tests` |
| 「所在」の表の「表」の行の行数（頂点ごとの値の行を足した後） | `METAL_FEATURE_TABLE` は 18 行 → 19 行（`FEATURE_SHADER_PER_VERTEX` の 1 行を足した。規則は `MetalRule::AppleFamilyAndMsl`） | `grep -n 'static METAL_FEATURE_TABLE' crates/contract/src/backend_metal.rs` |
| `FEATURE_SHADER_PER_VERTEX` の値 | `UNLISTED_FEATURE_QUERY` → Apple の GPU family の世代 10 以上かつ MSL 4.0 以上は `S2`・`RuntimeApi`、ほかは `Unsupported`・`NotSupported`・`RuntimeApi`、捕捉の失敗は `S0` | `cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::shader_misc_feature_tests` |
| 「能力の表と問合せ（1/3）」の、GPU family を問う順の始まり | `MTLGPUFamily::Apple9` から → `MTLGPUFamily::Apple10` から | `cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::family_answer_tests` |
