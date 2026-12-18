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

## 型の表現

| 項目 | 内容 |
| ---- | ---- |
| 所在 | `crates/core/src/wgsl/types.rs`。feature `wgsl` の裏で、crate の中だけにあり公開のパスは無い |
| 型 | スカラー（抽象の整数・抽象の浮動小数を含む）・ベクトル・行列・配列・束縛の配列・構造体・`atomic`・ポインタ・参照・名前の型 |
| 等しさ | 構造の一致。構造体は宣言の識別の番号、`override` の個数は識別の番号で比べる |
| 規則 | 抽象の型の具体化と具体化の候補の順、自動変換、2 つの型の共通の型、アドレス空間から決まるアクセス |
| 綴り | テンプレート引数を取らない予め宣言された型と、型の生成子の綴りを、固定の表から引く |

試験の所在は `types.rs` の `tests`。
