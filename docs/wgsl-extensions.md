# WGSL の enable・requires の表（TASK-1623）

`enable` の名前と機能の鍵の表、受け付ける `requires` の名前の集合の所在と、本リポの現状の事実を置く頁。
private spec 側の記録に従う（ポインタのみ）。

## 所在

- `crates/core/src/wgsl/extensions.rs`。公開のパスは `fandhe_silicon_core::wgsl`（feature `wgsl`）

## 表と集合

| 名前 | 内容 |
| ---- | ---- |
| `REQUIRES_NAMES: [&str; 3]` | `readonly_and_readwrite_storage_textures`・`packed_4x8_integer_dot_product`・`pointer_composite_access`（この順） |
| `enable_features(name: &str) -> Option<&'static [FeatureId]>` | 大文字と小文字を区別する完全一致。表に無い名前は `None` |

- `enable` の名前は 14 件。`wgpu_binding_array` は 6 件の鍵（`TEXTURE_BINDING_ARRAY`・`BUFFER_BINDING_ARRAY`・`SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING`・`UNIFORM_BUFFER_BINDING_ARRAYS`・`STORAGE_TEXTURE_ARRAY_NON_UNIFORM_INDEXING`・`ACCELERATION_STRUCTURE_BINDING_ARRAY`）、ほかの 13 件は 1 件の鍵
- 1 件の鍵の名前: `f16`→`SHADER_F16`、`clip_distances`→`CLIP_DISTANCES`、`dual_source_blending`→`DUAL_SOURCE_BLENDING`、`wgpu_mesh_shader`→`EXPERIMENTAL_MESH_SHADER`、`wgpu_ray_query`→`EXPERIMENTAL_RAY_QUERY`、`wgpu_ray_query_vertex_return`→`EXPERIMENTAL_RAY_HIT_VERTEX_RETURN`、`wgpu_ray_tracing_pipeline`→`EXPERIMENTAL_RAY_TRACING_PIPELINES`、`wgpu_cooperative_matrix`→`EXPERIMENTAL_COOPERATIVE_MATRIX`、`draw_index`→`SHADER_DRAW_INDEX`、`primitive_index`→`PRIMITIVE_INDEX`、`wgpu_per_vertex`→`SHADER_PER_VERTEX`、`wgpu_int16`→`SHADER_I16`、`subgroups`→`SUBGROUP`
- 関数は状態を持たず、能力の問合せも受理の判定もしない。`unsafe`・依存・I/O は無い

## 試験の入力と期待

所在は `crates/core/src/wgsl/extensions.rs` の `tests` と、`enable_features` の doctest。期待はリテラルで書く。

| 試験 | 入力 → 期待 |
| ---- | ---------- |
| 表 | 14 の名前 → 鍵の文字列（件数と順を含む） |
| 表に無い名前 | `F16`・空文字・`f16 `・`subgroup` → `None` |
| 集合 | `REQUIRES_NAMES` → 3 つの名前と順 |
| 重ならない | `REQUIRES_NAMES` の各名前 → `enable_features` が `None`、14 の名前に含まれない |
| doctest | `f16` → `SHADER_F16` の 1 件、表に無い名前 → `None` |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --features wgsl --lib wgsl::extensions
cargo test -p fandhe-silicon-core --features wgsl --doc wgsl
```
