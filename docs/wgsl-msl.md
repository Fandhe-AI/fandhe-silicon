# WGSL の compute の入口点から MSL への変換（TASK-1627）

private spec 側の記録に従う（ポインタのみ）。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| ファイル | `crates/core/src/wgsl/` の `msl.rs`（入口の宣言・長さの列の番号・入口の名前にしない綴り）・`dialect.rs`（CUDA C と違う字句）。文と式の組み立ては [CUDA C への変換](./wgsl-cuda-c.md) と同じ `cuda_c.rs`・`cuda_c_expr.rs`。試験は `msl_tests.rs` |
| 公開 | 無い。crate の中だけで、feature `wgsl` の裏 |
| 呼び出し元 | 試験だけ |
| 入力と出力 | `ValidatedCompute` を受け、MSL のソース、ソースに書いた入口の名前、長さの列を受ける引数の番号（storage のバッファが無ければ `None`）を返す。失敗は固定の英語の句で、入力の綴りと位置を持たない |

受けるもの・動き・添字の照らし・繰り返しの上限・整数の守り・断る句は、CUDA C への変換と同じ。下の表の綴りと入口の宣言だけが違う。

## 入口の宣言

- 先頭の行は `#include <metal_stdlib>`。続いて型の宣言、利用者の関数、入口の順に並ぶ
- 入口は `kernel void` の関数 1 つ。仮引数は次の順

| 仮引数 | 形 |
| ------ | -- |
| 入口点から届く storage のバッファ（番号の昇順） | `device <要素の型>* a<番号> [[buffer(<番号>)]]`。要素の型は、バッファの型のスカラーが 1 種類ならその型、混ざるなら `unsigned int` |
| 長さの列（storage のバッファがあるときだけ） | `constant unsigned long* lengths [[buffer(<K>)]]`。`K` は 0〜30 のうち、入口点から届くバッファが使わない最も大きい番号 |
| 入口点が宣言した組み込み値 | 下の表 |

- 長さの列の `i` 番目は、番号の昇順で `i` 番目のバッファの、束縛した範囲のバイト数。全部のバッファの分がある
- 番号が 30 を超えるバッファがあるか、0〜30 を全部使うときは、`buffer binding numbers are not supported` で断る
- 本体の先頭で、`b<番号>` に `a<番号>` を `device unsigned char*` にして入れ、`n<番号>` に長さを入れる。後の行は `b<番号>`・`n<番号>` だけを使う
- 利用者の関数は `static` で、`var<private>` の参照は `thread T&`、バッファのポインタは `device unsigned char*`

| WGSL | 仮引数 |
| ---- | ------ |
| `workgroup_id` | `metal::uint3 group [[threadgroup_position_in_grid]]` |
| `local_invocation_id` | `metal::uint3 local [[thread_position_in_threadgroup]]` |
| `num_workgroups` | `metal::uint3 groups [[threadgroups_per_grid]]` |
| `global_invocation_id` | `metal::uint3 global [[thread_position_in_grid]]` |
| `local_invocation_index` | `unsigned int index [[thread_index_in_threadgroup]]` |

入口の名前は、CUDA C への変換の条件に加えて、小文字を 1 つも含まない綴り、MSL の語、型の名前（後に数字か `x` が続くものを含む）でなければそのまま。ほかは `wgsl_entry`。

## CUDA C と違う綴り

| CUDA C | MSL |
| ------ | --- |
| `unsigned long long`・`long long`・`ull` | `unsigned long`・`long`・`ul` |
| `__uint_as_float(x)`・`__float_as_uint(x)` | `as_type<float>(x)`・`as_type<unsigned int>(x)` |
| `*(const float*)(b0 + …)`・`*(float*)(b0 + …)` | `*(const device float*)(b0 + …)`・`*(device float*)(b0 + …)` |
| `fabsf`・`floorf`・`ceilf`・`truncf`・`rintf`・`fmaf` | `metal::fabs`・`metal::floor`・`metal::ceil`・`metal::trunc`・`metal::rint`・`metal::fma` |
| `fminf`・`fmaxf` | `metal::precise::min`・`metal::precise::max` |
| `sqrtf`・`rsqrtf`・`expf`・`exp2f`・`logf`・`log2f`・`powf`・`sinf`・`cosf`・`tanf`・`tanhf` | `metal::precise::` の後に、`f` を除いた同じ名前 |

## 試験

`cargo test -p fandhe-silicon-core --features wgsl --lib wgsl::msl` で流す。
`the_body_is_the_same_as_the_cuda_c_output` は、上の表の綴りを直した出力が、CUDA C の出力と行ごとに同じであることを、`bounds_checks` の真偽の両方で照らす。
Metal のコンパイラには渡していない。
