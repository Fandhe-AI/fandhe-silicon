# Metal の背後実装の早い深度の試験・重心座標・頂点ごとの値の 3 機能の問合せの値（TASK-1166）の所在と本リポの現状

TASK-1166 の作業のうち、Metal の背後実装の `Capabilities::query`・`query_ex` が早い深度の試験・重心座標・頂点ごとの値の 3 機能に返す値の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。能力の表と問合せは [metal-capability-query](metal-capability-query.md) にある。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1166。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 表の行 | `crates/contract/src/backend_metal.rs` の `METAL_FEATURE_TABLE` の 3 行 | `grep -n 'feature: FEATURE_SHADER_EARLY_DEPTH_TEST\|feature: FEATURE_SHADER_BARYCENTRICS\|feature: FEATURE_SHADER_PER_VERTEX' crates/contract/src/backend_metal.rs` |
| 規則の当て方 | 同じファイルの `metal_evaluate` の `MetalRule::VendorTable` と `MetalRule::AppleFamilyAndMsl` | `grep -n 'fn metal_evaluate\|MetalRule::VendorTable =>\|MetalRule::AppleFamilyAndMsl { min, min_msl } =>' crates/contract/src/backend_metal.rs` |
| MSL の版の下限 | 同じファイルの `BARYCENTRICS_MIN_MSL`・`PER_VERTEX_MIN_MSL` | `grep -n 'const BARYCENTRICS_MIN_MSL\|const PER_VERTEX_MIN_MSL' crates/contract/src/backend_metal.rs` |
| 捕捉 | 同じファイルの `highest_apple_family`・`msl_version_for_macos` | `grep -n 'fn highest_apple_family\|fn msl_version_for_macos' crates/contract/src/backend_metal.rs` |
| device に触らない試験 | `backend_metal.rs` の `shader_misc_feature_tests` module | 下の「確かめ方」 |
| device の要る試験 | `crates/contract/src/backend_metal/imp/shader_misc_device_tests.rs` | 下の「device の要る試験（5/8・7/8）」 |

## 3 機能の行（2/8〜4/8）

| 鍵 | 規則 | `source` |
| -- | ---- | -------- |
| `FEATURE_SHADER_EARLY_DEPTH_TEST` | `MetalRule::VendorTable` | `Metal Shading Language Specification` |
| `FEATURE_SHADER_BARYCENTRICS` | `MetalRule::AppleFamilyAndMsl`（世代 7、MSL 2.3） | `Metal Feature Set Tables; Metal Shading Language Specification` |
| `FEATURE_SHADER_PER_VERTEX` | `MetalRule::AppleFamilyAndMsl`（世代 10、MSL 4.0） | `Metal Feature Set Tables; Metal Shading Language Specification` |

`metal_capability_of` が返す値は次のとおり。`MetalDevice` の `query`・`query_ex` は、この 3 鍵では `metal_capability_with_ledger` を通してこの値を返す。

| 鍵 | 条件 | level | 理由 | 根拠 |
| -- | ---- | ----- | ---- | ---- |
| `FEATURE_SHADER_EARLY_DEPTH_TEST` | 捕捉した値によらない（捕捉の失敗でも同じ） | `S1` | なし | `StaticVendorTable` |
| `FEATURE_SHADER_BARYCENTRICS` | Apple の GPU family の世代 7 以上かつ MSL 2.3 以上 | `S2` | なし | `RuntimeApi` |
| `FEATURE_SHADER_BARYCENTRICS` | 捕捉できて、上の条件に届かない（Apple の family なし・MSL の版が引けない場合を含む） | `Unsupported` | `NotSupported` | `RuntimeApi` |
| `FEATURE_SHADER_BARYCENTRICS` | 捕捉の失敗 | `S0` | なし | なし |
| `FEATURE_SHADER_PER_VERTEX` | Apple の GPU family の世代 10 以上かつ MSL 4.0 以上 | `S2` | なし | `RuntimeApi` |
| `FEATURE_SHADER_PER_VERTEX` | 捕捉できて、上の条件に届かない（Apple の family なし・MSL の版が引けない場合を含む） | `Unsupported` | `NotSupported` | `RuntimeApi` |
| `FEATURE_SHADER_PER_VERTEX` | 捕捉の失敗 | `S0` | なし | なし |

表の行数の変化と GPU family を世代 10 から問うことは、[metal-capability-query](metal-capability-query.md)・[capability-query-list](capability-query-list.md)・[metal-family-answer](metal-family-answer.md) の「今の値の補い（TASK-1166）」に置く。
`MetalRule::VendorTable` の行と `S1`・`StaticVendorTable` を返す鍵が 2 つになったことは、[metal-polygon-line-query](metal-polygon-line-query.md) の同じ名前の節に置く。

## device に触らない試験

`shader_misc_feature_tests` module の 9 本。どの OS でも流れる。

| 試験 | 照らす値 |
| ---- | -------- |
| `early_depth_test_has_one_vendor_table_row` | 早い深度の試験の表の行が 1 つで、規則が `MetalRule::VendorTable`、`source` が上の表の値 |
| `early_depth_test_is_s1_for_every_capture` | 捕捉の失敗・Apple の family なし・世代 1〜9 のどれでも、probe の結果によらず `S1`・理由なし・`StaticVendorTable` |
| `barycentrics_has_one_family_and_msl_row` | 重心座標の表の行が 1 つで、規則（世代 7、MSL 2.3）と `source` が上の表の値 |
| `barycentrics_need_apple7_and_the_msl_floor` | family なし・世代 6・7・9 × MSL の版なし・2.2・2.3・2.4 と、捕捉の失敗で、上の表の値 |
| `per_vertex_has_one_family_and_msl_row` | 頂点ごとの値の表の行が 1 つで、規則（世代 10、MSL 4.0）と `source` が上の表の値 |
| `per_vertex_needs_apple10_and_msl_4` | family なし・世代 6・9・10 × MSL の版なし・3.2・4.0・4.1 と、捕捉の失敗で、上の表の値 |
| `a_captured_apple10_reaches_the_per_vertex_row` | `highest_apple_family` が全部の問いに真を受けた捕捉（MSL 4.0）で `S2`、問いの上限を 9 にすると `Unsupported`・`NotSupported` |
| `apple10_changes_only_the_per_vertex_key` | 世代 9 と 10 で、機能・downlevel・limit・テクスチャの形式の鍵のうち値が変わるのは、MSL 4.0 のときの `FEATURE_SHADER_PER_VERTEX` だけ（MSL の版なし・3.2 では無し）。1 組のスレッドの総数の上限と、device の範囲の atomic の acquire・release の値も同じ |
| `the_three_features_have_baseline_diff_entries` | feature `test-support` のビルドだけ。比較基準（wgpu 30.0.1）との差の並びの鍵が 3 つの鍵の順で、`check_ledger_keys` が通る。並びの `Differs`・`Differs`・`Same` は置いた値で、この試験は比較基準を測らない |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::shader_misc_feature_tests
cargo test -p fandhe-silicon-contract --features backend-metal,test-support --lib backend_metal::shader_misc_feature_tests
cargo test -p fandhe-silicon-contract --all-features --lib backend_metal::shader_misc_feature_tests
```

1 本目は `8 passed; 0 failed; 0 ignored`。2 本目と 3 本目は `9 passed; 0 failed; 0 ignored`。

## device の要る試験（5/8・7/8）

`crates/contract/src/backend_metal/imp/shader_misc_device_tests.rs` に置く。macOS で、feature `graphics`・`native-blocking-wait`・`test-support` のある単体試験のビルドにだけ入る。
4 本とも `#[ignore = "touches the Metal device; run only in a dedicated device session"]` が付き、既定では流れない。

| 試験 | 照らす値 |
| ---- | -------- |
| `the_three_features_answer_as_the_table_says` | `ComputeOnly`・`Graphics` で開いた device の `query_ex`・`query` が、device に直接問うた GPU family と OS の版から引いた MSL の版による期待と一致する。鍵とプロファイルごとに 1 行出す |
| `barycentric_coordinates_match_the_cpu_reference` | 64×32 の描画先を覆う三角形の重心座標の色が、CPU の計算と `compare_pixels`・`T3` で一致する。重心座標が `S2` でない device では失敗になる |
| `an_early_test_with_a_depth_output_is_observed_at_creation` | 早い深度の試験の指定と深度の出力の片方だけを持つ関数はどちらも作れる。併せ持つ関数は、作られても、`msl` か `render-pipeline` の `ArtifactRejected` で拒まれても通り（ほかのエラーは失敗）、結果を 1 行出す |
| `a_fragment_behind_the_depth_does_not_write_with_early_tests` | 左半分に手前の深度を書いた描画先の全面の奥へ描き、早い深度の試験を指定した関数がバッファに書く印が、左半分は 0、右半分は全部印になる（`compare_pixels_exact`）。指定の無い関数の結果は 1 行出すだけ |

件数は行頭の `#[ignore` の数で 4 になる。

```bash
grep -c '^#\[ignore' crates/contract/src/backend_metal/imp/shader_misc_device_tests.rs
```

## 段

| 段 | イシュー |
| -- | -------- |
| 2/8 | #15297 |
| 3/8 | #15298 |
| 4/8 | #15299 |
| 5/8 | #15300 |
| 6/8 | #15301 |
| 7/8 | #15302 |
