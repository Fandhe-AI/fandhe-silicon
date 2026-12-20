# ブレンドの状態の型と検査の関数（TASK-2236）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-2236。

## 所在

- 実装: `crates/core/src/graphics/blend.rs`
- 公開のパス: `fandhe_silicon_core::graphics::{BlendFactor, BlendOperation, BlendComponent, BlendState, ColorWrites, ColorTargetState, check_color_targets}`（feature `graphics` の裏。`graphics` モジュールは [graphics-types.md](graphics-types.md)）

## 型

| 型 | 中身 |
| -- | ---- |
| `BlendFactor` | 17 値の列挙（`Zero`・`One`・`Src`・`OneMinusSrc`・`SrcAlpha`・`OneMinusSrcAlpha`・`Dst`・`OneMinusDst`・`DstAlpha`・`OneMinusDstAlpha`・`SrcAlphaSaturated`・`Constant`・`OneMinusConstant`・`Src1`・`OneMinusSrc1`・`Src1Alpha`・`OneMinusSrc1Alpha`）。`#[non_exhaustive]` ではない。`uses_second_source` は最後の 4 値だけ、`uses_constant` は `Constant`・`OneMinusConstant` だけ `true` |
| `BlendOperation` | `Add`・`Subtract`・`ReverseSubtract`・`Min`・`Max`。既定は `Add`。`#[non_exhaustive]` ではない |
| `BlendComponent` | `src_factor`・`dst_factor`・`operation` の公開の欄。`REPLACE`（`One`・`Zero`・`Add`）と `OVER`（`One`・`OneMinusSrcAlpha`・`Add`）。既定は `REPLACE` |
| `BlendState` | `color`・`alpha` の公開の欄。`REPLACE`・`ALPHA_BLENDING`・`PREMULTIPLIED_ALPHA_BLENDING`・`ADDITIVE` |
| `ColorWrites` | 中身は非公開。`RED`・`GREEN`・`BLUE`・`ALPHA`（ビット 0〜3）・`COLOR`・`ALL`。`bits`・`contains`・`BitOr`・`BitOrAssign`。既定は `ALL`。値 0 とビットから作る口は無い |
| `ColorTargetState` | `format`・`blend`・`write_mask` の公開の欄。`#[non_exhaustive]` で、外の crate は `new(format)`（`blend` は `None`、`write_mask` は `ALL`）で作る。`Copy` は無い |

## 検査の関数の返す値

`check_color_targets(targets, caps, required_level)` は、行 1〜4 を全部の出力について照らしてから行 5〜7 を照らし、最初に当たった 1 件を返す。同じ行の中は出力の 0 番から。`blend` が `None` の出力は行 1〜6 に当たらない。

| 行 | 場合 | 返す値 |
| -- | ---- | ------ |
| 1 | 0 番以外の出力の係数が 2 つ目の出力を使う | `InvalidArgument("second source blend factor is only allowed in color target 0")` |
| 2 | 2 つ目の出力を使う係数があり、並びの長さが 2 以上 | `InvalidArgument("second source blend factor requires exactly one color target")` |
| 3 | `Min`・`Max` の式で係数のどちらかが `One` でない | `InvalidArgument("min and max blend operations require both factors to be one")` |
| 4 | `blend` が `Some` で、`R32Float`・`Rg32Float`・`Rgba32Float` 以外の形式の `Blendable` が `S2` に満たない | `InvalidArgument("color target format is not blendable")` |
| 5 | 2 つ目の出力を使う係数があり、`FEATURE_DUAL_SOURCE_BLENDING` が満たない | `CapabilityInsufficient` |
| 6 | 上の 3 形式で `blend` が `Some`、`FEATURE_FLOAT32_BLENDABLE` が満たない | `CapabilityInsufficient` |
| 7 | `Some` の出力の `blend` か `write_mask` が違い、`DOWNLEVEL_INDEPENDENT_BLEND` が満たない | `CapabilityInsufficient` |

- 行 5〜7 の `required` は `required_level(feature)`、`actual` は問合せの値。
- 並びが空なら `Ok`。出力の数の上限・形式の面は照らさない。
- 行 1〜3 で返すときと、`blend` が全部 `None` で行 7 の違いも無いときは、`caps` を呼ばない。

## 確かめ方

```text
cargo test -p fandhe-silicon-core --features graphics --lib blend
cargo test -p fandhe-silicon-core --features graphics --doc blend
```

## CPU の参照

- 所在: `crates/core/src/parity/blend_reference.rs`。公開のパスは `fandhe_silicon_core::parity::blend_reference::{BlendInputs, BlendReferenceError, reference_blend}`。feature `test-support` と `graphics` の両方があるときだけ公開される（TASK-2236）。
- `reference_blend(blend, write_mask, &inputs)` は、成分 R・G・B・A の順の `f32` で式の値を返す。形式への変換・丸め・切り詰めはしない。係数を先に出し、積 2 つを作り、最後に足し引き（`Min`・`Max` は 2 つの積の小さい方・大きい方）する。
- 照らす順:
    1. `src`・`src1`（`Some` のとき）・`dst`・`constant` の全成分が有限で 0 以上 1 以下であること。使わない入力も照らす。外れれば `InputOutOfRange`。
    2. `blend` が `None` なら結果の元は `src`。
    3. `Some` なら `color`、`alpha` の順に 1 成分ずつ照らす。
- 成分ごとに返す `Err`:

| 場合 | 返す値 |
| ---- | ------ |
| 2 つ目の入力を使う係数があり `src1` が `None` | `SecondSourceMissing` |
| `alpha` の係数のどちらかが `SrcAlphaSaturated` | `SaturatedAlphaFactor` |
| `Min`・`Max` で係数のどちらかが `One` でない | `MinMaxFactorNotOne` |

- `color` の `SrcAlphaSaturated` は `min(src のアルファ, 1 - dst のアルファ)` として計算する。
- `write_mask` に無いチャネルは、`blend` が `None` でも `dst` の値のまま返す。
- module 内の試験が、エラー 4 種の `Display` の文字列と、17 係数の値を手で計算した値との一致を照らす。

確かめ方:

```text
cargo test -p fandhe-silicon-core --features test-support,graphics --lib blend_reference
```

## 外の crate からの試験

- `crates/core/tests/graphics_blend.rs`（feature `graphics`）: 9 本。`factor_queries`・`predefined_states_and_defaults`・`color_writes_bits`・`second_source_is_limited_to_a_single_target`・`min_max_need_one_factors`・`format_must_be_blendable`・`feature_shortages`・`independent_blend_compares_present_targets`・`first_failure_is_returned_in_order`（TASK-2236）。
- `crates/core/tests/parity_blend_reference.rs`（feature `test-support` と `graphics`）: 7 本。`thirteen_factors_match_hand_values`・`second_source_factors_match_hand_values`・`five_operations`・`predefined_states`・`write_mask_keeps_destination`・`inputs_outside_the_range_are_rejected`・`rejected_combinations`。
- どちらも公開のパスだけを使い、期待は手で計算したリテラルで書く。参照の入力は 2 進でちょうど表せる値で、比べは `==`。
- 検査の試験は、能力の問合せを試験の中の `Capabilities` の実装で与え、`query` と `texture_format_features` の呼び出しを数える。

確かめ方:

```text
cargo test -p fandhe-silicon-core --features graphics --test graphics_blend
cargo test -p fandhe-silicon-core --features test-support,graphics --test parity_blend_reference
```

## 完了の条件の確かめ（6/6）

引く対象は、2/6 の squash `c9da22c70a6cd737fcdec45500d8377333384fe8`、3/6 の squash `1361c33c1a136465032bf891b55f578f7703fab0`、4/6 の squash `7aa55a7be8834e1a06c7c9f603a233b486f544cd`。件数は `git grep` の出力の行数と `cargo test` の出力の件数。

### 型・関数・試験の所在

`git grep -nE '^ *pub (struct|enum) <名前>\b'`（型）、`'^ *(pub )?(const )?fn <名前>\b'`（関数）、`'^ *pub const <名前>\b'`（定数）、`'fn <名前>\b'`（試験）を名前ごとに引いた。次の注記のほかは各 1 件。

- `REPLACE` は `BlendComponent` と `BlendState` の 2 か所に当たり、2 件。
- `new` は `'pub fn new\(format'` で絞って引き、1 件（`ColorTargetState::new`）。絞らないと試験の補助の `new` を含む 2 件。
- `bits`・`contains` は `'pub const fn <名前>\b'` で引き、各 1 件。

| 種別 | コミット | ファイル | 名前 |
| ---- | -------- | -------- | ---- |
| 型 6 | 2/6 | `crates/core/src/graphics/blend.rs` | `BlendFactor`・`BlendOperation`・`BlendComponent`・`BlendState`・`ColorWrites`・`ColorTargetState` |
| 関数 6 | 2/6 | 同上 | `check_color_targets`・`uses_second_source`・`uses_constant`・`bits`・`contains`・`new` |
| 定数 12（11 名） | 2/6 | 同上 | `REPLACE`（2）・`OVER`・`ALPHA_BLENDING`・`PREMULTIPLIED_ALPHA_BLENDING`・`ADDITIVE`・`RED`・`GREEN`・`BLUE`・`ALPHA`・`COLOR`・`ALL` |
| module の中の試験 2 | 2/6 | 同上 | `predefined_values_fields`・`check_returns_each_row` |
| 型 2 | 3/6 | `crates/core/src/parity/blend_reference.rs` | `BlendInputs`・`BlendReferenceError` |
| 関数 1 | 3/6 | 同上 | `reference_blend` |
| module の中の試験 12 | 3/6 | 同上 | `display_strings`・`factor_values_match_hand_values`・`input_out_of_range_for_every_input`・`second_source_missing_and_present`・`saturated_alpha_factor_rejected_only_in_alpha`・`min_max_requires_both_factors_one`・`error_priority_order`・`operations_hand_values`・`alpha_component_uses_own_operation_and_factors`・`saturated_both_branches`・`blend_none_returns_src_with_mask`・`write_mask_keeps_dst_outside_mask` |
| 外の crate の試験 9 | 4/6 | `crates/core/tests/graphics_blend.rs` | 「外の crate からの試験」の節の 9 本 |
| 外の crate の試験 7 | 4/6 | `crates/core/tests/parity_blend_reference.rs` | 同節の 7 本 |

### 試験の件数

| コマンド（`-p fandhe-silicon-core --features test-support,graphics`） | passed | failed | ignored |
| -------- | ------ | ------ | ------- |
| `cargo test … --test graphics_blend` | 9 | 0 | 0 |
| `cargo test … --test parity_blend_reference` | 7 | 0 | 0 |
| `cargo test … --lib blend` | 14 | 0 | 0 |
| `cargo test … --doc graphics::blend` | 8（通常 6 + `compile_fail` 2） | 0 | 0 |

`--lib blend` の 14 本の内訳は、`graphics::blend` の 2 本、`parity::blend_reference` の 12 本、それ以外 0 本。

### `make public-api-check`

終了コードは 0。最後の行は `ok: 10 public API document(s) checked` で始まる。

### `#[ignore]` の数

行頭の `#[ignore` の属性は、4 つのファイルのどれも 0。

### 依存と unsafe の差

各段の squash そのものの差（`c^..c`）で測った。4/6 が `crates/core/Cargo.toml` に足したのは `[[test]]` の 2 項目（`graphics_blend` と `parity_blend_reference`。どちらも `name` と `required-features`）だけで、依存の行ではない。

| 段 | squash | 依存の差（ルートの `Cargo.toml`・`Cargo.lock`・`deps-approved.toml`） | `crates` の変更行のうち `unsafe` を含む行 | 同じく `#[ignore` を含む行 |
| -- | ------ | ------------------------------------------------------------------ | ------------------------------------------ | -------------------------- |
| 2/6 | `c9da22c7` | 0 行 | 0 | 0 |
| 3/6 | `1361c33c` | 0 行 | 0 | 0 |
| 4/6 | `7aa55a7b` | 0 行 | 0 | 0 |

### CI の run

| 項目 | 値 |
| ---- | -- |
| 4/6 を祖先に持つ main の push の run | `50624570382` |
| run の head | `7aa55a7be8834e1a06c7c9f603a233b486f544cd` |
| 結論 | success |
