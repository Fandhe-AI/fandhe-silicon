# 描画パイプラインの記述子の型と検査の関数（TASK-2260）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。TASK-2260。

## 所在

- 型の実装: `crates/core/src/graphics/render_pipeline_desc.rs`
- 検査の関数の実装: `crates/core/src/graphics/render_pipeline_check.rs`
- 外の crate からの試験: `crates/core/tests/graphics_render_pipeline_desc.rs`
- 公開のパス: `fandhe_silicon_core::graphics::{ShaderModuleSource, VertexState, FragmentState, TaskState, MeshState, RenderPipelineDescriptor, MeshPipelineDescriptor, ShaderEntryStage, ShaderEntry, select_shader_entry, check_color_target_formats, check_color_formats_match, check_pipeline_outputs}`（feature `graphics` の裏。`graphics` モジュールは [graphics-types.md](graphics-types.md)）

## 型

値は検査せずに保持する。

| 型 | 中身 |
| -- | ---- |
| `ShaderModuleSource<'a>` | シェーダーの成果物。variant は `PipelineInput` の variant と 1 対 1 で、欄の意味は同じ。入口の名前は持たない（[pipeline-input-kinds.md](pipeline-input-kinds.md)） |
| `VertexState<'a>` | `module`・`entry_point`・`buffers`。`new(module)` は `entry_point` が `None`、`buffers` が空 |
| `FragmentState<'a>` | `module`・`entry_point`・`targets`。`new(module)` は `entry_point` が `None`、`targets` が空 |
| `TaskState<'a>` | `module`・`entry_point`。`new(module)` は `entry_point` が `None` |
| `MeshState<'a>` | `module`・`entry_point`。`new(module)` は `entry_point` が `None` |
| `RenderPipelineDescriptor<'a>` | `label`・`vertex`・`fragment`・`layout`・`primitive`・`depth_stencil`・`multisample`・`multiview_mask`・`cache` |
| `MeshPipelineDescriptor<'a>` | `label`・`task`・`mesh`・`fragment`・`layout`・`primitive`・`depth_stencil`・`multisample`・`multiview_mask`・`cache` |
| `ShaderEntryStage` | `Vertex`・`Fragment`・`Compute`・`Task`・`Mesh`・`RayGeneration`・`AnyHit`・`ClosestHit`・`Miss` |
| `ShaderEntry<'a>` | 成果物が持つ入口 1 つ。`name`・`stage`。`new(name, stage)` |

- `RenderPipelineDescriptor::new(vertex)` と `MeshPipelineDescriptor::new(mesh)` は、`Option` の欄を `None`、`primitive`・`multisample` を既定にする。
- 2 つの記述子の `color_targets()` は `fragment` の `targets` を返し、`fragment` が `None` なら空を返す。
- 表の型はどれも `#[non_exhaustive]`。構造体は外の crate では `new` で作り、欄へ代入する。
- `ShaderEntryStage` は `Debug`・`Clone`・`Copy`・`PartialEq`・`Eq`・`Hash`。`ShaderEntry` は `Debug`・`Clone`・`Copy`・`PartialEq`・`Eq`。ほかの型は `Debug`・`Clone`。

欄の型の頁は次のとおり。

| 欄 | 頁 |
| -- | -- |
| `buffers` | [vertex-layout-types.md](vertex-layout-types.md) |
| `targets` | [blend-state-types.md](blend-state-types.md) |
| `primitive` | [primitive-state-types.md](primitive-state-types.md) |
| `depth_stencil` | [depth-stencil-state-types.md](depth-stencil-state-types.md) |
| `multisample` | [multisample-state-types.md](multisample-state-types.md) |
| `multiview_mask` | [multiview-types.md](multiview-types.md) |
| `cache` | [pipeline-cache-object.md](pipeline-cache-object.md) |

## 検査の関数

どれも値だけを受け、device に触れない。成果物の中身は読まず、入口の一覧は呼ぶ側が渡す。

### `select_shader_entry(kind, entries, stage, entry_point)`

`entry_point` が `Some` の場合は次の順で照らす。

1. 渡した名前に NUL があれば、一覧を見る前に `InvalidArgument` を返す。
2. 段と名前の組が一致する入口を返す。
3. 無ければ `ArtifactRejected` を返す。

`entry_point` が `None` の場合は、その段の入口がちょうど 1 つのときだけ選ぶ。選んだ名前に NUL があれば `InvalidArgument`、0 件か 2 件以上は `ArtifactRejected` を返す。

`ArtifactRejected` の `kind` は渡した値で、`reason` に渡した名前は載らない。`reason` は次のとおり（`X`・`Y` は段の英語の名前）。

| 場合 | `reason` |
| ---- | -------- |
| 名前の入口が無い | `entry point not found` |
| 名前はあるが段が違う。同じ名前が複数あるときは一覧の最初の段を `X` にする | `entry point not found: declared for stage X, not Y` |
| 名前の指定が無く、段の入口が無い | `no entry point was found for stage X` |
| 名前の指定が無く、段の入口が 2 つ以上 | `multiple entry points were found for stage X, but no entry point was specified` |

### `check_color_target_formats(targets, max_color_attachments)`

1. 並びの長さ（`None` の枠を含む）が `max_color_attachments` を超えれば `InvalidArgument`。上限ちょうどは通る。
2. 0 番から形式を照らし、色の面を持たない（`has_color_aspect` が偽の）形式があれば `InvalidArgument`。

形式が描画先にできるかと、ブレンドの能力は照らさない。能力の照らしは `check_color_targets`（[blend-state-types.md](blend-state-types.md)）。

### `check_color_formats_match(pipeline, pass)`

パイプラインの色の出力の形式の並びと、描画パスの色の並びを照らす。

1. 長さ（末尾の `None` も数える）が違えば `InvalidArgument`。
2. 0 番から枠ごとに照らし、最初の食い違いを `InvalidArgument` で返す。`None` の枠は `None` の枠とだけ一致する。

### `check_pipeline_outputs(fragment, depth_stencil)`

両方が `None` なら `InvalidArgument`。`targets` が空でも、フラグメントの段があれば通る。

## 試験

### 外の crate からの試験

`crates/core/tests/graphics_render_pipeline_desc.rs`（feature `graphics`）。

| 試験 | 確かめること |
| ---- | ------------ |
| `render_descriptor_keeps_every_field` | 描画の記述子の全部の欄の読み戻し |
| `mesh_descriptor_keeps_every_field` | mesh の記述子の全部の欄の読み戻し |
| `entry_is_selected_by_stage_and_name` | 段と名前の組で選ぶ |
| `unnamed_entry_is_selected_only_when_the_stage_has_one` | 名前の指定が無いときの 1 件・0 件・2 件 |
| `unmatched_name_is_rejected_without_echoing_it` | 一致しない名前と段の違いの `reason` |
| `rejection_carries_the_passed_kind` | `kind` が渡した値 |
| `nul_in_entry_name_is_invalid` | 名前の NUL |
| `descriptor_entry_points_drive_the_selection` | 記述子の `entry_point` を渡した選び方 |
| `color_target_count_is_limited_including_gaps` | 空きの枠を含む長さの上限 |
| `color_target_without_color_aspect_is_invalid` | 色の面を持たない形式と、照らす順 |
| `pipeline_colors_match_the_render_pass_slot_by_slot` | 長さと枠ごとの一致 |
| `descriptor_without_fragment_has_no_color_outputs` | `fragment` が `None` のとき色の出力が空 |
| `render_descriptor_needs_a_fragment_or_depth_stencil` | 描画の記述子の出力の有無 |
| `mesh_descriptor_needs_a_fragment_or_depth_stencil` | mesh の記述子の出力の有無 |

### モジュールの中の試験

- `render_pipeline_desc.rs`: `module_sources_match_pipeline_input_kinds`・`stage_states_have_empty_defaults`・`render_descriptor_new_fills_defaults`・`mesh_descriptor_new_fills_defaults`・`color_targets_follow_fragment_state`
- `render_pipeline_check.rs`: `named_entry_is_matched_by_stage_and_name`・`missing_name_and_wrong_stage_are_rejected`・`unnamed_entry_needs_exactly_one_in_stage`・`kind_is_carried_as_passed`・`nul_in_name_is_checked_before_the_list`・`nul_in_auto_selected_name_is_rejected`・`stage_names_appear_in_reasons`・`color_target_count_respects_the_limit`・`color_target_format_needs_a_color_aspect`・`color_formats_must_match_slot_by_slot`・`pipeline_needs_fragment_or_depth_stencil`

## 確かめ方

```text
cargo test -p fandhe-silicon-core --features graphics --lib graphics::render_pipeline_
cargo test -p fandhe-silicon-core --features graphics --test graphics_render_pipeline_desc
cargo test -p fandhe-silicon-core --features graphics --doc graphics::render_pipeline_desc::
cargo test -p fandhe-silicon-core --features graphics --doc graphics::render_pipeline_check::
```

## 完了の条件の確かめ（TASK-2260 の 4/4）

main の `6b409a78` で測った結果。この段は試験とコードの挙動を変えない。

### squash

| 段 | PR | squash | 足した `#[test]` |
| -- | -- | ------ | ---------------- |
| 2/4 | #23554 | `a5b0084e` | 16 |
| 3/4 | #23565 | `6b409a78` | 14 |

### 試験の件数

| コマンド（先頭の `cargo test -p fandhe-silicon-core --features graphics` は省く） | passed / failed / ignored |
| ---- | ---- |
| `--lib graphics::render_pipeline_` | 16 / 0 / 0 |
| `--test graphics_render_pipeline_desc` | 14 / 0 / 0 |
| `--doc graphics::render_pipeline_desc::`（`compile_fail` 1 を含む） | 2 / 0 / 0 |
| `--doc graphics::render_pipeline_check::` | 1 / 0 / 0 |

### feature なし

| コマンド | 結果 |
| -------- | ---- |
| `cargo test -p fandhe-silicon-core` | 成功。`graphics_render_pipeline_desc` の試験のファイルは流れない |
| `cargo test -p fandhe-silicon-core --test graphics_render_pipeline_desc` | 失敗。target が feature `graphics` を要るというエラー |

### 増減

2/4 と 3/4 の squash ごとに、親との差を測った。

| 項目 | 測ったコマンド | 結果 |
| ---- | -------------- | ---- |
| `unsafe` | `git diff -U0 <squash>^ <squash> -- crates` の足し引きの行で `unsafe` を含むもの | 2 つとも 0 |
| `#[ignore]` | 同じ差の足し引きの行で、行頭が `#[ignore` のもの | 2 つとも 0 |
| 依存 | `git diff <squash>^ <squash> -- '*.toml' '*.lock'` | 外部の依存と feature の追加は 0。差は 3/4 の `crates/core/Cargo.toml` の `[[test]]` の登録 1 件だけ |
