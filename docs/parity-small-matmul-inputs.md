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
- 試験の名前: `shapes_cover_tile_multiples_ones_and_remainders`・`inputs_are_deterministic_and_sized`・`exact_inputs_are_exact`・`exact_predicate_boundaries`・`reference_is_f64_sum_without_rounding`・`reference_rejects_bad_lengths`・`special_inputs_place_each_value`・`special_reference_follows_the_order`・`subnormal_inputs_agree`・`flush_reference_replaces_inputs_and_result`・`diverging_inputs_have_no_flush_reference`・`f64_reference_judge_boundaries`・`zero_dimension_with_huge_dimension_returns_immediately`
- 流し方: `cargo test -p fandhe-silicon-core --features test-support --test parity_small_matmul`

## 完了の条件の確かめ（4/4）

TASK-2172 の 2/4・3/4 が足した名前を引いた件数と、流したコマンドの結果。記録の正は private spec 側の記録に従う（ポインタのみ）。

- 名前の引き方: 基準 `3fd41fd6` に対し `git grep -hE "^\s*(pub )?(fn|struct|enum|const) <名前>\b" <基準> -- crates/core`。試験の補助の関数は数えない。
- 引いた名前は 38 件で、どれも 1 件（合計 38）。
    - 型・定数・関数（21 件）: `SmallMatmulShape`・`SMALL_MATMUL_SHAPES`・`SMALL_MATMUL_INPUT_SEED`・`SMALL_MATMUL_INT_LIMIT`・`SmallMatmulF32Kind`・`SmallMatmulF16Kind`・`SmallMatmulInputsF32`・`SmallMatmulInputsF16`・`generate_small_matmul_f32`・`generate_small_matmul_f16`・`is_exact_f32_input`・`SmallMatmulReference`・`SmallMatmulFlushReference`・`reference_small_matmul_f32`・`reference_small_matmul_f16`・`reference_small_matmul_f32_flush`・`flush_reference_defined_f32`・`judge_order_f64_reference`・`judge_relative_sum_f64_reference`・`relative_sum_margin_f64_reference`・`compare_relative_sum_f64_reference`
    - module の中の試験（5 件）と外からの試験（12 件）は、上の「試験」「外からの試験（3/4）」の節に並ぶ名前（外からの試験は、3/4 の列の 13 件から `zero_dimension_with_huge_dimension_returns_immediately` を除いた 12 件）。
- 流したコマンドの結果（いずれも `cargo test -p fandhe-silicon-core --features test-support` に続けて指定。failed・ignored・filtered は 0 件。ただし `--lib` と `--doc` の filtered は絞り込みの外の件数）:

| 指定 | passed |
| ---- | ------ |
| `--test parity_small_matmul` | 13 |
| `--lib parity::small_matmul` | 2 |
| `--lib parity::fallback_compare` | 3 |
| `--doc parity::small_matmul` | 3 |
| `--doc parity::fallback_compare` | 1 |

- `--test parity_small_matmul` の 13 件のうち、`zero_dimension_with_huge_dimension_returns_immediately` の 1 件は 3/4 の後に別の変更（#22554）で足された。3/4 の列の 13 件のうち、この 1 件を除いた 12 件が 3/4 の時点の名前。
- feature なしの `cargo test -p fandhe-silicon-core --no-run` の出力に `parity_small_matmul` の行は 0 件（`[[test]]` の `required-features = ["test-support"]` による）。
- 行頭の `#[ignore` の数は、試験のファイルと 3 つの parity の module で 0 件。2/4・3/4 の squash の差での増減も 0。
- 2/4・3/4 の squash そのものの差で、unsafe を含む行は 0 件、`Cargo.lock`・ルートの `Cargo.toml` の差は 0 件。`crates/core/Cargo.toml` の差は 3/4 の `[[test]]` の 1 項目だけで、依存の行の差は 0。
- `fallback_compare.rs` の既存の行の削除は、2/4・3/4 の squash の差でどちらも 0 行。
- 3/4 の squash `77b101ad` の main の push の CI（workflow `ci.yml`）の run は 50295697664（success）。
