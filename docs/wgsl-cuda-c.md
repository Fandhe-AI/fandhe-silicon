# WGSL の compute の入口点から CUDA C への変換（TASK-1629）

private spec 側の記録に従う（ポインタのみ）。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| ファイル | `crates/core/src/wgsl/` の `program.rs`（検証から変換へ渡す材料）・`cuda_c.rs`（入口の宣言・名前・文・上限）・`cuda_c_expr.rs`（式・定数・代入・バッファ・組み込み値）。試験は `cuda_c_tests.rs` |
| 公開 | 無い。crate の中だけで、feature `wgsl` の裏 |
| 呼び出し元 | 試験だけ |
| 入力と出力 | `ValidatedCompute` を受け、CUDA C のソースと、ソースに書いた入口の名前を返す。失敗は固定の英語の句で、入力の綴りと位置を持たない |

## 入口の宣言

- `extern "C" __global__ void` の関数 1 つ。仮引数は、バッファの番号の昇順の `unsigned char* b<番号>` 、続いて `unsigned long long n<番号>`（番号の昇順。使わないバッファの分もある）
- 入口の名前は、`[A-Za-z][A-Za-z0-9_]*` の形で、`__` を含まず、予約の一覧に無ければそのまま。ほかは `wgsl_entry`
- 入力の綴りのうち出力に入るのは、この入口の名前だけ。局所の値は `v<番号>`、一時の変数は `t<番号>`

## 受けるもの

ここに無いものは断る。

| 種類 | 内容 |
| ---- | ---- |
| 型 | `f32`・`i32`・`u32`・`bool` のスカラー |
| `var`（モジュール） | `@group(0)` の `var<storage>` で、中身が `f32`・`i32`・`u32` |
| 関数 | 入口点だけ |
| 仮引数 | `@builtin` が `workgroup_id`・`local_invocation_id`・`num_workgroups`・`global_invocation_id`・`local_invocation_index` |
| 文 | `let`・`var`・`const`・`const_assert`・`=`・`+=`・`-=`・`*=`・`&=`・`\|=`・`^=`・`_ =` |
| 式 | 定数式と `override` の式、名前、括弧、単項の `-`・`!`・`~`、二項の `+`・`-`・`*`・`&`・`\|`・`^`・`&&`・`\|\|` と比較、ベクトルの組み込み値の 1 成分 |

## 動き

- 定数式と `override` の式は、行き先の型で評価した値のリテラルになる。二項の鎖の頭から続く実行時でない項は、まとめて 1 つの値になる

| WGSL | 出力の形 |
| ---- | -------- |
| `f32` の 1.0 | `__uint_as_float(0x3f800000u)` |
| `i32` の -1 | `(int)4294967295u` |
| 初期値の無い `var x: u32;` | `unsigned int v0 = 0u;` |
| `i32` の `a + b` | `const int t2 = (int)((unsigned int)t0 + (unsigned int)t1);` |
| `i32` の `-a` | `const int t1 = (int)(0u - (unsigned int)t0);` |
| `x && y` | `bool t0 = <x>;`・`if (t0) {`・`<y の行>`・`t0 = <y>;`・`}` |
| `x \|\| y` | `bool t0 = <x>;`・`if (!t0) {`・`<y の行>`・`t0 = <y>;`・`}` |
| バッファの読み出し | `const unsigned int t0 = *(const unsigned int*)(b2 + 0ull);` |
| バッファへの書き込み | `*(unsigned int*)(b2 + 0ull) = t1;` |

- `var` とバッファの読み出しは一時の変数に置く。複合の代入では、左辺の読み出しの行が右辺の行より前に出る
- ベクトルの組み込み値は、仮引数を直接書いた 1 成分だけを受ける。`global_invocation_id` は `blockIdx * blockDim + threadIdx`
- 文と式の手数は 1,048,576、出力は 1,048,576 バイトが上限。超えると固定の句で断る
- 出力の行の順は WGSL の文の順。同じ `ValidatedCompute` を何度変換しても同じ文字列になる

## 試験

`cargo test -p fandhe-silicon-core --features wgsl --lib wgsl::cuda_c` で流す。device は使わず、出力の字句と断りの句を照らす。出力をコンパイルする試験は無い。

| 照らすこと | 試験 |
| ---------- | ---- |
| 仮引数の並びと型、入口の名前 | `parameters_follow_binding_numbers`・`entry_names_are_kept_or_replaced` |
| 式と文の出力 | `declarations_and_default_values`・`constants_take_the_destination_type`・`module_constants_and_overrides_are_evaluated`・`operators_per_type`・`compound_assignment_reads_the_target_first`・`builtin_components` |
| あふれの守り | `integer_arithmetic_of_i32_goes_through_unsigned` |
| 評価の順 | `a_read_keeps_its_value_across_a_later_write`・`short_circuit_reads_the_right_side_inside_the_branch` |
| 断り | `unsupported_inputs_are_rejected`・`unsupported_module_variables_are_rejected`・`unsupported_statements_are_rejected`・`unsupported_expressions_and_types_are_rejected`・`unsupported_targets_are_rejected`・`user_functions_are_rejected` |
| 上限と深さ | `limits_stop_the_translation`・`deep_expressions_do_not_overflow` |
| 同じ出力と `Debug` | `the_same_input_gives_the_same_bytes`・`debug_output_has_no_source_or_name` |
