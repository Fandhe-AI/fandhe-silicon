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
| `modf`・`frexp` | 具体の浮動小数だけを受け、抽象の浮動小数の引数は f32 に具体化した版になる（`fract`・`whole` は f32、`exp` は i32）。`frexp` の結果のメンバー名は `fract` と `exp`（`exponent` ではない）で、`exp` は要素の浮動小数と同じ幅の符号付き整数（f16 は i16、f32 は i32、f64 は i64。ベクトルは同じ要素数） |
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

## 名前解決

| 項目 | 内容 |
| ---- | ---- |
| 所在 | `crates/core/src/wgsl/resolve.rs`。feature `wgsl` の裏で、crate の中だけにあり公開のパスは無い |
| 入力 | 構文木とそのソース |
| 返し | 識別子の使用ごとの指す先（関数の中の宣言・モジュールの宣言・予め宣言されたもの・列挙子の位置）、関数の中の宣言の一覧、参照先が先になる宣言の順 |
| スコープ | 内のスコープ、モジュール、予め宣言されたものの順に引く。モジュールの宣言は予め宣言された名前を隠せる。宣言の前の参照は外の名前に当たる |
| 誤り | 固定の英語の句と位置。同じスコープの重複・未知の名前・型でない名前・呼べない名前・列挙子の位置の宣言済みの名前・宣言の循環・関数の再帰。入力の綴りは載せない |
| 上限 | 宣言の参照の連鎖の深さ（辺の数）は 128 まで。超えると誤り |
| 見ないもの | `enable`・能力・受理の判定、型を作ること、列挙子の綴りの正しさ |

試験の所在は `resolve.rs` の `tests`。

## 式の型検査

| 項目 | 内容 |
| ---- | ---- |
| 所在 | `crates/core/src/wgsl/typecheck.rs`。feature `wgsl` の裏で、crate の中だけにあり公開のパスは無い |
| 入力 | 構文木・ソース・名前解決の結果、配列の個数の式から値を求める口、関数の中の宣言ごとの型の枠 |
| 返し | 式の型と段（定数・`override`・実行時）。参照は参照のまま返し、値が要る位置で読み出す。モジュールの宣言の型の表は参照先が先の順に 1 回ずつ作る |
| 読み出し | 単項（`&` を除く）・二項・呼び出しの引数・添字の式で参照を値にする。`atomic` を含む型・実行時サイズの配列を含む型を指す参照と、書き込み専用の参照（複数成分の swizzle の基底を含む）は拒否する。実行時サイズの配列を要素にする型は拒否する |
| ポインタ | `&` は参照をポインタに、`*` はポインタを参照にする。ポインタ型の値への `.`・`[]` は参照とみなして型づけ、`requires` の有無で変わらない。ベクトルの成分への `&` は拒否する |
| 呼び出し | 組み込み関数は全引数が定数かどうかを渡して型を選び、型の構築子は推論つきの形も扱う。値を返さない呼び出しは式の位置で拒否する |
| 誤り | 固定の英語の句と位置。入力の綴りは載せない |
| 見ないもの | `enable`・能力・受理の判定、文と関数の本体、値の評価 |

試験の所在は `typecheck.rs` の `tests`。

## 文と関数の型検査

| 項目 | 内容 |
| ---- | ---- |
| 所在 | `crates/core/src/wgsl/typecheck_stmt.rs`。feature `wgsl` の裏で、crate の中だけにあり公開のパスは無い。入口の `check_bodies` は、`check_source`・`check_unit` から呼ばれ、`ConstEvaluator` を渡されると定数式の値も評価して具体の型へ入る値の範囲を照らす |
| 入力 | 式の型検査の `Checker`・構文木・名前解決の結果 |
| 返し | 全関数の本体とモジュールの `const_assert` を宣言の順に型づけし、最初の誤り 1 件か成功 |
| 宣言 | `let` は型指定との変換か初期値の具体化、`var` は `function` 空間だけで構築できる型に限り、`const` は定数の初期値だけ。実行時サイズの型は拒否 |
| 代入 | 左辺は参照で、書き込めること。複合代入は読み書きでき、二項演算の結果が左辺の型へ変換できること。`++`・`--` は具体の整数のスカラー。`_ = e` は式の型づけだけ（参照の読み出しは見ない） |
| 制御 | 条件は bool のスカラー。`switch` の判定と `case` は整数のスカラーで、`case` は定数かつ共通の型がとれること。`return` の値は戻り型へ変換でき、有無も合うこと |
| 呼び出し | 値を返す呼び出しも返さない呼び出しも文にできる |
| 誤り | 固定の英語の句と位置。入力の綴りは載せない |
| 見ないもの | 戻り忘れ・`break` の置き場所・`case` の重複 |

試験の所在は `typecheck_stmt.rs` の `tests`。

## 数値リテラルの値と定数式の演算

| 項目 | 内容 |
| ---- | ---- |
| 所在 | `crates/core/src/wgsl/const_eval.rs`。feature `wgsl` の裏で、crate の中だけにあり公開のパスは無い |
| 入力 | 構文木・ソース・名前解決の結果、`Checker`、関数の中の型の枠 |
| 返し | 式の値（スカラー・ベクトル・行列・配列・構造体）。定数式でない式は値なし |
| リテラル | 綴りから値を求め、型の範囲の外は拒否する。正確に表せない 16 進の浮動小数と `h` つきの 16 進は拒否する |
| 演算 | 抽象の整数の溢れ・0 で割る・0 の剰余・shift の溢れは拒否し、具体の整数の加減乗は折り返す。浮動小数は演算ごとにその型で丸め、有限でない結果は拒否する。f16 は f32 で計算して 1 回丸める |
| 変換 | 抽象の値は変換先の範囲を照らす。浮動小数から整数への変換は、0 の方向へ切り捨てた値が範囲の外なら、変換先の型と元の型の両方で正確に表せる最も近い値に寄せる。浮動小数から f16 への範囲の外は拒否する |
| 上限 | 1 つの値のスカラー 65,536・評価の手数 1,048,576・参照の連鎖 128。確保の前に照らす |
| 誤り | 固定の英語の句と位置。入力の綴りは載せない |
| 見ないもの | `override` 式の値・能力 |

試験の所在は `const_eval.rs` の `tests`。

## 定数式での組み込み関数の評価

| 項目 | 内容 |
| ---- | ---- |
| 所在 | `crates/core/src/wgsl/const_builtin.rs`。feature `wgsl` の裏で、crate の中だけにあり公開のパスは無い |
| 入力 | 語の綴りと定数の引数の値。`const_eval.rs` の呼び出しの評価から呼ばれる |
| 返し | 結果の値（`modf`・`frexp` の結果の構造体を含む）。定数式で値を求めない語は値なしで返し、定数式を要する文脈で拒否される。実行時の文脈では通る |
| 計算 | 引数を型づけで選んだ形へ変換してから求める。浮動小数は演算ごとにその型で丸め、有限でない結果は拒否する。f16 は f32 で計算して 1 回丸める |
| `quantizeToF16` | f16 の有限の値を超えると拒否する |
| `clamp` | 下限が上限より大きいと拒否する |
| 上限 | 評価を手数に数える |
| 誤り | 固定の英語の句と位置。入力の綴りは載せない |
| 見ないもの | `override` 式の値・`enable`・能力 |

試験の所在は `const_builtin.rs` の `tests`。

## `override` の宣言の検査と検査の入口

| 項目 | 内容 |
| ---- | ---- |
| 所在 | `crates/core/src/wgsl/check.rs`・`overrides.rs`。公開のパスは `fandhe_silicon_core::wgsl` で、feature `wgsl` の裏 |
| 公開の名前 | `check_source`・`check_unit`・`SemanticFailure`・`CheckedModule`・`OverrideInfo`・`OverrideIndex` |
| 入力 | WGSL のソース、または構文木とそのソース |
| 返し | 成功は `override` の一覧（宣言の順。番号・型・`@id`・既定値の有無）。失敗は位置つきの診断 1 件で、`ArtifactRejected { kind: "wgsl" }` に写せる |
| 照らす順 | 構文、属性の形、名前解決、型だけの検査、モジュールの `const`・`const_assert`、モジュールの `var`・`override` の初期値の定数の部分式、関数の本体の定数式、属性の引数の値、`override` の宣言。最初の誤り 1 件で止める |
| `override` の宣言 | 型は bool・i16・u16・i32・u32・f16・f32・f64。`@id` は 1 つで、引数は 0 から 65535 の定数の整数式。番号は重ならない |
| 誤り | 固定の英語の句と位置。入力の綴りは載せない |

試験の所在は `check.rs`・`overrides.rs` の `tests`。

## `override` の値の解決

| 項目 | 内容 |
| ---- | ---- |
| 所在 | `crates/core/src/wgsl/override_values.rs`。公開のパスは `fandhe_silicon_core::wgsl` で、feature `wgsl` の裏 |
| 公開の名前 | `resolve_overrides`・`OverrideValue` |
| 入力 | `CheckedModule`、値を求める `override` の集合（`OverrideIndex` の並び）、渡す定数の並び（鍵は `@id` の番号か名前） |
| 返し | 集合の `override` と、値を渡されていないものの初期値が参照する `override` の値。宣言の順で、集合の重複は 1 件。失敗は `InvalidArgument` か `ArtifactRejected { kind: "wgsl" }` |
| 照らす順 | 渡し方、鍵と型の照合、値の欠け、初期値の評価。最初の 1 件で止める。値を渡した `override` の初期値は評価しない |
| 誤り | 固定の英語の句と、渡した列の位置または宣言の位置。識別子と鍵の名前は載せない |

試験の所在は `override_values.rs` の `tests`。

## 属性の名前・場所・引数の形・組の検査

| 項目 | 内容 |
| ---- | ---- |
| 所在 | `crates/core/src/wgsl/attributes.rs`。crate の中だけで、公開の名前は増えない |
| 入力 | 構文木とそのソース |
| 返し | 成功は何も返さない。失敗は属性の位置つきの診断 1 件で、`check_source`・`check_unit` が `ArtifactRejected { kind: "wgsl" }` に写せる形で返す |
| 照らす順 | 構文の後、名前解決の前。宣言の順に、属性ごとに名前と場所、引数の形、繰り返し、続けて組、仮引数、戻り値の型、本体 |
| 誤り | 知らない名前、付けられない場所、引数の形、繰り返し、合わない組、文の属性。固定の英語の句で、入力の綴りは載せない |
| 見ないもの | 引数の値、`enable`、`override` の `@id` の数と繰り返し。`parse_source` の受理は変わらない |

試験の所在は `attributes.rs` と `check.rs` の `tests`。

## 属性の引数の値の検査

| 項目 | 内容 |
| ---- | ---- |
| 所在 | `crates/core/src/wgsl/attributes.rs`。整数の定数式の判定は `@id` と共有。公開の名前なし |
| 入力 | 構文木・ソース・型検査と評価の道具 |
| 返し | 成功は何も返さず、値は残さない。失敗は引数の式の位置つきの診断 1 件 |
| 照らす対象 | モジュールの `var` の `@group`・`@binding`、仮引数・戻り値の型・メンバーの `@location`・`@blend_src`、メンバーの `@size`・`@align`。使われない宣言も |
| 照らす順 | 本体の検査の後、`override` の宣言の検査の前。宣言の順で、1 つの宣言の中は名前の順（`var` は `@group`・`@binding`、メンバーは `@size`・`@align`・`@blend_src`・`@location`、仮引数と戻り値は `@blend_src`・`@location`） |
| 受ける値 | 抽象の整数・i16・u16・i32・u32の定数式で、0 以上 4294967295 以下。`@id` も同じ型を受ける |
| 誤り | 型の誤り、定数式の評価の誤り、整数の定数式でない、u32 に入らない。固定の英語の句 |
| 見ないもの | `@workgroup_size` の値、`@size`・`@align` の値の規則、`var<private>` の `@id`、`override` と `fn` の属性 |

試験の所在は `attributes.rs`・`overrides.rs`・`check.rs` の `tests`。

## 名前の誤りの試験

`crates/core/tests/wgsl_semantics.rs` は、公開の入口 `check_source`・`check_unit` を外の crate から確かめる統合テストで、`crates/core/Cargo.toml` の `[[test]]`（`required-features = ["wgsl"]`）で宣言する。

| 試験 | 入力と返し |
| ---- | ---------- |
| `undefined_names_are_rejected` | 宣言の無い識別子・型名・関数は位置つきの失敗。列はバイトで数える |
| `references_before_a_local_declaration_are_rejected` | 関数の中の宣言の前と、スコープの外からの参照は失敗。モジュールの宣言は順に依らず通る |
| `declaration_cycles_are_rejected` | モジュールの宣言の循環は失敗 |
| `function_recursion_is_rejected` | 関数の再帰は失敗 |
| `duplicate_and_misused_names_are_rejected` | 同じスコープの重複、型でない名前、呼べない名前は失敗 |
| `reference_chains_are_limited_to_128_links` | 参照の連鎖は 128 段が通り、129 段は失敗。宣言の並びに依らない |

## 型の誤りとポインタの試験

所在は `crates/core/tests/wgsl_semantics.rs`。誤りの試験は `reason` の全文と位置をリテラルで照らす。

| 試験 | 入力と返し |
| ---- | ---------- |
| `operand_and_initializer_types_are_checked` | 演算の型の組と、初期値と宣言の型の違いは位置つきの失敗 |
| `assignment_targets_are_checked` | 参照でない左辺、書き込めない左辺、値の型の違いは失敗 |
| `return_types_are_checked` | 戻り型との違いと、値の有無の違いは失敗 |
| `call_arguments_are_checked` | 関数・組み込み関数・型の構築子の引数の数と型の違いは失敗 |
| `conditions_must_be_bool` | 条件が bool のスカラーでなければ失敗 |
| `const_asserts_are_checked` | 偽、bool でない式、定数式でない式は失敗 |
| `pointer_members_and_elements_have_the_pointee_types` | ポインタへの `.`・`[]` は `(*p)` と同じ型で、`requires` の有無に依らない |
| `pointer_access_rules_do_not_depend_on_the_directive` | ポインタ越しの書き込みと誤りも `requires` の有無に依らない |
| `check_failures_never_echo_identifiers`・`override_failures_never_echo_names` | 失敗の表示に識別子と鍵の名前の綴りが出ず、文言は 128 バイト以下 |

## 定数式の評価の試験

所在は `crates/core/tests/wgsl_semantics.rs`。値は `const_assert` の比較か、`override` の初期値に渡して読んだビット列をリテラルと照らす。

| 試験 | 入力と返し |
| ---- | ---------- |
| `abstract_constants_concretize_to_the_context_type` | 抽象の値は使う所の型になり、入らない値は失敗 |
| `integer_and_logical_constants_have_exact_values`・`float_constants_are_rounded_at_every_operation` | 整数・論理・ベクトル・行列の値と、演算ごとに丸めた f32・f16 のビット列 |
| `integer_overflow_and_division_by_zero_are_rejected`・`non_finite_results_are_rejected`・`conversions_out_of_range_are_rejected` | 位置つきの失敗 |
| `float_to_integer_conversions_clamp_to_the_bounds` | 浮動小数から整数への定数の変換は、範囲の外なら境界の値になる |
| `eleven_functions_are_evaluated_in_constant_expressions`・`inexact_functions_are_accepted_with_their_types` | 前者は値、後者は受理と型 |
| `eighteen_functions_are_rejected_where_a_constant_is_required` | `const`・`const_assert`・配列の個数・`@binding` の引数では失敗し、`let` の初期値では通る |
| `constant_values_are_limited_to_65536_elements`・`constant_reference_chains_are_evaluated_up_to_128_links` | 上限ちょうどは通り、1 つ超えると失敗 |
| `long_constant_evaluations_are_rejected_without_a_panic` | 手数の上限を大きく超える入力は失敗 |

## `override` と属性の試験

所在は `crates/core/tests/wgsl_semantics.rs`。公開の入口だけを使い、`reason` の全文・位置・返る値をリテラルで照らす。

| 試験 | 入力と返し |
| ---- | ---------- |
| `override_declarations_are_checked` | `@id` の範囲・重複、型、初期値の違いは位置つきの失敗。受理は番号・型・既定値の有無まで確かめる |
| `override_arguments_are_checked_first`・`override_keys_and_types_must_match` | 集合の範囲外・鍵の重複・有限でない値は引数の失敗、鍵と型の不一致は位置なしの失敗で、前者が先 |
| `missing_override_values_are_limited_to_what_is_needed`・`override_initializers_are_evaluated_last` | 値の欠けは閉包の中だけで失敗し、初期値の評価は最後 |
| `override_defaults_are_returned_for_every_type` | 8 型の既定値が型どおりに返る |
| `attribute_shapes_are_checked`・`statement_attributes_are_rejected` | 属性の名前・場所・組合せ・繰り返し・引数の数は位置つきの失敗。正しい形は通る |
| `attribute_values_are_checked` | 属性の引数の負・小数・`true`・`override` の参照は失敗、`const` の参照は通る |

## 契約の crate の feature 越しの試験

所在は `crates/contract/tests/wgsl_semantics_front.rs`（`crates/contract/Cargo.toml` の `[[test]]` で feature `wgsl` を要求する）。公開の入口だけを使い、判定に背後実装の feature の分岐を使わない。device・背後実装・`create_pipeline` には触れず、背後実装の feature の組を変えても同じリテラルで通る。

| 試験 | 入力と返し |
| ---- | ---------- |
| `type_error_table_is_identical_across_feature_sets` | 型の誤り 11 行の文言・位置・`reason` の全文と記録の SHA-256 がリテラルと一致 |
| `pipeline_input_source_matches_direct_call` | `PipelineInput::Wgsl` の `source` を通した結果が直接渡した結果と同じ |
| `accepts_well_typed_modules` | 型の合う入力は通り、`override` の番号と既定値の有無が返る |
| `messages_never_echo_input` | 失敗の表示に入力の綴りが出ず、文言は 128 バイト以下 |

## 完了の条件の確かめ

下の値は、`ed5c14ed3252eb4970ea91caf9b9d83f96dc9aee`（`origin/main`）で取った出力。private spec 側の記録に従う（ポインタのみ）。

### 所在

2/18 から 17/18 までの 18 件の squash（12/18 の追加の 2 件を含む）のうち、公開の名前を足したのは 3 件。次の一覧は `git grep -noE '^ *pub (fn|struct|enum|const) <名前>\b' <base> -- <ファイル>` の出力を、ファイルごとに 1 行へ並べ直した整形済みの要約で、出力そのままではない（`fn` だけの行は `impl` の中の method）。`I32(`・`F32(` は enum のバリアントの行で、上の式には一致しないため `git grep -nE '^ *(I32|F32)\(' <base> -- crates/core/src/execution.rs` で別に引いた。

```text
execution.rs:99   I32(          execution.rs:101  F32(
execution.rs:118  pub enum PipelineConstantKey
execution.rs:140  pub struct PipelineConstant
wgsl/check.rs:30  pub struct SemanticFailure
wgsl/check.rs:59  fn diagnostics     :64 fn into_diagnostics   :69 fn to_contract_error
wgsl/check.rs:84  pub struct OverrideIndex     :92 fn get
wgsl/check.rs:107 pub struct OverrideInfo
wgsl/check.rs:130 fn index   :135 fn scalar   :140 fn id   :145 fn has_default
wgsl/check.rs:158 pub struct CheckedModule     :181 fn overrides
wgsl/check.rs:203 pub fn check_source          :224 pub fn check_unit
wgsl/override_values.rs:28  pub enum OverrideValue
wgsl/override_values.rs:123 pub fn resolve_overrides
```

### 件数

公開でない名前と試験の関数は名前を並べず、`git grep -c` の出力だけを載せる。

| 数えたもの | コマンドの形 | ファイルごとの件数 |
| ---------- | ------------ | ------------------ |
| `pub(crate)`・`pub(super)` | `-cE '^ *pub\((crate\|super)\) '` | attributes 2・builtin_types 9・builtin_types_resource 9・check 3・const_builtin 1・const_eval 53・override_values 0・overrides 2・resolve 19・typecheck 30・typecheck_stmt 4・types 21 |
| module の中の `#[test]` | `-c '#\[test\]'` | execution 4・attributes 18・builtin_types 9・builtin_types_resource 13・check 9・const_builtin 14・const_eval 24・override_values 9・overrides 5・resolve 15・typecheck 15・typecheck_stmt 17・types 12・tests/execution_type_coverage 3 |
| 試験の `fn` | `-cE '^ *fn [a-z0-9_]+\(\)'` | tests/wgsl_semantics 37・contract の tests/wgsl_semantics_front 5 |

### 試験

| コマンド | passed | failed | ignored |
| -------- | ------ | ------ | ------- |
| `cargo test -p fandhe-silicon-core --features wgsl --test wgsl_semantics` | 37 | 0 | 0 |
| `cargo test -p fandhe-silicon-contract --features wgsl --test wgsl_semantics_front` | 4 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --features wgsl --lib wgsl::` | 359 | 0 | 0 |

`--lib wgsl::` は名前の部分一致で絞るので、ほかの wgsl の module の試験も含む。`wgsl_semantics_front` の `fn` 5 件のうち 1 件は試験でない補助。

### `#[ignore]`

`git show <base>:<f> | grep -cE '^[[:space:]]*#\[ignore'` は、`tests/wgsl_semantics.rs`・contract の `tests/wgsl_semantics_front.rs`・`tests/execution_type_coverage.rs`・`execution.rs` のどれも 0。

### 依存と unsafe

各 squash の `git show --format= -U0 <sha> -- crates` で、変更行（`---`・`+++` を除く）のうち `unsafe` を含む行は 18 件とも 0。`Cargo.lock`・`deps-approved.toml`・`Cargo.toml` の `[dependencies]` の行の増減も 18 件とも 0。`[[test]]` の追加は 13/18（`crates/core/Cargo.toml`）と 17/18（`crates/contract/Cargo.toml`）の各 1 項目。`#[ignore` の行の増減は 18 件とも 0。

### CI の run

`cace1c12`（17/18）を祖先に持つ main の push の CI で success の run は 50614068424（head `5857f2320d56c746f0eee07a533f5981c9a35bdf`）。`cace1c12` 自身の run 50612933070 は cancelled。この run の head は上の base と異なり、base を確かめた run ではない。
