# Metal の形式の鍵の問合せ: 16 ビット系 15 形式（TASK-1316）

16 ビット系 15 形式の鍵の表・値の試験・問合せと作成の試験・完了の条件の確かめを置く。共通の冒頭・記録の所在・所在の表は [metal-texture-format-query](metal-texture-format-query.md) にある。

## 16 ビット系 15 形式の鍵の表と値の device に触らない試験（TASK-1316 の 2/4）

`METAL_TEXTURE_FORMAT_TABLE` の末尾に 16 ビット系 15 形式の行を足した。各行の規則は `MetalRule::AppleFamily { min: 2, below: NotMet::NotSupported, without_apple: NotMet::NotSupported }`、`source` は `"Metal Feature Set Tables; MTLDevice.supportsFamily"`。
行の並びは `TEXTURE_FORMAT_QUERY_KEYS` の中の相対の順で、値は[8 ビット系の頁](metal-texture-format-query-8bit.md)の表と同じ（世代 2 以上は `S2`・`RuntimeApi`、世代 1・family なしは `Unsupported`・`NotSupported`・`RuntimeApi`、捕捉の失敗は `S0`）。機能の表 `METAL_FEATURE_TABLE`・`MetalCapabilitySnapshot`・`MetalRule` は変わらない。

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
