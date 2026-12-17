# Metal の形式の鍵の問合せ: ETC2・EAC 10 形式と ASTC 42 組（TASK-1320）

ETC2・EAC 10 形式と ASTC 42 組の鍵の表・値の試験・問合せと作成の試験・完了の条件の確かめを置く。共通の冒頭・記録の所在・所在の表は [metal-texture-format-query](metal-texture-format-query.md) にある。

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
