# Metal の形式の鍵の問合せ: BC 14 形式（TASK-1319）

BC 14 形式の鍵の表・値の試験・問合せと作成の試験・完了の条件の確かめを置く。共通の冒頭・記録の所在・所在の表は [metal-texture-format-query](metal-texture-format-query.md) にある。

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
