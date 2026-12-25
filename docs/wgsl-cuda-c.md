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

- `extern "C" __global__ void` の関数 1 つ。仮引数は、入口点から届く storage のバッファの分で、番号の昇順の `unsigned char* b<番号>`、続いて番号の昇順の `unsigned long long n<番号>`（`n<番号>` は本体で使わなくても全部出る）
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

試験は `crates/core/src/wgsl/cuda_c_tests.rs`。`cargo test -p fandhe-silicon-core --features wgsl --lib wgsl::cuda_c` で流す。
