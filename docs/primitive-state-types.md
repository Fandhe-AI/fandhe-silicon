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

## 外の crate からの試験（3/4）

`crates/core/tests/graphics_primitive_state.rs`（feature `graphics`）。公開のパスだけを使い、`InvalidArgument` は文言の頭も照らす。

| 試験 | 確かめること |
| ---- | ------------ |
| `default_state_values` | `PrimitiveState` の 7 欄と 3 つの列挙の既定の値 |
| `fields_hold_written_values` | 7 欄を書き換えると書いた値と等しく、既定とは等しくない |
| `is_strip_for_every_topology` | 5 つのトポロジーの `is_strip` の値 |
| `strip_format_needs_strip_topology` | トポロジーと形式の 15 組のうち 6 組が `InvalidArgument` |
| `conservative_needs_fill_and_triangles` | `conservative` のとき、トポロジーと塗り方の 15 組のうち 2 組だけが `Ok` |
| `first_broken_rule_is_returned` | 3 つの誤りを 1 つずつ直すと、文言が照らす順に変わる |
| `requirements_for_every_combination` | 3 つの欄の 12 組ごとの鍵の並び |
| `required_level_comes_from_caller` | `required` が、渡した関数の鍵ごとの値と等しい |
| `missing_features_are_reported_in_order` | `check_requirements` に渡すと、足りない最初の鍵が `CapabilityInsufficient` に載り、`actual` は `S0`・`Unsupported` のまま |
| `strip_index_format_must_match` | トポロジーと 2 つの形式の 30 組のうち 8 組が `InvalidArgument` |
| `values_are_distinct` | 4 つの列挙の値の数（5・2・2・3）と、`_` の腕つきの `match` |

```text
cargo test -p fandhe-silicon-core --features graphics --test graphics_primitive_state
```
