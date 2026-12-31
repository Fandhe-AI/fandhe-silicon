# 深度・ステンシルの状態の型と検査の関数（TASK-2243）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-2243。

## 所在

- 実装: `crates/core/src/graphics/depth_stencil_state.rs`
- 公開のパス: `fandhe_silicon_core::graphics::…`（feature `graphics` の裏。`graphics` モジュールは [graphics-types.md](graphics-types.md)）
- CPU の参照: [parity-depth-stencil-reference.md](parity-depth-stencil-reference.md)

## 型と検査の関数

### 型

| 型 | 値・欄 | 既定 |
| -- | ------ | ---- |
| `StencilOperation` | `Keep`・`Zero`・`Replace`・`Invert`・`IncrementClamp`・`DecrementClamp`・`IncrementWrap`・`DecrementWrap` | `Keep` |
| `StencilFaceState` | `compare`（`CompareFunction`）・`fail_op`・`depth_fail_op`・`pass_op`（すべて公開） | `IGNORE`（`compare` は `Always`、操作は 3 つとも `Keep`） |
| `StencilState` | `front`・`back`・`read_mask`・`write_mask`（すべて公開。マスクは `u32` で、値は検査しない） | 両面が `IGNORE`、マスクが 0 |
| `DepthBiasState` | `constant`（`i32`）・`slope_scale`（`f32`）・`clamp`（`f32`）（すべて公開） | 3 つとも 0 |
| `DepthStencilState` | `format`（`TextureFormat`）・`depth_write_enabled`（`Option<bool>`）・`depth_compare`（`Option<CompareFunction>`）・`stencil`・`bias`（すべて公開） | なし（`Default` を実装しない） |

`StencilOperation` は `#[non_exhaustive]`。4 つの構造体には付かず、外の crate が構造体式で作れる。

| 型 | derive |
| -- | ------ |
| `StencilOperation`・`StencilState` | `Debug`・`Clone`・`Copy`・`PartialEq`・`Eq`・`Hash`・`Default` |
| `StencilFaceState` | `Debug`・`Clone`・`Copy`・`PartialEq`・`Eq`・`Hash`（`Default` は手書きの実装） |
| `DepthBiasState` | `Debug`・`Clone`・`Copy`・`PartialEq`・`Default` |
| `DepthStencilState` | `Debug`・`Clone`・`Copy`・`PartialEq` |

| メソッド | `true` になるとき |
| -------- | ----------------- |
| `StencilFaceState::needs_ref_value` | `compare` が参照値を使う（`Never`・`Always` 以外）か、操作のどれかが `Replace` |
| `StencilState::is_enabled` | どちらかの面が `IGNORE` と違い、かつ `read_mask` か `write_mask` が 0 でない |
| `StencilState::needs_ref_value` | どちらかの面が参照値を使う（マスクは見ない） |
| `DepthBiasState::is_enabled` | `constant` か `slope_scale` が 0 でない（`clamp` は見ない） |
| `DepthStencilState::is_depth_enabled` | `depth_compare` が `Always` 以外の値か、`depth_write_enabled` が `Some(true)` |

### 関数

| 関数 | 動き |
| ---- | ---- |
| `check_depth_stencil_state(&DepthStencilState)` | 次の順に照らし、最初の 1 件を `InvalidArgument` で返す。(1) `format` が深度の面もステンシルの面も持たない、(2) 深度の面を持つ形式で `depth_write_enabled` が `None`、(3) `depth_write_enabled` が `Some(true)` かどちらかの面の `depth_fail_op` が `Keep` 以外で、`depth_compare` が `None`、(4) 深度テストが有効で深度の面が無い、(5) ステンシルテストが有効でステンシルの面が無い、(6) `slope_scale` か `clamp` が NaN か無限大。どれにも当たらなければ `Ok(())`。device の能力は照らさない |
| `depth_stencil_requirements(&DepthStencilState, fn(FeatureId) -> CapabilityLevel)` | 形式の `required_feature`、`clamp` が 0 でないときの `DOWNLEVEL_DEPTH_BIAS_CLAMP` の順に `Requirement` を並べる（`-0.0` は 0）。`required` は渡した関数の値。1 つも無ければ空。値の誤りは照らさない |

### 確かめ方

```text
cargo test -p fandhe-silicon-core --features graphics --doc graphics::depth_stencil_state
```

## 外の crate からの試験

`crates/core/tests/graphics_depth_stencil_state.rs`（feature `graphics`）。公開のパスだけを使い、`InvalidArgument` は文言の頭も照らす。

| 試験 | 確かめること |
| ---- | ------------ |
| `defaults_disable_every_test` | 比較と操作の既定の値、面・ステンシル・バイアスの既定の値がどのテストも有効にしないこと |
| `reference_value_is_used_by_comparisons_and_replace` | 8 つの比較と、面の 3 つの操作の欄の 8 値ごとの `needs_ref_value` の値 |
| `stencil_test_needs_a_face_and_a_mask` | 面の 4 組とマスクの 4 組ごとの `StencilState::is_enabled` の値 |
| `bias_is_enabled_by_constant_or_slope_scale` | 7 組の `DepthBiasState::is_enabled` の値 |
| `depth_test_follows_compare_and_write` | 書き込みの 3 値と、比較の 8 値と `None` の組ごとの `is_depth_enabled` の値 |
| `format_must_have_a_depth_or_stencil_aspect` | 6 つの形式が `Ok`、3 つの形式が `InvalidArgument` |
| `depth_write_enabled_is_required_by_the_depth_aspect` | `None` は、深度の面を持つ 2 形式で `InvalidArgument`、`Stencil8` で `Ok` |
| `depth_compare_is_required_by_write_or_depth_fail_op` | 書き込むか `depth_fail_op` が `Keep` 以外のとき、比較が `None` なら `InvalidArgument` |
| `enabled_tests_need_their_aspect` | 有効な深度テスト・ステンシルテストは、その面の無い形式で `InvalidArgument` |
| `bias_values_must_be_finite` | NaN と正負の無限大は `InvalidArgument`、有限の値は負でも `Ok` |
| `first_broken_rule_is_returned` | 誤りを 1 つずつ直すと、文言が照らす順に変わる |
| `a_nonzero_clamp_and_the_format_are_requirements` | 形式と `clamp` の 6 組の要求の並びと、`check_requirements` に渡したときの結果 |

```text
cargo test -p fandhe-silicon-core --features graphics --test graphics_depth_stencil_state
```

## 完了の条件の確かめ（3/3）

所在は `349c2fcdbd8c757eedb3ed8a4b4562d19207ce84`（2/3 の squash）に対する `git grep` の出力の行数。試験の件数は `211a21541c0993720bca4ce9706c235d01e58642` で流した `cargo test` の出力の件数。

### 型・関数・試験の所在

`git grep -nE '^ *(pub )?(const )?(fn|struct|enum) <名前>\b' <コミット> -- <ファイル>` を名前ごとに引いた。どれも 1 件。

| 種別 | ファイル | 名前 | 件数 |
| ---- | -------- | ---- | ---- |
| 型 5 | `crates/core/src/graphics/depth_stencil_state.rs` | `StencilOperation`・`StencilFaceState`・`StencilState`・`DepthBiasState`・`DepthStencilState` | 各 1 |
| 関数 2 | 同上 | `check_depth_stencil_state`・`depth_stencil_requirements` | 各 1 |
| 比較関数の型とメソッド | `crates/core/src/graphics.rs` | `CompareFunction`・`needs_ref_value` | 各 1 |
| 外の crate の試験 12 | `crates/core/tests/graphics_depth_stencil_state.rs` | 「外の crate からの試験」の表の 12 本 | 各 1 |
| 値の一覧の試験 1 | `crates/core/tests/graphics_types.rs` | `value_types_have_listed_variants` | 1 |

### 試験の件数

| コマンド | passed | failed | ignored |
| -------- | ------ | ------ | ------- |
| `cargo test -p fandhe-silicon-core --features graphics --test graphics_depth_stencil_state` | 12 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --features graphics --test graphics_types` | 7 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --features graphics --doc graphics::depth_stencil_state` | 3（通常 1・`compile_fail` 2） | 0 | 0 |

feature を付けない `cargo test -p fandhe-silicon-core` は成功し、出力に `graphics_depth_stencil_state` は 0 回。この試験のファイルは `required-features = ["graphics"]` で、流れない。

### `#[ignore]` の数

行頭の `#[ignore` の属性は、`depth_stencil_state.rs`・`graphics_depth_stencil_state.rs`・`graphics_types.rs` のどれも 0。

### 依存と unsafe の差

各段の squash そのものの差（`<squash>^..<squash>`）で測った。

| 段 | squash | 依存の差（ルートの `Cargo.toml`・`Cargo.lock`・`deps-approved.toml`・`deny.toml`） | `crates` の変更行のうち `unsafe` を含む行 | 同じく `#[ignore` を含む行 |
| -- | ------ | -------------------------------------------------------------------------------- | ------------------------------------------ | -------------------------- |
| 1/3 | `3811c17c` | 0 行 | 0 | 0 |
| 2/3 | `349c2fcd` | 0 行 | 0 | 0 |

`crates/core/Cargo.toml` の差は 2/3 だけにあり、`[[test]]` の 1 項目（`name = "graphics_depth_stencil_state"`・`required-features = ["graphics"]`）の 4 行。

### CI の run

| 項目 | 値 |
| ---- | -- |
| 2/3 の squash | `349c2fcdbd8c757eedb3ed8a4b4562d19207ce84` |
| main の push の run | `51191465069` |
| run の head | `211a21541c0993720bca4ce9706c235d01e58642` |
| 祖先の関係 | `git merge-base --is-ancestor <2/3 の squash> <run の head>` が終了コード 0 |
| 結論 | success |
