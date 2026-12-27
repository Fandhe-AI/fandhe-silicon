# WGSL の compute の入口点から MSL への変換（TASK-1627）

private spec 側の記録に従う（ポインタのみ）。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| ファイル | `crates/core/src/wgsl/` の `msl.rs`（入口の宣言・長さの列の番号・入口の名前にしない綴り）・`dialect.rs`（CUDA C と違う字句）。文と式の組み立ては [CUDA C への変換](./wgsl-cuda-c.md) と同じ `cuda_c.rs`・`cuda_c_expr.rs`。試験は `msl_tests.rs` |
| 公開 | 背後実装だけが使う `__backend_translate_msl`（`#[doc(hidden)]`）。feature `wgsl` の裏 |
| 呼び出し元 | Metal の背後実装の `translate_to_msl`（単体試験のビルドだけ）と試験 |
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

## Metal の背後実装とのつなぎ

`crates/contract/src/backend_metal.rs` の `translate_to_msl` が、`bounds_checks` に `true` を渡して呼ぶ。`#[cfg(test)]` の関数で、製品のビルドの変換の口（`wgsl_translator`）は `None`。
作る操作の順と失敗の値は [Metal の WGSL の入力](./metal-wgsl-input.md) と同じ。

| 名前 | 使う所 |
| ---- | ------ |
| MSL のソースに書いた入口の名前（`TranslatedMsl` の `entry_point`） | MSL のコンパイルと関数の取り出し |
| 利用者が渡した WGSL の入口の名前（`WgslDispatch` の `entry_point`） | `pipeline_compile_info` が返す名前 |

| 試験（device に触らない） | 照らすこと |
| ------------------------- | ---------- |
| `the_computations_reach_the_body_with_their_buffers_and_the_length_argument` | 行列積・要素ごと・上位 k 個の WGSL が、番号の昇順のバッファと番号 30 の長さの列を引数に持つ MSL になる |
| `a_replaced_entry_name_is_kept_apart_from_the_wgsl_name` | `main` は `wgsl_entry` に置き換わり、WGSL の名前は別に残る |
| `a_source_that_the_translation_does_not_take_is_rejected` | 長さの列の番号が残らないソースと受けない語は `ArtifactRejected { kind: "wgsl-translate" }` で、理由に入力の綴りが無い |
| `backend_metal_wgsl_translation_is_checked_and_only_in_unit_tests` | `translate_to_msl` が `#[cfg(test)]` で、`bounds_checks` に `true` を渡す |
| `the_sources_for_the_device_use_every_spelling` | device の要る試験が使う残りの 2 つのソースが変換を通り、`SPELLINGS` の MSL が下の「CUDA C と違う綴り」の MSL の綴りを含む |
| `entry_points_that_do_not_fit_are_rejected_before_the_translation` | 無い入口点と `@vertex`・`@fragment` の入口点は `ArtifactRejected { kind: "wgsl" }` で、変換を呼ばない。同じソースの compute の入口点は通る |
| `wgsl_compute_cases::cases` の `only_the_reference_is_accepted`・`the_references_have_the_expected_shape`（feature `test-support`） | 出力の照らしが参照だけを通すことと、参照の並び |

計算の WGSL・入力・CPU の参照との照らしは `crates/contract/src/wgsl_compute_cases.rs` にある。小数の許容は `parity` の `T1`、上位 k 個の値と番号・組み込み値はビットの一致。

device の要る試験は `crates/contract/src/backend_metal.rs` の `device_tests::wgsl_compute` の 7 本（全部 `ignore`。macOS と feature `test-support`）。どの WGSL も、添字は束縛した範囲の中。

| 試験 | 照らすこと |
| ---- | ---------- |
| `every_source_compiles_and_keeps_its_wgsl_name` | 5 つのソースからパイプラインを作れ、`pipeline_compile_info` が WGSL の入口点の名前を返す（`SPELLINGS` は投入しない） |
| `the_outputs_match_the_cpu_reference` | 行列積・要素ごと・上位 k 個の出力が CPU の参照と合い、入力は変わらない |
| `a_nonzero_offset_leaves_the_surrounding_words` | 0 でない `offset` から束縛しても出力が合い、束縛の前と使う範囲の後ろは変わらない |
| `each_dispatch_uses_the_lengths_of_its_own_buffers` | 1 つの記録先に長さの違うバッファで 2 回記録し、どちらの出力も合う |
| `the_builtin_values_describe_the_dispatch` | 組み込み値の 5 つが投入の形と合う |
| `entry_points_that_do_not_fit_change_nothing` | 無い入口点・頂点・フラグメントの入口点を断り、コンパイルの回数と表が変わらない |
| `checked_creation_compares_only_the_declared_buffers` | 宣言つきの作成が WGSL のバッファの宣言だけで通り、型の食い違いは断る |

```bash
cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal,test-support --lib wgsl_compute_cases
cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal,test-support --lib device_tests::wgsl_ -- --ignored --test-threads=1
```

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
core の試験は、出力を Metal のコンパイラに渡さない。
