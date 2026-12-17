# ラスタライズの状態の型と検査の関数（TASK-2221）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-2221。

## 所在

- 実装: `crates/core/src/graphics/primitive_state.rs`
- 公開のパス: `fandhe_silicon_core::graphics::…`（feature `graphics` の裏。`graphics` モジュールは [graphics-types.md](graphics-types.md)）

## 型と検査の関数

### 型

| 型 | 値・欄 | 既定 |
| -- | ------ | ---- |
| `PrimitiveTopology` | `PointList`・`LineList`・`LineStrip`・`TriangleList`・`TriangleStrip` | `TriangleList` |
| `FrontFace` | `Ccw`・`Cw` | `Ccw` |
| `Face` | `Front`・`Back` | なし |
| `PolygonMode` | `Fill`・`Line`・`Point` | `Fill` |
| `PrimitiveState` | `topology`・`strip_index_format`（`Option<IndexFormat>`）・`front_face`・`cull_mode`（`Option<Face>`）・`unclipped_depth`・`polygon_mode`・`conservative`（すべて公開） | 各欄の既定（`Option` は `None`、`bool` は `false`） |

列挙と `PrimitiveState` は `#[non_exhaustive]`。derive は `Debug`・`Clone`・`Copy`・`PartialEq`・`Eq`・`Hash`（`Default` は上の表の既定がある型だけ）。
`PrimitiveTopology::is_strip` は `LineStrip`・`TriangleStrip` のときだけ `true`。

### 関数

| 関数 | 動き |
| ---- | ---- |
| `check_primitive_state(&PrimitiveState)` | 次の順に照らし、最初の 1 件を `InvalidArgument` で返す。(1) `strip_index_format` が `Some` で strip でない、(2) `conservative` で `polygon_mode` が `Fill` でない、(3) `conservative` で三角形のトポロジーでない。どれにも当たらなければ `Ok(())` |
| `primitive_requirements(&PrimitiveState, fn(FeatureId) -> CapabilityLevel)` | `unclipped_depth`、`polygon_mode` が `Line`／`Point`、`conservative` の順に `Requirement` を積む。`required` は渡した関数の値。1 つも無ければ空。組の誤りは照らさない |
| `check_strip_index_format(topology, strip_index_format, index_buffer_format)` | strip のトポロジーで `Some(index_buffer_format)` と一致しなければ（`None` を含む）`InvalidArgument`。strip でなければ `Ok(())` |

### 確かめ方

```text
cargo test -p fandhe-silicon-core --features graphics --lib graphics::primitive_state
cargo test -p fandhe-silicon-core --features graphics --doc graphics::primitive_state
```
