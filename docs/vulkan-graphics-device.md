# Vulkan の背後実装の描画の device の要件（TASK-870）

`Profile::Graphics` の device の要件を照らす関数と、`request` での照らし、その失敗の差し込みの、本リポの現状の事実を置く頁。
private spec 側の記録に従う（ポインタのみ）。

## 所在

| 項目 | 事実 |
| ---- | ---- |
| 関数 | `crates/contract/src/backend_vulkan.rs` の `required_dynamic_rendering`（非公開） |
| 差し込みの provider | 同じファイルの `VulkanNoDynamicRenderingProvider`（公開。feature `fault-injection`） |
| 機能の取得 | `crates/contract/src/backend_vulkan/physical_features.rs` の `read_features2`（範囲は `Features2Plan::dynamic_rendering_only()`） |
| 単体試験 | 上の 2 つのファイルの `mod tests` |
| device の要る試験 | `crates/contract/src/backend_vulkan/physical_features.rs` の `mod dynamic_rendering_device_tests` |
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

## `request` での照らし

`VulkanDeviceProvider::request` は、要求の検査の後、device を作る途中で次の順に照らす。どれを欠いても device を
作らず `DeviceUnavailable` を返す。

| 順 | 照らすこと | 欠けたときの文字列の頭 |
| -- | ---------- | ---------------------- |
| 1 | queue family の選択（`Graphics` は `COMPUTE` と `GRAPHICS` の両方） | `get_physical_device_queue_family_properties: ` |
| 2 | 実効の版が 1.3 以上 | `get_physical_device_properties: ` |
| 3 | 物理 device の `dynamicRendering` が真 | `get_physical_device_features2: ` |
| 4 | device の作成 | `create_device: ` |

- 2・3 の文字列の全体は、上の `required_dynamic_rendering` の表の値
- 3 を通った `Profile::Graphics` の device は、`VkPhysicalDeviceDynamicRenderingFeatures` の `dynamicRendering` を有効にして作る。拡張は足さない
- `Profile::ComputeOnly` は 2・3 の照らしを受けず、`dynamicRendering` を有効にしない

## 差し込みの入口

`VulkanNoDynamicRenderingProvider` は、feature `fault-injection` を有効にした `backend-vulkan` のビルド（wasm32 以外。Apple の target では `backend-vulkan-portability` も要る。[vulkan-apple-build](vulkan-apple-build.md)）にある。
`request` は要求の検査を先に走らせ、通った要求には固定の `DeviceUnavailable` を返す。文字列の頭は
`get_physical_device_features2: `、末尾は `(injected)`。ローダにも物理 device にも触れない。

## 試験

### device に触らない試験

`mod tests` の試験は次の名前で、入力と値は上の表と試験のコードが示す。
`dynamic_rendering_only_sets_just_its_own_item` は `physical_features.rs`、ほかは `backend_vulkan.rs` にある。

- `required_dynamic_rendering_accepts_a_supporting_device`
- `required_dynamic_rendering_rejects_a_missing_feature`
- `required_dynamic_rendering_rejects_an_old_version_without_reading`
- `required_dynamic_rendering_ignores_compute_only`
- `select_queue_family_graphics_without_a_graphics_family_is_device_unavailable`
- `dynamic_rendering_only_sets_just_its_own_item`

確かめ方:

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,fault-injection --lib backend_vulkan
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,fault-injection --test backend_vulkan_fault --test backend_vulkan_request_combinations
cargo test -p fandhe-silicon-contract --all-features --test backend_request_call_count
```

### device の要る試験

`physical_features.rs` の `mod dynamic_rendering_device_tests` にある。`open_device` が返す device を確かめる。

| 名前 | 要る feature | 確かめること |
| ---- | ------------ | ------------ |
| `graphics_device_enables_dynamic_rendering` | `backend-vulkan`・`graphics` | `Profile::Graphics` の device の版が 1.3 以上（variant は 0）で、同じ物理 device の `dynamicRendering` が真、device の構造体をつないだ記録も真 |
| `compute_only_device_leaves_dynamic_rendering_off` | `backend-vulkan` | `Profile::ComputeOnly` の device の構造体をつないだ記録が偽 |

- どちらも `#[ignore = "requires a Vulkan device"]` で、`--ignored` を付けたときだけ走る
- 要件を欠く device では `graphics_device_enables_dynamic_rendering` が落ちる

確かめ方（1 行目は device に触らず、試験は ignored になる。2 行目は Vulkan の device が要る）:

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics --lib dynamic_rendering_device_tests
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics --lib dynamic_rendering_device_tests -- --ignored
```

## 完了の条件の確かめ（4/4）

### 段と squash

| 段 | squash | 足したもの |
| -- | ------ | ---------- |
| 1/4 | `843ffa0d`（#22786） | `required_dynamic_rendering`・差し込みの provider・単体試験 |
| 2/4 | `50d7b12e`（#22940） | `request` での照らしと、`Profile::Graphics` の device の `dynamicRendering` の有効化 |
| 3/4 | `9388b784`（#22969） | device の要る試験 2 本 |

### 試験の名前と本数

`-- --list` の出力から数えた値。`--lib` で当たる名前は「試験」の節のもの。

| コマンド（`cargo test -p fandhe-silicon-contract` に続ける引数） | 当たる試験 |
| -------------------------------------------------------------- | ---------- |
| `--features backend-vulkan,graphics,fault-injection --lib dynamic_rendering -- --list` | 7 本（`required_dynamic_rendering_*` が 4 本、`dynamic_rendering_only_sets_just_its_own_item`、device の要る 2 本） |
| `--features backend-vulkan,graphics,fault-injection --lib dynamic_rendering -- --list --ignored` | 2 本（device の要る 2 本） |
| `--features backend-vulkan,graphics,fault-injection --lib select_queue_family_graphics_without_a_graphics_family_is_device_unavailable -- --list` | 1 本 |
| `--features backend-vulkan,graphics,fault-injection --test backend_vulkan_fault --test backend_vulkan_request_combinations -- --list` | 3 本と 3 本 |
| `--all-features --test backend_request_call_count -- --list` | 1 本 |

### 依存の増減

依存の増減は 0。3 つの squash のどれも、次のコマンドの出力が空。

```bash
git diff --name-only <squash>^ <squash> -- '*.lock' '*Cargo.toml' deps-approved.toml deny.toml
```

### CI

`9388b784` を head にした main の push の `ci.yml` の run `51492980107` の結論は `success`。
