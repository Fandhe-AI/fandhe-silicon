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
| 所在 | `crates/core/src/wgsl/types.rs`。feature `wgsl` の裏で、crate の中だけにあり公開のパスは無い。本番の経路からはまだ呼ばれておらず（配線は後の段）、解析の結果には反映されない |
| 型 | スカラー（抽象の整数・抽象の浮動小数を含む）・ベクトル・行列・配列・束縛の配列・構造体・`atomic`・ポインタ・参照・名前の型 |
| 等しさ | 構造の一致。構造体は宣言の識別の番号、`override` の個数は識別の番号で比べる |
| 規則 | 抽象の型の具体化と具体化の候補の順、自動変換、2 つの型の共通の型、アドレス空間から決まるアクセス |
| 綴り | テンプレート引数を取らない予め宣言された型と、型の生成子の綴りを、固定の表から引く |

試験の所在は `types.rs` の `tests`。

## 数値の組み込み関数の型づけ

| 項目 | 内容 |
| ---- | ---- |
| 所在 | `crates/core/src/wgsl/builtin_types.rs`。feature `wgsl` の裏で、crate の中だけにあり公開のパスは無い |
| 入力 | 語の綴り、`bitcast` の型の引数、参照を読み出した後の引数の型、引数が全部定数式かどうか |
| 返し | 引数ごとの変換先の型と結果の型。誤りは種類と引数の番号だけで、位置と入力の断片は持たない |
| 選び方 | 候補を一般的な順に並べ、前の引数から順に絞り、最初に残ったものを選ぶ。定数式でなければ抽象の型の候補を除く |
| 知らない語 | 綴りを引けず `None` を返し、拒否は呼び手が行う |
| `modf`・`frexp` | 全引数が定数式なら抽象の浮動小数版の結果の型も候補になり、`frexp` の結果のメンバー名は `fract` と `exp`（`exponent` ではない）で、`exp` は抽象版では抽象の整数。具体版の `exp` は要素の幅によらず i32 |
| `bitcast` | 抽象の引数は、既定の型（i32・f32）を先頭にした変換できる具体型の候補から、T の幅と形に合う最初のものを採る。詰め替えは 32 ビットと 16 ビットの組（スカラーと 2 要素、2 要素と 4 要素）だけ |

試験の所在は `builtin_types.rs` の `tests`。

## 資源と同期の組み込み関数の型づけ

| 項目 | 内容 |
| ---- | ---- |
| 所在 | `crates/core/src/wgsl/builtin_types_resource.rs`。feature `wgsl` の裏で、crate の中だけにあり公開のパスは無い |
| 入力 | 語の綴り、`coopLoadT` の型の引数、参照を読み出した後の引数の型 |
| 返し | 引数ごとの変換先の型、結果の型（値を返さない語は `None`）、定数式を要する引数の番号。誤りは数値の語と同じ種類と引数の番号 |
| 選び方 | 先頭の引数（ポインタ・テクスチャ・協調行列）の種類で場合を分け、後の引数を順に変換できるか照らす。抽象の引数は具体の型へ変換する |
| 知らない語 | 綴りを引けず `None` を返し、拒否は呼び手が行う |
| 見ないもの | `enable`・能力・受理の判定 |

試験の所在は `builtin_types_resource.rs` の `tests`。
