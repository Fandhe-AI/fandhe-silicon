# 頂点バッファの配置の型と検査の関数（TASK-2211）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-2211。

## 所在

- 実装: `crates/core/src/graphics/vertex_layout.rs`
- 公開のパス: `fandhe_silicon_core::graphics::{VertexStepMode, VertexAttribute, VertexBufferLayout, VertexInputLimits, VertexStep, VERTEX_STRIDE_ALIGNMENT, validate_vertex_buffers}`（feature `graphics` の裏。`graphics` モジュールは [graphics-types.md](graphics-types.md)、属性の形式 `VertexFormat` は [vertex-format-types.md](vertex-format-types.md)）
- 呼ぶ所: 試験だけ（`grep -rn 'validate_vertex_buffers' crates`）

## 型

| 型 | 中身 |
| -- | ---- |
| `VertexStepMode` | `Vertex`（既定）・`Instance` の列挙。`#[non_exhaustive]` |
| `VertexAttribute` | `format`（`VertexFormat`）・`offset`（`u64`）・`shader_location`（`u32`） |
| `VertexBufferLayout<'a>` | `array_stride`（`u64`）・`step_mode`・`attributes`（`&'a [VertexAttribute]`） |
| `VertexInputLimits` | `max_vertex_buffers`（`u32`）・`max_vertex_attributes`（`u32`）・`max_array_stride`（`Option<u64>`。`None` は上限なし） |
| `VertexStep` | `stride`（`u64`）・`last_stride`（`u64`）・`step_mode` |

4 つの構造体は、欄が全部公開で、外の crate から構造体式で作れる。`Default` は `VertexStepMode` だけにある。

## 検査の関数

`validate_vertex_buffers(buffers, limits)` は状態を持たない純粋関数。`buffers` の位置がスロットの番号で、`None` は空きのスロット。

次の順に、1 つの規則を全部のスロットで照らしてから次へ進み、最初に外れた 1 件を `InvalidArgument` で返す。

| 順 | 通る条件 | 外れたときの文言の頭 |
| -- | -------- | -------------------- |
| 1 | 並びの長さ（空きのスロットを含む）が `max_vertex_buffers` 以下 | `vertex buffer count` |
| 2 | `array_stride` が 0 か 4 の倍数で、`max_array_stride` 以下 | `vertex buffer array_stride is not aligned`・`vertex buffer array_stride exceeds the limit` |
| 3 | `offset` が、形式のバイト長と 4 の小さいほうの倍数 | `vertex attribute offset is not aligned` |
| 4 | `offset` とバイト長の和があふれず、`array_stride` 以下（`array_stride` が 0 なら `max_array_stride` 以下） | `vertex attribute does not fit in` |
| 5 | `shader_location` が `max_vertex_attributes` より小さい | `vertex attribute location is out of range` |
| 6 | `shader_location` が、全部のスロットを通して重ならない | `vertex attribute location is used more than once` |

- 属性の合計が `max_vertex_attributes` を超える並びは、5 か 6 のどちらかに必ず外れる
- 通ると、`buffers` と同じ長さの並びを返す。空きのスロットは `None`、ほかは `stride`・`step_mode` が配置の値、`last_stride` が属性の終わり（`offset` とバイト長の和）の最大（属性が無ければ 0）の `VertexStep`

## 外の crate からの試験

`crates/core/tests/graphics_vertex_layout.rs`（feature `graphics`）。公開のパスだけを使い、`InvalidArgument` は文言の頭も照らす。

| 試験 | 確かめること |
| ---- | ------------ |
| `step_mode_defaults_to_vertex` | 既定が `Vertex` |
| `accepted_layouts_return_one_step_per_slot` | 空き・`array_stride` 0・属性なしを含む並びで、返す値がスロットごとに表と等しい。配置を `const` で書ける |
| `slot_count_includes_empty_slots` | 空きだけの並びでも、長さが上限を超えると拒む |
| `stride_must_be_a_multiple_of_four_within_the_limit` | `array_stride` 0〜64 の全部の値と、上限の境、上限なし |
| `offset_alignment_follows_the_format_size_up_to_four` | 45 の形式の全部で、`offset` 0〜8 の受け入れと拒否 |
| `attributes_must_end_within_the_stride` | 属性の終わりが `array_stride` ちょうどなら通り、超えると拒む |
| `zero_stride_bounds_attributes_by_the_stride_limit` | `array_stride` が 0 のとき、`max_array_stride` を境にする |
| `an_overflowing_attribute_end_is_refused` | `offset` とバイト長の和が `u64` であふれると拒む |
| `locations_are_below_the_limit_and_unique_across_slots` | 番号の上限の境と、同じスロット・別のスロットの重なり |
| `more_attributes_than_the_limit_are_always_refused` | 属性の合計が上限ちょうどなら通り、超えると必ず拒む |
| `rules_are_checked_in_order_over_every_slot` | 複数の規則に外れるとき、表の順の最初の 1 件を返す |

```text
cargo test -p fandhe-silicon-core --features graphics --lib graphics::vertex_layout
cargo test -p fandhe-silicon-core --features graphics --doc graphics::vertex_layout
cargo test -p fandhe-silicon-core --features graphics --test graphics_vertex_layout
```

## 完了の条件の確かめ（2/2）

引く対象は、1/2 の squash `2741c257c4d29de3832a202484d5112558b84989`。件数は `cargo test` の出力の件数。

### 試験の件数

| コマンド | passed | failed | ignored |
| -------- | ------ | ------ | ------- |
| `cargo test -p fandhe-silicon-core --features graphics --lib graphics::vertex_layout` | 1 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --features graphics --doc graphics::vertex_layout` | 3（通常 2 + `compile_fail` 1） | 0 | 0 |
| `cargo test -p fandhe-silicon-core --features graphics --test graphics_vertex_layout` | 11 | 0 | 0 |

「外の crate からの試験」の表の 11 の名前は、3 つ目のコマンドの出力にすべてあり、どれも ok。

### feature なしの実行

`cargo test -p fandhe-silicon-core`（feature なし）の終了コードは 0 で、出力で `graphics_vertex_layout` を検索した件数は 0。この試験のファイルは流れない（`[[test]]` に `required-features = ["graphics"]` がある）。

### `make public-api-check`

終了コードは 0。最後の行は `ok: 10 public API document(s) checked` で始まる。

### 依存と unsafe の差

1/2 の squash そのものの差（`c^..c`）で測った。`crates/core/Cargo.toml` の差は `[[test]]` の 1 項目（`name = "graphics_vertex_layout"`・`required-features = ["graphics"]`）だけで、依存の行ではない。

| 段 | squash | 依存の差（ルートの `Cargo.toml`・`Cargo.lock`・`deps-approved.toml`） | `crates` の変更行のうち `unsafe` を含む行 | 同じく `#[ignore` を含む行 |
| -- | ------ | ------------------------------------------------------------------ | ------------------------------------------ | -------------------------- |
| 1/2 | `2741c257` | 0 行 | 0 | 0 |

### CI の run

| 項目 | 値 |
| ---- | -- |
| 1/2 の squash を祖先に持つ main の push の run | `51576240420` |
| run の head | `2741c257c4d29de3832a202484d5112558b84989` |
| 結論 | success |
