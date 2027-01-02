# WGSL の compute の入口点から MSL への変換（TASK-1627）

private spec 側の記録に従う（ポインタのみ）。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| ファイル | `crates/core/src/wgsl/` の `msl.rs`（入口の宣言・長さの列の番号・入口の名前にしない綴り）・`dialect.rs`（組み立てから分けた字句。一覧は CUDA C への変換の表）。文と式の組み立ては [CUDA C への変換](./wgsl-cuda-c.md) と同じ `cuda_c.rs`・`cuda_c_expr.rs`。試験は `msl_tests.rs` |
| 公開 | 背後実装だけが使う `__backend_translate_msl` と、変換の版の定数 `__BACKEND_MSL_TRANSLATOR_VERSION`（どちらも `#[doc(hidden)]`）。feature `wgsl` の裏 |
| 呼び出し元 | Metal の背後実装の `translate_to_msl` と試験。版の定数は `metal_cache_key` が `Wgsl` のキーの `compiler_version` に使う |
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

`crates/contract/src/backend_metal.rs` の `translate_to_msl` が、受けた `bounds_checks` をそのまま渡して呼ぶ。単体試験のほかのビルドの変換の口（`wgsl_translator_of`）は、`Wgsl` だけにこの関数を返す。
`bounds_checks` は、`WgslWithOptions` では [選択](./shader-runtime-checks.md) の範囲の検査の有無、`Wgsl` では `true`。単体試験のほかのビルドの compute の作る操作は、`Wgsl` を受け、`WgslWithOptions` を選択によらず `Unsupported` で断る。作ったパイプラインの投入は、ほかの入力から作ったものと同じく `Unsupported { op: "submit" }`。
描画の作る操作は、どちらの入力も `Unsupported` で断る。ほかの言語の入力を断る理由の文は、compute の作る操作が `accepted inputs are Msl, MslSpecialized, MslWithOptions, MslSpecializedWithOptions and Metallib`、描画の作る操作が `accepted inputs are Msl, MslSpecialized, MslWithOptions and MslSpecializedWithOptions`（どちらにも `Wgsl` は載らない）。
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
| `outside_unit_tests_only_the_plain_wgsl_input_is_translated` | `wgsl_translator_of` は `Wgsl` を core の変換に通し、`WgslWithOptions` は選択の 4 組とも `Unsupported`。口を持つ種類は受け付けの表と同じ |
| `backend_metal_wgsl_translator_takes_only_the_plain_wgsl_input_outside_unit_tests` | 単体試験のほかのビルドの口は `wgsl_translator_of` で、`Wgsl` だけに `translate_to_msl` を返す。3 か所の呼び出しは、受けた入力の種類をそのまま渡す |
| `backend_metal_wgsl_translation_follows_the_selection` | core の変換の呼び出しは `translate_to_msl` の 1 つだけ。選択から変換の口までの受け渡しと、検査なしの device の試験が選択つきの入力で作ることの字句も照らす |
| `the_translation_receives_the_selected_bounds_checks`・`only_the_selection_without_bounds_checks_changes_the_msl` | 変換の口が受ける `bounds_checks` が選択の値（`Wgsl` は `true`）で、検査なしの選択だけが違う MSL になる |
| `a_selection_without_loop_bounding_is_refused_before_the_source_is_read` | ループの打ち切りなしは、`slots` の重複・能力の不足・読めないソースより先に `InvalidCombination` で、変換も本体も呼ばない |
| `without_a_translator_every_selection_is_unsupported` | 変換の口が無ければ、選択の 4 組のどれも、本体の入力の分類が `Unsupported` にする |
| `the_sources_for_the_device_use_every_spelling` | device の要る試験が使う残りの 2 つのソースが変換を通り、`SPELLINGS` の MSL が下の「CUDA C と違う綴り」の MSL の綴りを含む |
| `entry_points_that_do_not_fit_are_rejected_before_the_translation` | 無い入口点と `@vertex`・`@fragment` の入口点は `ArtifactRejected { kind: "wgsl" }` で、変換を呼ばない。同じソースの compute の入口点は通る |
| `wgsl_compute_cases::cases` の `only_the_reference_is_accepted`・`the_references_have_the_expected_shape`（feature `test-support`） | 出力の照らしが参照だけを通すことと、参照の並び |

`crates/contract/tests/backend_metal_device.rs` の `a_wgsl_source_makes_a_pipeline_that_is_not_launched`（device が要る。`#[ignore]`）は、公開の `Device` から `Wgsl` の作成が通り、投入が `Unsupported` で、`WgslWithOptions` の作成が選択の 4 組とも `Unsupported` であることを照らす。

計算の WGSL・入力・CPU の参照との照らしは `crates/contract/src/wgsl_compute_cases.rs` にある。小数の許容は `parity` の `T1`、上位 k 個の値と番号・組み込み値はビットの一致。

device の要る試験は `crates/contract/src/backend_metal.rs` の `device_tests::wgsl_compute` の 10 本（全部 `ignore`。macOS と feature `test-support`）。下の表の 7 本は、どの WGSL も、添字が束縛した範囲の中。残りの 3 本は次の節。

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

## 束縛した範囲の外の添字

`crates/contract/src/wgsl_compute_cases.rs` の 4 つのソースは、束縛した範囲の外の添字で読み書きする。MSL と CUDA C のどちらの変換にも通す。
範囲の外の読みの参照は 0、書きの参照は「変わらない」。束縛した範囲は、`offset` から確保の終わりまで。

| ソース | 範囲の外の添字 |
| ------ | -------------- |
| `OUTSIDE_FIXED` | 個数の決まった配列・ベクトル（構造体の中と、関数の中・`var<private>` の変数） |
| `OUTSIDE_ELEMENTS` | 長さを書かない配列。負の `i32` と、2 語だけが範囲に入る最後の要素を含む |
| `OUTSIDE_LOOPS` | 終わる `for`・`while`・`loop` の中の、長さを書かない配列 |
| `THROUGH_POINTERS` | 関数の中のポインタを通した読み書き（storage のバッファ・関数の中の変数・`var<private>`）。ポインタを作った後で添字の元の変数を書き換える。範囲の検査なしは変換だけを照らし、投入しない |

| 試験 | device | 照らすこと |
| ---- | ------ | ---------- |
| `every_outside_access_is_compared_and_every_loop_is_bounded` | 触らない | 2 つの変換の出力で、実行時の添字を使う行が全部、その添字を個数に照らす `if` の中にあり、3 つの繰り返しが残りの回数の上限を持つ |
| `the_marks_and_zero_differ_from_the_bound_words` | 触らない | どのバッファと参照にも印の語が無く、番号 0 の入力に 0 が無い |
| `device_tests::wgsl_compute` の `accesses_outside_the_bound_ranges_read_zero_and_write_nothing` | 要る | 出力が参照と合い、束縛の前と、束縛しないバッファが変わらない |
| `without_checks_every_outside_access_is_clamped_and_every_loop_is_bounded` | 触らない | 範囲の検査なし（`bounds_checks` が `false`）の出力で、実行時の添字が全部範囲の中へ寄せたもので、繰り返しの上限が残る |
| `a_mark_or_a_changed_input_is_not_contained` | 触らない | 検査なしの照らしが、印の語と、入力の変化を断る |
| `device_tests::wgsl_compute` の `accesses_without_checks_stay_inside_the_bound_ranges` | 要る | 検査なしの選択の `WgslWithOptions` で渡した投入で、束縛の前と、束縛しないバッファが変わらず、読めた値に印が無い。範囲の中の値は照らさない。寄せた添字の書きが重ならないように、1 回の投入は 1 スレッド |
| `the_unchecked_dispatches_run_one_thread_each` | 触らない | 検査なしの投入がどれも 1 スレッドで、添字の並びが `outside` と同じ |
| `the_pointer_case_has_indices_on_both_sides_and_the_expected_values` | 触らない | `THROUGH_POINTERS` の添字の組が、2 つの添字の中と外の 4 通りを持ち、参照が手で求めた値と合う |
| `device_tests::wgsl_compute` の `accesses_through_pointers_match_the_cpu_reference` | 要る | `THROUGH_POINTERS` の出力が参照と合い、束縛の前と、束縛しないバッファが変わらない |

- 投入は `outside` の並びの順（検査なしの試験は、同じ順で添字を 1 つずつに分けた投入）で、合わなければ次を流さない。`outside` の前の 3 つは、バッファの添字の検査が無くても試験の確保の中に収まる大きさで、後の 2 つは確保の終わりを 256 バイトまで超える
- 検査なしの投入は、範囲の検査なしの選択の `WgslWithOptions` で作る。検査つきの投入は `Wgsl` で作る
- 束縛しないバッファが、束縛したバッファと隣り合う番地になるとは限らない
- 確保の終わりから 256 バイトより遠い添字は、device の試験では使わない

### 束縛した範囲の外の添字の確かめ（TASK-1685 の 4/4）

base は `060e386d`。device の要る試験は流していない（`#[ignore]`）。宣言の数だけを数える。

| 段 | PR | squash |
| -- | -- | ------ |
| 1/4 | #23328 | `f3864658` |
| 2/4 | #23330 | `8de39787` |
| 3/4 | #23338 | `54de5fb7` |

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | base の 2 つの module の `#[test]`・`#[ignore` の属性の行を数える | 出力 (1) |
| (2) | device に触らない試験 | 出力 (2) のコマンド（Linux で実行） | 出力 (2)。どれも通る |
| (3) | 依存と CI の設定 | 3 つの squash の親との差と、base の `make deps-check` の終了コード | 出力 (3)。差は無い |
| (4) | unsafe | 3 つの squash の親との差の `unsafe` を含む行を数える | 出力 (4)。どれも 0 行 |
| (5) | CI | base の main の push の run | 出力 (5)。success |

出力 (1):

```text
$ for m in wgsl_input_tests wgsl_compute; do for p in '#\[test\]' '#\[ignore'; do echo "$m $p $(git show 060e386d:crates/contract/src/backend_metal.rs | awk "/^ *mod $m \\{\$/{f=1; e=\$0; sub(/mod.*/, \"}\", e)} f{print} f&&\$0==e{exit}" | grep -c "^[[:space:]]*$p")"; done; done
wgsl_input_tests #\[test\] 31
wgsl_input_tests #\[ignore 0
wgsl_compute #\[test\] 9
wgsl_compute #\[ignore 9
```

出力 (2)（`running` と `test result:` の行。`finished in` から後は省く）:

```text
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal,test-support --lib wgsl_input_tests
running 31 tests
test result: ok. 31 passed; 0 failed; 0 ignored; 0 measured; 873 filtered out
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal,test-support --lib wgsl_compute_cases
running 7 tests
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 897 filtered out
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal --test backend_metal_no_recording backend_metal_wgsl_
running 6 tests
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 34 filtered out
$ cargo test -p fandhe-silicon-contract --all-features --test backend_metal_unsafe_count
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

出力 (3):

```text
$ for c in f3864658 8de39787 54de5fb7; do echo "== $c"; git diff --stat $c^ $c -- Cargo.lock deps-approved.toml Cargo.toml '*/Cargo.toml' .github; done
== f3864658
== 8de39787
== 54de5fb7
$ make deps-check > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (4):

```text
$ for c in f3864658 8de39787 54de5fb7; do echo "$c $(git diff -U0 $c^ $c -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe)"; done
f3864658 0
8de39787 0
54de5fb7 0
```

出力 (5)（ignore の理由の文は省く）:

```text
$ gh run view 52292586478 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
060e386dd9693b7b03bb56791c2f175b2fdbac6e
make deny (cargo-deny): success
make verify (fmt + clippy + test): success
make verify + build-profiles (macos-latest): success
$ gh run view --job 161733205790 --log | grep -oE '(device_tests::wgsl_compute|wgsl_compute_cases::translation_tests)::[a-z_]*(checks|outside)[a-z_]* \.\.\. (ok|ignored)' | sort -u
device_tests::wgsl_compute::accesses_outside_the_bound_ranges_read_zero_and_write_nothing ... ignored
device_tests::wgsl_compute::accesses_without_checks_stay_inside_the_bound_ranges ... ignored
wgsl_compute_cases::translation_tests::every_outside_access_is_compared_and_every_loop_is_bounded ... ok
wgsl_compute_cases::translation_tests::without_checks_every_outside_access_is_clamped_and_every_loop_is_bounded ... ok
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
`the_output_and_the_translator_version_change_together` は、`sources()` の WGSL を `bounds_checks` の真偽の両方で変換し、ソース・入口の名前・長さの列の番号を並べた列の SHA-256 と `__BACKEND_MSL_TRANSLATOR_VERSION` を、試験に書いた値と照らす。出力が変わる変更では版を上げて 2 つの値を書き直し、`sources()` の WGSL を足し引きしただけならハッシュだけを直す。
ポインタを通す本体（`POINTER_BODIES`）のソースは `sources()` に足さず、同じ版に対する別のハッシュの組で照らす。`a_pointer_writes_the_same_lines_as_the_direct_form` は、ポインタを通す形と直に書いた形の出力が同じであることを照らす。
core の試験は、出力を Metal のコンパイラに渡さない。

## 確かめ（7/7）

base は `060e386d`。device の要る試験は流していない（`#[ignore]`）。宣言の数だけを数える。

| 段 | PR | squash |
| -- | -- | ------ |
| 1/7 | #23297 | `120cd9ee` |
| 2/7 | #23308 | `66ed0522` |
| 3/7 | #23302 | `22ef27fe` |
| 4/7 | #23313 | `c3698fd8` |
| 5/7 | #23321 | `f16805db` |
| 6/7 | #23324 | `169d4ab7` |

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | base の 4 つの module の `#[test]`・`#[ignore` の属性の行を数える | 出力 (1)。`wgsl_input`・`wgsl_dispatch`・`wgsl_compute` は全部が device の要る試験 |
| (2) | device に触らない試験 | 出力 (2) のコマンド（Linux で実行） | 出力 (2)。どれも通る |
| (3) | 依存と CI の設定 | 6 つの squash の親との差と、base の `make deps-check` の終了コード | 出力 (3)。差は無い |
| (4) | unsafe | 6 つの squash の親との差の `unsafe` を含む行を数える | 出力 (4)。どれも 0 行 |
| (5) | CI | base の main の push の run | 出力 (5)。success |

(1) と (2) の件数には、TASK-1685 の 1/4〜3/4 で足した試験も入る（base はその 3 つの squash も含む）。

出力 (1):

```text
$ for m in wgsl_input_tests wgsl_input wgsl_dispatch wgsl_compute; do for p in '#\[test\]' '#\[ignore'; do echo "$m $p $(git show 060e386d:crates/contract/src/backend_metal.rs | awk "/^ *mod $m \\{\$/{f=1; e=\$0; sub(/mod.*/, \"}\", e)} f{print} f&&\$0==e{exit}" | grep -c "^[[:space:]]*$p")"; done; done
wgsl_input_tests #\[test\] 31
wgsl_input_tests #\[ignore 0
wgsl_input #\[test\] 3
wgsl_input #\[ignore 3
wgsl_dispatch #\[test\] 4
wgsl_dispatch #\[ignore 4
wgsl_compute #\[test\] 9
wgsl_compute #\[ignore 9
```

出力 (2)（`running` と `test result:` の行。`finished in` から後は省く）:

```text
$ cargo test -p fandhe-silicon-core --features wgsl --lib wgsl::msl
running 9 tests
test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 1290 filtered out
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal,test-support --lib wgsl_input_tests
running 31 tests
test result: ok. 31 passed; 0 failed; 0 ignored; 0 measured; 873 filtered out
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal,test-support --lib wgsl_compute_cases
running 7 tests
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 897 filtered out
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal --test backend_metal_no_recording backend_metal_wgsl_
running 6 tests
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 34 filtered out
$ cargo test -p fandhe-silicon-contract --all-features --test backend_metal_unsafe_count
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

出力 (3):

```text
$ for c in 120cd9ee 66ed0522 22ef27fe c3698fd8 f16805db 169d4ab7; do echo "== $c"; git diff --stat $c^ $c -- Cargo.lock deps-approved.toml Cargo.toml '*/Cargo.toml' .github; done
== 120cd9ee
== 66ed0522
== 22ef27fe
== c3698fd8
== f16805db
== 169d4ab7
$ make deps-check > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (4):

```text
$ for c in 120cd9ee 66ed0522 22ef27fe c3698fd8 f16805db 169d4ab7; do echo "$c $(git diff -U0 $c^ $c -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe)"; done
120cd9ee 0
66ed0522 0
22ef27fe 0
c3698fd8 0
f16805db 0
169d4ab7 0
```

出力 (5)（2 つ目は、試験の module ごとの件数。同じ試験の繰り返しは 1 件に数える）:

```text
$ gh run view 52292586478 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
060e386dd9693b7b03bb56791c2f175b2fdbac6e
make deny (cargo-deny): success
make verify (fmt + clippy + test): success
make verify + build-profiles (macos-latest): success
$ gh run view --job 161733205790 --log | grep -oE '(msl_tests|device_tests::wgsl_(input|dispatch|compute))::[a-z_]+ \.\.\. [a-z]+' | sort -u | sed -E 's/::[a-z_]+ \.\.\./ .../' | uniq -c
      9 device_tests::wgsl_compute ... ignored
      4 device_tests::wgsl_dispatch ... ignored
      3 device_tests::wgsl_input ... ignored
      9 msl_tests ... ok
```
