# 数値の入力の表と CPU の参照（TASK-2150）

private spec 側の記録に従う（ポインタのみ）。

## 所在

`crates/core/src/parity/numeric_inputs.rs`。feature `test-support` の裏の `fandhe_silicon_core::parity::numeric_inputs`。
背後実装・試験用の device には配線しない。f32 から整数への変換は含まない。

## 表の並びと行の数

行の並びは型（f16・f32・f64）・群・演算（`Add`・`Sub`・`Mul`・`Fma`・`Min`・`Max`・`Clamp`・`Convert`）・引数の組の順。

| 群 | 行の数 | 内容 |
| -- | ------ | ---- |
| `Boundary` | 型ごとに 7,890（計 23,670） | 境界の 15 値の全組。変換 15・2 引数 5 演算 × 225・3 引数 2 演算 × 3,375 |
| `OutputSubnormal` | 896 | 14 組の (演算, 型) ごとに 64 行。入力は全て 0 でない正規化数で、保つ参照が 0 でない非正規化数 |
| `FmaRounding` | 192 | 型ごとに 64 行。入力は全て有限の正規化数で、丸め 1 回と 2 回の参照のビットが違う |
| `Conversion` | 200 | f32 の 20 値とその符号反転を、f16・snorm8・snorm16・unorm8・unorm16 へ |

合計は 24,958 行。選ぶ群は、候補を作って条件を満たす行だけを集める。候補は 1 組ごとに `1 << 20` 回まで試す。

## バイト列

`NumericInputTable::to_bytes` は、頭に seed と行の数（u64 LE）、続けて 1 行 53 バイト。
`sha256` は定数 `NUMERIC_INPUT_TABLE_SHA256` と一致する。同じ seed から毎回同じバイト列になる。

## 参照と旗

- `keep`: 非正規化数を保つ参照。`flush`: 入力と出力の非正規化数を符号を保った 0 に置き換える参照。
- `double_rounded`: `FmaRounding` の行だけ。積を 1 回丸めてから和をもう 1 回丸める。
- NaN の結果は型ごとの正規の静かな NaN。NaN を含む `Min`・`Max`・`Clamp` と、lo > hi の `Clamp` は `keep`・`flush` が `None`。
- 旗: 零の符号を見ない（`Min`・`Max`・`Clamp` で参照ごと）・NaN の引数あり・lo > hi。
- `fast_math_sensitive`: `FmaRounding` の行と、引数に NaN・±Inf・±0 がある `Boundary` の行で真。

## 失敗の返し

あふれは `SizeOverflow`、確保の失敗は `AllocationFailed`、64 行に届かない群は `LengthMismatch`（`input` は群の名前）。

## 試験と確かめ方

```text
cargo test -p fandhe-silicon-core --features test-support --lib parity::numeric_
cargo test -p fandhe-silicon-core --features test-support --doc parity::numeric_
```

lib の試験 8 本（sha256 の一致・2 回の生成で同じバイト列・`Boundary` の行の数と lo > hi の `Clamp`・選ぶ群の条件・変換結果・flush・旗・fast_math_sensitive）と doctest 2 本。

## 比べ方（numeric_compare）

`crates/core/src/parity/numeric_compare.rs`（feature `test-support` の裏）。行と実測のビット列を分類して数える。合否は返さず、閾値も使わない。

- 比べる幅は出力の型のビット幅（f16 は 16、f32 は 32、f64 は 64、snorm8・unorm8 は 8、snorm16・unorm16 は 16）。参照と実測の両方に同じ幅の mask を掛けてから見る。整数の出力には NaN と零の符号の規則を当てない。
- NaN の参照には、実測が NaN なら一致（payload と符号は見ない）。旗が立つ参照の零には、実測が零なら一致（符号は問わない）。
- `classify_bits`: `keep()` が `None` の行は `None`。保つ参照を先に比べて一致なら `Keep`、次に落とす参照と一致なら `Flush`、ほかは `Neither`。二つの参照が同じビットなら `Keep`。
- `classify_nan_propagation`: NaN の引数を持つ `Min`・`Max`・`Clamp` の行だけ `Some`。実測が NaN なら `Nan`、NaN でない引数と値が等しければ `OtherOperand`（+0 と -0 は等しい）、ほかは `Other`。
- `classify_fma_rounding`: `FmaRounding` の行だけ `Some`。`keep()` と一致なら `Single`、`double_rounded()` と一致なら `Double`、ほかは `Neither`。
- `tally_bits`: 渡した (演算, 型) の行だけを数え、`classify_bits` が `None` の行は数えない。`BitTally` の欄は `keep`・`flush`・`neither` と、`Keep` の行のうち二つの参照が同じビットだった行の数 `coincident`。長さ違いは `LengthMismatch`、長さ 0 は `EmptyInput`（長さ違いを先に見る）。確保しない。

```text
cargo test -p fandhe-silicon-core --features test-support --lib parity::numeric_compare
cargo test -p fandhe-silicon-core --features test-support --doc parity::numeric_compare
```

lib の試験 9 本（整数の行の幅・誤りの順・`coincident`・NaN の参照の payload と符号の無視・`zero_sign_free` の有無による ±0 の比べ方・`Keep` の無い行が `None`・`NanPropagation::Other` と省略・FMA の `neither` と FMA でない行の `None`・集計の絞り込みと `flush`・`neither` の数え方）と doctest 4 本。

## 外からの試験（parity_numeric_inputs）

`crates/core/tests/parity_numeric_inputs.rs`（`required-features = ["test-support"]`）。公開のパスだけを使い、期待はリテラルか試験の中の独立した計算で書く。feature なしではこのファイルは流れない。

```text
cargo test -p fandhe-silicon-core --features test-support --test parity_numeric_inputs
```

6 本（`6 passed`）。

- `boundary_values_are_fixed`: f16・f32・f64 の境界の 15 値がリテラルの並びと一致し、f16 は `S_VALUES` と同じ並び。
- `boundary_rows_cover_all_tuples`: 型ごとの `Boundary` の行が 15 値の全組を重複なく覆い、合計 7,890 行。lo > hi の `Clamp` を独立に数えて `clamp_bounds_inverted()` と一致し、その行の `keep()`・`flush()` は `None`。
- `flush_reference_zeroes_subnormals`: 非正規化数の入力で `keep()` と `flush()` が分かれる行の値と、`flush()` の出力が非正規化数でないこと。
- `output_subnormal_rows_have_normal_inputs`: `OutputSubnormal` の入力が 0 でない正規化数、`keep()` が 0 でない非正規化数。(演算, 型) ごとの行数と群の合計 896。
- `fma_rounding_rows_differ`: `FmaRounding` の各型 64 行で `keep()` と `double_rounded()` が異なり、`keep()` が試験の中の正確な 1 回丸めと一致（照合できた行は型ごとに 64）。
- `conversion_rows_follow_rounding`: `Conversion` の f16・snorm・unorm への変換の丸め・飽和・NaN の値。

## 外からの試験（比べ方）

同じ `crates/core/tests/parity_numeric_inputs.rs` に、比べ方の公開の関数（`classify_bits`・`classify_nan_propagation`・`classify_fma_rounding`・`tally_bits`）と `fast_math_sensitive` を呼ぶ試験を足す（TASK-2150）。期待はリテラルか試験の中の独立した数え方で書き、製品の関数から作らない。このファイルの試験は合わせて 12 本（`12 passed`）。

```text
cargo test -p fandhe-silicon-core --features test-support --test parity_numeric_inputs
```

- `bit_classes_split_keep_and_flush`: 保つ参照と落とす参照が分かれる行で、実測が `Keep`・`Flush`・`Neither` に分かれる。二つの参照が同じ行は保つ側の値で `Keep`。
- `nan_matches_any_nan`: 参照が NaN の行は payload と符号が違う NaN でも `Keep`。参照が有限で実測が NaN なら `Neither`。
- `nan_operand_rows_use_propagation`: NaN の引数を持つ `Min`・`Max`・`Clamp` の行だけ、`classify_bits` が `None`・`classify_nan_propagation` が `Some`。`Nan`・`OtherOperand`（+0 と -0 は等しい）・`Other` に分かれる。
- `zero_sign_free_rows_ignore_sign`: 旗が立つ参照の零は実測の零の符号を問わない。旗が立たない側は符号まで比べる。
- `fma_rounding_classes`: `FmaRounding` の行で保つ参照は `Single`、2 回丸めの参照は `Double`、どちらとも違う値は `Neither`。ほかの群の行は `None`。
- `tally_counts_by_op_and_type`: 演算と型ごとの `tally_bits` の件数と `coincident` が試験の中の数え方と一致。長さ 0 は `EmptyInput`、長さ違いは `LengthMismatch`。`fast_math_sensitive` が群と引数の値で決まる。
