# 複素数の値の型・並び・ホストのバイト列との変換の所在（TASK-2742）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-2742。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| 実装 | `crates/core/src/complex.rs` |
| 公開のパス | `fandhe_silicon_core::complex::{Complex32, Complex64, ComplexBinary16, ComplexBfloat16}` |
| feature の条件 | なし |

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

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --lib complex
cargo test -p fandhe-silicon-core --doc complex
```

## 段の表

| 段 | Issue | 内容 |
| -- | ----- | ---- |
| 1/6 | #9213 | 値の型と並び・ホストのバイト列との変換 |
