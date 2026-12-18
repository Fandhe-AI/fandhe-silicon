# WGSL の意味の検査と定数の値と鍵の型（TASK-1618）

private spec 側の記録に従う（ポインタのみ）。

## 所在

- `crates/core/src/execution.rs`。公開のパスは `fandhe_silicon_core::execution`（条件なし。feature の裏ではない）

## 定数の値と鍵の型

| 型 | 形 |
| -- | -- |
| `FunctionConstantValue` | `#[non_exhaustive]` の enum（`U32`・`Bool`・`I32`・`F32`）。`Copy` |
| `PipelineConstantKey<'a>` | `#[non_exhaustive]` の enum（`Id(u32)`・`Name(&'a str)`）。`Copy` |
| `PipelineConstant<'a>` | 公開フィールド `key`・`value` の struct。`Copy`。`#[non_exhaustive]` ではない |

試験の所在は `crates/core/src/execution.rs` の `tests` の `execution_small_enums_have_expected_variants`・`execution_pipeline_constant_keeps_key_and_value` と、`PipelineConstant` の doctest。
