# 検証を通った描画の WGSL の入口点の型（TASK-2975）

private spec 側の記録に従う（ポインタのみ）。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| ファイル | `crates/core/src/wgsl/validate_render.rs` |
| 公開のパス | `fandhe_silicon_core::wgsl::{ValidatedRenderStage, validate_render_stage}`。feature `wgsl` の裏 |
| 統合試験 | `crates/core/tests/wgsl_validated_render_stage.rs`（`crates/core/Cargo.toml` の `[[test]]`、feature `wgsl` が要る） |
| 引数 | `source`・`stage`・`entry_point`（`Option`）・`bindings`・`constants`・`capabilities`・`backend` |
| 戻り | `Result<ValidatedRenderStage, ValidationFailure>` |

`ValidatedRenderStage` は外から組み立てられず（`compile_fail` の doctest）、`entry_point()` と `stage()` で名前と段を読む。`Debug` は段だけを出す。

## 照らす順

1. 入口点の名前の NUL
2. ソースの意味の検査
3. 規則の[検証](wgsl-validation.md)（モジュール全体）
4. [描画の入口点の解決](wgsl-render-entry-point.md)。解決できた直後に、mesh の段と CUDA を断る
5. `override` の代入と、届く式の評価
6. 代入した後の添字とレイアウト
7. 届く `var` の束縛
8. `capabilities` に照らした受理の規則
9. 届く `var<immediate>` の大きさ

順の本体は `validate_compute.rs` にあり、compute の検証と共有する。`@workgroup_size` の上限は compute の段だけで照らす。

## 返す値

| 場合 | `to_contract_error()` | 試験 |
| ---- | --------------------- | ---- |
| 通る | （`Ok`） | `accepts_vertex_and_fragment` |
| 名前に NUL | `InvalidArgument` | `nul_in_the_name_comes_before_the_source` |
| 名前が無い・段の無い関数・指定なしで 0 件か 2 件以上 | `ArtifactRejected`（`kind` は `wgsl`） | `rejects_unselectable_entry` |
| 段が違う | `ArtifactRejected`。診断の位置は関数の名前 | `rejects_stage_mismatch_at_the_name` |
| mesh の段 | 診断の無い `Unsupported` | `mesh_is_unsupported_on_every_backend` |
| `BackendKind::Cuda` | 診断の無い `Unsupported`（compute の検証が描画の段に返す値と同じ） | `cuda_is_unsupported_like_the_compute_validation` |
| 束縛・添字・式・能力の違反 | `ArtifactRejected` | 下の表 |

## そのほかの試験

| 見たいこと | 試験 |
| ---------- | ---- |
| 代入した後の添字と、届かない関数 | `index_is_checked_after_substitution` |
| 代入した値で評価できない式 | `expressions_are_evaluated_after_substitution` |
| 要る `override` の範囲 | `only_reached_overrides_need_values` |
| 束縛の集合の照らし方 | `bindings_of_reached_variables_must_be_listed` |
| 能力の不足 | `capabilities_are_checked` |
| 上限を答えない能力 | `workgroup_limits_apply_to_compute_only` |
| 違反が重なったときに返る 1 件 | `failures_are_returned_in_order` |
| 大きさを求められない `var<immediate>` | `immediate_without_size_is_rejected_when_reached` |
| 失敗の文と `Debug` に綴りが載らないこと | `output_carries_no_spelling_from_the_input` |
| 手数の上限と深い式 | `untrusted_input_is_bounded` |

変換の材料が、選んだ入口点から届くものだけを持つことは、`validate_render.rs` の単体試験が照らす。

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --features wgsl --test wgsl_validated_render_stage
cargo test -p fandhe-silicon-core --features wgsl --lib wgsl::validate_render
cargo test -p fandhe-silicon-core --features wgsl --doc validate_render
```
