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

複素数の演算（TASK-2803）で使う物と CUDA の同梱のカーネルの作り方は [complex-ops](complex-ops.md)。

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

## 比較と加減乗除・絶対値の参照（3/6）

- `equal`・`not_equal` は実部どうしと虚部どうしを IEEE の意味で比べた真偽の列（`Vec<bool>`）を返す。NaN の成分を含めば `equal` は偽、`+0` と `-0` は等しい。`not_equal` は `equal` の否定。
- `add`・`subtract`・`multiply`・`divide` は要素ごとの結果の列（`Vec<T>`）、`abs` は同じ精度の実数の列（`Vec<T::Real>`）を返す。どれも 4 精度に使える（`ComplexArithmetic`）。
- `Complex32` は f32、`Complex64` は f64 で計算する。16 bit の 2 型は成分を f32 へ広げて計算し、格納のときに 1 回だけ丸める。積と和は別々に計算し、積和をまとめない。
- `divide` は `|c| >= |d|` かどうかで 2 通りに分け、除数が 0 でも失敗にせず式どおりの値（NaN を含みうる）を返す。
- `abs` は、両成分が 0 なら `+0`、無限大を含めば `+∞`、そうでなく NaN を含めば NaN を返す。それ以外は大きいほうの成分で割ってから計算するので、`1e30+1e30i` のような値でもあふれない。
- 二項の関数は 2 つの列の長さが違うと確保の前に `ReferenceError::LengthMismatch`（`input` は `"b"`）を返す。要素数 0 の入力は空の列を返し、確保に失敗したときは `ReferenceError::AllocationFailed` を返す。

## 書いて読み戻した値と取り出しの一致の試験（4/6）

- 4 型それぞれで、有限の値・`+0`・`-0`・`±∞`・payload つきの NaN・最小の非正規化数・最大有限値を実部・虚部の両方の位置に置いた列を使い、成分をビット列で比べる（許容は使わない）。
- 往復の試験は、`BYTE_SIZE` が 4・4・8・16 であること、`to_le_bytes` が実部・虚部の順のリトルエンディアンであること、`from_le_bytes`・`slice_to_le_bytes`・`slice_from_le_bytes` で読み戻した成分が全部一致することを確かめる。長さが倍数でないバイト列は `InvalidArgument`、空は空の列を返す。
- 取り出しの試験は、`real_parts`・`imag_parts` が元の成分とビット一致し、`from_parts` がその逆になること、実数の列から作って取り出すと元に戻ること、要素数 0 は空を返し、長さ違いは `ReferenceError::LengthMismatch`（`input` は `"im"`）を返すことを確かめる。

## 比較と数学の演算の試験（5/6）

- 比較は、同じ値・実部だけ違う・虚部だけ違う・`+0` と `-0`・NaN（実部・虚部・両方）・`±∞` の表で `equal` の結果を確かめ、全行で `not_equal` が否定になることと、16 bit の 2 型の結果が f32 と同じことを確かめる。
- 加算・減算・乗算・除算は、4 型それぞれで手で計算した値とビット一致させる。除算は `|c| >= |d|` の側と `|c| < |d|` の側を 1 入力ずつ使う。
- 16 bit の 2 型は、広げた f32 で計算して 1 回だけ丸めた値と一致し、積を一度丸めてから引いた値とは異なる入力を使う。
- 符号反転と共役は、`-0`・NaN・最小の非正規化数を含む列で、符号のビットだけが反転することを確かめる。除数が 0 の除算は panic せず NaN を返す。
- 絶対値は、`3+4i`・0・無限大・NaN と、二乗するとあふれる大きさの値（`Complex32`・`Complex64`）を確かめる。二項の関数は長さ違いで `ReferenceError::LengthMismatch`（`input` は `"b"`）を返し、空の入力は空を返す。

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --lib complex
cargo test -p fandhe-silicon-core --doc complex
cargo test -p fandhe-silicon-core --features test-support --lib parity::complex_reference
cargo test -p fandhe-silicon-core --features test-support --doc complex
cargo test -p fandhe-silicon-core --features test-support --test complex_bytes
cargo test -p fandhe-silicon-core --features test-support --test complex_reference
```

## 公開 API の検査と完了の条件の確かめ（6/6）

6/6（#9218）の時点で本リポで観測できた事実だけを記録する（ポインタ: `docs/spec/05-tasks.md` の TASK-2742）。GPU の実機なしで実行した。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 型と区分の名前が条件なしで公開されている | `grep -n 'pub mod complex' crates/core/src/lib.rs`・`cargo check -p fandhe-silicon-core` | `lib.rs:60`・終了コード 0 |
| 2 | CPU 参照が `test-support` の裏に公開されている | `grep -n complex_reference crates/core/src/parity.rs`・`cargo check -p fandhe-silicon-core --features test-support` | `parity.rs:11`・終了コード 0 |
| 3 | 試験の宣言の数 | `grep -c '#\[test\]'` | `complex.rs` 2・`parity/complex_reference.rs` 8・`tests/complex_bytes.rs` 3・`tests/complex_reference.rs` 6 |
| 4 | 書いて読み戻した値と取り出しの一致の試験 | `cargo test -p fandhe-silicon-core --features test-support --test complex_bytes` | `complex_bytes_round_trip`・`complex_slice_bytes_length_cases`・`complex_parts_extract_exactly` の 3 本が passed |
| 5 | 比較と数学の演算の試験 | `cargo test -p fandhe-silicon-core --features test-support --test complex_reference` | `complex_equality_cases`・`complex_math_cases`・`complex_narrow_types_round_once`・`complex_negate_conjugate_bits`・`complex_divide_by_zero_does_not_panic`・`complex_abs_special_cases` の 6 本が passed |
| 6 | crate の中の試験と doctest | `--lib complex`・`--features test-support --lib parity::complex_reference`・`--doc complex`・`--features test-support --doc complex` | 2 passed・8 passed・23 passed・39 passed（failed は全部 0） |
| 7 | 公開 API の検査 | `make public-api-check`・`make public-name-check`・`make public-api-webgpu-check`・`make public-api-sdk-check`・`make core-deps-check`・`make doctest-error-code-check` | 終了コードはいずれも 0。`record:` の行は `public_items_total=21221`（wgpu 系の参照 0）・`public_items_total=18516 name_hits_total=0 source_hits_total=0 field_hits_total=0`・`public_items_total=4726 blocking_wait_names_total=0 pipeline_input_violations_total=0`・`sdk_type_refs_total=0 sdk_other_refs_total=0`・`unexpected=0 missing=0 forward_violations=0`。`doctest-error-code-check` は `doctest error codes ok` |
| 8 | 依存 0・unsafe 0 | `Cargo.lock`・`deps-approved.toml` の差・`grep -c unsafe`・`grep -n forbid crates/core/src/lib.rs`・`cargo tree -p fandhe-silicon-core -e normal --depth 1` | 2 つのファイルの差は 0 行。`complex.rs`・`parity/complex_reference.rs`・2 つの試験のファイルの `unsafe` は 0。`lib.rs:51` に `#![forbid(unsafe_code)]`。`cargo tree` は 1 行（`fandhe-silicon-core` だけ） |
| 9 | crate 全体の試験 | `cargo test -p fandhe-silicon-core --features test-support` | 合計 1911 passed・0 failed・7 ignored・終了コード 0 |

品質ゲートの終了コード: `make check`・`make verify`・`make deny`・`make deps-check`・`make build-profiles`・`make wasm-verify` はいずれも 0。

完了の条件の正は private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-2742）。確かめた base は `94d63089295886a2edd991e18d27a531be4da230`。

### 再実行の契機

- `crates/core/src/complex.rs`・`crates/core/src/parity/complex_reference.rs`・`crates/core/tests/complex_bytes.rs`・`crates/core/tests/complex_reference.rs` を変えたとき。
- 公開 API の検査のスクリプトを変えたとき。

## 段の表

| 段 | Issue | 内容 |
| -- | ----- | ---- |
| 1/6 | #9213 | 値の型と並び・ホストのバイト列との変換 |
| 2/6 | #9214 | 用途の区分の名前・bfloat16 の変換・符号反転と共役・取り出しと組み立ての参照 |
| 3/6 | #9215 | 比較と加減乗除・絶対値の参照 |
| 4/6 | #9216 | 書いて読み戻した値と取り出しの一致の試験 |
| 5/6 | #9217 | 比較と数学の演算の試験 |
| 6/6 | #9218 | 公開 API の検査と完了の条件の確かめ（本頁の 6/6 の節） |
