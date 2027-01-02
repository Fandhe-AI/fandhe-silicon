# 行列とベクトルの記述子・範囲の検査・写しの操作の所在（TASK-2754）

行列とベクトルをバッファの上の範囲として表す型と、範囲と写しの引数を照らす純粋関数、写しを記録する口と記録に結び付けた一時の値の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-2754。ポインタのみ）。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| 型と記述子 | `crates/core/src/matrix.rs` の `MatrixElementType`・`MatrixDescriptor`・`VectorDescriptor`・`MatrixRegion` |
| 写しの検査 | `crates/core/src/matrix/copy_check.rs` の `MatrixCopySide`・`validate_matrix_copy` |
| 写しの操作と一時の値 | `crates/core/src/matrix/ops.rs` の `MatrixOps`・`MatrixSection`・`TemporaryMatrix`・`TemporaryVector`・`MatrixOperand`・`MatrixOperandSide` |
| device の口 | `Device::matrices`（既定は `None`） |
| 試験用の device の実装 | `crates/core/src/stub_device/matrix.rs` |
| 公開のパス | `fandhe_silicon_core::matrix`（feature の条件なし） |

記述子と写しの検査の口は、値を返すか引数を照らすだけで、device に触れず、写しを行わない。断るときは `ContractError::InvalidArgument` を返す。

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

同じバッファかは、2 つのハンドルの世代・識別子・device の識別子が一致するかで見る。
`validate_matrix_copy` は device を受け取らないので、ハンドルが写しを行う device の払い出したものかは照らさない（写しを積む側が照らす）。用途も照らさない。
確保長は `BufferHandle::size` と照らす。この値は範囲の検査の正ではない。

## 写しの操作と一時の値

- `Device::matrices` を上書きするのは、試験用の `StubDevice` と、中の device の口を渡す包み（`ScopedDevice`・`ValidationLayer`・`SharedDevice`・`SharedMetalDevice`・`CallProbe`）。Metal・Vulkan・CUDA・GL の device は `None` を返す。
- `MatrixOps` の操作の method は、上書きしなければ記録先に何も足さずに `Unsupported` を返す。
- `MatrixSection` は記録先を可変で借りる。一時の値は区間を借りるので、区間が終わった後と投入の後に使う形はコンパイルできない（`compile_fail` の doctest）。
- 一時の値は番号と記述子だけを持ち、バッファのハンドルを持たない。
- 区間は、別の記録の一時の値を口へ渡す前に `InvalidArgument` で断る。
- `StubDevice` は記録の時に引数を照らし、投入の時に CPU で写す。断った写しは記録先にも写し先にも何も足さない。
- `StubDevice` の一時の記憶は `allocate_transient` で確保し、投入を登録した後か、記録を投入せずに捨てたとき（投入の失敗を含む）に手放す。
- `StubDevice` は、写しが参照するバッファが投入の前に解放されていれば、投入を `InvalidArgument` で断る。写し元が書き込み用のビューを貸したことがあるバッファなら、`Unsupported` で断る。

## 試験

| 試験 | 件数 | 照らす内容 |
| ---- | ---- | ---------- |
| `crates/core/tests/matrix_descriptor.rs` | 10 | 要素の大きさ・確保長の境界・0 の欄・間隔の条件・あふれ・小さい形の総当たりと 1 要素ずつの数えの一致 |
| `crates/core/tests/matrix_copy_check.rs` | 7 | 通る形・型の違い・範囲の超え・確保長の不足・重なり・バッファの区別・小さい行列の総当たりと 1 要素ずつの数えの一致 |
| `crates/core/tests/matrix_ops_stub.rs` | 9 | そのままの device と 2 つの包みでの写しの結果・一時の行列を経る写し・手放しが 1 回ずつであることの数・断りで何も足さないこと・別の記録の一時の値・書き込み用のビューを貸した写し元・上限・口の有無・既定の断り |

## 確かめ方

```bash
cargo test -p fandhe-silicon-core --test matrix_descriptor --test matrix_copy_check
cargo test -p fandhe-silicon-core --features test-support --test matrix_ops_stub
cargo test -p fandhe-silicon-core --doc -- matrix
```
