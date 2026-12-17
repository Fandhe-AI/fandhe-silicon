# WGSL の受理表の共有の型（TASK-1624）

組み込み関数の受理表が共有する型と、ソースの `enable` の名前の集合の所在と、本リポの現状の事実を置く頁。
private spec 側の記録に従う（ポインタのみ）。

## 所在

- `crates/core/src/wgsl/acceptance.rs`。公開のパスは `fandhe_silicon_core::wgsl`（feature `wgsl`）

## 共有の型

| 型 | 内容 |
| ---- | ---------- |
| `WgslScalar` | 数値型 10 種（`Bool`・`I32`・`U32`・`F32`・`F16`・`F64`・`I16`・`U16`・`I64`・`U64`）。`name()` は WGSL の綴り、`from_name(&str)` は大文字と小文字を区別する完全一致で、表に無い名前は `None` |
| `AccessMode` | `Read`・`Write`・`ReadWrite` |
| `AddressSpace` | 9 種。`Storage(AccessMode)` を含む。`name()` は WGSL の綴りで、`Storage` はアクセスに依らず `storage` |

- どれも `#[non_exhaustive]`。状態を持たず、能力の問合せも受理の判定もしない。`unsafe`・依存・I/O は無い

## `enable` の名前の集合

- `EnabledExtensions::from_unit(&TranslationUnit, source)` は `enable` の名前を集める。`requires` は集めない
- `contains(name)` は完全一致。表に無い名前は偽
- 名前は `enable_features` の表と同じ 14 件。表に無い名前と綴りを引けない名前は集合に入れず、panic しない
- 集めるだけで能力には照らさない。照らすのは `check_language_extensions`

## 試験の入力と期待

所在は `crates/core/src/wgsl/acceptance.rs` の `tests` と、各 doctest。期待はリテラルで書く。

| 試験 | 入力 → 期待 |
| ---- | ---------- |
| 数値型 | 10 個 → 綴り。`from_name` の往復。`""`・`F32`・`f8` → `None` |
| アドレス空間 | 9 種 → 綴り。`Storage` は 3 つのアクセスのどれでも `storage` |
| 表 | 14 の名前が重ならず、全部 `enable_features` で `Some` |
| 1 つずつ | 1 つの名前を宣言 → その名前だけ真 |
| 分けた指示 | `enable f16; enable subgroups;` → `enable f16, subgroups;` と等しい |
| 重なり・未知 | 同じ名前の重なり → 1 回と等しい。未知の名前は偽で、ほかの名前に影響しない |
| 空・別のソース | 空のソース → 既定の集合。解析に使っていないソース → panic せず偽 |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --features wgsl --lib wgsl::acceptance
cargo test -p fandhe-silicon-core --features wgsl --doc wgsl
```
