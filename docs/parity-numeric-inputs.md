# 数値の入力の表と CPU の参照（TASK-2150）

private spec 側の記録に従う（ポインタのみ）。

## 所在

`crates/core/src/parity/numeric_inputs.rs`。feature `test-support` の裏の `fandhe_silicon_core::parity::numeric_inputs`。
背後実装・試験用の device には配線しない。f32 から i32・u32 への変換を含む。

## 表の並びと行の数

行の並びは型（f16・f32・f64）・群・演算（`Add`・`Sub`・`Mul`・`Fma`・`Min`・`Max`・`Clamp`・`Convert`）・引数の組の順。

| 群 | 行の数 | 内容 |
| -- | ------ | ---- |
| `Boundary` | 型ごとに 7,890（計 23,670） | 境界の 15 値の全組。変換 15・2 引数 5 演算 × 225・3 引数 2 演算 × 3,375 |
| `OutputSubnormal` | 896 | 14 組の (演算, 型) ごとに 64 行。入力は全て 0 でない正規化数で、保つ参照が 0 でない非正規化数 |
| `FmaRounding` | 192 | 型ごとに 64 行。入力は全て有限の正規化数で、丸め 1 回と 2 回の参照のビットが違う |
| `Conversion` | 252 | f32 の 20 値とその符号反転を f16・snorm8・snorm16・unorm8・unorm16 へ、f32 の 13 値とその符号反転を i32・u32 へ |

合計は 25,010 行。選ぶ群は、候補を作って条件を満たす行だけを集める。候補は 1 組ごとに `1 << 20` 回まで試す。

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

lib の試験 9 本（sha256 の一致・2 回の生成で同じバイト列・`Boundary` の行の数と lo > hi の `Clamp`・選ぶ群の条件・変換結果・i32・u32 への変換結果・flush・旗・fast_math_sensitive）と doctest 2 本。

## 比べ方（numeric_compare）

`crates/core/src/parity/numeric_compare.rs`（feature `test-support` の裏）。行と実測のビット列を分類して数える。合否は返さず、閾値も使わない。

- 比べる幅は出力の型のビット幅（f16 は 16、f32 は 32、f64 は 64、snorm8・unorm8 は 8、snorm16・unorm16 は 16、i32・u32 は 32）。参照と実測の両方に同じ幅の mask を掛けてから見る。整数の出力には NaN と零の符号の規則を当てない。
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

17 本（`17 passed`）。内訳は表の 6 本・比べ方の 6 本・i32・u32 への変換の 5 本（次の節の箇条書き）。

- `boundary_values_are_fixed`: f16・f32・f64 の境界の 15 値がリテラルの並びと一致し、f16 は `S_VALUES` と同じ並び。
- `boundary_rows_cover_all_tuples`: 型ごとの `Boundary` の行が 15 値の全組を重複なく覆い、合計 7,890 行。lo > hi の `Clamp` を独立に数えて `clamp_bounds_inverted()` と一致し、その行の `keep()`・`flush()` は `None`。
- `flush_reference_zeroes_subnormals`: 非正規化数の入力で `keep()` と `flush()` が分かれる行の値と、`flush()` の出力が非正規化数でないこと。
- `output_subnormal_rows_have_normal_inputs`: `OutputSubnormal` の入力が 0 でない正規化数、`keep()` が 0 でない非正規化数。(演算, 型) ごとの行数と群の合計 896。
- `fma_rounding_rows_differ`: `FmaRounding` の各型 64 行で `keep()` と `double_rounded()` が異なり、`keep()` が試験の中の正確な 1 回丸めと一致（照合できた行は型ごとに 64）。
- `conversion_rows_follow_rounding`: `Conversion` の f16・snorm・unorm への変換の丸め・飽和・NaN の値。

## 外からの試験（比べ方）

同じ `crates/core/tests/parity_numeric_inputs.rs` に、比べ方の公開の関数（`classify_bits`・`classify_nan_propagation`・`classify_fma_rounding`・`tally_bits`）と `fast_math_sensitive` を呼ぶ試験を足す（TASK-2150）。期待はリテラルか試験の中の独立した数え方で書き、製品の関数から作らない。このファイルの試験は合わせて 17 本（`17 passed`）。

```text
cargo test -p fandhe-silicon-core --features test-support --test parity_numeric_inputs
```

- `bit_classes_split_keep_and_flush`: 保つ参照と落とす参照が分かれる行で、実測が `Keep`・`Flush`・`Neither` に分かれる。二つの参照が同じ行は保つ側の値で `Keep`。
- `nan_matches_any_nan`: 参照が NaN の行は payload と符号が違う NaN でも `Keep`。参照が有限で実測が NaN なら `Neither`。
- `nan_operand_rows_use_propagation`: NaN の引数を持つ `Min`・`Max`・`Clamp` の行だけ、`classify_bits` が `None`・`classify_nan_propagation` が `Some`。`Nan`・`OtherOperand`（+0 と -0 は等しい）・`Other` に分かれる。
- `zero_sign_free_rows_ignore_sign`: 旗が立つ参照の零は実測の零の符号を問わない。旗が立たない側は符号まで比べる。
- `fma_rounding_classes`: `FmaRounding` の行で保つ参照は `Single`、2 回丸めの参照は `Double`、どちらとも違う値は `Neither`。ほかの群の行は `None`。
- `tally_counts_by_op_and_type`: 演算と型ごとの `tally_bits` の件数と `coincident` が試験の中の数え方と一致。長さ 0 は `EmptyInput`、長さ違いは `LengthMismatch`。`fast_math_sensitive` が群と引数の値で決まる。
- `int_conversion_rows_saturate_then_truncate`: f32 から i32・u32 への `Conversion` の行で、`keep()` が 0 方向への切り捨てと範囲での飽和（NaN は 0）の値になる。
- `int_conversion_rows_differ_from_cast`: 範囲の境目・tie の入力で、`keep()` が Rust の `as` の変換や偶数丸めの値とは異なる。
- `int_conversion_flush_matches_keep`: i32・u32 の全 52 行で `flush()` が `keep()` と同じ値で `Some`。零の符号の旗・`clamp_bounds_inverted()`・`double_rounded()` は立たず、`has_nan_operand()` が入力の NaN と一致。
- `int_conversion_compare_width`: 負の i32 の行（9 行）と u32 の行で、`classify_bits` が 32 ビットを超える上位の bit を問わず `Keep`、下位 1 bit が違えば `Neither`。
- `table_counts_after_int_conversion`: (群, 型) ごとの行数（`Conversion` は f32 が 252 行）と、型ごとの合計（f16 8,210・f32 8,526・f64 8,274）・全体 25,010 行。

## 完了の条件の確かめ（TASK-2150）

引く対象は `06df2626fcc8390b4ebaf46962d55f39c0849009`（5/6 の squash）。作業木の 4 つのファイル（`parity/numeric_inputs.rs`・`parity/numeric_compare.rs`・`tests/parity_numeric_inputs.rs`・この頁。ただしこの頁は本節の追記前の作業木での確認）は、この squash との差が 0。本節を足した後のこの頁は 5/6 との差が 0 ではない。

### 名前の所在

名前の範囲は公開の型・定数・関数・メソッドと試験の関数。`git grep -nE '^ *pub const <名前>\b' <コミット> -- <ファイル>`（定数）と `git grep -nE '^ *(pub(\([a-z]+\))? )?(const )?(fn|struct|enum) <名前>\b' <コミット> -- <ファイル>`（そのほか）を名前ごとに引いた。

| 段 | ファイル | 名前 | 件数 |
| -- | -------- | ---- | ---- |
| 2/6 | `parity/numeric_inputs.rs` | `NUMERIC_INPUT_SEED`・`NUMERIC_INPUT_TABLE_SHA256` | 各 1 |
| 2/6 | 同上 | `NumericType`・`ConvertTarget`・`NumericOp`・`NumericGroup`・`NumericRow`・`NumericInputTable` | 各 1 |
| 2/6 | 同上 | `boundary_values`・`numeric_input_table`・`fast_math_sensitive` | 各 1 |
| 2/6 | 同上 | `NumericRow` のメソッド `op`・`input_type`・`group`・`args`・`keep`・`flush`・`double_rounded`・`keep_zero_sign_free`・`flush_zero_sign_free`・`has_nan_operand`・`clamp_bounds_inverted` | 各 1 |
| 2/6 | 同上 | `NumericInputTable` のメソッド `seed`・`rows`・`to_bytes`・`sha256` | 各 1 |
| 2/6 | 同上の module の試験 8 | `sha256_matches_constant`・`two_generations_give_same_bytes`・`boundary_counts_and_inverted_clamp`・`selected_groups_meet_their_conditions`・`conversion_to_normalized_integers`・`flush_reference_removes_subnormals`・`row_flags`・`fast_math_sensitivity` | 各 1 |
| 3/6 | `parity/numeric_compare.rs` | `BitClass`・`NanPropagation`・`FmaRoundingClass`・`BitTally` | 各 1 |
| 3/6 | 同上 | `classify_bits`・`classify_nan_propagation`・`classify_fma_rounding`・`tally_bits` | 各 1 |
| 3/6 | 同上の module の試験 9 | `integer_row_accepts_sign_extended_and_raw_actual`・`tally_error_order`・`coincident_counts_only_equal_references`・`nan_reference_ignores_payload_and_sign`・`zero_sign_is_ignored_only_with_flag`・`row_without_keep_is_none`・`nan_propagation_other_and_none`・`fma_neither_and_non_fma_none`・`tally_filters_and_counts_flush_neither` | 各 1 |
| 4/6 | `tests/parity_numeric_inputs.rs` の試験 6 | 上の「外からの試験」の節の 6 つ | 各 1 |
| 5/6 | 同上の試験 6 | 上の「外からの試験（比べ方）」の節の 6 つ | 各 1 |

### 試験の件数

このブランチの作業木で流した。

| コマンド | passed | failed | ignored |
| -------- | ------ | ------ | ------- |
| `cargo test -p fandhe-silicon-core --features test-support --test parity_numeric_inputs` | 12 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --features test-support --lib parity::numeric_` | 17 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --features test-support --doc parity::numeric_` | 6 | 0 | 0 |

feature なしの `cargo test -p fandhe-silicon-core` は failed 0 で、出力に `parity_numeric_inputs` を含む行は 0。

### 表の行の数と sha256

`numeric_input_table()` の `rows()` を (群, 型) で数えた。

| 群 | f16 | f32 | f64 |
| -- | --- | --- | --- |
| `Boundary` | 7,890 | 7,890 | 7,890 |
| `OutputSubnormal` | 256 | 320 | 320 |
| `FmaRounding` | 64 | 64 | 64 |
| `Conversion` | 0 | 200 | 0 |
| 型の合計 | 8,210 | 8,474 | 8,274 |

総計は 24,958 行。`NUMERIC_INPUT_TABLE_SHA256` の 16 進は `491799477acf3f49c9a82a93a4747161a58c3ac5ee357e29e99a5600e6ca0946`。module の試験 `sha256_matches_constant` が通る。

### `#[ignore]` の数

行頭の `#[ignore` の属性は、3 つのファイル（`parity/numeric_inputs.rs`・`parity/numeric_compare.rs`・`tests/parity_numeric_inputs.rs`）のどれも 0。

### 依存と unsafe の差

各段の squash そのものの差で測った。依存はルートの `Cargo.toml`・`Cargo.lock`・`deps-approved.toml`。4/6 は `crates/core/Cargo.toml` に `[[test]]`・`name`・`required-features`・空行の 4 行を足していて、依存の行は無い。

| 段 | squash | 依存の差 | 変更行の `unsafe` | 変更行の `#[ignore` |
| -- | ------ | -------- | ----------------- | ------------------- |
| 2/6 | `0c9091e4` | 0 行 | 0 | 0 |
| 3/6 | `bccde0ec` | 0 行 | 0 | 0 |
| 4/6 | `c6ce57f4` | 0 行 | 0 | 0 |
| 5/6 | `06df2626` | 0 行 | 0 | 0 |

### CI の run

| 項目 | 値 |
| ---- | -- |
| 5/6 を祖先に持つ main の push の run | `50283090634`（head `bb14752d797dcf805fa3e22cb6416c607dfce572`） |
| 結論 | success |

5/6 の squash 自身の push の run（`50282905243`）の結論は cancelled。

## 完了の条件の確かめ（i32・u32 への変換）

引く対象は `429e90440f872c0b52b8138391242f1b9eec356c`（8/9 の squash）。作業木の 3 つのファイル（`parity/numeric_inputs.rs`・`parity/numeric_compare.rs`・`tests/parity_numeric_inputs.rs`）は、`git diff 429e9044 -- <3 ファイル>` で、この squash との差が 0。

### 名前の所在

`ConvertTarget` の変種は `git grep -nE '^ *I32,$'` と `git grep -nE '^ *U32,$'` で引いた。関数は `git grep -nE '^ *(pub(\([a-z]+\))? )?(const )?(fn|struct|enum) <名前>\b' <コミット> -- <ファイル>` を名前ごとに引いた。

| 段 | ファイル | 名前 | 件数 |
| -- | -------- | ---- | ---- |
| 7/9 | `parity/numeric_inputs.rs` | `ConvertTarget::I32`・`ConvertTarget::U32` | 各 1 |
| 7/9 | 同上の module の試験 | `conversion_to_32_bit_integers` | 1 |
| 8/9 | `tests/parity_numeric_inputs.rs` の試験 5 | `int_conversion_rows_saturate_then_truncate`・`int_conversion_rows_differ_from_cast`・`int_conversion_flush_matches_keep`・`int_conversion_compare_width`・`table_counts_after_int_conversion` | 各 1 |

### 試験の件数

このブランチの作業木で流した。

| コマンド | passed | failed | ignored |
| -------- | ------ | ------ | ------- |
| `cargo test -p fandhe-silicon-core --features test-support --test parity_numeric_inputs` | 17 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --features test-support --lib parity::numeric_` | 18 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --features test-support --doc parity::numeric_` | 6 | 0 | 0 |

### 表の行の数と sha256

`numeric_input_table()` の `rows()` を (群, 型) で数えた値を、試験 `table_counts_after_int_conversion` が assert する。

| 群 | f16 | f32 | f64 |
| -- | --- | --- | --- |
| `Boundary` | 7,890 | 7,890 | 7,890 |
| `OutputSubnormal` | 256 | 320 | 320 |
| `FmaRounding` | 64 | 64 | 64 |
| `Conversion` | 0 | 252 | 0 |
| 型の合計 | 8,210 | 8,526 | 8,274 |

総計は 25,010 行。`NUMERIC_INPUT_TABLE_SHA256` の 16 進は `c64f51f8a83b4b96c7c1fa01077432c30afbc3a15a67ad3a69bfb37a7463910c`。module の試験 `sha256_matches_constant` が通る。

### `#[ignore]` の数

行頭の `#[ignore` の属性は、3 つのファイルのどれも 0。

### 依存と unsafe の差

各段の squash そのものの差（`git show <squash>`）で測った。依存はルートの `Cargo.toml`・`Cargo.lock`・`deps-approved.toml`。

| 段 | squash | 依存の差 | 変更行の `unsafe` | 変更行の `#[ignore` |
| -- | ------ | -------- | ----------------- | ------------------- |
| 7/9 | `281a6bb8` | 0 行 | 0 | 0 |
| 8/9 | `429e9044` | 0 行 | 0 | 0 |

### CI の run

| 項目 | 値 |
| ---- | -- |
| 8/9 を祖先に持つ main の push の run | `50432002954`（head `429e90440f872c0b52b8138391242f1b9eec356c`） |
| 結論 | success |
