# Metal の背後実装の形式の鍵の問合せの値（TASK-1315）の所在と本リポの現状

TASK-1315 の作業のうち、Metal の背後実装の `Capabilities::query`・`query_ex` が形式の鍵（`texformat:`）に返す値の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。能力の表と問合せは [metal-capability-query](metal-capability-query.md) にある。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1315。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 形式の鍵の表 | `crates/contract/src/backend_metal.rs` の `METAL_TEXTURE_FORMAT_TABLE`（15 行）。機能の表 `METAL_FEATURE_TABLE` とは別の静的な表 | `grep -n 'METAL_TEXTURE_FORMAT_TABLE' crates/contract/src/backend_metal.rs` |
| 引き分け | 同じファイルの `metal_capability_of`。鍵は `FeatureId` の完全一致で引く | `grep -n 'fn metal_capability_of' crates/contract/src/backend_metal.rs` |
| 規則の当て方 | 同じファイルの `metal_evaluate`（`MetalRule::AppleFamily`） | `grep -n 'fn metal_evaluate' crates/contract/src/backend_metal.rs` |
| device に触らない試験 | `backend_metal.rs` の `texture_format_key_tests` module の 3 本（どの OS でも流れる） | 下の「確かめ方」 |
| 15 鍵の値の device に触らない試験（2/4） | `backend_metal.rs` の `texture_format_capture_tests` module（どの OS でも流れる） | 下の「8 ビット系 15 鍵の値の device に触らない試験（2/4）」 |
| 15 鍵の問合せと作成の device の要る試験（3/4） | `crates/contract/tests/backend_metal_texture_format_query.rs`（`[[test]]` の feature は `backend-metal`・`graphics`・`test-support`。cfg は `target_os = "macos"`） | 下の「8 ビット系 15 鍵の問合せと作成の device の要る試験（3/4）」 |

## 8 ビット系 15 形式の鍵の表（1/4）

15 行はどれも `MetalRule::AppleFamily { min: 2, below: NotMet::NotSupported, without_apple: NotMet::NotSupported }` で、`source` は `Metal Feature Set Tables; MTLDevice.supportsFamily`。

| 定数（`fandhe_silicon_core::texture_format_key`） | 鍵 |
| ---- | ---- |
| `TEXFORMAT_R8_UNORM` | `texformat:R8Unorm` |
| `TEXFORMAT_R8_SNORM` | `texformat:R8Snorm` |
| `TEXFORMAT_R8_UINT` | `texformat:R8Uint` |
| `TEXFORMAT_R8_SINT` | `texformat:R8Sint` |
| `TEXFORMAT_RG8_UNORM` | `texformat:Rg8Unorm` |
| `TEXFORMAT_RG8_SNORM` | `texformat:Rg8Snorm` |
| `TEXFORMAT_RG8_UINT` | `texformat:Rg8Uint` |
| `TEXFORMAT_RG8_SINT` | `texformat:Rg8Sint` |
| `TEXFORMAT_RGBA8_UNORM` | `texformat:Rgba8Unorm` |
| `TEXFORMAT_RGBA8_UNORM_SRGB` | `texformat:Rgba8UnormSrgb` |
| `TEXFORMAT_RGBA8_SNORM` | `texformat:Rgba8Snorm` |
| `TEXFORMAT_RGBA8_UINT` | `texformat:Rgba8Uint` |
| `TEXFORMAT_RGBA8_SINT` | `texformat:Rgba8Sint` |
| `TEXFORMAT_BGRA8_UNORM` | `texformat:Bgra8Unorm` |
| `TEXFORMAT_BGRA8_UNORM_SRGB` | `texformat:Bgra8UnormSrgb` |

捕捉した値ごとに `metal_capability_of` が返す値は次のとおり。

| 捕捉した値 | level | 理由 | 根拠 |
| ---------- | ----- | ---- | ---- |
| Apple の GPU family が 2 以上 | `S2` | なし | `RuntimeApi` |
| Apple の GPU family が 1 | `Unsupported` | `NotSupported` | `RuntimeApi` |
| Apple の family なし | `Unsupported` | `NotSupported` | `RuntimeApi` |
| 捕捉の失敗 | `S0` | なし | なし |

表を引く順は、テクスチャを作る操作の行の鍵（feature `graphics` のとき）、機能の表、形式の鍵の表、表示先の表。どれにも行の無い鍵は `UNLISTED_FEATURE_QUERY`（`Unsupported`・`UnknownFeature`・根拠なし）になる。
`Capabilities::texture_format_features` は既定の本体のままで、形式の単位の値を返し、要素は持たない。

### device に触らない試験

| 試験 | 照らす値 |
| ---- | -------- |
| `texture_format_key_tests::fifteen_rows_carry_the_eight_bit_format_keys_and_the_family_rule` | 表の行の鍵の並びが上の 15 個と等しく、全行が上の規則で、15 鍵が `TEXTURE_FORMAT_QUERY_KEYS` にあり、機能の表・表示先の表に行が無い |
| `texture_format_key_tests::format_keys_follow_the_family_rule_through_metal_capability_of` | 15 鍵 × 世代 2・9・1・family なし・捕捉の失敗で、上の表の値 |
| `texture_format_key_tests::other_format_keys_have_no_row` | `TEXTURE_FORMAT_QUERY_KEYS` の 15 鍵以外が、捕捉の失敗・family なし・世代 1・9 で `UNLISTED_FEATURE_QUERY` |

### 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::texture_format_key_tests
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib backend_metal::texture_format_key_tests
cargo test -p fandhe-silicon-contract --all-features --lib backend_metal::texture_format_key_tests
```

3 本とも `3 passed; 0 failed; 0 ignored` になる。

## 8 ビット系 15 鍵の値の device に触らない試験（2/4）

捕捉の値は、捕捉の失敗・Apple の family なし・世代 1・6・9 の 5 つ。期待は `CapabilityQuery` のリテラルで書き、`metal_runtime_decided` を経由しない。

| 試験 | 照らす値 |
| ---- | -------- |
| `texture_format_capture_tests::fifteen_keys_by_five_captures` | 15 鍵が重ならず、5 つの捕捉の値で、捕捉の失敗は `S0`（理由・根拠なし）、family なし・世代 1 は `Unsupported`（`NotSupported`・`RuntimeApi`）、世代 6・9 は `S2`（`RuntimeApi`）。`S0` は捕捉の失敗だけ |
| `texture_format_capture_tests::format_unit_equals_query_ex_of_the_format_key` | `TEXTURE_FORMAT_ROWS` の 15 組で、`texture_format_features(format).format_query()` が同じ鍵の `query_ex` と等しく、上の値とも等しい |
| `texture_format_capture_tests::format_key_table_passes_the_common_checks`（`test-support` のとき） | `check_table_keys`・`check_table_queries`（5 つの捕捉の値）を通る |
| `texture_format_capture_tests::format_features_pass_the_common_frame`（`test-support` のとき） | `check_texture_format_features` が 5 つの捕捉の値で通る |

### 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::texture_format_capture_tests
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib backend_metal::texture_format_capture_tests
cargo test -p fandhe-silicon-contract --all-features --lib backend_metal::texture_format_capture_tests
```

先の 2 つは `2 passed; 0 failed; 0 ignored`、`--all-features` は `4 passed; 0 failed; 0 ignored` になる。

## 8 ビット系 15 鍵の問合せと作成の device の要る試験（3/4）

どちらも `#[ignore]` 付きで、`ComputeOnly`・`Graphics` の両プロファイルで流す。macOS 以外では 0 件になる。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `eight_bit_format_keys_pass_the_common_frame` | `check_texture_format_queries`・`check_texture_format_features`（`TEXTURE_FORMAT_ROWS` 全行）・`check_rowless_texture_format_keys`・`texture_format_keys_without_rows` | 15 組が `TEXTURE_FORMAT_ROWS` の組と 1 回ずつ一致し、4 つの検査が通り、15 鍵に行の無い鍵が無い。鍵ごとの level・理由・根拠を 1 行ずつ出す |
| `eight_bit_queries_match_2d_texture_creation` | `query_ex`・`TextureOps::create_texture`・`destroy_texture` | 15 鍵とも level が `Unsupported` でない。2D・4x4・mip 1・sample 1・`TEXTURE_BINDING \| COPY_DST` の作成の可否が、level が `S0`・`Unsupported` 以外かどうかと一致する。作れたときは形式と次元が入力と等しい |

`Rgba8Unorm` は上の 15 組に含まれ、同じ形で照らす。

### `Bgra8Unorm` の描画先

| 試験 | 照らす値 |
| ---- | -------- |
| `backend_metal::offscreen_format_device_tests::bgra8unorm_target_is_bgra8_with_four_bytes_per_pixel`（lib の試験） | 描画先の画素の形式が `MTLPixelFormat::BGRA8Unorm` |
| `graphics_device_creates_bgra8unorm_and_rgba32float_targets`（`backend_metal_offscreen_formats`） | 作成の成功と、device の識別子・世代が同じこと |

詳細は [metal-offscreen-target-formats](metal-offscreen-target-formats.md) にある。

### 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,graphics,test-support --test backend_metal_texture_format_query
cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --features backend-metal,graphics,test-support -- -D warnings
```

Linux では 1 本目は `running 0 tests` と `test result: ok. 0 passed; 0 failed; 0 ignored` になる。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/4 | 8 ビット系 15 形式の鍵の表 | #6722 |
| 2/4 | 8 ビット系 15 鍵の値の device に触らない試験 | #6723 |
| 3/4 | 8 ビット系 15 鍵の問合せと作成の device の要る試験 | #6724 |
