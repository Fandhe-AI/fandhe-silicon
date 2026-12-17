# Metal の背後実装の compute の拡張の鍵の問合せの値（TASK-2051）の所在と本リポの現状

TASK-2051 の作業のうち、Metal の背後実装が compute の拡張の鍵ごとに返す値と、それを固定する試験の所在を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。鍵の意味は [compute-extension-capability](compute-extension-capability.md) にある。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-2051。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 表 | `METAL_COMPUTE_EXTENSION_TABLE`（`crates/contract/src/backend_metal.rs`） | `git grep -n "METAL_COMPUTE_EXTENSION_TABLE" -- crates/contract/src/backend_metal.rs` |
| 規則の当て方 | `metal_evaluate` | `git grep -n "fn metal_evaluate" -- crates/contract/src/backend_metal.rs` |
| 引く関数 | `metal_capability_of` | `git grep -n "fn metal_capability_of" -- crates/contract/src/backend_metal.rs` |
| 試験 | module `compute_extension_tests` | `git grep -n "mod compute_extension_tests" -- crates/contract/src/backend_metal.rs` |

## 引いた資料

| 資料 | 版 | URL |
| ---- | -- | --- |
| Metal Shading Language Specification | 4.1 | `https://developer.apple.com/metal/Metal-Shading-Language-Specification.pdf` |
| Metal Feature Set Tables | 2026-10-23 | `https://developer.apple.com/metal/Metal-Feature-Set-Tables.pdf` |
| Metal API reference | 版の表示なし | `https://developer.apple.com/documentation/metal` |

## 鍵ごとの結果

行の有る 16 の鍵は、理由が `UnknownFeature` から `NoApi` に変わった（段階と根拠は同じ）。行の無い 5 つの鍵は `UNLISTED_FEATURE_QUERY` と同じ値を返す。
捕捉の失敗でも、どの鍵も同じ値を返す。この頁の表は下の 21 の鍵。

| 鍵 | 段階 | 理由 | 根拠 | `source` |
| -- | ---- | ---- | ---- | -------- |
| `SUBGROUP_SIZE_CONTROL` | `Unsupported` | `NoApi` | なし | `Metal Shading Language Specification 4.1; Metal API reference` |
| `DYNAMIC_SHARED_MEMORY_OPT_IN` | `Unsupported` | `NoApi` | なし | `Metal Feature Set Tables 2026-10-23; Metal API reference` |
| `WORKGROUP_CLUSTER` | `Unsupported` | `NoApi` | なし | `Metal Shading Language Specification 4.1; Metal Feature Set Tables 2026-10-23; Metal API reference` |
| `CLUSTER_LAUNCH_CONTROL` | `Unsupported` | `NoApi` | なし | `Metal Shading Language Specification 4.1; Metal Feature Set Tables 2026-10-23; Metal API reference` |
| `ASYNC_MEMORY_BARRIER` | `Unsupported` | `NoApi` | なし | `Metal Shading Language Specification 4.1` |
| `ASYNC_MEMORY_BULK_COPY` | `Unsupported` | `NoApi` | なし | `Metal Shading Language Specification 4.1; Metal API reference` |
| `ASYNC_MEMORY_CLUSTER_STORE` | `Unsupported` | `NoApi` | なし | `Metal Shading Language Specification 4.1; Metal Feature Set Tables 2026-10-23; Metal API reference` |
| `ASYNC_MEMORY_MULTICAST` | `Unsupported` | `NoApi` | なし | `Metal Shading Language Specification 4.1; Metal Feature Set Tables 2026-10-23; Metal API reference` |
| `DEPENDENT_LAUNCH` | `Unsupported` | `NoApi` | なし | `Metal API reference` |
| `COMPUTE_DERIVATIVES` | `Unsupported` | `NoApi` | なし | `Metal Shading Language Specification 4.1` |
| `SHADER_CLOCK_SUBGROUP` | `Unsupported` | `NoApi` | なし | `Metal Shading Language Specification 4.1; Metal API reference` |
| `SHADER_CLOCK_DEVICE` | `Unsupported` | `NoApi` | なし | `Metal Shading Language Specification 4.1; Metal API reference` |
| `WORK_GRAPHS` | `Unsupported` | `NoApi` | なし | `Metal Shading Language Specification 4.1; Metal API reference` |
| `DEVICE_SIDE_LAUNCH` | `Unsupported` | `NoApi` | なし | `Metal Shading Language Specification 4.1` |
| `EXECUTION_CONTEXT_PARTITION` | `Unsupported` | `NoApi` | なし | `Metal API reference` |
| `EXECUTION_CONTEXT_PRIORITY` | `Unsupported` | `NoApi` | なし | `Metal API reference` |
| `SHARED_MEMORY_LAYOUT_EXPLICIT` | `Unsupported` | `UnknownFeature` | なし | 行なし |
| `SHARED_MEMORY_LAYOUT_VARIABLE_SIZE` | `Unsupported` | `UnknownFeature` | なし | 行なし |
| `ASYNC_MEMORY_COPY` | `Unsupported` | `UnknownFeature` | なし | 行なし |
| `COOPERATIVE_LAUNCH` | `Unsupported` | `UnknownFeature` | なし | 行なし |
| `COMMAND_CAPTURE_REPLAY` | `Unsupported` | `UnknownFeature` | なし | 行なし |

## `MetalDevice` の 2 つのメソッドの本体

- `compute_extension_values` は `ComputeExtensionValues::new()` を返す
- `compute_pipeline_extension_values` は `Unsupported { op: "compute_pipeline_extension_values", backend: Metal }` を返す

## 対応するテスト

試験は `crates/contract/src/backend_metal.rs` の module `compute_extension_tests` にあり、どの OS でも流れる。期待の値は表からではなくリテラルの定数から作る。

| 試験 | 照らす値 |
| ---- | -------- |
| `the_table_rows_and_sources_are_fixed` | 表の `(feature, source)` の並びが 16 行と等しく、規則が全行 `MetalRule::NoApi` |
| `the_two_groups_are_disjoint_and_listed` | 16 と 5 の和が 21 件で互いに異なり、どれも `COMPUTE_EXTENSION_KEYS` に含まれる。残りは `SPLIT_BARRIER`・`DEVICE_GENERATED_DISPATCH` |
| `the_keys_have_no_row_in_the_other_tables` | 21 鍵が既存の 5 つの表に行を持たず、行の無い 5 鍵は `METAL_COMPUTE_EXTENSION_TABLE` にも無い |
| `the_sixteen_keys_keep_one_value_for_every_capture` | 16 鍵 × 捕捉 11 の `metal_capability_of` が上の値と等しい |
| `the_five_keys_keep_the_unlisted_value_for_every_capture` | 5 鍵 × 捕捉 11 の `metal_capability_of` が `UNLISTED_FEATURE_QUERY` と等しい |
| `the_values_do_not_change_with_probe_and_ledger` | 21 鍵 × 捕捉 11 × probe 3 通り（なし・全行不通過・全行通過）の `metal_capability_with_ledger` が上の値と等しい |
| `the_values_pass_the_common_checks` | 21 鍵 × 捕捉 11 が `capability_rule::check_query` で違反なし。feature `test-support` のビルドだけにある |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal --lib compute_extension_tests
cargo test -p fandhe-silicon-contract --features backend-metal,test-support --lib compute_extension_tests
```
