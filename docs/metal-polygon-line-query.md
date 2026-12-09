# Metal の背後実装のポリゴンの線描きの問合せの値の試験（TASK-1189）の所在と本リポの現状

TASK-1189 の作業のうち、Metal の背後実装の `Capabilities::query`・`query_ex` がポリゴンの線描きの機能に返す値の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。能力の表と問合せは [metal-capability-query](metal-capability-query.md) にある。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1189。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 表の行 | `crates/contract/src/backend_metal.rs` の `METAL_FEATURE_TABLE` の 1 行。規則は `MetalRule::VendorTable`、`source` は `Metal API reference objc2-metal 0.3.2: MTLTriangleFillMode` | `grep -n 'FEATURE_POLYGON_MODE_LINE' crates/contract/src/backend_metal.rs` |
| 規則の当て方 | 同じファイルの `metal_evaluate`（`metal_capability_of` から呼ばれる）。`MetalRule::VendorTable` は欄を持たず、捕捉した値を読まない | `grep -n 'MetalRule::VendorTable =>' crates/contract/src/backend_metal.rs` |
| device に触らない試験 | `backend_metal.rs` の `polygon_line_feature_tests` module の 4 本（どの OS でも流れる） | 下の「device に触らない試験」 |
| device の要る試験 | `backend_metal.rs` の `imp` module の `polygon_line_feature_device_tests` の 1 本（macOS でだけビルドされる） | 下の「device の要る試験（2/3）」 |
| 既存の試験の直し | `capability_tests::s3_is_returned_only_for_probed_keys_when_s2_holds` の、probe なし・全不通過の期待を、この鍵の分だけ `S1` の完全一致に分けた（ほかの鍵は変えていない） | 同名の試験を読む |

## 行（1/3）

`metal_capability_of`（`MetalDevice` の `query`・`query_ex` が呼ぶ）は、次の鍵に、device を作る時点で捕捉した Apple の GPU family を読まずに答える。捕捉の失敗でも値は変わらない。

| 鍵 | level | 理由 | 根拠 |
| -- | ----- | ---- | ---- |
| `FEATURE_POLYGON_MODE_LINE` | `S1` | なし | `StaticVendorTable` |

この鍵は前は表に行が無く、`Unsupported`・`UnknownFeature` を返していた。ほかの鍵の値は変わらない。

### device に触らない試験

| 試験 | 照らす値 |
| ---- | -------- |
| `polygon_line_feature_tests::polygon_mode_line_has_one_vendor_table_row` | 表の行が 1 つで規則が `MetalRule::VendorTable`、`source` の字句、`MetalRule::VendorTable` の行がこの 1 行だけ、`Cargo.toml` の `objc2-metal` が `=0.3.2` |
| `polygon_line_feature_tests::polygon_mode_line_is_s1_vendor_table_for_every_capture` | 捕捉の失敗・Apple の family なし・世代 1〜9 のどれでも、また probe なし・全不通過・全通過のどれでも `S1`・理由なし・`StaticVendorTable` |
| `polygon_line_feature_tests::only_polygon_mode_line_returns_s1_or_vendor_table` | 機能・downlevel・上限・形式の全鍵のうち、`S1` か `StaticVendorTable` を返すのはこの鍵だけ |
| `polygon_line_feature_tests::other_rows_keep_their_values` | ポリゴンの点の塗り・保守的ラスタライズの 2 鍵は変わらず、ほかの行の値は規則の評価と一致する |

### 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::polygon_line_feature_tests
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib backend_metal::polygon_line_feature_tests
cargo test -p fandhe-silicon-contract --all-features --lib backend_metal::polygon_line_feature_tests
```

どれも `4 passed; 0 failed; 0 ignored` になる。

## device の要る試験（2/3）

`#[ignore = "touches the Metal device; run only in a dedicated device session"]` が付き、既定では流れない。
`MetalDeviceProvider::request`（`ComputeOnly`。feature `graphics` のビルドでは `Graphics` も）で開いた device で、`query_ex` が `S1`・理由なし・`StaticVendorTable`、`query` が `S1` であることを照らし、プロファイルごとに `query: profile=<プロファイル> feature=<鍵> level=<段階> reason=<理由> evidence=<根拠>` の 1 行を標準出力に出す。

| 試験 | 鍵 |
| ---- | -- |
| `polygon_line_feature_device_tests::polygon_mode_line_is_s1_vendor_table_over_the_device` | `FEATURE_POLYGON_MODE_LINE` |

確かめ方（macOS。device に触らない）: `cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::imp::polygon_line_feature_device_tests`（1 件が `ignored` と数えられる）。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | 規則と行 | #6463 |
| 2/3 | device の要る試験 | #6464 |
