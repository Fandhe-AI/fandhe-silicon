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
