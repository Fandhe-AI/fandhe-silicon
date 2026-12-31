# WGSL の compute の入口点から CUDA C への変換（TASK-1629）

private spec 側の記録に従う（ポインタのみ）。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| ファイル | `crates/core/src/wgsl/` の `program.rs`（検証から変換へ渡す材料）・`cuda_c.rs`（型の宣言・関数・入口・モジュールの `var`・名前・文・上限）・`cuda_c_expr.rs`（値と場所・演算・定数・呼び出し・組み込み関数・型の構築と変換・代入・バッファ・組み込み値）・`dialect.rs`（組み立てから分けた字句。添字と長さの整数の型と繰り返しの回数・小数と `i32` のリテラル・型の変換・まとまりの初期化・数学の関数・バッファの読み書き・実行時の添字で選ぶ左辺・ポインタと参照の型・関数の宣言の頭・組み込み値の綴り）。試験は `cuda_c_tests.rs` |
| 共用 | 文と式の組み立ては [MSL への変換](./wgsl-msl.md)・[GLSL への変換](./wgsl-glsl.md) と同じ |
| 公開 | 背後実装だけが使う `__backend_translate_cuda_c_with_thread_bounds`（`#[doc(hidden)]`）。feature `wgsl` の裏 |
| 呼び出し元 | CUDA の背後実装の `translate_to_cuda_c` と試験 |
| 入力と出力 | `ValidatedCompute` を受け、CUDA C のソースと、ソースに書いた入口の名前を返す。失敗は固定の英語の句で、入力の綴りと位置を持たない |

## 入口の宣言

- 出力は、型の宣言、利用者の関数（呼ばれる側が先）、入口の順に並ぶ
- 入口は `extern "C" __global__ void` の関数 1 つ。仮引数は、入口点から届く storage のバッファの分で、番号の昇順の `unsigned char* b<番号>`、続いて番号の昇順の `unsigned long long n<番号>`（`n<番号>` は本体で使わなくても全部出る）、最後に下の「総数の外のスレッドが戻る形」の `g0`・`g1`・`g2`
- 利用者の関数は `static __device__ <返り値の型> f<宣言の添字>(...)`。仮引数は、その関数と呼ぶ先が使うバッファのポインタ、長さ、`var<private>` の参照（`T& p<宣言の添字>`）、値の引数（`const T v<番号>`）の順
- 入口の名前は、`[A-Za-z][A-Za-z0-9_]*` の形で、`__` を含まず、`T` か `f` の後が数字だけの綴りではなく、予約の一覧に無ければそのまま。ほかは `wgsl_entry`
- 入力の綴りのうち出力に入るのは、この入口の名前だけ。型は `T<番号>`、ベクトルの成分・行列の列・構造体のメンバーは `m<位置>`、配列は `e`、局所の値は `v<番号>`、一時の変数は `t<番号>`

## 総数の外のスレッドが戻る形（TASK-2070）

入口は、走らせるスレッドの総数を `g0`（x）・`g1`（y）・`g2`（z）で受け、番号が総数の外のスレッドは最初の文で戻る。バッファの無い空の `add_one` は次になる。

```text
extern "C" __global__ void add_one(unsigned long long g0, unsigned long long g1, unsigned long long g2) {
  if ((unsigned long long)blockIdx.x * blockDim.x + threadIdx.x >= g0 || (unsigned long long)blockIdx.y * blockDim.y + threadIdx.y >= g1 || (unsigned long long)blockIdx.z * blockDim.z + threadIdx.z >= g2) return;
}
```

| 試験（`cuda_c_tests.rs`） | 照らすこと |
| ---- | ---------- |
| `threads_outside_the_totals_return_first` | 上の全文と、バッファ 2 つと `var<private>` のある入口の全文 |
| `only_the_totals_and_the_return_are_added` | `g0`〜`g2` と `if` の行を消すと、どちらも足さない組み立ての出力になる |
| `kernels_that_depend_on_other_threads_are_not_marked` | 「受けるもの」に無い語を、`g0`〜`g2` を足さない組み立てと同じ句で断る |

返り値の `__BackendThreadBoundedCudaC` は、ソース・入口の名前と、`if` の行を書いたかの `skips_threads_outside` を持つ。ほかの試験は、`g0`〜`g2` と `if` の行が 1 回ずつあることを確かめて除いた後の字句と照らす。
CUDA の背後実装が渡す値は [起動の属性](./launch-attributes.md) の「CUDA の WGSL のカーネルに渡す総数」。`skips_threads_outside` は、倍数でない総数を受けるかの照らしに使う（[照らす順](./launch-check-dry-run.md)）。

## CUDA の背後実装とのつなぎ

`crates/contract/src/backend_cuda.rs` の `translate_to_cuda_c` が、受けた `bounds_checks` をそのまま渡して呼ぶ。単体試験のほかのビルドの変換の口（`wgsl_translator_of`）は、`Wgsl` だけにこの関数を返す。
`bounds_checks` は、`WgslWithOptions` では [選択](./shader-runtime-checks.md) の範囲の検査の有無、`Wgsl` では `true`。単体試験のほかのビルドの作る操作は、`Wgsl` を受け、`WgslWithOptions` を選択によらず `Unsupported` で断る。作ったパイプラインの投入は、ほかの入力から作ったものと同じく `Unsupported { op: "submit" }`。
作る操作の順と失敗の値は [CUDA の WGSL の入力](./cuda-wgsl-input.md) と同じ。

| 名前 | 使う所 |
| ---- | ------ |
| CUDA C のソースに書いた入口の名前（`TranslatedWgsl` の `function`） | 入口名の判定と、モジュールからの関数の取り出し |
| 利用者が渡した WGSL の入口の名前（`TranslatedWgsl` の `entry_point`） | `pipeline_compile_info` が返す名前 |

| 試験 | device | 照らすこと |
| ---- | ------ | ---------- |
| `the_translated_kernel_takes_the_pointers_and_then_the_lengths` | 触らない | 仮引数が番号の昇順のポインタ、同じ順の長さ、総数 3 つだけで、`main` は `wgsl_entry` に置き換わり、WGSL の名前は別に残る |
| `a_construct_the_translation_does_not_take_is_rejected` | 触らない | 受けない語は `ArtifactRejected { kind: "wgsl-translate" }` で、理由に入力の綴りが無い |
| `outside_unit_tests_only_the_plain_wgsl_input_is_translated` | 触らない | `wgsl_translator_of` は `Wgsl` を core の変換に通し、`WgslWithOptions` は選択の 4 組とも `Unsupported`。口を持つ種類は受け付けの表と同じ |
| `a_wgsl_source_makes_a_pipeline_that_is_not_launched`（`crates/contract/tests/backend_cuda_reach.rs`） | 要る | `Wgsl` の作成が通り、投入は `Unsupported`。`WgslWithOptions` の作成は `Unsupported` |
| `backend_cuda_wgsl_translator_takes_only_the_plain_wgsl_input_outside_unit_tests` | 触らない | 単体試験のほかのビルドの口は `wgsl_translator_of` で、`Wgsl` だけに `translate_to_cuda_c` を返す。core の変換の呼び出しはその関数の 1 つだけ。選択から変換の口までの受け渡しと、検査なしの device の試験が選択つきの入力で作ることの字句も照らす |
| `the_translation_receives_the_selected_bounds_checks`・`only_the_selection_without_bounds_checks_changes_the_cuda_c` | 触らない | 変換の口が受ける `bounds_checks` が選択の値（`Wgsl` は `true`）で、検査なしの選択だけが違う CUDA C になる |
| `a_selection_without_loop_bounding_is_refused_before_the_source_is_read` | 触らない | ループの打ち切りなしは、`slots` の重複・能力の不足・読めないソースより先に `InvalidCombination` で、変換を呼ばない |
| `without_a_translator_every_selection_is_unsupported` | 触らない | 変換の口が無ければ、選択の 4 組のどれも `Unsupported` |
| `the_compile_info_names_the_wgsl_entry_point` | 要る | 入口が `main` のパイプラインの `pipeline_compile_info` が `main` を返す |
| `the_sources_for_the_device_are_translated` | 触らない | 下の 5 つのソースが変換を通り、番号の昇順のバッファを持つ |
| `entry_points_that_do_not_fit_are_rejected_before_the_translation` | 触らない | 無い入口点は `ArtifactRejected { kind: "wgsl" }`、`@vertex`・`@fragment` の入口点は `Unsupported` で、変換を呼ばない。同じソースの compute の入口点は通る |
| `a_refused_render_entry_point_is_explained_by_the_capability_query` | 触らない | `@vertex`・`@fragment` の入口点を `Unsupported` で断った後、描画先の鍵 `TEXTURE_RENDER_ATTACHMENT` の問合せの理由が `ProvidedBySameGpu { backend: Vulkan }` |

計算の WGSL・入力・CPU の参照との照らしは `crates/contract/src/wgsl_compute_cases.rs` にあり、Metal の試験（[wgsl-msl](./wgsl-msl.md)）と同じ物を使う。
ポインタで読み書きする `THROUGH_POINTERS` は変換だけを照らし、CUDA の device の試験では投入しない。
device の要る試験は `crates/contract/src/backend_cuda.rs` の `wgsl_compute_device_tests` の 9 本（全部 `ignore`。feature `native-blocking-wait` と `test-support`）。下の表の最後の 2 本のほかは、どの WGSL も、添字が束縛した範囲の中。

| 試験 | 照らすこと |
| ---- | ---------- |
| `every_source_compiles_and_keeps_its_wgsl_name` | 5 つのソースが 4 つの作る操作を通り、`pipeline_compile_info` が WGSL の入口点の名前を返す（`SPELLINGS` は投入しない） |
| `the_outputs_match_the_cpu_reference` | 行列積・要素ごと・上位 k 個の出力が CPU の参照と合い、入力は変わらない |
| `a_nonzero_offset_leaves_the_surrounding_words` | 0 でない `offset` から束縛しても出力が合い、束縛の前と使う範囲の後ろは変わらない |
| `each_dispatch_uses_the_lengths_of_its_own_buffers` | 1 つの記録先に長さの違うバッファで 2 回記録し、どちらの出力も合う |
| `the_builtin_values_describe_the_dispatch` | 組み込み値の 5 つが投入の形と合う |
| `entry_points_that_do_not_fit_change_nothing` | 無い入口点と頂点・フラグメントの入口点を断り、NVRTC と driver の呼び出しの回数と表が変わらない |
| `a_refused_render_entry_point_is_explained_on_a_device` | 頂点・フラグメントの入口点を断った後、同じ device の `TEXTURE_RENDER_ATTACHMENT` の問合せの理由が `ProvidedBySameGpu { backend: Vulkan }` |
| `accesses_outside_the_bound_ranges_read_zero_and_write_nothing` | 束縛した範囲の外の添字のソース（[wgsl-msl](./wgsl-msl.md) の「束縛した範囲の外の添字」）で、読みが 0、書きが捨てられ、束縛の前と、束縛しないバッファが変わらない |
| `accesses_without_checks_stay_inside_the_bound_ranges` | 同じソースを、範囲の検査なしの選択の `WgslWithOptions` で渡し、束縛の前と、束縛しないバッファが変わらず、読めた値に印が無い。範囲の中の値は照らさない。寄せた添字の書きが重ならないように、1 回の投入は 1 スレッド |

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib backend_cuda::wgsl_ -- --ignored --test-threads=1
```

## 受けるもの

ここに無いものは断る。

| 種類 | 内容 |
| ---- | ---- |
| 型 | `f32`・`i32`・`u32`・`bool` のスカラーとベクトル、`f32` の行列、固定長の配列、メンバーが全部この表の型の構造体 |
| `var`（モジュール） | `@group(0)` の `var<storage>`（`bool` を含まない型。実行時の長さの配列と、末尾にそれを持つ構造体を含む）と `var<private>` |
| 関数 | 入口点と、そこから届く利用者の関数 |
| 仮引数 | 入口は `@builtin` が `workgroup_id`・`local_invocation_id`・`num_workgroups`・`global_invocation_id`・`local_invocation_index`。利用者の関数は「型」の値 |
| 文 | `let`・`var`・`const`・`const_assert`・`=`・`+=`・`-=`・`*=`・`/=`・`%=`・`<<=`・`>>=`・`&=`・`\|=`・`^=`・`++`・`--`・`_ =`・利用者の関数の呼び出し・`return`・`if`（`else if`・`else`）・`switch`・`loop`（`continuing`・`break if`）・`for`・`while`・`break`・`continue`。関数の中のポインタの `let p = &x;` |
| 式 | 定数式と `override` の式、名前、括弧、利用者の関数の呼び出し、単項の `-`・`!`・`~`、二項の `+`・`-`・`*`・`/`・`%`（整数）・`<<`・`>>`・`&`・`\|`・`^`・`&&`・`\|\|` と比較、成分・メンバー・入れ替え、添字、下の表の組み込み関数、型の構築と変換、32 ビットの型の間の `bitcast`、ポインタの `*p`・`p.m`・`p[i]` |

ポインタは、`&` の後の根が局所の `var`・`var<private>`・storage のバッファである `let`（型の明記と外側の括弧も可）だけを受ける。`*p`・`p.m`・`p[i]` を通して読み・代入・複合の代入・`++`・`--` ができる。添字は `let` の所で 1 回だけ求め、後で元の変数が変わっても同じ所を指す。照らしは直に書いた形と同じで、ポインタの宣言は出力に無い。次は断る: ポインタから作るポインタ（`let q = p;`・`&*p`・`&p.m`）、仮引数のポインタ、`workgroup`・`atomic` へのポインタ、`continuing` を持つ繰り返しの中で作るポインタ、`_ = p;`。

`f32` の `%` は断る。組み込みの関数は「組み込み関数」の表の語と型の組だけを受け、ほかは全部断る。

## 動き

- 定数式と `override` の式は、行き先の型で評価した値のリテラルになる。二項の鎖の頭から続く実行時でない項は、まとめて 1 つの値になる。実行時に断る語も、定数の引数で評価した値があれば値になる
- `bitcast` を含む定数式は評価した値が無いので、呼び出しと括弧に限り実行時の形で書く。`-bitcast<f32>(1u)` や `1.0 + bitcast<f32>(1u) + f` の頭の 2 項のように、演算子の相手が全部実行時でない式は断る。相手に実行時の値がある式（`bitcast<f32>(1u) + f`）は受ける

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

## 組み込み関数

引数は左から順に受ける。結果は一時の変数に置く。ベクトルは成分ごとで、スカラーの引数は全成分で使う。`x`・`y`・`z` は引数の字句、`F0`・`F1` は `f32` の 0.0・1.0、`I0` は `(int)0u`。利用者が同じ名前の関数を宣言したときは、その関数の呼び出しになる。

| WGSL | 型 | 出力の形 |
| ---- | -- | -------- |
| `abs(x)` | `f32` | `fabsf(x)` |
| `abs(x)` | `i32` | `x < I0 ? (int)(0u - (unsigned int)x) : x` |
| `abs(x)` | `u32` | `x` |
| `min(x, y)`・`max(x, y)` | `f32` | `fminf(x, y)`・`fmaxf(x, y)` |
| `min(x, y)`・`max(x, y)` | `i32`・`u32` | `x < y ? x : y`・`x > y ? x : y` |
| `clamp(x, y, z)` | `f32` | `fminf(fmaxf(x, y), z)` |
| `clamp(x, y, z)` | `i32`・`u32` | `x < y ? (y < z ? y : z) : (x < z ? x : z)` |
| `sign(x)` | `f32` | `x > F0 ? F1 : x < F0 ? <-1.0> : F0` |
| `sign(x)` | `i32` | `x > I0 ? (int)1u : x < I0 ? (int)4294967295u : I0` |
| `saturate(x)` | `f32` | `fminf(fmaxf(x, F0), F1)` |
| `step(x, y)` | `f32` | `x <= y ? F1 : F0` |
| `floor`・`ceil`・`trunc`・`round` | `f32` | `floorf`・`ceilf`・`truncf`・`rintf` |
| `fract(x)` | `f32` | `x - floorf(x)` |
| `sqrt`・`inverseSqrt` | `f32` | `sqrtf`・`rsqrtf` |
| `exp`・`exp2`・`log`・`log2`・`pow` | `f32` | `expf`・`exp2f`・`logf`・`log2f`・`powf` |
| `sin`・`cos`・`tan`・`tanh` | `f32` | `sinf`・`cosf`・`tanf`・`tanhf` |
| `fma(x, y, z)` | `f32` | `fmaf(x, y, z)` |
| `mix(x, y, z)` | `f32` | `x * (F1 - z) + y * z` |
| `select(x, y, z)` | 全部 | `z ? y : x` |
| `dot(x, y)` | `f32`・`u32` | `x.m0 * y.m0 + x.m1 * y.m1` |
| `dot(x, y)` | `i32` | `(int)((unsigned int)x.m0 * (unsigned int)y.m0 + …)` |
| `all(x)`・`any(x)` | `bool` | 成分を `&&`・`\|\|` でつなぐ |
| `bitcast<u32>(x)`・`bitcast<i32>(x)` | `f32` | `__float_as_uint(x)`・`(int)__float_as_uint(x)` |
| `bitcast<f32>(x)` | `u32`・`i32` | `__uint_as_float(x)`・`__uint_as_float((unsigned int)x)` |
| `bitcast` | 整数どうし・同じ型 | `(int)x`・`(unsigned int)x`・`x` |

## 型の構築と変換

| WGSL | 出力の形 |
| ---- | -------- |
| `f32` から `i32`・`u32` | 「整数の演算と変換」の 3 項の式 |
| `i32`・`u32` から `f32` | `(float)x` |
| `i32` と `u32` の間 | `(int)x`・`(unsigned int)x` |
| `bool` から数値 | `x ? 1 : 0` を行き先の型のリテラルで |
| 数値から `bool` | `x != 0`（0 は元の型のリテラル） |
| ベクトルの変換・複製 | 成分ごとに上の形を `{…}` に並べる。同じ行列の型はその値をそのまま使う |
| 引数の並びのベクトル・行列 | ベクトルの引数を成分に開いて並べ、行列は行の数ごとに列へ区切る |
| 固定長の配列・構造体 | `{{a, b}}`・`{a, b}` |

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

## 大きさ・整列・スレッド数の照らし

CUDA の背後実装は、`Wgsl` から作ったパイプラインの投入の記録で、渡された物をソースと照らす。`crates/contract/src/backend_cuda.rs` の `check_wgsl_dispatch` は、次の順に照らし、最初に当たったものを `InvalidArgument` で返す。拒否は記録先を変えない。

| 順 | 条件 | 値の文 |
| -- | ---- | ------ |
| 1 | `threads_per_threadgroup` が `@workgroup_size` と 1 つの軸でも違う | `dispatch_ex: threads_per_threadgroup does not match the kernel local size` |
| 2 | `threadgroup_memory` に要素がある（0 バイトの要素も含む） | `dispatch_ex: threadgroup memory is not used by the WGSL source` |
| 3 | 束縛の `offset` が型の整列の倍数でない | `dispatch_ex: binding slot <slot> offset is not a multiple of <align>` |
| 4 | 確保の長さ − `offset` が型の最小の大きさより小さい | `dispatch_ex: binding slot <slot> has <n> bytes after the offset, but the WGSL source needs <m>` |

- 3 と 4 は、渡す束縛 1 つずつに、番号の昇順で当てる。渡さない束縛（`unpassed`）には当てない
- 最小の大きさと整列は core の `ValidatedCompute::storage_buffers` の値で、長さを書かない配列は 1 要素と数える
- 簡易版の `dispatch` は `threads_per_threadgroup` に `[1, 1, 1]` を渡すので、`@workgroup_size(1)` の WGSL から作ったパイプラインだけを通す
- この照らしは、slot・定数・共有メモリの照らしの後（`check_dispatch_record` の最後）、能力の要求の当て直しの前

## 試験

試験は `crates/core/src/wgsl/cuda_c_tests.rs`。`cargo test -p fandhe-silicon-core --features wgsl --lib wgsl::cuda_c` で流す。

## 束縛した範囲の外の添字の確かめ（TASK-1687 の 4/4）

base は `0703d22f`。device の要る試験は、宣言の数だけを数える。

| 段 | PR | squash |
| -- | -- | ------ |
| 1/4 | #23332 | `13b39bc4` |
| 2/4 | #23334 | `ab8606dd` |
| 3/4 | #23341 | `78bb5f4d` |

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | base の 2 つの module の `#[test]`・`#[ignore` の属性の行を数える | 出力 (1) |
| (2) | device に触らない試験 | 出力 (2) のコマンド（Linux で実行） | 出力 (2)。どれも通る |
| (3) | 依存と CI の設定 | 3 つの squash の親との差と `make deps-check` の終了コード | 出力 (3)。差は無い |
| (4) | unsafe | 3 つの squash の親との差の `unsafe` を含む行を数える | 出力 (4)。どれも 0 行 |
| (5) | CI | base の main の push の run | 出力 (5)。success |

出力 (1):

```text
$ for m in wgsl_input_tests wgsl_compute_device_tests; do for p in '#\[test\]' '#\[ignore'; do echo "$m $p $(git show 0703d22f:crates/contract/src/backend_cuda.rs | awk "/^mod $m \\{\$/{f=1} f{print} f&&/^}\$/{exit}" | grep -c "^[[:space:]]*$p")"; done; done
wgsl_input_tests #\[test\] 22
wgsl_input_tests #\[ignore 0
wgsl_compute_device_tests #\[test\] 8
wgsl_compute_device_tests #\[ignore 8
```

出力 (2)（`running` と `test result:` の行。`finished in` から後は省く）:

```text
$ cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib backend_cuda::wgsl_
running 44 tests
test result: ok. 22 passed; 0 failed; 22 ignored; 0 measured; 1154 filtered out
$ cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib wgsl_compute_cases::
running 7 tests
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 1191 filtered out
$ cargo test -p fandhe-silicon-contract --test backend_cuda_dispatch_gate
running 4 tests
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-contract --features backend-cuda --test backend_cuda_unsafe_count
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

出力 (3):

```text
$ for c in 13b39bc4 ab8606dd 78bb5f4d; do echo "== $c"; git diff --stat $c^ $c -- Cargo.lock deps-approved.toml Cargo.toml '*/Cargo.toml' .github; done
== 13b39bc4
== ab8606dd
== 78bb5f4d
$ make deps-check > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (4):

```text
$ for c in 13b39bc4 ab8606dd 78bb5f4d; do echo "$c $(git diff -U0 $c^ $c -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe)"; done
13b39bc4 0
ab8606dd 0
78bb5f4d 0
```

出力 (5)（ignore の理由の文は省く）:

```text
$ gh run view 52276049652 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
0703d22faef2509a348a23e4cacc3ea5daae5cf7
make deny (cargo-deny): success
make verify (fmt + clippy + test): success
make verify + build-profiles (macos-latest): success
$ gh run view --job 161664486448 --log | grep -oE '(backend_cuda::wgsl_compute_device|wgsl_compute_cases::translation)_tests::[a-z_]*(checks|outside)[a-z_]* \.\.\. (ok|ignored)' | sort | uniq -c
      1 backend_cuda::wgsl_compute_device_tests::accesses_outside_the_bound_ranges_read_zero_and_write_nothing ... ignored
      1 backend_cuda::wgsl_compute_device_tests::accesses_without_checks_stay_inside_the_bound_ranges ... ignored
      1 wgsl_compute_cases::translation_tests::every_outside_access_is_compared_and_every_loop_is_bounded ... ok
      1 wgsl_compute_cases::translation_tests::without_checks_every_outside_access_is_clamped_and_every_loop_is_bounded ... ok
```
