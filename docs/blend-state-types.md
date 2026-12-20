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
