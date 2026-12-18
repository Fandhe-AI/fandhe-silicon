# 小さな行列積の試験の入力と CPU の参照（TASK-2172）

private spec 側の記録に従う（ポインタのみ）。

## 所在（2/4）

- `crates/core/src/parity/small_matmul_inputs.rs`: 形の表・入力の生成器
- `crates/core/src/parity/small_matmul_reference.rs`: CPU の参照
- `crates/core/src/parity/fallback_compare.rs`: f64 の参照を受ける比べの 4 関数

公開のパスは `fandhe_silicon_core::parity` の下。feature `test-support` の裏だけで、製品の経路から参照しない。

## 振る舞い（2/4）

- 型は f32 と、binary16 のビット列の a・b（積和と c は f32）の 2 つ。並びは行優先で隙間なし。
- 形の表 `SMALL_MATMUL_SHAPES` は 12 通り（`(m, k, n)`）: `(1,1,1)`・`(1,8,8)`・`(8,1,8)`・`(8,8,1)`・`(8,8,8)`・`(16,16,16)`・`(8,64,8)`・`(7,8,8)`・`(8,7,8)`・`(8,8,7)`・`(9,9,9)`・`(15,17,13)`。
- 入力の種類は f32 が `Exact`・`General`・`Special`・`Subnormal`、binary16 が `General`・`Special`。同じ seed から同じ列になる。
- `Exact` は -16〜16 の整数。`is_exact_f32_input` は、要素がすべて有限の整数値で出力ごとの Σ|a·b| が 2^24 未満のときだけ真。
- 参照は a・b を f64 へ正確に広げた積を k の昇順に f64 で足し、f32 に丸めない。出力ごとの Σ|x| も返す。
- `reference_small_matmul_f32_flush` は、非正規化数の入力を +0 に置き換えて積和し、丸めた値が非正規化数なら +0 にする。`flush_reference_defined_f32` が偽の入力では `None` を返す。
- 比べの 4 関数は参照を f64 のまま受ける。前段は、参照が NaN・±Inf・±0 なら既存の f32 の前段に渡し、有限で 0 でない参照は実測が有限かどうかで決める。
- 失敗の返し: 形のあふれは `SizeOverflow`、長さ違いは `LengthMismatch`（a が先）、確保の失敗は `AllocationFailed`。検査の前に確保も添字アクセスもしない。

## 試験

- 末尾の試験: `seeds_differ_across_shapes_and_kinds`・`special_values_correspond_between_f32_and_f16`（入力）、`f64_reference_boundary_is_inclusive`・`f64_reference_tiny_nonzero_is_numeric`・`f64_reference_length_error_keeps_margins`（比べ）
- doctest: `is_exact_f32_input`・`reference_small_matmul_f32`・`reference_small_matmul_f32_flush`・`judge_relative_sum_f64_reference`

## 外からの試験（3/4）

- 試験のファイル: `crates/core/tests/parity_small_matmul.rs`（`required-features = ["test-support"]`。feature なしの `cargo test` では流れない）
- 公開のパスだけを使い、期待はリテラルか試験の中の独立した計算（整数の積和は `i64`、特殊値の分類は手書きの数え上げ）で書く。
- 試験の名前: `shapes_cover_tile_multiples_ones_and_remainders`・`inputs_are_deterministic_and_sized`・`exact_inputs_are_exact`・`exact_predicate_boundaries`・`reference_is_f64_sum_without_rounding`・`reference_rejects_bad_lengths`・`special_inputs_place_each_value`・`special_reference_follows_the_order`・`subnormal_inputs_agree`・`flush_reference_replaces_inputs_and_result`・`diverging_inputs_have_no_flush_reference`・`f64_reference_judge_boundaries`
- 流し方: `cargo test -p fandhe-silicon-core --features test-support --test parity_small_matmul`
