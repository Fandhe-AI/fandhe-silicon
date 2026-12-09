# Metal の背後実装の形式の鍵の問合せの値（TASK-1315）の所在と本リポの現状

TASK-1315 の作業のうち、Metal の背後実装の `Capabilities::query`・`query_ex` が形式の鍵（`texformat:`）に返す値の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。能力の表と問合せは [metal-capability-query](metal-capability-query.md) にある。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1315。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 形式の鍵の表 | `crates/contract/src/backend_metal.rs` の `METAL_TEXTURE_FORMAT_TABLE`（114 行）。機能の表 `METAL_FEATURE_TABLE` とは別の静的な表 | `grep -n 'METAL_TEXTURE_FORMAT_TABLE' crates/contract/src/backend_metal.rs` |
| 引き分け | 同じファイルの `metal_capability_of`。鍵は `FeatureId` の完全一致で引く | `grep -n 'fn metal_capability_of' crates/contract/src/backend_metal.rs` |
| 規則の当て方 | 同じファイルの `metal_evaluate`（`MetalRule::AppleFamily`・`MetalRule::BcCompression`） | `grep -n 'fn metal_evaluate' crates/contract/src/backend_metal.rs` |
| device に触らない試験 | `backend_metal.rs` の `texture_format_key_tests` module の 3 本（どの OS でも流れる） | 下の「確かめ方」 |
| 15 鍵の値の device に触らない試験（2/4） | `backend_metal.rs` の `texture_format_capture_tests` module（どの OS でも流れる） | 下の「8 ビット系 15 鍵の値の device に触らない試験（2/4）」 |
| 15 鍵の問合せと作成の device の要る試験（3/4） | `crates/contract/tests/backend_metal_texture_format_query.rs`（`[[test]]` の feature は `backend-metal`・`graphics`・`test-support`。cfg は `target_os = "macos"`） | 下の「8 ビット系 15 鍵の問合せと作成の device の要る試験（3/4）」 |
| 13 鍵の値の device に触らない試験（TASK-1317 の 2/4） | `backend_metal.rs` の `texture_format_wide_packed_capture_tests` module（どの OS でも流れる） | 下の「32 ビット系・詰め形式 13 鍵の値の device に触らない試験（TASK-1317 の 2/4）」 |
| 16 ビット系 15 鍵の値の device に触らない試験（TASK-1316 の 2/4） | `backend_metal.rs` の `texture_format_sixteen_bit_capture_tests` module（どの OS でも流れる。作成の計画との一致の試験は feature `graphics` のとき） | 下の「16 ビット系 15 形式の鍵の表と値の device に触らない試験（TASK-1316 の 2/4）」 |
| BC 14 鍵の値の device に触らない試験（TASK-1319 の 2/4） | `backend_metal.rs` の `texture_format_bc_capture_tests` module（どの OS でも流れる。作成の計画との一致の試験は feature `graphics` のとき） | 下の「BC 14 形式の鍵の表と値の device に触らない試験（TASK-1319 の 2/4）」 |
| ETC2・EAC 10 鍵と ASTC 42 鍵の値の device に触らない試験（TASK-1320 の 2/4） | `backend_metal.rs` の `texture_format_etc2_eac_astc_capture_tests` module（どの OS でも流れる。作成の計画との一致の試験は feature `graphics` のとき） | 下の「ETC2・EAC 10 形式と ASTC 42 組の鍵の表と値の device に触らない試験（TASK-1320 の 2/4）」 |
| depth-stencil 5 鍵の値の device に触らない試験（TASK-1321 の 2/4） | `backend_metal.rs` の `texture_format_depth_stencil_capture_tests` module（どの OS でも流れる。作成の計画との一致の試験は feature `graphics` のとき） | 下の「depth-stencil 5 形式の鍵の表と値の device に触らない試験（TASK-1321 の 2/4）」 |
| 13 鍵の問合せと作成の device の要る試験（TASK-1317 の 3/4） | `crates/contract/tests/backend_metal_texture_format_query.rs`（feature と cfg は上の 3/4 の行と同じ） | 下の「32 ビット系・詰め形式 13 鍵の問合せと作成の device の要る試験（TASK-1317 の 3/4）」 |
| 16 ビット系 15 鍵の問合せと作成の device の要る試験（TASK-1316 の 3/4） | `crates/contract/tests/backend_metal_texture_format_query.rs`（feature と cfg は上の 3/4 の行と同じ） | 下の「16 ビット系 15 鍵の問合せと作成の device の要る試験（TASK-1316 の 3/4）」 |
| BC 14 鍵の問合せと作成の device の要る試験（TASK-1319 の 3/4） | `crates/contract/tests/backend_metal_texture_format_query.rs`（feature と cfg は上の 3/4 の行と同じ） | 下の「BC 14 鍵の問合せと作成の device の要る試験（TASK-1319 の 3/4）」 |
| ETC2・EAC 10 鍵と ASTC 42 鍵の問合せと作成の device の要る試験（TASK-1320 の 3/4） | `crates/contract/tests/backend_metal_texture_format_query.rs`（feature と cfg は上の 3/4 の行と同じ） | 下の「ETC2・EAC 10 鍵と ASTC 42 鍵の問合せと作成の device の要る試験（TASK-1320 の 3/4）」 |
| depth-stencil 5 鍵の問合せと作成の device の要る試験（TASK-1321 の 3/4） | `crates/contract/tests/backend_metal_texture_format_query.rs`（feature と cfg は上の 3/4 の行と同じ） | 下の「depth-stencil 5 鍵の問合せと作成の device の要る試験（TASK-1321 の 3/4）」 |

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
| `texture_format_key_tests::rows_carry_the_registered_format_keys_and_the_family_rule` | 表の行の鍵の並びが上の 15 個に 13 個（下の「32 ビット系・詰め形式 13 形式の鍵の表（TASK-1317 の 1/4）」の並び）と 15 個（下の「16 ビット系 15 形式の鍵の表と値の device に触らない試験（TASK-1316 の 2/4）」の並び）を続けた 43 個と等しく、全行が上の規則で、43 鍵が `TEXTURE_FORMAT_QUERY_KEYS` にあり、機能の表・表示先の表に行が無い |
| `texture_format_key_tests::format_keys_follow_the_family_rule_through_metal_capability_of` | 43 鍵 × 世代 2・9・1・family なし・捕捉の失敗で、上の表の値 |
| `texture_format_key_tests::other_format_keys_have_no_row` | `TEXTURE_FORMAT_QUERY_KEYS` の 43 鍵以外が、捕捉の失敗・family なし・世代 1・9 で `UNLISTED_FEATURE_QUERY` |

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
| `backend_metal::imp::offscreen_format_device_tests::bgra8unorm_target_is_bgra8_with_four_bytes_per_pixel`（lib の試験） | 描画先の画素の形式が `MTLPixelFormat::BGRA8Unorm` |
| `graphics_device_creates_bgra8unorm_and_rgba32float_targets`（`backend_metal_offscreen_formats`） | 作成の成功と、device の識別子・世代が同じこと |

詳細は [metal-offscreen-target-formats](metal-offscreen-target-formats.md) にある。

### 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,graphics,test-support --test backend_metal_texture_format_query
cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --features backend-metal,graphics,test-support -- -D warnings
```

Linux では 1 本目は `running 0 tests` と `test result: ok. 0 passed; 0 failed; 0 ignored` になる。

## 32 ビット系・詰め形式 13 形式の鍵の表（TASK-1317 の 1/4）

`METAL_TEXTURE_FORMAT_TABLE` の末尾に 13 行を足している。13 行はどれも `MetalRule::AppleFamily { min: 2, below: NotMet::NotSupported, without_apple: NotMet::NotSupported }` で、`source` は `Metal Feature Set Tables; MTLDevice.supportsFamily`。値は上の 8 ビット系の節の捕捉の値ごとの表と同じ（Apple2 以上は `S2`・`RuntimeApi`、届かない GPU と family の無い GPU は `Unsupported`・`NotSupported`・`RuntimeApi`、捕捉の失敗は `S0`）。

行の並びは `TEXTURE_FORMAT_QUERY_KEYS` の中の相対の順。

| 鍵の定数（`fandhe_silicon_core::texture_format_key`） |
| --- |
| `TEXFORMAT_R32_UINT` |
| `TEXFORMAT_R32_SINT` |
| `TEXFORMAT_R32_FLOAT` |
| `TEXFORMAT_RGB9E5_UFLOAT` |
| `TEXFORMAT_RGB10A2_UINT` |
| `TEXFORMAT_RGB10A2_UNORM` |
| `TEXFORMAT_RG11B10_UFLOAT` |
| `TEXFORMAT_RG32_UINT` |
| `TEXFORMAT_RG32_SINT` |
| `TEXFORMAT_RG32_FLOAT` |
| `TEXFORMAT_RGBA32_UINT` |
| `TEXFORMAT_RGBA32_SINT` |
| `TEXFORMAT_RGBA32_FLOAT` |

`texture_format_key_tests` の 3 本が 28 鍵を照らす。

| 試験 | 前 → 後 |
| --- | --- |
| `rows_carry_the_registered_format_keys_and_the_family_rule` | 行の鍵の並び 15 → 28、鍵ごとの照らしの対象 15 → 28 |
| `format_keys_follow_the_family_rule_through_metal_capability_of` | 回す鍵 15 → 28 |
| `other_format_keys_have_no_row` | 除く鍵 15 → 28 |

確かめ方: `cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::texture_format_key_tests`（`backend-metal,graphics` と `--all-features` の組でも同じ）。期待は `test result: ok. 3 passed; 0 failed; 0 ignored`。

## 32 ビット系・詰め形式 13 鍵の値の device に触らない試験（TASK-1317 の 2/4）

捕捉の値は、捕捉の失敗・Apple の family なし・世代 1・6・9 の 5 つ。期待は `CapabilityQuery` のリテラルで書き、`metal_runtime_decided` を経由しない。

| 試験 | 照らす値 |
| ---- | -------- |
| `texture_format_wide_packed_capture_tests::thirteen_keys_by_five_captures` | 13 鍵が重ならず、`TEXTURE_FORMAT_QUERY_KEYS` にあり、形式の鍵の表に 1 行ずつ、機能の表・表示先の表に行が無い。5 つの捕捉の値で、捕捉の失敗は `S0`（理由・根拠なし）、family なし・世代 1 は `Unsupported`（`NotSupported`・`RuntimeApi`）、世代 6・9 は `S2`（`RuntimeApi`）。`S0` は捕捉の失敗だけ |
| `texture_format_wide_packed_capture_tests::format_unit_equals_query_ex_of_the_wide_and_packed_keys` | `TEXTURE_FORMAT_ROWS` の 13 組で、`texture_format_features(format).format_query()` が同じ鍵の `query_ex` と等しく、上の値とも等しい |
| `texture_format_wide_packed_capture_tests::wide_and_packed_rows_pass_the_common_table_checks`（`test-support` のとき） | 形式の鍵の表が `check_table_keys`・`check_table_queries`（5 つの捕捉の値）を通る |
| `texture_format_wide_packed_capture_tests::wide_and_packed_keys_are_looked_up_by_exact_match` | 似た綴りの鍵・空の鍵・上限と downlevel の鍵の全件が、5 つの捕捉の値で `metal_capability_of` と `query_ex` の両方とも `UNLISTED_FEATURE_QUERY` |

### 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::texture_format_wide_packed_capture_tests
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib backend_metal::texture_format_wide_packed_capture_tests
cargo test -p fandhe-silicon-contract --all-features --lib backend_metal::texture_format_wide_packed_capture_tests
```

先の 2 つは `3 passed; 0 failed; 0 ignored`、`--all-features` は `4 passed; 0 failed; 0 ignored` になる。

## 32 ビット系・詰め形式 13 鍵の問合せと作成の device の要る試験（TASK-1317 の 3/4）

どちらも `#[ignore]` 付きで、`ComputeOnly`・`Graphics` の両プロファイルで流す。macOS 以外では 0 件になる。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `wide_and_packed_format_keys_pass_the_common_frame` | `check_texture_format_queries`・`check_texture_format_features`（`TEXTURE_FORMAT_ROWS` 全行）・`check_rowless_texture_format_keys`・`texture_format_keys_without_rows` | 13 組が `TEXTURE_FORMAT_ROWS` の組と 1 回ずつ一致し、4 つの検査が通り、13 鍵に行の無い鍵が無い。13 鍵とも `query_ex` が level `S2`・理由なし・根拠 `RuntimeApi`（`Unsupported` でない）。鍵ごとの level・理由・根拠を 1 行ずつ出す |
| `wide_and_packed_queries_match_2d_texture_creation` | `query_ex`・`TextureOps::create_texture`・`destroy_texture` | 13 鍵とも level が `Unsupported` でない。2D・4x4・mip 1・sample 1・`TEXTURE_BINDING \| COPY_DST` の作成の可否が、level が `S0`・`Unsupported` 以外かどうかと一致する。作れたときは形式と次元が入力と等しい |

### `Rgba32Float` の描画先

| 試験 | 照らす値 |
| ---- | -------- |
| `backend_metal::imp::offscreen_format_device_tests::rgba32float_target_is_rgba32float_with_sixteen_bytes_per_pixel`（lib の試験） | 描画先の画素の形式が `MTLPixelFormat::RGBA32Float`、1 画素 16 バイト |
| `graphics_device_creates_bgra8unorm_and_rgba32float_targets`（`backend_metal_offscreen_formats`） | 作成の成功と、device の識別子・世代が同じこと |

詳細は [metal-offscreen-target-formats](metal-offscreen-target-formats.md) にある。

### 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,graphics,test-support --test backend_metal_texture_format_query
cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --features backend-metal,graphics,test-support -- -D warnings
```

Linux では 1 本目は `running 0 tests` と `test result: ok. 0 passed; 0 failed; 0 ignored` になる。

## 完了の条件の確かめ（4/4）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1315。ポインタのみ）。
時点のコミットは `9b7b7fb7`。1/4 の squash は `b319d0d8`、2/4 の squash は `99ff0b60`、3/4 の squash は `9b7b7fb7`。
device の要る 2 本は流していない（`--ignored` を付けない）。(3)・(4)・(5) のコマンドは時点のコミットを作業木に取り出して流した。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言の数 | `backend_metal.rs` の行頭の `#[test]`・`#[ignore` を `b319d0d8^`・`b319d0d8`・`99ff0b60`・`9b7b7fb7` の 4 点で数える。`backend_metal_texture_format_query.rs` の行頭の `#[ignore` も数える | `#[test]` は 597 → 600 → 604 → 604、`#[ignore` は 4 点とも 218。`backend_metal_texture_format_query.rs` は 2 |
| (2) | 試験の名前と `#[ignore]` | 頁に挙げた試験の関数を `9b7b7fb7` で引き、device の要る 4 本は直前の行も見る | 引いた 11 本とも在り、device の要る 4 本の直前に `#[ignore = "touches the Metal device; run only in a dedicated device session"]` |
| (3) | device に触らない試験 | `texture_format_key_tests`・`texture_format_capture_tests` を 3 つの feature の組で流す | 下の出力。すべて `failed` 0 |
| (4) | device の要る試験のファイル（0 件の確認）と unsafe の個数の試験 | `backend_metal_texture_format_query` を `--ignored` なしで流し、`backend_metal_unsafe_count` を流す。macOS 向けの型検査を流す | Linux では `running 0 tests`、unsafe の個数の試験は `1 passed`、`aarch64-apple-darwin` の clippy は警告なしで終わる |
| (5) | 依存と crates の差 | 1/4・2/4・3/4 の各 squash の差 | `Cargo.lock`・`deps-approved.toml`・ルートの `Cargo.toml`・`crates/core` の差は空。`crates` の差は 1/4・2/4 が `crates/contract/src/backend_metal.rs` だけ、3/4 が `crates/contract/Cargo.toml` と `crates/contract/tests/backend_metal_texture_format_query.rs`。`unsafe` を含む行は 4 点とも 25。`make deps-check` は ok |
| (6) | CI | 3/4 の squash の push の `ci.yml` の run | 1/4・2/4 の squash は 3/4 の squash の祖先（`exit=0`）。run は `success`、headSha は `9b7b7fb7…`。`make verify`・`make deny`・macOS の `make verify + build-profiles`・`ci-complete` の各 job は `success` |
| (7) | CI のログの試験の行 | verify の job と macOS の job のログ | device に触らない 3 本と 4 本は `ok`、device の要る 2 本は macOS の job で `ignored`（Linux の job のログには出ない） |

- (1) 試験の宣言の数（`b319d0d8^`・`b319d0d8`・`99ff0b60`・`9b7b7fb7` の順。各コミットの `backend_metal.rs` に当てた出力）:

    ```text
    $ grep -c '^[[:space:]]*#\[test\]'
    597
    600
    604
    604
    $ grep -c '^[[:space:]]*#\[ignore'
    218
    218
    218
    218
    ```

- (2) 試験の名前（`9b7b7fb7` の行番号。`backend_metal.rs` の 8 本と、`backend_metal_texture_format_query.rs` の 2 本と、`backend_metal_offscreen_formats.rs` の 1 本）:

    ```text
    backend_metal.rs
    5534:    fn fifteen_rows_carry_the_eight_bit_format_keys_and_the_family_rule() {
    5559:    fn format_keys_follow_the_family_rule_through_metal_capability_of() {
    5591:    fn other_format_keys_have_no_row() {
    5684:    fn fifteen_keys_by_five_captures() {
    5706:    fn format_unit_equals_query_ex_of_the_format_key() {
    5725:    fn format_key_table_passes_the_common_checks() {
    5748:    fn format_features_pass_the_common_frame() {
    17110:        #[ignore = "touches the Metal device; run only in a dedicated device session"]
    17111:        fn bgra8unorm_target_is_bgra8_with_four_bytes_per_pixel() {
    backend_metal_texture_format_query.rs
    83:#[ignore = "touches the Metal device; run only in a dedicated device session"]
    84:fn eight_bit_format_keys_pass_the_common_frame() {
    120:#[ignore = "touches the Metal device; run only in a dedicated device session"]
    121:fn eight_bit_queries_match_2d_texture_creation() {
    backend_metal_offscreen_formats.rs
    16:#[ignore = "touches the Metal device; run only in a dedicated device session"]
    17:fn graphics_device_creates_bgra8unorm_and_rgba32float_targets() {
    ```

- (3)・(4) `test result:` の行（`running` の行と合わせて抜く）:

    ```text
    $ cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::texture_format_key_tests
    running 3 tests
    test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 305 filtered out
    $ cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib backend_metal::texture_format_key_tests
    running 3 tests
    test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 347 filtered out
    $ cargo test -p fandhe-silicon-contract --all-features --lib backend_metal::texture_format_key_tests
    running 3 tests
    test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 1228 filtered out
    $ cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::texture_format_capture_tests
    running 2 tests
    test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 306 filtered out
    $ cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib backend_metal::texture_format_capture_tests
    running 2 tests
    test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 348 filtered out
    $ cargo test -p fandhe-silicon-contract --all-features --lib backend_metal::texture_format_capture_tests
    running 4 tests
    test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 1227 filtered out
    $ cargo test -p fandhe-silicon-contract --features backend-metal,graphics,test-support --test backend_metal_texture_format_query
    running 0 tests
    test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
    $ cargo test -p fandhe-silicon-contract --features backend-metal --test backend_metal_unsafe_count
    running 1 test
    test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
    ```

- (5) 依存と crates の差（各 squash の `git diff --name-only <squash>^ <squash> -- crates` と、`unsafe` を含む行の数）:

    ```text
    b319d0d8: crates/contract/src/backend_metal.rs
    99ff0b60: crates/contract/src/backend_metal.rs
    9b7b7fb7: crates/contract/Cargo.toml
              crates/contract/tests/backend_metal_texture_format_query.rs
    unsafe を含む行（backend_metal.rs）: 25 / 25 / 25 / 25
    $ make deps-check
    [deps-check.sh] ok: all dependency requirements are pinned to =x.y.z and match deps-approved.toml
    ```

- (6) CI（`9b7b7fb7` の main の push の `ci.yml` の run `47838529760`）:

    ```text
    success
    9b7b7fb726a4cd05a09592b2cdbdcf2e9ab56ccf
    146696020410 make deny (cargo-deny) success
    146696020440 make verify (fmt + clippy + test) success
    146696356536 make verify + build-profiles (macos-latest) success
    146740572679 ci-complete success
    ```

- (7) CI のログの試験の行（job `146696356536` の macOS の job。`sort | uniq -c` の左の数は feature の組ごとに流れた回数）:

    ```text
          2 eight_bit_format_keys_pass_the_common_frame ... ignored, touches the Metal device; run only in a dedicated device session
          2 eight_bit_queries_match_2d_texture_creation ... ignored, touches the Metal device; run only in a dedicated device session
          8 texture_format_capture_tests::fifteen_keys_by_five_captures ... ok
          3 texture_format_capture_tests::format_features_pass_the_common_frame ... ok
          3 texture_format_capture_tests::format_key_table_passes_the_common_checks ... ok
          8 texture_format_capture_tests::format_unit_equals_query_ex_of_the_format_key ... ok
          8 texture_format_key_tests::fifteen_rows_carry_the_eight_bit_format_keys_and_the_family_rule ... ok
          8 texture_format_key_tests::format_keys_follow_the_family_rule_through_metal_capability_of ... ok
          8 texture_format_key_tests::other_format_keys_have_no_row ... ok
    ```

    verify の job `146696020440` は、上の 9 行のうち device の要る 2 本を除いた 7 本が、同じ回数で `ok`。

### device の要る試験の流し方と出力の見方

device の要る試験は 4 本で、どれも `#[ignore]` 付き。

| 試験 | 所在 |
| ---- | ---- |
| `eight_bit_format_keys_pass_the_common_frame` | `crates/contract/tests/backend_metal_texture_format_query.rs` |
| `eight_bit_queries_match_2d_texture_creation` | 同上 |
| `graphics_device_creates_bgra8unorm_and_rgba32float_targets` | `crates/contract/tests/backend_metal_offscreen_formats.rs`（`Bgra8Unorm` の描画先） |
| `backend_metal::imp::offscreen_format_device_tests::bgra8unorm_target_is_bgra8_with_four_bytes_per_pixel` | `crates/contract/src/backend_metal.rs`（lib の試験） |

device の専用の回の手順は [metal-run-procedure](metal-run-procedure.md) にある。流すコマンドは次のとおり。

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,graphics,test-support --test backend_metal_texture_format_query -- --ignored --nocapture
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --test backend_metal_offscreen_formats -- --ignored
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib backend_metal::imp::offscreen_format_device_tests::bgra8unorm_target_is_bgra8_with_four_bytes_per_pixel -- --ignored
```

出力の見方は次のとおり。

- macOS 以外では `running 0 tests` で、0 件。
- macOS で `--ignored` を付けないと、4 本とも `ignored, touches the Metal device; run only in a dedicated device session` と数えられる。
- `--ignored --nocapture` を付けると、`eight_bit_format_keys_pass_the_common_frame` が 15 鍵それぞれの level・理由・根拠を 1 行ずつ出す。4 本とも `ok` なら、「8 ビット系 15 鍵の問合せと作成の device の要る試験（3/4）」の表の値が成り立っている。
- `eight_bit_queries_match_2d_texture_creation` が落ちるときは、問合せの level と 2D テクスチャの作成の可否が食い違っている。

## 完了の条件の確かめ（TASK-1317 の 4/4）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1317。ポインタのみ）。
時点のコミットは `72d88f4f`。1/4 の squash は `6a6c2e2d`、2/4 の squash は `a0c190f6`、3/4 の squash は `72d88f4f`。
device の要る 4 本は流していない（`--ignored` を付けない）。(3)・(4)・(5) のコマンドは、`crates/contract` と本頁が `72d88f4f` と差のない作業木で流した。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言の数 | `backend_metal.rs` の行頭の `#[test]`・`#[ignore` を `6a6c2e2d^`・`6a6c2e2d`・`a0c190f6`・`72d88f4f` の 4 点で数える。`backend_metal_texture_format_query.rs` の行頭の `#[ignore` も数える | `#[test]` は 604 → 604 → 608 → 608、`#[ignore` は 4 点とも 218。`backend_metal_texture_format_query.rs` は 2 → 2 → 2 → 4 |
| (2) | 試験の名前と `#[ignore]` | 頁に挙げた試験の関数を `72d88f4f` で引き、device の要る 4 本は直前の行も見る | 引いた 11 本とも在り、device の要る 4 本の直前に `#[ignore = "touches the Metal device; run only in a dedicated device session"]` |
| (3) | 13 鍵の値の表の行 | `METAL_TEXTURE_FORMAT_TABLE` の 13 個の `TEXFORMAT_*` の行と、行の規則を数える | 表は 28 行。13 鍵の行は表の中に 1 行ずつ在り、規則は 13 行とも `MetalRule::AppleFamily { min: 2, … }` |
| (4) | device に触らない試験 | `texture_format_key_tests`・`texture_format_wide_packed_capture_tests` を 3 つの feature の組で流す | 下の出力。すべて `failed` 0 |
| (5) | device の要る試験のファイル（0 件の確認）と unsafe の個数の試験 | `backend_metal_texture_format_query` を `--ignored` なしで流し、`backend_metal_unsafe_count` を流す。macOS 向けの型検査を流す | Linux では `running 0 tests`、unsafe の個数の試験は `1 passed`、`aarch64-apple-darwin` の clippy は警告なしで終わる |
| (6) | 依存と crates の差 | 1/4・2/4・3/4 の各 squash の差 | `Cargo.lock`・`deps-approved.toml`・ルートの `Cargo.toml`・`crates/*/Cargo.toml`・`crates/core` の差は空。`crates` の差は 1/4・2/4 が `crates/contract/src/backend_metal.rs` だけ、3/4 が `crates/contract/tests/backend_metal_texture_format_query.rs` だけ。`unsafe` を含む行は 4 点とも 25。`make deps-check` は ok |
| (7) | CI | 3/4 の squash の push の `ci.yml` の run | 1/4・2/4 の squash は 3/4 の squash の祖先（`exit=0`）。run は `success`、headSha は `72d88f4f…`。`make verify`・`make deny`・`make check`・macOS の `make verify + build-profiles`・`ci-complete` の各 job は `success` |
| (8) | CI のログの試験の行 | verify の job と macOS の job のログ | device に触らない 7 本は `ok`、device の要る 4 本は macOS の job で `ignored`（Linux の job のログには device の要る 4 本は出ない） |

- (1) 試験の宣言の数（`6a6c2e2d^`・`6a6c2e2d`・`a0c190f6`・`72d88f4f` の順）:

    ```text
    backend_metal.rs  #[test]: 604 / 604 / 608 / 608
    backend_metal.rs  #[ignore: 218 / 218 / 218 / 218
    backend_metal_texture_format_query.rs  #[ignore: 2 / 2 / 2 / 4
    ```

- (2) 試験の名前（`72d88f4f` の行番号。`backend_metal.rs` の 8 本と、`backend_metal_texture_format_query.rs` の 2 本と、`backend_metal_offscreen_formats.rs` の 1 本）:

    ```text
    backend_metal.rs
    5679:    fn rows_carry_the_registered_format_keys_and_the_family_rule() {
    5704:    fn format_keys_follow_the_family_rule_through_metal_capability_of() {
    5736:    fn other_format_keys_have_no_row() {
    5982:    fn thirteen_keys_by_five_captures() {
    6012:    fn format_unit_equals_query_ex_of_the_wide_and_packed_keys() {
    6031:    fn wide_and_packed_rows_pass_the_common_table_checks() {
    6052:    fn wide_and_packed_keys_are_looked_up_by_exact_match() {
    17447:        #[ignore = "touches the Metal device; run only in a dedicated device session"]
    17448:        fn rgba32float_target_is_rgba32float_with_sixteen_bytes_per_pixel() {
    backend_metal_texture_format_query.rs
    187:#[ignore = "touches the Metal device; run only in a dedicated device session"]
    188:fn wide_and_packed_format_keys_pass_the_common_frame() {
    231:#[ignore = "touches the Metal device; run only in a dedicated device session"]
    232:fn wide_and_packed_queries_match_2d_texture_creation() {
    backend_metal_offscreen_formats.rs
    16:#[ignore = "touches the Metal device; run only in a dedicated device session"]
    17:fn graphics_device_creates_bgra8unorm_and_rgba32float_targets() {
    ```

- (3) 13 鍵の値の表の行（`backend_metal.rs` の `METAL_TEXTURE_FORMAT_TABLE`。行は 5073 行目から 9 行ずつ）:

    ```text
    4936: static METAL_TEXTURE_FORMAT_TABLE: [FeatureRow<MetalRule>; 28] = [
    5073: feature: TEXFORMAT_R32_UINT         5082: feature: TEXFORMAT_R32_SINT
    5091: feature: TEXFORMAT_R32_FLOAT        5100: feature: TEXFORMAT_RGB9E5_UFLOAT
    5109: feature: TEXFORMAT_RGB10A2_UINT     5118: feature: TEXFORMAT_RGB10A2_UNORM
    5127: feature: TEXFORMAT_RG11B10_UFLOAT   5136: feature: TEXFORMAT_RG32_UINT
    5145: feature: TEXFORMAT_RG32_SINT        5154: feature: TEXFORMAT_RG32_FLOAT
    5163: feature: TEXFORMAT_RGBA32_UINT      5172: feature: TEXFORMAT_RGBA32_SINT
    5181: feature: TEXFORMAT_RGBA32_FLOAT
    表の中の `feature:` の行: 28、`min: 2` の行: 28、13 行の範囲の `MetalRule::AppleFamily`: 13
    ```

- (4) `test result:` の行（`running` の行と合わせて抜く）:

    ```text
    $ cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::texture_format_key_tests
    running 3 tests
    test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 308 filtered out
    $ cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::texture_format_wide_packed_capture_tests
    running 3 tests
    test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 308 filtered out
    $ cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib backend_metal::texture_format_key_tests
    running 3 tests
    test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 350 filtered out
    $ cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib backend_metal::texture_format_wide_packed_capture_tests
    running 3 tests
    test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 350 filtered out
    $ cargo test -p fandhe-silicon-contract --all-features --lib backend_metal::texture_format_key_tests
    running 3 tests
    test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 1237 filtered out
    $ cargo test -p fandhe-silicon-contract --all-features --lib backend_metal::texture_format_wide_packed_capture_tests
    running 4 tests
    test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 1236 filtered out
    ```

- (5) device の要る試験のファイルと unsafe の個数の試験:

    ```text
    $ cargo test -p fandhe-silicon-contract --features backend-metal,graphics,test-support --test backend_metal_texture_format_query
    running 0 tests
    test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
    $ cargo test -p fandhe-silicon-contract --features backend-metal --test backend_metal_unsafe_count
    running 1 test
    test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
    $ cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --features backend-metal,graphics,test-support -- -D warnings
    Finished `dev` profile [unoptimized + debuginfo] target(s)
    ```

- (6) 依存と crates の差（各 squash の `git diff --name-only <squash>^ <squash> -- crates` と、`unsafe` を含む行の数）:

    ```text
    6a6c2e2d: crates/contract/src/backend_metal.rs
    a0c190f6: crates/contract/src/backend_metal.rs
    72d88f4f: crates/contract/tests/backend_metal_texture_format_query.rs
    unsafe を含む行（backend_metal.rs）: 25 / 25 / 25 / 25
    $ make deps-check
    [deps-check.sh] ok: all dependency requirements are pinned to =x.y.z and match deps-approved.toml
    ```

- (7) CI（`72d88f4f` の main の push の `ci.yml` の run `47897765671`）:

    ```text
    completed success
    72d88f4fcbe447c630b7caad9e28892115341ccd
    146905150584 make deny (cargo-deny) success
    146905150640 make check (editorconfig-checker + shellcheck) success
    146905150717 make verify (fmt + clippy + test) success
    146905386241 make verify + build-profiles (macos-latest) success
    146912642521 ci-complete success
    ```

- (8) CI のログの試験の行（`sort | uniq -c` の左の数は feature の組ごとに流れた回数。`graphics_device_creates_bgra8unorm_and_rgba32float_targets` は Vulkan の試験にも同じ名前があり、その行は `ignored, requires a Vulkan device` なので除く）:

    macOS の job `146905386241`:

    ```text
          2 backend_metal::imp::offscreen_format_device_tests::rgba32float_target_is_rgba32float_with_sixteen_bytes_per_pixel ... ignored, touches the Metal device; run only in a dedicated device session
          8 backend_metal::texture_format_key_tests::format_keys_follow_the_family_rule_through_metal_capability_of ... ok
          8 backend_metal::texture_format_key_tests::other_format_keys_have_no_row ... ok
          8 backend_metal::texture_format_key_tests::rows_carry_the_registered_format_keys_and_the_family_rule ... ok
          8 backend_metal::texture_format_wide_packed_capture_tests::format_unit_equals_query_ex_of_the_wide_and_packed_keys ... ok
          8 backend_metal::texture_format_wide_packed_capture_tests::thirteen_keys_by_five_captures ... ok
          8 backend_metal::texture_format_wide_packed_capture_tests::wide_and_packed_keys_are_looked_up_by_exact_match ... ok
          3 backend_metal::texture_format_wide_packed_capture_tests::wide_and_packed_rows_pass_the_common_table_checks ... ok
          2 graphics_device_creates_bgra8unorm_and_rgba32float_targets ... ignored, touches the Metal device; run only in a dedicated device session
          2 wide_and_packed_format_keys_pass_the_common_frame ... ignored, touches the Metal device; run only in a dedicated device session
          2 wide_and_packed_queries_match_2d_texture_creation ... ignored, touches the Metal device; run only in a dedicated device session
    ```

    verify の job `146905150717` は、上のうち device に触らない 7 本が、同じ回数で `ok`。device の要る 4 本の行は無い。

### 13 鍵の device の要る試験の流し方と出力の見方

device の要る試験は 4 本で、どれも `#[ignore]` 付き。

| 試験 | 所在 |
| ---- | ---- |
| `wide_and_packed_format_keys_pass_the_common_frame` | `crates/contract/tests/backend_metal_texture_format_query.rs` |
| `wide_and_packed_queries_match_2d_texture_creation` | 同上 |
| `graphics_device_creates_bgra8unorm_and_rgba32float_targets` | `crates/contract/tests/backend_metal_offscreen_formats.rs`（`Rgba32Float` の描画先） |
| `backend_metal::imp::offscreen_format_device_tests::rgba32float_target_is_rgba32float_with_sixteen_bytes_per_pixel` | `crates/contract/src/backend_metal.rs`（lib の試験） |

device の専用の回の手順は [metal-run-procedure](metal-run-procedure.md) にある。流すコマンドは次のとおり。

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,graphics,test-support --test backend_metal_texture_format_query wide_and_packed -- --ignored --nocapture
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --test backend_metal_offscreen_formats -- --ignored
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib backend_metal::imp::offscreen_format_device_tests::rgba32float_target_is_rgba32float_with_sixteen_bytes_per_pixel -- --ignored
```

出力の見方は次のとおり。

- macOS 以外では `running 0 tests` で、0 件。
- macOS で `--ignored` を付けないと、4 本とも `ignored, touches the Metal device; run only in a dedicated device session` と数えられる。
- `--ignored --nocapture` を付けると、`wide_and_packed_format_keys_pass_the_common_frame` が 13 鍵それぞれの level・理由・根拠を 1 行ずつ出す。
- `wide_and_packed_queries_match_2d_texture_creation` が落ちるときは、問合せの level と 2D テクスチャの作成の可否が食い違っている。

## 16 ビット系 15 形式の鍵の表と値の device に触らない試験（TASK-1316 の 2/4）

`METAL_TEXTURE_FORMAT_TABLE` の末尾に 16 ビット系 15 形式の行を足した。各行の規則は `MetalRule::AppleFamily { min: 2, below: NotMet::NotSupported, without_apple: NotMet::NotSupported }`、`source` は `"Metal Feature Set Tables; MTLDevice.supportsFamily"`。
行の並びは `TEXTURE_FORMAT_QUERY_KEYS` の中の相対の順で、値は上の 8 ビット系の表と同じ（世代 2 以上は `S2`・`RuntimeApi`、世代 1・family なしは `Unsupported`・`NotSupported`・`RuntimeApi`、捕捉の失敗は `S0`）。機能の表 `METAL_FEATURE_TABLE`・`MetalCapabilitySnapshot`・`MetalRule` は変わらない。

| 定数（`fandhe_silicon_core::texture_format_key`） | 鍵 |
| ---- | ---- |
| `TEXFORMAT_R16_UINT` | `texformat:R16Uint` |
| `TEXFORMAT_R16_SINT` | `texformat:R16Sint` |
| `TEXFORMAT_R16_UNORM` | `texformat:R16Unorm` |
| `TEXFORMAT_R16_SNORM` | `texformat:R16Snorm` |
| `TEXFORMAT_R16_FLOAT` | `texformat:R16Float` |
| `TEXFORMAT_RG16_UINT` | `texformat:Rg16Uint` |
| `TEXFORMAT_RG16_SINT` | `texformat:Rg16Sint` |
| `TEXFORMAT_RG16_UNORM` | `texformat:Rg16Unorm` |
| `TEXFORMAT_RG16_SNORM` | `texformat:Rg16Snorm` |
| `TEXFORMAT_RG16_FLOAT` | `texformat:Rg16Float` |
| `TEXFORMAT_RGBA16_UINT` | `texformat:Rgba16Uint` |
| `TEXFORMAT_RGBA16_SINT` | `texformat:Rgba16Sint` |
| `TEXFORMAT_RGBA16_UNORM` | `texformat:Rgba16Unorm` |
| `TEXFORMAT_RGBA16_SNORM` | `texformat:Rgba16Snorm` |
| `TEXFORMAT_RGBA16_FLOAT` | `texformat:Rgba16Float` |

`texture_format_key_tests` の 3 本は、表の行の並びと鍵の一覧に 15 鍵を続けた。

| 試験 | 前 → 後 |
| --- | --- |
| 表の長さ（`METAL_TEXTURE_FORMAT_TABLE`） | 28 → 43 |
| `rows_carry_the_registered_format_keys_and_the_family_rule` | 行の鍵の並び 28 → 43、鍵ごとの照らしの対象 28 → 43 |
| `format_keys_follow_the_family_rule_through_metal_capability_of` | 回す鍵 28 → 43 |
| `other_format_keys_have_no_row` | 除く鍵 28 → 43 |

### device に触らない試験

| 試験 | 照らす値 |
| ---- | -------- |
| `texture_format_sixteen_bit_capture_tests::sixteen_bit_keys_by_five_captures` | 15 鍵が重ならず、`TEXTURE_FORMAT_QUERY_KEYS` にあり、形式の鍵の表に 1 行ずつ、機能の表・表示先の表に行が無い。5 つの捕捉の値（捕捉の失敗・family なし・世代 1・6・9）で上の値。`S0` は捕捉の失敗だけ |
| `texture_format_sixteen_bit_capture_tests::format_unit_equals_query_ex_of_the_sixteen_bit_keys` | `TEXTURE_FORMAT_ROWS` の 15 組で、`texture_format_features(format).format_query()` が同じ鍵の `query_ex` と等しく、上の値とも等しい |
| `texture_format_sixteen_bit_capture_tests::sixteen_bit_rows_pass_the_common_table_checks`（`test-support` のとき） | 形式の鍵の表が `check_table_keys`・`check_table_queries`（5 つの捕捉の値）を通る |
| `texture_format_sixteen_bit_capture_tests::sixteen_bit_keys_are_looked_up_by_exact_match` | 似た綴りの鍵・空の鍵・上限と downlevel の鍵の全件が、5 つの捕捉の値で `metal_capability_of` と `query_ex` の両方とも `UNLISTED_FEATURE_QUERY` |
| `texture_format_sixteen_bit_capture_tests::sixteen_bit_norm_plans_match_the_queries`（`graphics` のとき） | `R16Unorm`・`R16Snorm`・`Rg16Unorm`・`Rg16Snorm`・`Rgba16Unorm`・`Rgba16Snorm` の 6 形式で、Apple の family なし・世代 1 は作成の計画が `Unsupported`（`create_texture`・Metal）かつ問合せが `Unsupported`、世代 2・9 は計画が `Ok` かつ問合せが `S2`。計画が `Ok` であることと問合せが `S2` であることが世代ごとに一致する |

### 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::texture_format_sixteen_bit_capture_tests
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib backend_metal::texture_format_sixteen_bit_capture_tests
cargo test -p fandhe-silicon-contract --all-features --lib backend_metal::texture_format_sixteen_bit_capture_tests
```

先の 2 つはそれぞれ `3 passed`・`4 passed`、`--all-features` は `5 passed`（いずれも `0 failed; 0 ignored`）になる。

## 16 ビット系 15 鍵の問合せと作成の device の要る試験（TASK-1316 の 3/4）

どちらも `#[ignore]` 付きで、`ComputeOnly`・`Graphics` の両プロファイルで流す。macOS 以外では 0 件になる。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `sixteen_bit_format_keys_pass_the_common_frame` | `check_texture_format_queries`・`check_texture_format_features`（`TEXTURE_FORMAT_ROWS` 全行）・`check_rowless_texture_format_keys`・`texture_format_keys_without_rows` | 15 組が `TEXTURE_FORMAT_ROWS` の組と 1 回ずつ一致し、4 つの検査が通り、15 鍵に行の無い鍵が無い。15 鍵とも `query_ex` が level `S2`・理由なし・根拠 `RuntimeApi`（`Unsupported` でない）。鍵ごとの level・理由・根拠を 1 行ずつ出す |
| `sixteen_bit_queries_match_2d_texture_creation` | `query_ex`・`TextureOps::create_texture`・`destroy_texture` | 15 鍵とも level が `Unsupported` でない。2D・4x4・mip 1・sample 1・`TEXTURE_BINDING \| COPY_DST` の作成の可否が、level が `S0`・`Unsupported` 以外かどうかと一致する。作れたときはテクスチャの問い合わせ 9 つ（大きさ・幅・高さ・奥行き／層数・mip 数・sample 数・次元・形式・用途）が入力と等しい |

48 形式の作成は `backend_metal_texture` の `every_provided_format_creates_a_2d_texture` が確かめる。

### 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,graphics,test-support --test backend_metal_texture_format_query
cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --features backend-metal,graphics,test-support -- -D warnings
```

Linux では 1 本目は `running 0 tests` と `test result: ok. 0 passed; 0 failed; 0 ignored` になる。

## 完了の条件の確かめ（TASK-1316 の 4/4）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1316。ポインタのみ）。
時点のコミットは `0b5ee30b`。1/4 の squash は `098f071b`（#21793）、2/4 の squash は `6349e6ea`（#21802）、3/4 の squash は `0b5ee30b`（#21803）。
device の要る 3 本は流していない（`--ignored` を付けない）。(2)・(3)・(4)・(5) のコマンドは、`crates/contract` と本頁が `0b5ee30b` と差のない作業木で流した。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 16 ビット系 15 鍵の値の表の行 | `METAL_TEXTURE_FORMAT_TABLE` の宣言と、15 個の `TEXFORMAT_R16_*`・`TEXFORMAT_RG16_*`・`TEXFORMAT_RGBA16_*` の `feature:` の行、その範囲の `AppleFamily` の行を数える。6 形式の作成の写し `metal_texture_format` の `MTLPixelFormat::` の行も引く | 表は 43 行。15 鍵の行は表の中に 1 行ずつ在り、範囲の `AppleFamily` は 15 行で 15 行とも `min: 2`。16 ビット正規化 6 形式の写しは 6 行 |
| (2) | 単体の試験の `test result:` | `texture_format_sixteen_bit_capture_tests`・`texture_format_key_tests` を 3 つの feature の組で、`texture_plan_tests` を 2 つの組で流す | 下の出力。すべて `failed` 0 |
| (3) | device の要る試験が `ignored` で数えられること | Linux で 2 つの試験ファイルを `--ignored` なしで流す。macOS 向けの型検査を流す。行頭の `#[ignore` と `#[test]` を 4 点で数える。CI のログの試験の行を抜く | Linux では `running 0 tests`。`aarch64-apple-darwin` の clippy は警告なしで終わる。macOS の job で device の要る 3 本は `ignored`、device に触らない試験は `ok` |
| (4) | unsafe の個数の試験 | `backend_metal_unsafe_count` を流す。`backend_metal.rs` の `unsafe` を含む行を 4 点で数え、各 squash の差を数える | `1 passed`。`unsafe` を含む行は 4 点とも 25、各 squash の差の `unsafe` を含む行は 0 |
| (5) | 依存と crates の差 | 各 squash の `Cargo.lock`・`deps-approved.toml`・`Cargo.toml`・`crates/*/Cargo.toml`・`crates/core` の差と、`crates` の差の一覧。`make deps-check` | 依存の差は 3 つとも空。`crates` の差は 1/4 が `backend_metal.rs` と `backend_metal_texture.rs`、2/4 が `backend_metal.rs`、3/4 が `backend_metal_texture_format_query.rs`。`make deps-check` は ok |
| (6) | CI | 3/4 の squash の push の `ci.yml` の run | 1/4・2/4 の squash は 3/4 の squash の祖先（`exit=0`）。run は `completed`・`success`、headSha は `0b5ee30b…`。PR title の job だけ `skipped`、ほかの job は `success` |
| (7) | 試験の名前と `#[ignore]` | 頁に挙げた試験の関数を `0b5ee30b` で引く | 引いた関数は在り、device の要る 3 本は直前の行に `#[ignore = "touches the Metal device; run only in a dedicated device session"]` |

- (1) 表の行（`crates/contract/src/backend_metal.rs`）:

```text
5059:static METAL_TEXTURE_FORMAT_TABLE: [FeatureRow<MetalRule>; 43] = [
5313:        feature: TEXFORMAT_R16_UINT,
5322:        feature: TEXFORMAT_R16_SINT,
5331:        feature: TEXFORMAT_R16_UNORM,
5340:        feature: TEXFORMAT_R16_SNORM,
5349:        feature: TEXFORMAT_R16_FLOAT,
5358:        feature: TEXFORMAT_RG16_UINT,
5367:        feature: TEXFORMAT_RG16_SINT,
5376:        feature: TEXFORMAT_RG16_UNORM,
5385:        feature: TEXFORMAT_RG16_SNORM,
5394:        feature: TEXFORMAT_RG16_FLOAT,
5403:        feature: TEXFORMAT_RGBA16_UINT,
5412:        feature: TEXFORMAT_RGBA16_SINT,
5421:        feature: TEXFORMAT_RGBA16_UNORM,
5430:        feature: TEXFORMAT_RGBA16_SNORM,
5439:        feature: TEXFORMAT_RGBA16_FLOAT,
12148:            F::R16Unorm => MTLPixelFormat::R16Unorm,
12149:            F::R16Snorm => MTLPixelFormat::R16Snorm,
12150:            F::Rg16Unorm => MTLPixelFormat::RG16Unorm,
12151:            F::Rg16Snorm => MTLPixelFormat::RG16Snorm,
12152:            F::Rgba16Unorm => MTLPixelFormat::RGBA16Unorm,
12153:            F::Rgba16Snorm => MTLPixelFormat::RGBA16Snorm,
```

- (2) 単体の試験（`--features` の組ごと。`running` の行と `test result:` の行）:

```text
texture_format_sixteen_bit_capture_tests  backend-metal           running 3 tests / 3 passed; 0 failed; 0 ignored
texture_format_sixteen_bit_capture_tests  backend-metal,graphics  running 4 tests / 4 passed; 0 failed; 0 ignored
texture_format_sixteen_bit_capture_tests  --all-features          running 5 tests / 5 passed; 0 failed; 0 ignored
texture_format_key_tests                  backend-metal           running 3 tests / 3 passed; 0 failed; 0 ignored
texture_format_key_tests                  backend-metal,graphics  running 3 tests / 3 passed; 0 failed; 0 ignored
texture_format_key_tests                  --all-features          running 3 tests / 3 passed; 0 failed; 0 ignored
texture_plan_tests                        backend-metal,graphics  running 7 tests / 7 passed; 0 failed; 0 ignored
texture_plan_tests                        --all-features          running 7 tests / 7 passed; 0 failed; 0 ignored
```

- (3) 行頭の `#[ignore` と `#[test]`（`098f071b^`・`098f071b`・`6349e6ea`・`0b5ee30b` の順）:

```text
backend_metal.rs                          #[test]    608 → 609 → 614 → 616
backend_metal.rs                          #[ignore   218 → 218 → 218 → 220
backend_metal_texture_format_query.rs     #[ignore   4 → 4 → 4 → 6
backend_metal_texture.rs                  #[ignore   5 → 5 → 5 → 5
```

macOS の job（`make verify + build-profiles (macos-latest)`）のログの試験の行を `sort | uniq -c` で数えた。device の要る 3 本は 2 回ずつ `ignored`、device に触らない試験は `ok`。

```text
      2 test every_provided_format_creates_a_2d_texture ... ignored, touches the Metal device; run only in a dedicated device session
      2 test sixteen_bit_format_keys_pass_the_common_frame ... ignored, touches the Metal device; run only in a dedicated device session
      2 test sixteen_bit_queries_match_2d_texture_creation ... ignored, touches the Metal device; run only in a dedicated device session
      2 test backend_metal::texture_plan_tests::every_provided_format_takes_the_basic_usages ... ok
      2 test backend_metal::texture_plan_tests::sixteen_bit_norm_formats_need_apple_family_two ... ok
      8 test backend_metal::texture_format_sixteen_bit_capture_tests::format_unit_equals_query_ex_of_the_sixteen_bit_keys ... ok
      8 test backend_metal::texture_format_sixteen_bit_capture_tests::sixteen_bit_keys_are_looked_up_by_exact_match ... ok
      8 test backend_metal::texture_format_sixteen_bit_capture_tests::sixteen_bit_keys_by_five_captures ... ok
      2 test backend_metal::texture_format_sixteen_bit_capture_tests::sixteen_bit_norm_plans_match_the_queries ... ok
      3 test backend_metal::texture_format_sixteen_bit_capture_tests::sixteen_bit_rows_pass_the_common_table_checks ... ok
```

verify の job（Linux）のログには device の要る 3 本の行は無く、device に触らない 5 種は `ok`。

- (4)・(5) 各 squash の差:

```text
098f071b  crates/contract/src/backend_metal.rs, crates/contract/tests/backend_metal_texture.rs  deps-diff: []  unsafe-diff: 0
6349e6ea  crates/contract/src/backend_metal.rs                                                  deps-diff: []  unsafe-diff: 0
0b5ee30b  crates/contract/tests/backend_metal_texture_format_query.rs                            deps-diff: []  unsafe-diff: 0
```

- (7) device の要る 3 本の `#[ignore]` の行:

```text
crates/contract/tests/backend_metal_texture_format_query.rs
314:#[ignore = "touches the Metal device; run only in a dedicated device session"]
315:fn sixteen_bit_format_keys_pass_the_common_frame() {
358:#[ignore = "touches the Metal device; run only in a dedicated device session"]
359:fn sixteen_bit_queries_match_2d_texture_creation() {
crates/contract/tests/backend_metal_texture.rs
267:#[ignore = "touches the Metal device; run only in a dedicated device session"]
268:fn every_provided_format_creates_a_2d_texture() {
```

### 16 ビット系 15 鍵の device の要る試験の流し方と出力の見方

device の要る試験は 3 本で、どれも `#[ignore]` 付き。

| 試験 | 所在 |
| ---- | ---- |
| `sixteen_bit_format_keys_pass_the_common_frame` | `crates/contract/tests/backend_metal_texture_format_query.rs` |
| `sixteen_bit_queries_match_2d_texture_creation` | 同上 |
| `every_provided_format_creates_a_2d_texture` | `crates/contract/tests/backend_metal_texture.rs` |

device の専用の回の手順は [metal-run-procedure](metal-run-procedure.md) にある。流すコマンドは次のとおり（`required-features` は `crates/contract/Cargo.toml` の `[[test]]` に合わせる）。

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,graphics,test-support --test backend_metal_texture_format_query sixteen_bit -- --ignored --nocapture
cargo test -p fandhe-silicon-contract --features backend-metal,graphics,fault-injection --test backend_metal_texture every_provided_format_creates_a_2d_texture -- --ignored
```

出力の見方は次のとおり。

- macOS 以外では `running 0 tests` で、0 件。
- macOS で `--ignored` を付けないと、3 本とも `ignored, touches the Metal device; run only in a dedicated device session` と数えられる。
- `--ignored --nocapture` を付けると、`sixteen_bit_format_keys_pass_the_common_frame` が 15 鍵それぞれの level・理由・根拠を 1 行ずつ出す。
- `sixteen_bit_queries_match_2d_texture_creation` が落ちるときは、問合せの level と 2D テクスチャの作成の可否が食い違っている。`every_provided_format_creates_a_2d_texture` は `query_ex` を呼ばず、提供対象 48 形式の作成可否や、非提供形式の `Unsupported` の応答が想定と食い違っている。

## BC 14 形式の鍵の表と値の device に触らない試験（TASK-1319 の 2/4）

`METAL_TEXTURE_FORMAT_TABLE` の末尾に BC 系 14 形式の行を足した。各行の規則は `MetalRule::BcCompression`、`source` は `"Metal Feature Set Tables; MTLDevice.supportsBCTextureCompression"`。
行の並びは `TEXTURE_FORMAT_QUERY_KEYS` の中の相対の順。値は device を作るときに捕捉した `MetalCapabilitySnapshot::bc_texture_compression` の真偽で決まり、Apple の GPU family の世代は読まない。

| 捕捉 | 値 |
| ---- | -- |
| 捕捉の失敗 | `S0`（理由・根拠なし） |
| `bc_texture_compression` が真（family の有無によらない） | `S2`・理由なし・`RuntimeApi` |
| `bc_texture_compression` が偽（family の有無によらない） | `Unsupported`・`NotSupported`・`RuntimeApi` |

機能の表 `METAL_FEATURE_TABLE`・作成の写しは変わらない。`texture_format_features` は実装（既定実装のまま）が表の行を引くので、BC の 14 形式の値は表に足した行の評価値になる。

| 定数（`fandhe_silicon_core::texture_format_key`） | 鍵 |
| ---- | ---- |
| `TEXFORMAT_BC1_RGBA_UNORM` | `texformat:Bc1RgbaUnorm` |
| `TEXFORMAT_BC1_RGBA_UNORM_SRGB` | `texformat:Bc1RgbaUnormSrgb` |
| `TEXFORMAT_BC2_RGBA_UNORM` | `texformat:Bc2RgbaUnorm` |
| `TEXFORMAT_BC2_RGBA_UNORM_SRGB` | `texformat:Bc2RgbaUnormSrgb` |
| `TEXFORMAT_BC3_RGBA_UNORM` | `texformat:Bc3RgbaUnorm` |
| `TEXFORMAT_BC3_RGBA_UNORM_SRGB` | `texformat:Bc3RgbaUnormSrgb` |
| `TEXFORMAT_BC4_R_UNORM` | `texformat:Bc4RUnorm` |
| `TEXFORMAT_BC4_R_SNORM` | `texformat:Bc4RSnorm` |
| `TEXFORMAT_BC5_RG_UNORM` | `texformat:Bc5RgUnorm` |
| `TEXFORMAT_BC5_RG_SNORM` | `texformat:Bc5RgSnorm` |
| `TEXFORMAT_BC6H_RGB_UFLOAT` | `texformat:Bc6hRgbUfloat` |
| `TEXFORMAT_BC6H_RGB_FLOAT` | `texformat:Bc6hRgbFloat` |
| `TEXFORMAT_BC7_RGBA_UNORM` | `texformat:Bc7RgbaUnorm` |
| `TEXFORMAT_BC7_RGBA_UNORM_SRGB` | `texformat:Bc7RgbaUnormSrgb` |

`texture_format_key_tests` の期待は、family の 43 鍵と BC の 14 鍵を分けて持つ形に直した。

| 試験 | 前 → 後 |
| --- | --- |
| 表の長さ（`METAL_TEXTURE_FORMAT_TABLE`） | 43 → 57 |
| `rows_carry_the_registered_format_keys_and_the_family_rule` | 行の鍵の並び 43 → 57（family の 43 鍵に BC の 14 鍵を続けた並び）、規則の照らし 43 行が `AppleFamily`（世代 2・`NotSupported`・`NotSupported`）→ 先頭 43 行が `AppleFamily` で末尾 14 行が `BcCompression`、鍵ごとの照らしの対象 43 → 57 |
| `other_format_keys_have_no_row` | 除く鍵 43 → 57 |
| `format_keys_follow_the_family_rule_through_metal_capability_of` | 回す鍵 43 のまま |

### device に触らない試験

| 試験 | 照らす値 |
| ---- | -------- |
| `texture_format_bc_capture_tests::bc_keys_by_eight_captures` | 14 鍵が重ならず、`TEXTURE_FORMAT_QUERY_KEYS` にあり、形式の鍵の表に 1 行ずつ（規則は `BcCompression`）、機能の表・表示先の表に行が無い。8 つの捕捉の値（捕捉の失敗・family なしで BC 偽・family なしで BC 真・世代 6 で偽・世代 7 で偽・世代 7 で真・世代 8 で真・世代 9 で真）で上の値。`S0` は捕捉の失敗だけ |
| `texture_format_bc_capture_tests::format_unit_equals_query_ex_of_the_bc_keys` | `TEXTURE_FORMAT_ROWS` の 14 組で、`texture_format_features(format).format_query()` が同じ鍵の `query_ex` と等しく、上の値とも等しい |
| `texture_format_bc_capture_tests::bc_rows_pass_the_common_table_checks`（`test-support` のとき） | 形式の鍵の表が `check_table_keys`・`check_table_queries`（8 つの捕捉の値）を通る |
| `texture_format_bc_capture_tests::bc_keys_are_looked_up_by_exact_match` | 似た綴りの鍵・空の鍵・上限と downlevel の鍵の全件が、8 つの捕捉の値で `metal_capability_of` と `query_ex` の両方とも `UNLISTED_FEATURE_QUERY` |
| `texture_format_bc_capture_tests::bc_plans_match_the_queries`（`graphics` のとき） | 14 形式の 8×8・2D・`TEXTURE_BINDING` の記述子で、Apple の family がある 5 つの捕捉の値について、「作成の計画が `Ok` かつ `bc_creatable` が真」と「問合せが `S2`」が等しく、どちらも `bc_texture_compression` の真偽と等しい。family なしの 2 つは計画が `Unsupported`（`create_texture`・Metal） |

### 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::texture_format_bc_capture_tests
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib backend_metal::texture_format_bc_capture_tests
cargo test -p fandhe-silicon-contract --all-features --lib backend_metal::texture_format_bc_capture_tests
```

先の 2 つはそれぞれ `3 passed`・`4 passed`、`--all-features` は `5 passed`（いずれも `0 failed; 0 ignored`）になる。

## BC 14 鍵の問合せと作成の device の要る試験（TASK-1319 の 3/4）

どちらも `#[ignore]` 付きで、`ComputeOnly`・`Graphics` の両プロファイルで流す。macOS 以外では 0 件になる。期待は device の `supportsBCTextureCompression` の真偽から決め、`query_ex` の結果からは作らない。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `bc_format_keys_pass_the_common_frame` | `check_texture_format_queries`・`check_texture_format_features`（`TEXTURE_FORMAT_ROWS` 全行）・`check_rowless_texture_format_keys`・`texture_format_keys_without_rows` | 14 組が `TEXTURE_FORMAT_ROWS` の組と 1 回ずつ一致し、4 つの検査が通り、14 鍵に行の無い鍵が無い。性質が真なら 14 鍵とも `S2`・理由なし・`RuntimeApi`、偽なら `Unsupported`・`NotSupported`・`RuntimeApi`。鍵ごとの level・理由・根拠を 1 行ずつ出す |
| `bc_queries_match_2d_texture_creation` | `query_ex`・`TextureOps::create_texture`・`destroy_texture` | 14 鍵とも上の値。2D・`block_dimensions()` の 4 倍の大きさ・mip 1・sample 1・`TEXTURE_BINDING \| COPY_DST` の作成の可否が、問合せの level と性質の真偽の両方と一致する。作れたときはテクスチャの問い合わせ 9 つが入力と等しく、作れないときのエラーは `Unsupported`（`create_texture`・Metal） |

全形式の作成は `backend_metal_texture` の `every_provided_format_creates_a_2d_texture` が確かめる。

### 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,graphics,test-support --test backend_metal_texture_format_query
cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --features backend-metal,graphics,test-support -- -D warnings
```

Linux では 1 本目は `running 0 tests` になる。

## 完了の条件の確かめ（BC 系）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1319。ポインタのみ）。
時点のコミットは `6dd3161f`（CI の run の head）。1/4 の squash は `646dcbce`（#21816）、2/4 の squash は `c8e8a2c4`（#21823）、3/4 の squash は `beb62bff`（#21831）。
device の要る 3 本は流していない（`--ignored` を付けない）。(2)・(3)・(4)・(5) のコマンドは、`c49da94b` から切った作業木で流した。行番号の付いた出力は `beb62bff` の中身から引いた。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | BC 14 鍵の値の表の行 | `METAL_TEXTURE_FORMAT_TABLE` の宣言と、14 個の `TEXFORMAT_BC*` の `feature:` の行、`rule: MetalRule::BcCompression` の行を数える。14 形式の作成の写し `metal_texture_format` の `MTLPixelFormat::BC` の行と、性質の捕捉の呼び出しの行も引く | 表は 57 行。14 鍵の行は表の中に 1 行ずつ在り、`BcCompression` は 14 行。作成の写しは 14 行。`supportsBCTextureCompression` の呼び出しは 1 行 |
| (2) | 単体の試験の `test result:` | `texture_format_bc_capture_tests`・`texture_format_key_tests` を 3 つの feature の組で、`texture_plan_tests` を 2 つの組で流す | 下の出力。すべて `failed` 0 |
| (3) | device の要る試験が `ignored` で数えられること | Linux で 2 つの試験ファイルを `--ignored` なしで流す。macOS 向けの型検査を流す。行頭の `#[ignore` と `#[test]` を各 squash の前後で数える。CI のログの試験の行を抜く | Linux では `running 0 tests`。`aarch64-apple-darwin` の clippy は警告なしで終わる（`exit=0`）。macOS の job で device の要る 3 本は `ignored`、device に触らない試験は `ok` |
| (4) | unsafe の個数の試験 | `backend_metal_unsafe_count` を流す。`backend_metal.rs` の `unsafe` を含む行を各 squash の前後で数え、各 squash の差を数える | `1 passed`。`unsafe` を含む行は各 squash の前後とも 25、各 squash の差の `unsafe` を含む行は 0 |
| (5) | 依存と crates の差 | 各 squash の `Cargo.lock`・`deps-approved.toml`・`Cargo.toml`・`crates/*/Cargo.toml`・`crates/core` の差と、`crates` の差の一覧。`make deps-check` | 依存の差は 3 つとも空。`crates` の差は 1/4 が `backend_metal.rs` と `backend_metal_texture.rs`、2/4 が `backend_metal.rs`、3/4 が `backend_metal_texture_format_query.rs`。`make deps-check` は ok |
| (6) | CI | 3 つの squash が `6dd3161f` の祖先であることと、`6dd3161f` の push の `ci.yml` の run | 3 つの squash はどれも `6dd3161f` の祖先。run は `completed`・`success`。PR title の job だけ `skipped`、ほかの 8 job は `success`。3/4 の squash 自身の push の run は `cancelled` で終わっている |
| (7) | 試験の名前と `#[ignore]` | 頁に挙げた試験の関数を `beb62bff` で引く | 引いた関数は在り、device の要る 3 本は直前の行に `#[ignore = "touches the Metal device; run only in a dedicated device session"]` |

- (1) 表の行（`beb62bff` の `crates/contract/src/backend_metal.rs`）:

```text
5251:static METAL_TEXTURE_FORMAT_TABLE: [FeatureRow<MetalRule>; 57] = [
5640:        feature: TEXFORMAT_BC1_RGBA_UNORM,
5645:        feature: TEXFORMAT_BC1_RGBA_UNORM_SRGB,
5650:        feature: TEXFORMAT_BC2_RGBA_UNORM,
5655:        feature: TEXFORMAT_BC2_RGBA_UNORM_SRGB,
5660:        feature: TEXFORMAT_BC3_RGBA_UNORM,
5665:        feature: TEXFORMAT_BC3_RGBA_UNORM_SRGB,
5670:        feature: TEXFORMAT_BC4_R_UNORM,
5675:        feature: TEXFORMAT_BC4_R_SNORM,
5680:        feature: TEXFORMAT_BC5_RG_UNORM,
5685:        feature: TEXFORMAT_BC5_RG_SNORM,
5690:        feature: TEXFORMAT_BC6H_RGB_UFLOAT,
5695:        feature: TEXFORMAT_BC6H_RGB_FLOAT,
5700:        feature: TEXFORMAT_BC7_RGBA_UNORM,
5705:        feature: TEXFORMAT_BC7_RGBA_UNORM_SRGB,
3603:fn bc_creatable(format: TextureFormat, snapshot: Option<&MetalCapabilitySnapshot>) -> bool {
12165:            bc_texture_compression: device.supportsBCTextureCompression(),
14069:            F::Bc1RgbaUnorm => MTLPixelFormat::BC1_RGBA,
14070:            F::Bc1RgbaUnormSrgb => MTLPixelFormat::BC1_RGBA_sRGB,
14071:            F::Bc2RgbaUnorm => MTLPixelFormat::BC2_RGBA,
14072:            F::Bc2RgbaUnormSrgb => MTLPixelFormat::BC2_RGBA_sRGB,
14073:            F::Bc3RgbaUnorm => MTLPixelFormat::BC3_RGBA,
14074:            F::Bc3RgbaUnormSrgb => MTLPixelFormat::BC3_RGBA_sRGB,
14075:            F::Bc4RUnorm => MTLPixelFormat::BC4_RUnorm,
14076:            F::Bc4RSnorm => MTLPixelFormat::BC4_RSnorm,
14077:            F::Bc5RgUnorm => MTLPixelFormat::BC5_RGUnorm,
14078:            F::Bc5RgSnorm => MTLPixelFormat::BC5_RGSnorm,
14079:            F::Bc6hRgbUfloat => MTLPixelFormat::BC6H_RGBUfloat,
14080:            F::Bc6hRgbFloat => MTLPixelFormat::BC6H_RGBFloat,
14081:            F::Bc7RgbaUnorm => MTLPixelFormat::BC7_RGBAUnorm,
14082:            F::Bc7RgbaUnormSrgb => MTLPixelFormat::BC7_RGBAUnorm_sRGB,
```

- (2) 単体の試験（`--features` の組ごと。`running` の行と `test result:` の行）:

```text
texture_format_bc_capture_tests  backend-metal           running 3 tests / 3 passed; 0 failed; 0 ignored
texture_format_bc_capture_tests  backend-metal,graphics  running 4 tests / 4 passed; 0 failed; 0 ignored
texture_format_bc_capture_tests  --all-features          running 5 tests / 5 passed; 0 failed; 0 ignored
texture_format_key_tests         backend-metal           running 3 tests / 3 passed; 0 failed; 0 ignored
texture_format_key_tests         backend-metal,graphics  running 3 tests / 3 passed; 0 failed; 0 ignored
texture_format_key_tests         --all-features          running 3 tests / 3 passed; 0 failed; 0 ignored
texture_plan_tests               backend-metal,graphics  running 10 tests / 10 passed; 0 failed; 0 ignored
texture_plan_tests               --all-features          running 10 tests / 10 passed; 0 failed; 0 ignored
```

- (3) 行頭の `#[test]` と `#[ignore`（各 squash の前 → 後。squash の間にほかの変更が入るので、squash をまたいで足し合わせない）:

```text
646dcbce  backend_metal.rs                          #[test]    630 → 633
646dcbce  backend_metal.rs                          #[ignore   224 → 224
646dcbce  backend_metal_texture.rs                  #[ignore   5 → 5
c8e8a2c4  backend_metal.rs                          #[test]    633 → 638
c8e8a2c4  backend_metal.rs                          #[ignore   224 → 224
beb62bff  backend_metal.rs                          #[test]    655 → 655
beb62bff  backend_metal.rs                          #[ignore   226 → 226
beb62bff  backend_metal_texture_format_query.rs     #[ignore   6 → 8
```

`6dd3161f` の push の run（48050744296）の macOS の job（`make verify + build-profiles (macos-latest)`）のログの試験の行を `sort | uniq -c` で数えた。device の要る 3 本は 2 回ずつ `ignored`、device に触らない試験は `ok`。

```text
      2 test every_provided_format_creates_a_2d_texture ... ignored, touches the Metal device; run only in a dedicated device session
      2 test bc_format_keys_pass_the_common_frame ... ignored, touches the Metal device; run only in a dedicated device session
      2 test bc_queries_match_2d_texture_creation ... ignored, touches the Metal device; run only in a dedicated device session
      2 test backend_metal::texture_plan_tests::every_provided_format_takes_the_basic_usages ... ok
      2 test backend_metal::texture_plan_tests::bc_formats_plan_in_blocks ... ok
      2 test backend_metal::texture_plan_tests::bc_block_byte_count_overflow_is_invalid_argument ... ok
      2 test backend_metal::texture_plan_tests::bc_creatable_follows_the_captured_property ... ok
      8 test backend_metal::texture_format_bc_capture_tests::bc_keys_are_looked_up_by_exact_match ... ok
      8 test backend_metal::texture_format_bc_capture_tests::bc_keys_by_eight_captures ... ok
      8 test backend_metal::texture_format_bc_capture_tests::format_unit_equals_query_ex_of_the_bc_keys ... ok
      3 test backend_metal::texture_format_bc_capture_tests::bc_rows_pass_the_common_table_checks ... ok
      2 test backend_metal::texture_format_bc_capture_tests::bc_plans_match_the_queries ... ok
```

verify の job（Linux）のログには device の要る 3 本の行は無く、device に触らない試験は同じ件数で `ok`。

- (4)・(5) 各 squash の差:

```text
646dcbce  crates/contract/src/backend_metal.rs, crates/contract/tests/backend_metal_texture.rs  deps-diff: []  unsafe-diff: 0
c8e8a2c4  crates/contract/src/backend_metal.rs                                                  deps-diff: []  unsafe-diff: 0
beb62bff  crates/contract/tests/backend_metal_texture_format_query.rs                            deps-diff: []  unsafe-diff: 0
```

- (7) device の要る 3 本の `#[ignore]` の行（`beb62bff`）:

```text
crates/contract/tests/backend_metal_texture_format_query.rs
463:#[ignore = "touches the Metal device; run only in a dedicated device session"]
464:fn bc_format_keys_pass_the_common_frame() {
516:#[ignore = "touches the Metal device; run only in a dedicated device session"]
517:fn bc_queries_match_2d_texture_creation() {
crates/contract/tests/backend_metal_texture.rs
285:#[ignore = "touches the Metal device; run only in a dedicated device session"]
286:fn every_provided_format_creates_a_2d_texture() {
```

lib の試験の `bc_formats_plan_in_blocks`（4850 行）・`bc_block_byte_count_overflow_is_invalid_argument`（4885 行）・`bc_creatable_follows_the_captured_property`（4901 行）・`mod texture_format_bc_capture_tests`（7480 行）も `beb62bff` に在る。

### BC 14 鍵の device の要る試験の流し方と出力の見方

device の要る試験は 3 本で、どれも `#[ignore]` 付き。

| 試験 | 所在 |
| ---- | ---- |
| `bc_format_keys_pass_the_common_frame` | `crates/contract/tests/backend_metal_texture_format_query.rs` |
| `bc_queries_match_2d_texture_creation` | 同上 |
| `every_provided_format_creates_a_2d_texture` | `crates/contract/tests/backend_metal_texture.rs` |

device の専用の回の手順は [metal-run-procedure](metal-run-procedure.md) にある。流すコマンドは次のとおり（`required-features` は `crates/contract/Cargo.toml` の `[[test]]` に合わせる）。

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,graphics,test-support --test backend_metal_texture_format_query bc_ -- --ignored --nocapture
cargo test -p fandhe-silicon-contract --features backend-metal,graphics,fault-injection --test backend_metal_texture every_provided_format_creates_a_2d_texture -- --ignored
```

出力の見方は次のとおり。

- macOS 以外では `running 0 tests` で、0 件。
- macOS で `--ignored` を付けないと、3 本とも `ignored, touches the Metal device; run only in a dedicated device session` と数えられる。
- `--ignored --nocapture` を付けると、`bc_format_keys_pass_the_common_frame` が 14 鍵それぞれの level・理由・根拠を 1 行ずつ出す。
- `bc_queries_match_2d_texture_creation` が落ちるときは、問合せの level と 2D テクスチャの作成の可否、または device の `supportsBCTextureCompression` の真偽が食い違っている。`every_provided_format_creates_a_2d_texture` は `query_ex` を呼ばず、提供対象の形式の作成可否や、非提供形式の `Unsupported` の応答が想定と食い違っている。

## ETC2・EAC 10 形式と ASTC 42 組の鍵の表と値の device に触らない試験（TASK-1320 の 2/4）

`METAL_TEXTURE_FORMAT_TABLE` の末尾（BC 系の行の後）に、ETC2・EAC の 10 行と ASTC の 42 行を足した。各行の規則は `MetalRule::AppleFamily { min, below: NotMet::NotSupported, without_apple: NotMet::NotSupported }`、`source` は `"Metal Feature Set Tables; MTLDevice.supportsFamily"`。
行の並びは `TEXTURE_FORMAT_QUERY_KEYS` の中の相対の順（ETC2・EAC の 10 鍵、続けて ASTC の block を外・channel を内にした 42 鍵）。`min` は ETC2・EAC と ASTC の `Unorm`・`UnormSrgb` の 38 行が 2、ASTC の `Hdr` の 14 行が 6。

| 捕捉 | 値 |
| ---- | -- |
| 捕捉の失敗 | `S0`（理由・根拠なし） |
| Apple の family が `min` 以上 | `S2`・理由なし・`RuntimeApi` |
| Apple の family が `min` 未満 | `Unsupported`・`NotSupported`・`RuntimeApi` |
| Apple の family なし | `Unsupported`・`NotSupported`・`RuntimeApi` |

`texformat:Astc`（1 つの鍵としての ASTC）には行が無く、問合せは `UNLISTED_FEATURE_QUERY` を返す。鍵は `FeatureId` の完全一致で引き、文字列を解析して block・channel の値を作らない。
機能の表 `METAL_FEATURE_TABLE`・作成の写し・`texture_format_features` は変わらない。

| 定数（`fandhe_silicon_core::texture_format_key`） | 件数 | `min` |
| ---- | ---- | ----- |
| `TEXFORMAT_ETC2_RGB8_UNORM`・`_UNORM_SRGB`、`TEXFORMAT_ETC2_RGB8_A1_UNORM`・`_UNORM_SRGB`、`TEXFORMAT_ETC2_RGBA8_UNORM`・`_UNORM_SRGB`、`TEXFORMAT_EAC_R11_UNORM`・`_SNORM`、`TEXFORMAT_EAC_RG11_UNORM`・`_SNORM` | 10 | 2 |
| `TEXFORMAT_ASTC_B<w>X<h>_UNORM`・`_UNORM_SRGB`（block は `4X4`・`5X4`・`5X5`・`6X5`・`6X6`・`8X5`・`8X6`・`8X8`・`10X5`・`10X6`・`10X8`・`10X10`・`12X10`・`12X12` の 14 通り） | 28 | 2 |
| `TEXFORMAT_ASTC_B<w>X<h>_HDR`（同じ 14 通り） | 14 | 6 |

`texture_format_key_tests` の期待は、family の 43 鍵・BC の 14 鍵・ETC2・EAC の 10 鍵・ASTC の 42 鍵を分けて持つ形に直した。

| 試験 | 前 → 後 |
| --- | --- |
| 表の長さ（`METAL_TEXTURE_FORMAT_TABLE`） | 57 → 109 |
| `rows_carry_the_registered_format_keys_and_the_family_rule` | 行の鍵の並び 57 → 109（BC の後ろに ETC2・EAC の 10 鍵と ASTC の 42 鍵を続けた並び）、表の分け方 43 / 14 → 43 / 14 / 52、末尾 52 行は `AppleFamily`（`Hdr` の 14 行が `min` 6、ほかの 38 行が `min` 2）、鍵ごとの照らしの対象 57 → 109 |
| `other_format_keys_have_no_row` | 除く鍵 57 → 109、残りの鍵の件数 → 9 件と等しいことを照らす |
| `format_keys_follow_the_family_rule_through_metal_capability_of` | 回す鍵 43 のまま |

### device に触らない試験

| 試験 | 照らす値 |
| ---- | -------- |
| `texture_format_etc2_eac_astc_capture_tests::etc2_eac_astc_keys_by_seven_captures` | 52 鍵が重ならず、`TEXTURE_FORMAT_QUERY_KEYS` にあり、形式の鍵の表に 1 行ずつ（規則は上の `min` の `AppleFamily`）、機能の表・表示先の表に行が無い。7 つの捕捉の値（捕捉の失敗・family なし・世代 1・2・5・6・9）で上の値。`S0` は捕捉の失敗だけ。`Hdr` の 14 鍵は世代 5 で `Unsupported`・世代 6 で `S2`、ETC2・EAC の 10 鍵と LDR の 28 鍵は世代 1 で `Unsupported`・世代 2 で `S2` |
| `texture_format_etc2_eac_astc_capture_tests::astc_keys_pair_with_the_42_formats` | `TEXTURE_FORMAT_ROWS` の `"Astc"` の行の 42 組の形式が `AstcBlock::all()` × `AstcChannel::all()` の順と等しく、42 組すべてに形式の鍵の表の行があり、`min` が channel `Hdr` のとき 6、ほかは 2 |
| `texture_format_etc2_eac_astc_capture_tests::format_unit_equals_query_ex_of_the_etc2_eac_astc_keys` | `TEXTURE_FORMAT_ROWS` の 52 組で、`texture_format_features(format).format_query()` が同じ鍵の `query_ex` と等しく、上の値とも等しい |
| `texture_format_etc2_eac_astc_capture_tests::etc2_eac_astc_rows_pass_the_common_table_checks`（`test-support` のとき） | 形式の鍵の表が `check_table_keys`・`check_table_queries`（7 つの捕捉の値）を通る |
| `texture_format_etc2_eac_astc_capture_tests::etc2_eac_astc_keys_are_looked_up_by_exact_match` | `texformat:Astc` を含む似た綴りの鍵・空の鍵・上限と downlevel の鍵の全件が、7 つの捕捉の値で `metal_capability_of` と `query_ex` の両方とも `UNLISTED_FEATURE_QUERY` |
| `texture_format_etc2_eac_astc_capture_tests::etc2_eac_astc_plans_match_the_queries`（`graphics` のとき） | 52 形式の（ブロックの 4 倍の大きさの）2D・`TEXTURE_BINDING` の記述子で、Apple の family がある捕捉の値について、作成の計画が `Ok` であることと問合せが `S2` であることが等しく、どちらも世代が `min` 以上であることと等しい。計画が拒むときは `Unsupported`（`create_texture`・Metal）。family なしの捕捉は計画が `Unsupported` で問合せも `Unsupported` |

### 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::texture_format_etc2_eac_astc_capture_tests
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib backend_metal::texture_format_etc2_eac_astc_capture_tests
cargo test -p fandhe-silicon-contract --all-features --lib backend_metal::texture_format_etc2_eac_astc_capture_tests
```

それぞれ `4 passed`・`5 passed`・`6 passed`（いずれも `0 failed; 0 ignored`）になる。

## ETC2・EAC 10 鍵と ASTC 42 鍵の問合せと作成の device の要る試験（TASK-1320 の 3/4）

どちらも `#[ignore]` 付きで、`ComputeOnly`・`Graphics` の両プロファイルで流す。macOS 以外では 0 件になる。期待は定数 `ETC2_EAC_ASTC_EXPECTED`（`S2`・理由なし・`RuntimeApi`）から作り、`query_ex` の結果からは作らない。`Hdr` の 14 鍵は Apple6 以上の device を前提にする。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `etc2_eac_astc_format_keys_pass_the_common_frame` | `check_texture_format_queries`・`check_texture_format_features`（`TEXTURE_FORMAT_ROWS` 全行）・`check_rowless_texture_format_keys`・`texture_format_keys_without_rows`・`query`・`query_ex` | 52 組の形式と鍵が重ならず、ASTC の 42 組が `AstcBlock::all()` × `AstcChannel::all()` と一致し、`TEXTURE_FORMAT_ROWS` の組と 1 回ずつ一致する。4 つの検査が通り、52 鍵とも期待の値で `Unsupported` でない。鍵ごとの level・理由・根拠を 1 行ずつ出す。`texformat:Astc` は `query_ex` が `UNLISTED_FEATURE_QUERY`、`query` が `Unsupported` |
| `etc2_eac_astc_queries_match_2d_texture_creation` | `query_ex`・`TextureOps::create_texture`・`destroy_texture` | 52 鍵とも期待の値。2D・`block_dimensions()` の 4 倍の大きさ・mip 1・sample 1・`TEXTURE_BINDING \| COPY_DST` の作成の可否が問合せの level と一致する。作れたときはテクスチャの問い合わせ 9 つが入力と等しく、作れないときのエラーは `Unsupported`（`create_texture`・Metal） |

全形式の作成は `backend_metal_texture` の `every_provided_format_creates_a_2d_texture` が確かめる。

### 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,graphics,test-support --test backend_metal_texture_format_query
cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --test backend_metal_texture_format_query --features backend-metal,graphics,test-support -- -D warnings
```

Linux では 1 本目は `running 0 tests` になる。

## 完了の条件の確かめ（ETC2・EAC・ASTC）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1320。ポインタのみ）。
時点のコミットは `fd0eaea7`（CI の run の head）。1/4 の squash は `8b60cd50`（#21870）、2/4 の squash は `11df62a3`（#21880）、3/4 の squash は `fd0eaea7`（#21886）。
device の要る 3 本は流していない（`--ignored` を付けない）。(2)・(3)・(4)・(5) のコマンドは、`691574ef` から切った作業木で流した。行番号の付いた出力は `fd0eaea7` の中身から引いた。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | ETC2・EAC・ASTC 52 鍵の値の表の行 | `METAL_TEXTURE_FORMAT_TABLE` の宣言と、10 個の `TEXFORMAT_ETC2_*`・`TEXFORMAT_EAC_*` の `feature:` の行、42 個の `TEXFORMAT_ASTC_*` の `feature:` の行を数える。52 行の範囲の `min` と `MetalRule::AppleFamily` を数える。`texture_format_min_family` と、作成の写し `metal_texture_format` の `MTLPixelFormat::ETC2`・`EAC`・`ASTC` の行を引く | 表は 109 行。ETC2・EAC の 10 行と ASTC の 42 行は表の中に 1 行ずつ在り、`AppleFamily` は 52 行、`min: 2` は 38 行、`min: 6` は 14 行。作成の写しは ETC2・EAC が 10 行、ASTC が 42 行 |
| (2) | 単体の試験の `test result:` | `texture_format_etc2_eac_astc_capture_tests`・`texture_format_key_tests` を 3 つの feature の組で、`texture_plan_tests` を 2 つの組で流す | 下の出力。すべて `failed` 0 |
| (3) | device の要る試験が `ignored` で数えられること | Linux で 2 つの試験ファイルを `--ignored` なしで流す。macOS 向けの型検査を流す。行頭の `#[ignore` と `#[test]` を各 squash の前後で数える。CI のログの試験の行を抜く | Linux では `running 0 tests`。`aarch64-apple-darwin` の clippy は警告なしで終わる（`exit=0`）。macOS の job で device の要る 3 本は `ignored`、device に触らない試験は `ok` |
| (4) | unsafe の個数の試験 | `backend_metal_unsafe_count` を流す。`backend_metal.rs` の `unsafe` を含む行を各 squash の前後で数え、各 squash の差を数える | `1 passed`。`unsafe` を含む行は各 squash の前後とも 25、各 squash の差の `unsafe` を含む行は 0 |
| (5) | 依存と crates の差 | 各 squash の `Cargo.lock`・`deps-approved.toml`・`Cargo.toml`・`crates/*/Cargo.toml`・`crates/core` の差と、`crates` の差の一覧。`make deps-check` | 依存の差は 3 つとも空。`crates` の差は 1/4 が `backend_metal.rs` と `backend_metal_texture.rs`、2/4 が `backend_metal.rs`、3/4 が `backend_metal_texture_format_query.rs`。`make deps-check` は ok |
| (6) | CI | 3 つの squash が `fd0eaea7` の祖先であることと、`fd0eaea7` の push の `ci.yml` の run | 3 つの squash はどれも `fd0eaea7` の祖先（3/4 は自身）。run（48086432427）は `completed`・`success`。PR title の job だけ `skipped`、ほかの 8 job（`ci-complete` を含む）は `success` |
| (7) | 試験の名前と `#[ignore]` | 頁に挙げた試験の関数を `fd0eaea7` で引く | 引いた関数は在り、device の要る 3 本は直前の行に `#[ignore = "touches the Metal device; run only in a dedicated device session"]` |

- (1) 表の行（`fd0eaea7` の `crates/contract/src/backend_metal.rs`。ETC2・EAC の 10 行は全部、ASTC の 42 行は先頭の 3 行と末尾の 3 行を挙げる）:

```text
5509:static METAL_TEXTURE_FORMAT_TABLE: [FeatureRow<MetalRule>; 109] = [
5968:        feature: TEXFORMAT_ETC2_RGB8_UNORM,
5977:        feature: TEXFORMAT_ETC2_RGB8_UNORM_SRGB,
5986:        feature: TEXFORMAT_ETC2_RGB8_A1_UNORM,
5995:        feature: TEXFORMAT_ETC2_RGB8_A1_UNORM_SRGB,
6004:        feature: TEXFORMAT_ETC2_RGBA8_UNORM,
6013:        feature: TEXFORMAT_ETC2_RGBA8_UNORM_SRGB,
6022:        feature: TEXFORMAT_EAC_R11_UNORM,
6031:        feature: TEXFORMAT_EAC_R11_SNORM,
6040:        feature: TEXFORMAT_EAC_RG11_UNORM,
6049:        feature: TEXFORMAT_EAC_RG11_SNORM,
6058:        feature: TEXFORMAT_ASTC_B4X4_UNORM,
6067:        feature: TEXFORMAT_ASTC_B4X4_UNORM_SRGB,
6076:        feature: TEXFORMAT_ASTC_B4X4_HDR,
6409:        feature: TEXFORMAT_ASTC_B12X12_UNORM,
6418:        feature: TEXFORMAT_ASTC_B12X12_UNORM_SRGB,
6427:        feature: TEXFORMAT_ASTC_B12X12_HDR,
3648:fn texture_format_min_family(format: TextureFormat) -> u8 {
16029:            F::Etc2Rgb8Unorm => MTLPixelFormat::ETC2_RGB8,
16030:            F::Etc2Rgb8UnormSrgb => MTLPixelFormat::ETC2_RGB8_sRGB,
16031:            F::Etc2Rgb8A1Unorm => MTLPixelFormat::ETC2_RGB8A1,
16032:            F::Etc2Rgb8A1UnormSrgb => MTLPixelFormat::ETC2_RGB8A1_sRGB,
16033:            F::Etc2Rgba8Unorm => MTLPixelFormat::EAC_RGBA8,
16034:            F::Etc2Rgba8UnormSrgb => MTLPixelFormat::EAC_RGBA8_sRGB,
16035:            F::EacR11Unorm => MTLPixelFormat::EAC_R11Unorm,
16036:            F::EacR11Snorm => MTLPixelFormat::EAC_R11Snorm,
16037:            F::EacRg11Unorm => MTLPixelFormat::EAC_RG11Unorm,
16038:            F::EacRg11Snorm => MTLPixelFormat::EAC_RG11Snorm,
16040:                (B::B4x4, C::Unorm) => MTLPixelFormat::ASTC_4x4_LDR,
16041:                (B::B4x4, C::UnormSrgb) => MTLPixelFormat::ASTC_4x4_sRGB,
16080:                (B::B12x12, C::UnormSrgb) => MTLPixelFormat::ASTC_12x12_sRGB,
16081:                (B::B12x12, C::Hdr) => MTLPixelFormat::ASTC_12x12_HDR,
```

- (2) 単体の試験（`--features` の組ごと。`running` の行と `test result:` の行）:

```text
texture_format_etc2_eac_astc_capture_tests  backend-metal           running 4 tests / 4 passed; 0 failed; 0 ignored
texture_format_etc2_eac_astc_capture_tests  backend-metal,graphics  running 5 tests / 5 passed; 0 failed; 0 ignored
texture_format_etc2_eac_astc_capture_tests  --all-features          running 6 tests / 6 passed; 0 failed; 0 ignored
texture_format_key_tests                    backend-metal           running 3 tests / 3 passed; 0 failed; 0 ignored
texture_format_key_tests                    backend-metal,graphics  running 3 tests / 3 passed; 0 failed; 0 ignored
texture_format_key_tests                    --all-features          running 3 tests / 3 passed; 0 failed; 0 ignored
texture_plan_tests                          backend-metal,graphics  running 14 tests / 14 passed; 0 failed; 0 ignored
texture_plan_tests                          --all-features          running 14 tests / 14 passed; 0 failed; 0 ignored
```

- (3) 行頭の `#[test]` と `#[ignore`（各 squash の前 → 後。squash の間にほかの変更が入るので、squash をまたいで足し合わせない）:

```text
8b60cd50  backend_metal.rs                          #[test]    669 → 674
8b60cd50  backend_metal.rs                          #[ignore   234 → 234
8b60cd50  backend_metal_texture.rs                  #[ignore   5 → 5
11df62a3  backend_metal.rs                          #[test]    685 → 691
11df62a3  backend_metal.rs                          #[ignore   234 → 234
fd0eaea7  backend_metal.rs                          #[test]    699 → 699
fd0eaea7  backend_metal.rs                          #[ignore   242 → 242
fd0eaea7  backend_metal_texture_format_query.rs     #[ignore   8 → 10
```

`fd0eaea7` の push の run（48086432427）の macOS の job（`make verify + build-profiles (macos-latest)`）のログの試験の行を `sort | uniq -c` で数えた。device の要る 3 本は 2 回ずつ `ignored`、device に触らない試験は `ok`。

```text
      2 test etc2_eac_astc_format_keys_pass_the_common_frame ... ignored, touches the Metal device; run only in a dedicated device session
      2 test etc2_eac_astc_queries_match_2d_texture_creation ... ignored, touches the Metal device; run only in a dedicated device session
      2 test every_provided_format_creates_a_2d_texture ... ignored, touches the Metal device; run only in a dedicated device session
      2 test backend_metal::texture_plan_tests::astc_block_byte_count_overflow_is_invalid_argument ... ok
      2 test backend_metal::texture_plan_tests::astc_set_is_the_product_of_blocks_and_channels ... ok
      2 test backend_metal::texture_plan_tests::etc2_eac_and_astc_formats_need_their_min_family ... ok
      2 test backend_metal::texture_plan_tests::etc2_eac_and_astc_reject_three_dimensional_and_unaligned_sizes ... ok
      8 test backend_metal::texture_format_etc2_eac_astc_capture_tests::astc_keys_pair_with_the_42_formats ... ok
      8 test backend_metal::texture_format_etc2_eac_astc_capture_tests::etc2_eac_astc_keys_are_looked_up_by_exact_match ... ok
      8 test backend_metal::texture_format_etc2_eac_astc_capture_tests::etc2_eac_astc_keys_by_seven_captures ... ok
      2 test backend_metal::texture_format_etc2_eac_astc_capture_tests::etc2_eac_astc_plans_match_the_queries ... ok
      3 test backend_metal::texture_format_etc2_eac_astc_capture_tests::etc2_eac_astc_rows_pass_the_common_table_checks ... ok
      8 test backend_metal::texture_format_etc2_eac_astc_capture_tests::format_unit_equals_query_ex_of_the_etc2_eac_astc_keys ... ok
```

verify の job（Linux）のログには device の要る 3 本の行は無く、device に触らない試験は `ok`。

- (4)・(5) 各 squash の差:

```text
8b60cd50  crates/contract/src/backend_metal.rs, crates/contract/tests/backend_metal_texture.rs  deps-diff: []  unsafe-diff: 0
11df62a3  crates/contract/src/backend_metal.rs                                                  deps-diff: []  unsafe-diff: 0
fd0eaea7  crates/contract/tests/backend_metal_texture_format_query.rs                            deps-diff: []  unsafe-diff: 0
```

- (7) device の要る 3 本の `#[ignore]` の行（`fd0eaea7`）:

```text
crates/contract/tests/backend_metal_texture_format_query.rs
943:#[ignore = "touches the Metal device; run only in a dedicated device session"]
944:fn etc2_eac_astc_format_keys_pass_the_common_frame() {
995:#[ignore = "touches the Metal device; run only in a dedicated device session"]
996:fn etc2_eac_astc_queries_match_2d_texture_creation() {
crates/contract/tests/backend_metal_texture.rs
341:#[ignore = "touches the Metal device; run only in a dedicated device session"]
342:fn every_provided_format_creates_a_2d_texture() {
```

lib の試験の `etc2_eac_and_astc_formats_need_their_min_family`（5060 行）・`etc2_eac_and_astc_reject_three_dimensional_and_unaligned_sizes`（5097 行）・`astc_block_byte_count_overflow_is_invalid_argument`（5140 行）・`mod texture_format_etc2_eac_astc_capture_tests`（9078 行）も `fd0eaea7` に在る。

### ETC2・EAC・ASTC 52 鍵の device の要る試験の流し方と出力の見方

device の要る試験は 3 本で、どれも `#[ignore]` 付き。

| 試験 | 所在 |
| ---- | ---- |
| `etc2_eac_astc_format_keys_pass_the_common_frame` | `crates/contract/tests/backend_metal_texture_format_query.rs` |
| `etc2_eac_astc_queries_match_2d_texture_creation` | 同上 |
| `every_provided_format_creates_a_2d_texture` | `crates/contract/tests/backend_metal_texture.rs` |

device の専用の回の手順は [metal-run-procedure](metal-run-procedure.md) にある。流すコマンドは次のとおり（`required-features` は `crates/contract/Cargo.toml` の `[[test]]` に合わせる）。

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,graphics,test-support --test backend_metal_texture_format_query etc2_eac_astc_ -- --ignored --nocapture
cargo test -p fandhe-silicon-contract --features backend-metal,graphics,fault-injection --test backend_metal_texture every_provided_format_creates_a_2d_texture -- --ignored
```

出力の見方は次のとおり。

- macOS 以外では `running 0 tests` で、0 件。
- macOS で `--ignored` を付けないと、3 本とも `ignored, touches the Metal device; run only in a dedicated device session` と数えられる。
- `--ignored --nocapture` を付けると、`etc2_eac_astc_format_keys_pass_the_common_frame` が 52 鍵それぞれの level・理由・根拠を 1 行ずつ出す。ASTC の `Hdr` の 14 鍵は Apple6 以上の device を前提にする。
- `etc2_eac_astc_queries_match_2d_texture_creation` が落ちるときは、問合せの level と 2D テクスチャの作成の可否が食い違っている。`every_provided_format_creates_a_2d_texture` は `query_ex` を呼ばず、提供対象の形式の作成可否や、非提供形式の `Unsupported` の応答が想定と食い違っている。

## depth-stencil 5 形式の鍵の表と値の device に触らない試験（TASK-1321 の 2/4）

`METAL_TEXTURE_FORMAT_TABLE` の末尾（ASTC の行の後）に 5 行を足した。各行の規則は `MetalRule::AppleFamily { min: 2, below: NotMet::NotSupported, without_apple: NotMet::NotSupported }`、`source` は `"Metal Feature Set Tables; MTLDevice.supportsFamily"`。
行の並びは `TEXTURE_FORMAT_QUERY_KEYS` の中の相対の順（`Stencil8`・`Depth16Unorm`・`Depth24Plus`・`Depth24PlusStencil8`・`Depth32FloatStencil8`）。

| 捕捉 | 値 |
| ---- | -- |
| 捕捉の失敗 | `S0`（理由・根拠なし） |
| Apple の family が 2 以上 | `S2`・理由なし・`RuntimeApi` |
| Apple の family が 1 | `Unsupported`・`NotSupported`・`RuntimeApi` |
| Apple の family なし | `Unsupported`・`NotSupported`・`RuntimeApi` |

`TEXFORMAT_DEPTH32_FLOAT` には行が無く、問合せは `UNLISTED_FEATURE_QUERY` を返す。
機能の表 `METAL_FEATURE_TABLE`・作成の写し・`texture_format_features` は変わらない。

| 定数（`fandhe_silicon_core::texture_format_key`） | 件数 | `min` |
| ---- | ---- | ----- |
| `TEXFORMAT_STENCIL8`・`TEXFORMAT_DEPTH16_UNORM`・`TEXFORMAT_DEPTH24_PLUS`・`TEXFORMAT_DEPTH24_PLUS_STENCIL8`・`TEXFORMAT_DEPTH32_FLOAT_STENCIL8` | 5 | 2 |

| 試験 | 前 → 後 |
| --- | --- |
| 表の長さ（`METAL_TEXTURE_FORMAT_TABLE`） | 109 → 114 |
| `rows_carry_the_registered_format_keys_and_the_family_rule` | 行の鍵の並び 109 → 114（ASTC の後ろに 5 鍵を続けた並び）、表の分け方 43 / 14 / 52 → 43 / 14 / 52 / 5、末尾 5 行は `AppleFamily`（`min` 2）、鍵ごとの照らしの対象 109 → 114 |
| `other_format_keys_have_no_row` | 除く鍵 109 → 114、残りの鍵の件数 9 → 4 |
| `format_keys_follow_the_family_rule_through_metal_capability_of` | 回す鍵 43 のまま |

### device に触らない試験

| 試験 | 照らす値 |
| ---- | -------- |
| `texture_format_depth_stencil_capture_tests::depth_stencil_keys_by_five_captures` | 5 鍵が重ならず、`TEXTURE_FORMAT_QUERY_KEYS` にあり、形式の鍵の表に 1 行ずつ（規則は上の `AppleFamily`）、機能の表・表示先の表に行が無い。5 つの捕捉の値（捕捉の失敗・family なし・世代 1・6・9）で上の値。`S0` は捕捉の失敗だけ。世代 1 で `Unsupported`・世代 2 で `S2` |
| `texture_format_depth_stencil_capture_tests::format_unit_equals_query_ex_of_the_depth_stencil_keys` | `TEXTURE_FORMAT_ROWS` の 5 組で、`texture_format_features(format).format_query()` が同じ鍵の `query_ex` と等しく、上の値とも等しい |
| `texture_format_depth_stencil_capture_tests::depth_stencil_rows_pass_the_common_table_checks`（`test-support` のとき） | 形式の鍵の表が `check_table_keys`・`check_table_queries`（5 つの捕捉の値）を通る |
| `texture_format_depth_stencil_capture_tests::depth_stencil_keys_are_looked_up_by_exact_match` | 似た綴りの鍵・空の鍵・上限と downlevel の鍵の全件が、5 つの捕捉の値で `metal_capability_of` と `query_ex` の両方とも `UNLISTED_FEATURE_QUERY` |
| `texture_format_depth_stencil_capture_tests::depth32float_key_has_no_row` | `TEXFORMAT_DEPTH32_FLOAT` が形式の鍵の表に行を持たず、5 つの捕捉の値で `UNLISTED_FEATURE_QUERY` |
| `texture_format_depth_stencil_capture_tests::depth_stencil_plans_match_the_queries`（`graphics` のとき） | 5 形式の 2D・`TEXTURE_BINDING` の記述子で、世代 2・9 は計画が `Ok` かつ問合せが `S2`。世代 1 は 5 形式とも計画が `Unsupported`（`create_texture`・Metal）かつ問合せも `Unsupported`。family なしは 5 形式とも計画・問合せとも `Unsupported` |

### 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::texture_format_depth_stencil_capture_tests
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib backend_metal::texture_format_depth_stencil_capture_tests
cargo test -p fandhe-silicon-contract --all-features --lib backend_metal::texture_format_depth_stencil_capture_tests
```

それぞれ `4 passed`・`5 passed`・`6 passed`（いずれも `0 failed; 0 ignored`）になる。

## depth-stencil 5 鍵の問合せと作成の device の要る試験（TASK-1321 の 3/4）

どの試験も `#[ignore]` 付きで、`ComputeOnly`・`Graphics` の両プロファイルで流す。macOS 以外では 0 件になる。期待は定数 `DEPTH_STENCIL_EXPECTED`（`S2`・理由なし・`RuntimeApi`）から作り、`query_ex` の結果からは作らない。Apple2 以上の device を前提にする。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `depth_stencil_format_keys_pass_the_common_frame` | `check_texture_format_queries`・`check_texture_format_features`（`TEXTURE_FORMAT_ROWS` 全行）・`check_rowless_texture_format_keys`・`texture_format_keys_without_rows`・`query_ex` | 5 組が `TEXTURE_FORMAT_ROWS` の組と 1 回ずつ一致する。4 つの検査が通り、5 鍵とも期待の値で `Unsupported` でない。鍵ごとの level・理由・根拠を 1 行ずつ出す |
| `depth_stencil_queries_match_2d_texture_creation` | `query_ex`・`TextureOps::create_texture`・`destroy_texture` | 5 鍵とも期待の値。2D・`block_dimensions()` の 4 倍の大きさ・mip 1・sample 1・`TEXTURE_BINDING \| COPY_DST` の作成の可否が問合せの level と一致する。作れたときはテクスチャの問い合わせ 9 つが入力と等しく、作れないときのエラーは `Unsupported`（`create_texture`・Metal） |
| `depth_stencil_formats_create_render_attachment_textures` | `query_ex`・`TextureOps::create_texture`・`destroy_texture` | 5 鍵とも期待の値。2D・4x4・mip 1・sample 1・`RENDER_ATTACHMENT \| TEXTURE_BINDING` の作成が `Ok` になり、テクスチャの問い合わせ 9 つが入力と等しい |

全形式の作成は `backend_metal_texture` の `every_provided_format_creates_a_2d_texture` が確かめる。

### 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,graphics,test-support --test backend_metal_texture_format_query
cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --test backend_metal_texture_format_query --features backend-metal,graphics,test-support -- -D warnings
```

Linux では 1 本目は `running 0 tests` になる。

## 完了の条件の確かめ（depth-stencil）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1321。ポインタのみ）。
時点のコミットは `88e1cb8b`（CI の run の head）。1/4 の squash は `2e60a815`（#21902）、2/4 の squash は `255e7052`（#21905）、3/4 の squash は `88e1cb8b`（#21906）。
device の要る 4 本は流していない（`--ignored` を付けない）。(3)・(4)・(5)・(6) のコマンドは、`9ccc822c` から切った作業木で流した。行番号の付いた出力は `88e1cb8b` の中身から引いた。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | depth-stencil 5 鍵の値の表の行 | `METAL_TEXTURE_FORMAT_TABLE` の宣言と、5 個の `TEXFORMAT_*` の `feature:` の行を引き、5 行の範囲の `MetalRule::AppleFamily` と `min: 2` を数える。`TEXFORMAT_DEPTH32_FLOAT` の `feature:` の行を数える | 表は 114 行。5 行は表の中に 1 行ずつ在り、`AppleFamily` は 5 行、`min: 2` は 5 行。`TEXFORMAT_DEPTH32_FLOAT` の `feature:` の行は 0 |
| (2) | 5 形式と `MTLPixelFormat` の対応 | 作成の写し `metal_texture_format` の 5 形式の行、`texture_format_min_family`、`texture_format_floor` の行と、対応を固定する試験の所在を引く | 下の表。写しは 5 形式とも固定の `MTLPixelFormat` を返し、`Depth32FloatStencil8` の最小の family は 2 |
| (3) | 単体の試験の `test result:` | `texture_format_depth_stencil_capture_tests`・`texture_format_key_tests` を 3 つの feature の組で、`texture_plan_tests` を 2 つの組で流す | 下の出力。すべて `failed` 0 |
| (4) | device の要る試験が `ignored` で数えられること | Linux で 2 つの試験ファイルを `--ignored` なしで流す。macOS 向けの型検査を流す。行頭の `#[test]` と `#[ignore` を各 squash の前後で数える。CI のログの試験の行を抜く | Linux では `running 0 tests`。`aarch64-apple-darwin` の clippy は 2 つの試験ファイルとも警告なしで終わる。macOS の job で device の要る 4 本は `ignored`、device に触らない試験は `ok` |
| (5) | unsafe の個数の試験 | `backend_metal_unsafe_count` を流す。`backend_metal.rs` の `unsafe` を含む行を各 squash の前後で数え、各 squash の差を数える | `1 passed`。`unsafe` を含む行は各 squash の前後とも 28、各 squash の差の `unsafe` を含む行は 0 |
| (6) | 依存と crates の差 | 各 squash の `Cargo.lock`・`deps-approved.toml`・`Cargo.toml`・`crates/*/Cargo.toml`・`crates/core` の差と、`crates` の差の一覧。`make deps-check` | 依存の差は 3 つとも空。`crates` の差は 1/4 が `backend_metal.rs` と `backend_metal_texture.rs`、2/4 が `backend_metal.rs`、3/4 が `backend_metal_texture_format_query.rs`。`make deps-check` は ok |
| (7) | CI | 3 つの squash が `88e1cb8b` の祖先であることと、`88e1cb8b` の push の `ci.yml` の run | 3 つの squash はどれも `88e1cb8b` の祖先（3/4 は自身）。run（48192225316）は `completed`・`success`。PR title の job だけ `skipped`、ほかの 8 job（`ci-complete` を含む）は `success` |
| (8) | 試験の名前と `#[ignore]` | 頁に挙げた試験の関数を `88e1cb8b` で引く | 引いた関数は在り、device の要る 4 本は直前の行に `#[ignore = "touches the Metal device; run only in a dedicated device session"]` |

- (1) 表の行（`88e1cb8b` の `crates/contract/src/backend_metal.rs`）:

```text
5929:static METAL_TEXTURE_FORMAT_TABLE: [FeatureRow<MetalRule>; 114] = [
6856:        feature: TEXFORMAT_STENCIL8,
6865:        feature: TEXFORMAT_DEPTH16_UNORM,
6874:        feature: TEXFORMAT_DEPTH24_PLUS,
6883:        feature: TEXFORMAT_DEPTH24_PLUS_STENCIL8,
6892:        feature: TEXFORMAT_DEPTH32_FLOAT_STENCIL8,
```

- (2) 5 形式の対応（`88e1cb8b`。`metal_texture_format` は 16966〜16970 行、`texture_format_min_family` は 3766 行で `Depth32FloatStencil8 => 2` は 3795 行、`texture_format_floor` の 8 バイトの行は 3731 行）:

| `TextureFormat` | `MTLPixelFormat` |
| --------------- | ---------------- |
| `Stencil8` | `Stencil8` |
| `Depth16Unorm` | `Depth16Unorm` |
| `Depth24Plus` | `Depth32Float` |
| `Depth24PlusStencil8` | `Depth32Float_Stencil8` |
| `Depth32FloatStencil8` | `Depth32Float_Stencil8` |

対応を固定する試験は `imp::texture_format_map_tests::depth_stencil_formats_map_to_fixed_pixel_formats`（17098 行。macOS の cfg の中）。

- (3) 単体の試験（`--features` の組ごと。`running` の行と `test result:` の行）:

```text
texture_format_depth_stencil_capture_tests  backend-metal           running 4 tests / 4 passed; 0 failed; 0 ignored
texture_format_depth_stencil_capture_tests  backend-metal,graphics  running 5 tests / 5 passed; 0 failed; 0 ignored
texture_format_depth_stencil_capture_tests  --all-features          running 6 tests / 6 passed; 0 failed; 0 ignored
texture_format_key_tests                    backend-metal           running 3 tests / 3 passed; 0 failed; 0 ignored
texture_format_key_tests                    backend-metal,graphics  running 3 tests / 3 passed; 0 failed; 0 ignored
texture_format_key_tests                    --all-features          running 3 tests / 3 passed; 0 failed; 0 ignored
texture_plan_tests                          backend-metal,graphics  running 15 tests / 15 passed; 0 failed; 0 ignored
texture_plan_tests                          --all-features          running 15 tests / 15 passed; 0 failed; 0 ignored
```

- (4) 行頭の `#[test]` と `#[ignore`（各 squash の前 → 後。squash の間にほかの変更が入るので、squash をまたいで足し合わせない）:

```text
2e60a815  backend_metal.rs                          #[test]    714 → 716
2e60a815  backend_metal.rs                          #[ignore   242 → 242
2e60a815  backend_metal_texture.rs                  #[ignore   5 → 5
255e7052  backend_metal.rs                          #[test]    716 → 722
255e7052  backend_metal.rs                          #[ignore   242 → 242
88e1cb8b  backend_metal.rs                          #[test]    722 → 722
88e1cb8b  backend_metal.rs                          #[ignore   242 → 242
88e1cb8b  backend_metal_texture_format_query.rs     #[ignore   10 → 13
```

`88e1cb8b` の push の run（48192225316）の macOS の job（`make verify + build-profiles (macos-latest)`）のログの試験の行を `sort | uniq -c` で数えた。device の要る 4 本は 2 回ずつ `ignored`、device に触らない試験は `ok`。

```text
      2 test depth_stencil_format_keys_pass_the_common_frame ... ignored, touches the Metal device; run only in a dedicated device session
      2 test depth_stencil_formats_create_render_attachment_textures ... ignored, touches the Metal device; run only in a dedicated device session
      2 test depth_stencil_queries_match_2d_texture_creation ... ignored, touches the Metal device; run only in a dedicated device session
      2 test every_provided_format_creates_a_2d_texture ... ignored, touches the Metal device; run only in a dedicated device session
      2 test backend_metal::imp::texture_format_map_tests::depth_stencil_formats_map_to_fixed_pixel_formats ... ok
      2 test backend_metal::texture_plan_tests::depth32float_stencil8_needs_apple_family_two ... ok
      8 test backend_metal::texture_format_depth_stencil_capture_tests::depth32float_key_has_no_row ... ok
      8 test backend_metal::texture_format_depth_stencil_capture_tests::depth_stencil_keys_are_looked_up_by_exact_match ... ok
      8 test backend_metal::texture_format_depth_stencil_capture_tests::depth_stencil_keys_by_five_captures ... ok
      2 test backend_metal::texture_format_depth_stencil_capture_tests::depth_stencil_plans_match_the_queries ... ok
      3 test backend_metal::texture_format_depth_stencil_capture_tests::depth_stencil_rows_pass_the_common_table_checks ... ok
      8 test backend_metal::texture_format_depth_stencil_capture_tests::format_unit_equals_query_ex_of_the_depth_stencil_keys ... ok
```

- (5)・(6) 各 squash の差:

```text
2e60a815  crates/contract/src/backend_metal.rs, crates/contract/tests/backend_metal_texture.rs  deps-diff: []  unsafe-diff: 0
255e7052  crates/contract/src/backend_metal.rs                                                  deps-diff: []  unsafe-diff: 0
88e1cb8b  crates/contract/tests/backend_metal_texture_format_query.rs                            deps-diff: []  unsafe-diff: 0
```

- (8) device の要る 4 本の `#[ignore]` の行（`88e1cb8b`）:

```text
crates/contract/tests/backend_metal_texture_format_query.rs
1069:#[ignore = "touches the Metal device; run only in a dedicated device session"]
1070:fn depth_stencil_format_keys_pass_the_common_frame() {
1113:#[ignore = "touches the Metal device; run only in a dedicated device session"]
1114:fn depth_stencil_queries_match_2d_texture_creation() {
1164:#[ignore = "touches the Metal device; run only in a dedicated device session"]
1165:fn depth_stencil_formats_create_render_attachment_textures() {
crates/contract/tests/backend_metal_texture.rs
343:#[ignore = "touches the Metal device; run only in a dedicated device session"]
344:fn every_provided_format_creates_a_2d_texture() {
```

lib の試験の `depth32float_stencil8_needs_apple_family_two`（5334 行）・`mod texture_format_depth_stencil_capture_tests`（9973 行）も `88e1cb8b` に在る。

### depth-stencil 5 鍵の device の要る試験の流し方と出力の見方

device の要る試験は 4 本で、どれも `#[ignore]` 付き。

| 試験 | 所在 |
| ---- | ---- |
| `depth_stencil_format_keys_pass_the_common_frame` | `crates/contract/tests/backend_metal_texture_format_query.rs` |
| `depth_stencil_queries_match_2d_texture_creation` | 同上 |
| `depth_stencil_formats_create_render_attachment_textures` | 同上 |
| `every_provided_format_creates_a_2d_texture` | `crates/contract/tests/backend_metal_texture.rs` |

device の専用の回の手順は [metal-run-procedure](metal-run-procedure.md) にある。流すコマンドは次のとおり（`required-features` は `crates/contract/Cargo.toml` の `[[test]]` に合わせる）。

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,graphics,test-support --test backend_metal_texture_format_query depth_stencil_ -- --ignored --nocapture
cargo test -p fandhe-silicon-contract --features backend-metal,graphics,fault-injection --test backend_metal_texture every_provided_format_creates_a_2d_texture -- --ignored
```

出力の見方は次のとおり。

- macOS 以外では `running 0 tests` で、0 件。
- macOS で `--ignored` を付けないと、4 本とも `ignored, touches the Metal device; run only in a dedicated device session` と数えられる。
- `--ignored --nocapture` を付けると、`depth_stencil_format_keys_pass_the_common_frame` が 5 鍵それぞれの level・理由・根拠を 1 行ずつ出す。5 鍵とも Apple2 以上の device を前提にする。
- `depth_stencil_queries_match_2d_texture_creation` が落ちるときは、問合せの level と 2D テクスチャの作成の可否が食い違っている。`depth_stencil_formats_create_render_attachment_textures` が落ちるときは、`RENDER_ATTACHMENT | TEXTURE_BINDING` の作成が通らないか、テクスチャの問い合わせが入力と食い違っている。`every_provided_format_creates_a_2d_texture` は `query_ex` を呼ばず、提供対象の形式の作成可否や、非提供形式の `Unsupported` の応答が想定と食い違っている。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/4 | 8 ビット系 15 形式の鍵の表 | #6722 |
| 2/4 | 8 ビット系 15 鍵の値の device に触らない試験 | #6723 |
| 3/4 | 8 ビット系 15 鍵の問合せと作成の device の要る試験 | #6724 |
| 4/4 | 8 ビット系の完了の条件の確かめ | #6726 |
