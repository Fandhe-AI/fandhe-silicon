# WGSL の compute の入口点から CUDA C への変換（TASK-1629）

private spec 側の記録に従う（ポインタのみ）。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| ファイル | `crates/core/src/wgsl/` の `program.rs`（検証から変換へ渡す材料）・`cuda_c.rs`（型の宣言・関数・入口・モジュールの `var`・名前・文・上限）・`cuda_c_expr.rs`（値と場所・演算・定数・呼び出し・代入・バッファ・組み込み値）。試験は `cuda_c_tests.rs` |
| 公開 | 無い。crate の中だけで、feature `wgsl` の裏 |
| 呼び出し元 | 試験だけ |
| 入力と出力 | `ValidatedCompute` を受け、CUDA C のソースと、ソースに書いた入口の名前を返す。失敗は固定の英語の句で、入力の綴りと位置を持たない |

## 入口の宣言

- 出力は、型の宣言、利用者の関数（呼ばれる側が先）、入口の順に並ぶ
- 入口は `extern "C" __global__ void` の関数 1 つ。仮引数は、入口点から届く storage のバッファの分で、番号の昇順の `unsigned char* b<番号>`、続いて番号の昇順の `unsigned long long n<番号>`（`n<番号>` は本体で使わなくても全部出る）
- 利用者の関数は `static __device__ <返り値の型> f<宣言の添字>(...)`。仮引数は、その関数と呼ぶ先が使うバッファのポインタ、長さ、`var<private>` の参照（`T& p<宣言の添字>`）、値の引数（`const T v<番号>`）の順
- 入口の名前は、`[A-Za-z][A-Za-z0-9_]*` の形で、`__` を含まず、`T` か `f` の後が数字だけの綴りではなく、予約の一覧に無ければそのまま。ほかは `wgsl_entry`
- 入力の綴りのうち出力に入るのは、この入口の名前だけ。型は `T<番号>`、ベクトルの成分・行列の列・構造体のメンバーは `m<位置>`、配列は `e`、局所の値は `v<番号>`、一時の変数は `t<番号>`

## 受けるもの

ここに無いものは断る。

| 種類 | 内容 |
| ---- | ---- |
| 型 | `f32`・`i32`・`u32`・`bool` のスカラーとベクトル、`f32` の行列、固定長の配列、メンバーが全部この表の型の構造体 |
| `var`（モジュール） | `@group(0)` の `var<storage>`（`bool` を含まない型。実行時の長さの配列と、末尾にそれを持つ構造体を含む）と `var<private>` |
| 関数 | 入口点と、そこから届く利用者の関数 |
| 仮引数 | 入口は `@builtin` が `workgroup_id`・`local_invocation_id`・`num_workgroups`・`global_invocation_id`・`local_invocation_index`。利用者の関数は「型」の値 |
| 文 | `let`・`var`・`const`・`const_assert`・`=`・`+=`・`-=`・`*=`・`/=`・`%=`・`<<=`・`>>=`・`&=`・`\|=`・`^=`・`++`・`--`・`_ =`・利用者の関数の呼び出し・`return`・`if`（`else if`・`else`）・`switch`・`loop`（`continuing`・`break if`）・`for`・`while`・`break`・`continue` |
| 式 | 定数式と `override` の式、名前、括弧、利用者の関数の呼び出し、単項の `-`・`!`・`~`、二項の `+`・`-`・`*`・`/`・`%`（整数）・`<<`・`>>`・`&`・`\|`・`^`・`&&`・`\|\|` と比較、成分・メンバー・入れ替え、添字、実行時の `f32` のスカラー 1 つから `i32`・`u32` への変換 |

`f32` の `%`、ほかの型の変換、`bitcast`、組み込みの関数は断る。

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
| まとまりの読み出し | `T2 t0;`・`t0.m0 = *(const float*)(b0 + 0ull);`・… |
| まとまりの定数 | `const T0 t0 = {…};`（配列は `{{…}}`） |
| ベクトルの `a + b` | `const T0 t2 = {t0.m0 + t1.m0, t0.m1 + t1.m1};` |
| 行列 × ベクトルの 1 成分 | `m.m0.m0 * v.m0 + m.m1.m0 * v.m1` |

- `var`・`var<private>`・バッファの読み出しは一時の変数に置く。複合の代入では、左辺の読み出しの行が右辺の行より前に出る
- メンバーの位置・配列の間隔・行列の列の間隔は `HostLayout` の計算で決まる。まとまりの値はスカラー 1 つずつ読み書きし、詰め物のバイトには書かない
- 行列は列のベクトルを持ち、積は列優先の並びで成分の積和になる
- `var<private>` は入口の先頭で宣言の順に初期値（無ければ 0）を入れる
- 呼び出しの引数は左から順に一時の変数に置いてから呼ぶ。返り値も一時の変数に置く
- ベクトルの組み込み値は、丸ごと・入れ替え・添字も受ける。`global_invocation_id` は `blockIdx * blockDim + threadIdx`
- 変換の手数は 1,048,576、出力は 1,048,576 バイトが上限。超えると固定の句で断る
- 関数の中の行の順は WGSL の文の順。`for` の更新は本体の後に出し、`continuing` がある `loop` は本体の直下の `let`・`var` の宣言を本体の前に出す。同じ `ValidatedCompute` を何度変換しても同じ文字列になる

## 条件と繰り返し

| WGSL | 出力の形 |
| ---- | -------- |
| `if`・`else` | `if (c) {`・…・`} else {`・…・`}` |
| `else if` がある `if` | `bool p = !c0;`・`if (c0) {…}`・節ごとに `if (p) {`・`<条件の行>`・`p = !c1;`・`if (c1) {…}`・`}`・最後の `else` は `if (p) {…}`。節は入れ子にならない |
| `switch` | 選択子は 1 回だけ評価する。`switch (t) {` の中に、`case <値>:`・`default:` を WGSL の順に並べ、節ごとに `{`・本体・`break;`・`}` |
| `loop`・`for`・`while` | 下の枠 |
| 繰り返しの直下の `break` | `m = 1u;`・`break;` |
| 繰り返しの直下の `continue` | `break;` |
| `switch` の中の `break` | `break;` |
| `switch` の中の `continue` | `m = 2u;`・`break;`。`switch` の直後に `if (m == 2u) {`・`break;`・`}`（入れ子の `switch` は、それぞれの直後） |
| `return;`・`return 式;` | `return;`・`return <値>;` |

- 繰り返しの枠は、次の順の行。`for` の初期化は枠の前に 1 回出る
    1. `unsigned long long r = 18446744073709551615ull;`・`while (true) {`
    2. `if (r == 0ull) {`・`break;`・`}`・`r = r - 1ull;`
    3. `for`・`while` の条件の行と `if (!c) {`・`break;`・`}`
    4. `unsigned int m = 0u;`・`do {`・本体・`} while (false);`
    5. `if (m == 1u) {`・`break;`・`}`
    6. `continuing` の本体か `for` の更新
    7. `break if` の条件の行と `if (c) {`・`break;`・`}`
    8. `}`
- どの繰り返しも、`bounds_checks` によらず、残りの回数が 0 になると抜ける。条件の行は繰り返しの中にあり、毎回評価する
- `switch` の選択子と `case` の型は、共通の型にそろえる（抽象なら具体化した型）
- `continuing` がある `loop` は、本体の直下の `let`・`var` を `do {` の前に 0 で宣言し、元の位置には代入を出す（`continue` が宣言を飛び越えた回は 0 を読む）
- 値を返す関数の本体の最後の文が `return` でないときは、末尾に `return <0>;`（まとまりは `return {};`）を出す
- 裸の複文 `{ }` は断る

## 添字の照らし

実行時に決まる添字と、実行時の長さの配列の添字（定数を含む）は、出力の中で個数に照らす。実行時の長さの配列を通らず、添字が全部定数の読み書きには照らしの行が無い。

- 添字は 1 回だけ評価して `unsigned long long` の一時の変数に受ける。`i32` は `(unsigned long long)(long long)` で符号を保って広げるので、負の値は 2^63 以上になり、範囲の外になる
- 実行時の長さの配列の個数は `n<番号> < <始まり>ull ? 0ull : (n<番号> - <始まり>ull) / <間隔>ull`
- 変換の引数 `bounds_checks` が真なら、比較を `if` の条件に出す。読み出し先の変数は 0 で始め、書き込みは `if` の中だけに出す。添字が続くときは全部の条件を `&&` でつないだ 1 つの `if` にする
- 偽なら添字を最後の要素へ寄せる。個数が 0 のときは触らない
- 右の辺は条件の外で評価する。`a[f()] += g()` と `a[f()]++` の出力では、`f` の呼び出しの行は最初の `if (` より前に 1 度だけ現れる

| 対象 | 出力の形 |
| ---- | -------- |
| バッファの読み出し（`bounds_checks` が真） | `unsigned int t2 = 0u;`・`if (t1 < 4ull) {`・`t2 = *(const unsigned int*)(b0 + 0ull + t1 * 4ull);`・`}` |
| 同じ読み出し（偽） | `const unsigned long long t2 = t1 < 4ull ? t1 : 3ull;`・`… (b0 + 0ull + t2 * 4ull);` |
| 局所・`var<private>` の配列 | `v1.e[t1]` |
| ベクトルの成分・行列の列 | `(t1 == 0ull ? v2.m0 : t1 == 1ull ? v2.m1 : v2.m2)` |

## 整数の演算と変換

| WGSL | 出力の形 |
| ---- | -------- |
| `u32` の `a / b`・`a % b` | `b == 0u ? a : a / b`・`b == 0u ? 0u : a % b` |
| `i32` の `a / b` | `b == (int)0u \|\| (a == (int)2147483648u && b == (int)4294967295u) ? a : a / b`（`%` は同じ条件で `(int)0u`） |
| `a << b`・`a >> b` | `a << (b & 31u)`・`a >> (b & 31u)`（`i32` の `<<` は `unsigned int` を通す） |
| `i32(x)`・`u32(x)`（`x` は `f32`） | 定数と比べる 3 項の式。結果は `i32` が -2147483648 から 2147483520、`u32` が 0 から 4294967040 で、NaN は 0 |

## 試験

試験は `crates/core/src/wgsl/cuda_c_tests.rs`。`cargo test -p fandhe-silicon-core --features wgsl --lib wgsl::cuda_c` で流す。
