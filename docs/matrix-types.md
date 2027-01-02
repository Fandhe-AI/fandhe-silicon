# 行列とベクトルの記述子と範囲の検査の所在（TASK-2754）

行列とベクトルをバッファの上の範囲として表す型と、範囲と写しの引数を照らす純粋関数の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-2754。ポインタのみ）。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| 型と記述子 | `crates/core/src/matrix.rs` の `MatrixElementType`・`MatrixDescriptor`・`VectorDescriptor`・`MatrixRegion` |
| 写しの検査 | `crates/core/src/matrix/copy_check.rs` の `MatrixCopySide`・`validate_matrix_copy` |
| 公開のパス | `fandhe_silicon_core::matrix`（feature の条件なし） |

どの口も値を返すか引数を照らすだけで、device に触れず、写しを行わない。断るときは `ContractError::InvalidArgument` を返す。

## 記述子

- 要素の型は、8・16・32 ビットの符号つきと符号なしの整数、`Float16`、`Float32`。`MatrixElementType` は `#[non_exhaustive]`。
- `MatrixDescriptor` は行数・列数・行の間隔・行列の数・行列の間隔・要素の型を持つ。`VectorDescriptor` は長さ・数・間隔・要素の型を持つ。間隔はバイト。
- 欄は非公開で、`new` の検査を通った値だけが作れる。
- 行数・列数・行列の数（ベクトルは長さ・数）の 0 を断る。
- 行の間隔が要素の大きさの倍数でないか、1 行が収まらなければ断る。ベクトルの間隔は数が 1 でも同じに見る。
- 行列が 2 つ以上なら、行列の間隔が行の間隔の倍数でないか、行の間隔と行数の積より小さければ断る。行列が 1 つなら行列の間隔は見ない。
- `byte_len` は先頭から最後の要素の終わりまでのバイト数。計算は `checked_*` と `StridedRegion::end_bytes` で行い、あふれは断る。
- `validate_range` は、終わりが確保長ちょうどなら通し、超えれば断る。offset の整列は見ない。

## 写しの検査

`validate_matrix_copy` は次の順に照らす。

1. 行数と列数が 1 以上。
2. 元と先の要素の型が同じ。
3. 元、先の順に、行列の並びがバッファに収まる・番号が行列の数より小さい・転置した側の起点が 0・範囲が行列に収まる（転置した側は行数と列数を入れ替える）。
4. 同じバッファなら、両側の触る最初の要素から最後の要素の終わりまでの範囲が重ならない（接するだけなら通す）。

同じバッファかは世代・識別子・device の識別子で見る。用途と払い出し元の device は見ない。
確保長は `BufferHandle::size` と照らす。この値は範囲の検査の正ではない。

## 試験

| 試験 | 件数 | 照らす内容 |
| ---- | ---- | ---------- |
| `crates/core/tests/matrix_descriptor.rs` | 10 | 要素の大きさ・確保長の境界・0 の欄・間隔の条件・あふれ・小さい形の総当たりと 1 要素ずつの数えの一致 |
| `crates/core/tests/matrix_copy_check.rs` | 7 | 通る形・型の違い・範囲の超え・確保長の不足・重なり・バッファの区別・小さい行列の総当たりと 1 要素ずつの数えの一致 |

## 確かめ方

```bash
cargo test -p fandhe-silicon-core --test matrix_descriptor --test matrix_copy_check
cargo test -p fandhe-silicon-core --doc -- matrix
```
