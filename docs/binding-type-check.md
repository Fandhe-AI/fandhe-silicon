# 束縛の種類の型（TASK-1999）の所在と本リポの現状

束縛の種類の型の所在と、本リポの現状の事実を置く。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。
対応づけは TASK-1999 のポインタだけにする。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1999。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 束縛の種類の型

すべて `crates/core/src/binding.rs`（`fandhe_silicon_core::binding`。feature の条件なし）。

| 名前 | 内容 |
| ---- | ---- |
| `BindingType` | `Buffer`・`Sampler { ty }`・`Texture { sample_type, view_dimension, multisampled }`・`StorageTexture { access, format, view_dimension }`・`AccelerationStructure { vertex_return }`・`ExternalTexture` の 6 種。変種も `#[non_exhaustive]` |
| `SamplerBindingType` | `Filtering`・`NonFiltering`・`Comparison`（`#[non_exhaustive]`） |
| `TextureSampleType` | `Float { filterable }`・`Depth`・`Sint`・`Uint`（`#[non_exhaustive]`） |

- 組み立ては `BindingType::sampler`・`texture`・`storage_texture`・`acceleration_structure`・`external_texture`（どれも `const fn` で、検査をしない）
- 外の crate の `match` の腕は `BindingType::ExternalTexture { .. }` と書く

## 対応するテスト

| 確かめること | テスト |
| ------------ | ------ |
| 5 種の組み立て関数の生成・照合・等価性 | `crates/core/tests/binding_types.rs` の `rest_binding_type_constructors_build_matching_variants` |
| 3 つの列挙が `#[non_exhaustive]` のまま | `crates/core/tests/binding_non_exhaustive.rs`、rustdoc の `compile_fail,E0004`・`compile_fail,E0639` |

## 確かめ方

```text
cargo test -p fandhe-silicon-core --test binding_non_exhaustive
cargo test -p fandhe-silicon-core --doc binding
make doctest-error-code-check
```

## 束縛の種類ごとの検査の関数

置き場は `crates/core/src/binding/type_check.rs`、公開のパスは `fandhe_silicon_core::binding`（feature の条件なし）。
どれも状態を持たない純粋関数で、照らす順に最初に当たった 1 件を返す（TASK-1999）。

| 関数 | 返す値の種類 |
| ---- | ------------ |
| `check_binding_type` | `InvalidArgument`。能力は問い合わせない |
| `check_acceleration_structure_capability` | `CapabilityInsufficient` |
| `check_external_texture_capability` | `CapabilityInsufficient` |
| `check_sampler_binding` | `InvalidArgument` |
| `check_texture_binding` | `InvalidArgument` |
| `check_storage_texture_binding` | `InvalidArgument` |
| `check_external_texture_view` | `InvalidArgument` |
| `check_sampling_pair` | `InvalidArgument` |

- `check_binding_type` は storage のアクセスと形式の能力、加速構造・外部テクスチャの機能を照らさない。
- `check_texture_binding` の `features` は view の形式の値、`sample_count` は元のテクスチャの値を呼び手が渡す。
- 照らす順と拒否の条件は、各関数の rustdoc の `# Errors` 節にある。各条件と順序は `crates/core/src/binding/type_check.rs` の単体試験（`*_rejections_follow_the_documented_order`）が確かめる。

```text
cargo test -p fandhe-silicon-core --lib binding::type_check
cargo test -p fandhe-silicon-core --doc binding
```
