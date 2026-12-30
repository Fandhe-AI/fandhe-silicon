# 頂点形式の値の CPU の参照（TASK-2212）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-2212。

## 所在

- 実装: `crates/core/src/parity/vertex_reference.rs`
- 公開のパス: `fandhe_silicon_core::parity::vertex_reference::{VertexValue, reference_vertex_value}`（feature `test-support` と `graphics` の両方があるときだけ）
- 試験: `crates/core/tests/parity_vertex_reference.rs`
- 使う型: `VertexFormat` は [vertex-format-types](vertex-format-types.md)、`parity` の全体は [parity-tool](parity-tool.md)

## 公開の名前

| 名前 | 内容 |
| ---- | ---- |
| `VertexValue` | 参照が返す値。`U32(Vec<u32>)`・`I32(Vec<i32>)`・`F32(Vec<f32>)` |
| `reference_vertex_value(format, bytes)` | 1 頂点ぶんのバイト列を `format` として読み、`Result<VertexValue, ContractError>` を返す |

## 動き

多バイトの成分はリトルエンディアンで読む。返す値の型と成分の数は `format.shader_input()` と一致する。

| 形式 | 返す値 |
| ---- | ------ |
| `Uint8`・`Uint16`・`Uint32` の系 | `U32`。値を保って 32 ビットへ広げる |
| `Sint8`・`Sint16`・`Sint32` の系 | `I32`。符号を保って 32 ビットへ広げる |
| `Unorm8`・`Unorm16` の系 | `F32`。型の最大値で割る |
| `Snorm8`・`Snorm16` の系 | `F32`。型の最大値で割り、下限は -1.0 |
| `Float16` の系 | `F32`。`f32` へ広げる |
| `Float32` の系 | `F32`。ビットのまま |
| `Unorm10_10_10_2` | `F32`。1 語の下位から x・y・z（各 10 ビット、1023 で割る）と w（2 ビット、3 で割る） |
| `Unorm8x4Bgra` | `F32`。B・G・R・A の並びのバイトを R・G・B・A の順で返す。各 255 で割る |

次の入力は `Err(ContractError::InvalidArgument)` になる。

- `bytes` の長さが `format.byte_size()` と違う
- `Float64` の系の 4 値

## 外の crate からの試験

`crates/core/tests/parity_vertex_reference.rs`。公開のパスだけを使う。

| 試験 | 確かめること |
| ---- | ------------ |
| `unsigned_integers_keep_their_values_in_component_order` | 符号なし整数の端の値と中間の値が、成分の順に保たれる |
| `signed_integers_keep_their_values_in_component_order` | 符号つき整数の端の値と中間の値が、成分の順に保たれる |
| `integer_tests_cover_every_integer_format` | 上の 2 つの試験の形式が、整数をシェーダーへ渡す形式の全部である |
| `unsigned_normalized_formats_map_to_zero_through_one` | 符号なしの正規化の端の値と中間の値 |
| `signed_normalized_formats_map_to_minus_one_through_one` | 符号つきの正規化の端の値と中間の値。型の最小値とその 1 つ上は、どちらも -1.0 |
| `half_float_formats_are_widened_bit_exactly` | `Float16` の系を広げた結果がビットで一致する。符号つきの零・非正規化数・無限大・NaN を含む |
| `single_float_formats_keep_their_bits` | `Float32` の系がビットを保つ。符号つきの零・非正規化数・無限大・NaN を含む |
| `packed_10_10_10_2_fields_are_independent` | `Unorm10_10_10_2` の 4 つの欄が互いに独立 |
| `bgra_bytes_are_independent_and_returned_in_rgba_order` | `Unorm8x4Bgra` の 4 バイトが独立で、R・G・B・A の順で返る |
| `every_format_matches_its_shader_input_or_is_rejected` | `VertexFormat::ALL` の全 45 値のうち、41 値は `shader_input()` どおりの型と成分の数を返し、残る `Float64` の系の 4 値は拒む |
| `wrong_lengths_are_rejected_for_every_format` | 全部の形式で、長さが 0・1 少ない・1 多い入力を拒む |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --features test-support,graphics --test parity_vertex_reference
cargo test -p fandhe-silicon-core --features test-support,graphics --lib parity::vertex_reference
cargo test -p fandhe-silicon-core --features test-support,graphics --doc parity::vertex_reference
make public-api-check
```

## 確かめ（6/6）

対象は次の 4 つの squash。試験と `make public-api-check` は、5/6 の squash の版で流した。

| 段 | squash |
| -- | ------ |
| 2/6 | `608388f00ffb4b2b3d63083153a1b3bdfea46436` |
| 3/6 | `9a86253ffb855c8b7141fabd0a2d672ca77b1f74` |
| 4/6 | `43488e5c82741c82cb2d6d2fa2e10e9ae08c6332` |
| 5/6 | `74f8f17f89e55907212489c926e11f87d165262b` |

### 試験の件数

| コマンド | 終了コード | passed | failed | ignored |
| -------- | ---------- | ------ | ------ | ------- |
| `cargo test -p fandhe-silicon-core --features test-support,graphics --test parity_vertex_reference` | 0 | 11 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --features test-support,graphics --lib parity::vertex_reference` | 0 | 11 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --features test-support,graphics --doc parity::vertex_reference` | 0 | 1 | 0 | 0 |

「外の crate からの試験」の表の 11 の名前は、すべて 1 つ目のコマンドの出力にあり、`ok`。

### `make public-api-check`

終了コードは 0。最後の行は `ok: 10 public API document(s) checked` で始まる。

### 依存と unsafe の差

各段の squash そのものの差（`c^..c`）で測った。4/6 が `crates/core/Cargo.toml` に足したのは `[[test]]` の 1 項目（`name = "parity_vertex_reference"`・`required-features = ["test-support", "graphics"]`）だけで、依存の行ではない。

| 段 | 依存の差（ルートの `Cargo.toml`・`Cargo.lock`・`deps-approved.toml`） | `crates` の変更行のうち `unsafe` を含む行 | 同じく `#[ignore` を含む行 |
| -- | ------------------------------------------------------------------ | ------------------------------------------ | -------------------------- |
| 2/6 | 0 行 | 0 | 0 |
| 3/6 | 0 行 | 0 | 0 |
| 4/6 | 0 行 | 0 | 0 |
| 5/6 | 0 行 | 0 | 0 |

### 品質の検査

5/6 の squash の版に、本書と索引の変更を足した状態で流した。

| コマンド | 終了コード |
| -------- | ---------- |
| `make check` | 0 |
| `make verify` | 0 |
| `make deny` | 0 |
| `make build-profiles` | 0 |
