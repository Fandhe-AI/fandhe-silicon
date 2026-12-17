# Metal の形式の鍵の問合せ: depth-stencil 5 形式（TASK-1321）

depth-stencil 5 形式の鍵の表・値の試験・問合せと作成の試験・完了の条件の確かめを置く。共通の冒頭・記録の所在・所在の表は [metal-texture-format-query](metal-texture-format-query.md) にある。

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
