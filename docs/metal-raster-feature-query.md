# Metal の背後実装のポリゴンの点の塗り・保守的ラスタライズの問合せの値の試験（TASK-1190）の所在と本リポの現状

TASK-1190 の作業のうち、Metal の背後実装の `Capabilities::query`・`query_ex` がポリゴンの点の塗りと保守的ラスタライズの 2 機能に返す値の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。能力の表と問合せは [metal-capability-query](metal-capability-query.md) にある。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1190。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 表の行 | `crates/contract/src/backend_metal.rs` の `METAL_FEATURE_TABLE` の 2 行。規則は `MetalRule::NoApi`、`source` は `Metal API reference` | `grep -n 'FEATURE_POLYGON_MODE_POINT\|FEATURE_CONSERVATIVE_RASTERIZATION' crates/contract/src/backend_metal.rs` |
| 規則の当て方 | 同じファイルの `metal_evaluate`（`metal_capability_of` から呼ばれる）。`MetalRule::NoApi` は欄を持たず、根拠は行ごとに変わらない | `grep -n 'MetalRule::NoApi =>' crates/contract/src/backend_metal.rs` |
| device に触らない試験 | `backend_metal.rs` の `raster_feature_tests` module の 2 本（どの OS でも流れる） | 下の「device に触らない試験」 |
| device の要る試験 | `backend_metal.rs` の `imp` module の `raster_feature_device_tests` の 2 本（macOS でだけビルドされる） | 下の「device の要る試験（2/3）」 |

## 2 機能の行（1/3）

`metal_capability_of`（`MetalDevice` の `query`・`query_ex` が呼ぶ）は、次の 2 つの鍵に、device を作る時点で捕捉した Apple の GPU family を読まずに答える。捕捉の失敗でも値は変わらない。

| 鍵 | level | 理由 | 根拠 |
| -- | ----- | ---- | ---- |
| `FEATURE_POLYGON_MODE_POINT` | `Unsupported` | `NoApi` | なし |
| `FEATURE_CONSERVATIVE_RASTERIZATION` | `Unsupported` | `NoApi` | なし |

2 つの鍵は前は表に行が無く、理由が `UnknownFeature` → `NoApi` に変わった（段階と根拠は同じ）。ほかの鍵の値は変わらない。

### device に触らない試験

| 試験 | 照らす値 |
| ---- | -------- |
| `raster_feature_tests::polygon_mode_point_is_no_api_without_evidence_for_every_capture` | `FEATURE_POLYGON_MODE_POINT` の表の行が 1 つで規則が `MetalRule::NoApi`、捕捉の失敗・Apple の family なし・世代 1〜9 のどれでも `Unsupported`・`NoApi`・根拠なし |
| `raster_feature_tests::conservative_rasterization_is_no_api_without_evidence_for_every_capture` | `FEATURE_CONSERVATIVE_RASTERIZATION` について同じ |

`MetalRule::NoApi` の行の鍵の集合を照らす `vulkan_only_feature_tests` の 3 本は、期待をこの 2 つの鍵を足した 6 つに広げてある（試験の名前は変えていない。[metal-vulkan-only-feature-query](metal-vulkan-only-feature-query.md)）。

### 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::raster_feature_tests
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib backend_metal::raster_feature_tests
cargo test -p fandhe-silicon-contract --all-features --lib backend_metal::raster_feature_tests
```

どれも `2 passed; 0 failed; 0 ignored` になる。

## device の要る試験（2/3）

どちらも `#[ignore = "touches the Metal device; run only in a dedicated device session"]` が付き、既定では流れない。
`MetalDeviceProvider::request`（`ComputeOnly`。feature `graphics` のビルドでは `Graphics` も）で開いた device で、`query_ex` が `Unsupported`・`NoApi`・根拠なし、`query` が `Unsupported` であることを照らし、プロファイルごとに `query: profile=<プロファイル> feature=<鍵> level=<段階> reason=<理由> evidence=<根拠>` の 1 行を標準出力に出す。

| 試験 | 鍵 |
| ---- | -- |
| `raster_feature_device_tests::polygon_mode_point_is_no_api_over_the_device` | `FEATURE_POLYGON_MODE_POINT` |
| `raster_feature_device_tests::conservative_rasterization_is_no_api_over_the_device` | `FEATURE_CONSERVATIVE_RASTERIZATION` |

確かめ方（macOS。device に触らない）: `cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::imp::raster_feature_device_tests`（2 件が `ignored` と数えられる）。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | 2 機能の行 | #6472 |
| 2/3 | device の要る試験 | #6473 |
| 3/3 | 完了の条件の確かめ | #21685 |
