# 複素数の値の型・並び・ホストのバイト列との変換の所在（TASK-2742）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-2742。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| 実装 | `crates/core/src/complex.rs` |
| 公開のパス | `fandhe_silicon_core::complex::{Complex32, Complex64, ComplexBinary16, ComplexBfloat16}` |
| feature の条件 | なし |
| 区分と演算の種類の公開のパス | `fandhe_silicon_core::complex::{ComplexClass, ComplexOp}`（条件なし） |
| 参照の実装 | `crates/core/src/parity/complex_reference.rs` |
| 参照の公開のパス | `fandhe_silicon_core::parity::complex_reference`（feature `test-support`） |

## 値の型と並び（1/6）

| 型 | 成分の型 | `BYTE_SIZE` |
| -- | -------- | ----------- |
| `ComplexBinary16` | `u16`（binary16 のビット列） | 4 |
| `ComplexBfloat16` | `u16`（bfloat16 のビット列） | 4 |
| `Complex32` | `f32` | 8 |
| `Complex64` | `f64` | 16 |

- 欄は `re`（実部）・`im`（虚部）で、どちらも公開。型は `Debug`・`Clone`・`Copy`・`Default` を実装し、`PartialEq` は実装しない。
- 直列化したバイト列（`to_le_bytes`・`from_le_bytes`・`slice_to_le_bytes`・`slice_from_le_bytes`）の並びは実部、虚部の順で、各成分はリトルエンディアン。構造体自体のメモリ配置（`repr`）は保証しない。
- `to_le_bytes` は 1 要素を `[u8; BYTE_SIZE]` へ、`from_le_bytes` はその逆（前半が実部、後半が虚部）。
- `slice_to_le_bytes` は要素の列を並べたバイト列を返す。
- `slice_from_le_bytes` は長さが `BYTE_SIZE` の倍数でない入力に `ContractError::InvalidArgument` を返し、空の入力には空の列を返す。

## 用途の区分の名前と符号反転・共役・取り出しと組み立ての参照（2/6）

- `ComplexOp::class` は演算の種類を `ComplexClass`（`Core`・`Compare`・`Math`）へ写す。`Read`・`Write`・`Real`・`Imag`・`FromParts` は `Core`、`Eq`・`Ne` は `Compare`、`Add`・`Sub`・`Mul`・`Div`・`Neg`・`Conj`・`Abs` は `Math`。どちらの列挙も `#[non_exhaustive]`。
- `f32_to_bfloat16_bits` は f32 を最近接偶数で 1 回丸め、`bfloat16_bits_to_f32` は下位 16 bit を 0 にして広げる。NaN は NaN のまま、無限大は無限大のまま。bfloat16 の全 65536 パターンが往復でビット一致する。
- `negate` は両成分、`conjugate` は虚部の符号のビットだけを整数演算で反転する。`real_parts`・`imag_parts` は成分をそのまま取り出し、`from_parts` は実部の列と虚部の列から成分をそのまま置いた列を返す。どれも 4 精度に使え（`ComplexElement`）、要素数 0 の入力は空の列を返す。
- `from_parts` は 2 つの列の長さが違うと確保の前に `ReferenceError::LengthMismatch`（`input` は `"im"`）を返す。出力の確保に失敗したときは `ReferenceError::AllocationFailed` を返し、panic しない。

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --lib complex
cargo test -p fandhe-silicon-core --doc complex
cargo test -p fandhe-silicon-core --features test-support --lib parity::complex_reference
cargo test -p fandhe-silicon-core --features test-support --doc complex
```

## 段の表

| 段 | Issue | 内容 |
| -- | ----- | ---- |
| 1/6 | #9213 | 値の型と並び・ホストのバイト列との変換 |
| 2/6 | #9214 | 用途の区分の名前・bfloat16 の変換・符号反転と共役・取り出しと組み立ての参照 |
