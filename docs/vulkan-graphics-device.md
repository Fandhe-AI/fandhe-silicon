# Vulkan の背後実装の描画の device の要件（TASK-870）

`Profile::Graphics` の device の要件を照らす関数と、その失敗の差し込みの、本リポの現状の事実を置く頁。
private spec 側の記録に従う（ポインタのみ）。

## 所在

| 項目 | 事実 |
| ---- | ---- |
| 関数 | `crates/contract/src/backend_vulkan.rs` の `required_dynamic_rendering`（非公開） |
| 差し込みの provider | 同じファイルの `VulkanNoDynamicRenderingProvider`（公開。feature `fault-injection`） |
| 単体試験 | 同じファイルの `mod tests` |
| 差し込みの試験 | `crates/contract/tests/backend_vulkan_fault.rs`・`backend_vulkan_request_combinations.rs`・`backend_request_call_count.rs` |

## `required_dynamic_rendering` の入力と返す値

入力は `profile`・実効の版 `effective_version`・`dynamicRendering` の有無を返すクロージャ `read_feature`。
native の資源には触れない。

| `profile` | 実効の版 | `read_feature` の値 | 返す値 | `read_feature` の呼び出し |
| --------- | -------- | ------------------- | ------ | ------------------------- |
| `Graphics` 以外 | 問わない | 問わない | `Ok(false)` | 0 回 |
| `Graphics` | 1.3 未満か variant が 0 以外 | 問わない | `DeviceUnavailable("get_physical_device_properties: Profile::Graphics requires Vulkan 1.3")` | 0 回 |
| `Graphics` | 1.3 以上 | 真 | `Ok(true)` | 1 回 |
| `Graphics` | 1.3 以上 | 偽 | `DeviceUnavailable("get_physical_device_features2: dynamicRendering is not supported")` | 1 回 |

## 差し込みの入口

`VulkanNoDynamicRenderingProvider` は、feature `fault-injection` を有効にした `backend-vulkan` のビルド（wasm32 以外）にある。
`request` は要求の検査を先に走らせ、通った要求には固定の `DeviceUnavailable` を返す。文字列の頭は
`get_physical_device_features2: `、末尾は `(injected)`。ローダにも物理 device にも触れない。

## 試験

どれも device に触らない。`mod tests` の試験は次の名前で、入力と値は上の表と試験のコードが示す。

- `required_dynamic_rendering_accepts_a_supporting_device`
- `required_dynamic_rendering_rejects_a_missing_feature`
- `required_dynamic_rendering_rejects_an_old_version_without_reading`
- `required_dynamic_rendering_ignores_compute_only`
- `select_queue_family_graphics_without_a_graphics_family_is_device_unavailable`

確かめ方:

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,fault-injection --lib backend_vulkan
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,fault-injection --test backend_vulkan_fault --test backend_vulkan_request_combinations
cargo test -p fandhe-silicon-contract --all-features --test backend_request_call_count
```
