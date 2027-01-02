# Vulkan の能力の問合せの結果を決定表と 2 つの利用コードの模擬へ流す試験（TASK-1364）の所在と本リポの現状

TASK-1364 の作業のうち、Vulkan の背後実装の `query_ex` の結果を、共通の crate の決定表と 2 つの利用コードの模擬（fail-fast と縮退）へ流す試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1364。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 試験 | `crates/contract/tests/backend_vulkan_decision_policies.rs` | 下の「確かめ方」 |
| `required-features` | `backend-vulkan`（`crates/contract/Cargo.toml` の `[[test]]`） | `grep -n -A1 'name = "backend_vulkan_decision_policies"' crates/contract/Cargo.toml` |
| cfg | `not(target_arch = "wasm32")`。Apple の target では `backend-vulkan-portability` も要る（[vulkan-apple-build](vulkan-apple-build.md)） | 同ファイル |
| 利用コードの模擬と決定表を呼ぶ口 | `crates/contract/tests/policy_mocks/mod.rs`（試験のファイルが `mod policy_mocks;` で取り込む。模擬の本体は `crates/core/tests/common/policy_mocks.rs`） | [decision-policy-mocks](decision-policy-mocks.md)（TASK-219） |
| 決定表 | `crates/core/src/decision.rs` の `decide` | [decision-table](decision-table.md) |
| 能力の問合せ | `crates/contract/src/backend_vulkan.rs` の `query_ex` | [vulkan-capability-query](vulkan-capability-query.md) |

決定表に渡す入力は、能力の段階のほかは `policy_mocks` の固定の値（規模 `Large`・常駐位置 `Unified`・数値型 `F32`）。
段階ごとの `decision_for` の戻り値と、経路の候補がある段階（`S5`・`S6`）を 2 つの模擬に渡す試験は、[decision-policy-mocks](decision-policy-mocks.md) の「利用コードの模擬と device に触らない試験（1/3）」にある。

## 能力の問合せの結果を利用コードの模擬へ流す試験（2/3）

| 試験 | `#[ignore]` | 呼ぶ口 | 照らす値 |
| ---- | ----------- | ------ | -------- |
| `the_vulkan_source_names_no_product` | 無し（device に触らない） | `crates/contract/src/backend_vulkan.rs` と、`crates/contract/src/backend_vulkan/` の `graphics.rs`・`spirv_operands.rs` のソース | `fandhe-ai`・`fandhe_ai`・`fandhe-db`・`fandhe_db`・`vector-db`・`vector_db`・`fandhe-3d`・`fandhe_3d` を含まない（大小文字を区別しない） |
| `vulkan_query_results_flow_into_both_policies` | `requires a Vulkan device` | `request_or_fail::<VulkanDeviceProvider>`（`Vulkan`・`ComputeOnly`・`ProductIndependent`）で作った device の、下の 11 の機能の `query_ex`。バッファの確保・パイプラインの生成・投入はしない | 機能ごとに `decision_for(<段階>)` を 2 つの模擬に渡し、`Route(候補)` は `Ok(候補)` と `PrimarySlot::Route(候補)`、それ以外は `Err(NoRoute(<その値>))` と `Unavailable`。イベントは候補なしの機能ごとに 1 つで、問い合わせの順。`query_ex` の値、`backend()`（`Vulkan`）、`diagnostics()` は流す前後で同じ。`backend_name` は `vulkan`、`adapter_name` は空でない |

11 の機能の段階の値は、この試験では固定しない（値を照らす試験は [vulkan-capability-query](vulkan-capability-query.md)）。

11 の機能（問い合わせの順）: `feature:EXPERIMENTAL_COOPERATIVE_MATRIX`・`feature:SHADER_F16`・`feature:SUBGROUP`・`feature:SUBGROUP_BARRIER`・`feature:SHADER_FLOAT32_ATOMIC`・`feature:TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES`・`feature:MAPPABLE_PRIMARY_BUFFERS`・`feature:VULKAN_EXTERNAL_MEMORY_FD`・`feature:MULTI_DRAW_INDIRECT_COUNT`・`feature:TEXTURE_COMPRESSION_ASTC_HDR`・`feature:EXPERIMENTAL_MESH_SHADER`

`vulkan_query_results_flow_into_both_policies` が標準出力に出す行。

| 行 | 数 |
| -- | -- |
| `diagnostics: adapter=<adapter_name> backend=<backend_name>` | 1 |
| `decision: <機能> level=<段階> output=<output> reason=<reason> fail_fast=<route_or_fail の戻り> slot=<slot の戻り>` | 11（問い合わせの順） |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_decision_policies
```

device の無い環境では 1 件が流れ、1 件が `ignored` と数えられる。device のある環境では `-- --ignored --show-output` を付けて流すと、上の 12 行が出る。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 2/3 | 能力の問合せの結果を決定表と利用コードの模擬へ流す試験を足す | #3909 |
