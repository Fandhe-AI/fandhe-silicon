# WGSL の前段の出力とフラグメントの入力の突き合わせ（TASK-1737）

private spec 側の記録に従う（ポインタのみ）。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| ファイル | `crates/core/src/wgsl/stage_interface.rs` |
| 公開のパス | `fandhe_silicon_core::wgsl::check_stage_interface`。feature `wgsl` の裏 |
| 統合試験 | `crates/core/tests/wgsl_stage_interface.rs`（`crates/core/Cargo.toml` の `[[test]]`、feature `wgsl` が要る） |
| 引数 | `previous`・`fragment`。どちらも `CheckedModule` と、[`resolve_render_entry`](wgsl-render-entry-point.md) が返す `RenderEntry` の参照の組 |
| 戻り | `Result<(), ValidationFailure>` |

device・背後実装の種類・能力・上限の値は引数に無い（`the_signature_takes_only_modules_and_entry_points` が署名を固定する）。

## 返す値

| 場合 | `to_contract_error()` | 試験 |
| ---- | --------------------- | ---- |
| 合う | （`Ok`） | `matching_interfaces_are_accepted`・`matching_mesh_outputs_are_accepted` |
| 入口点が、組にしたモジュールから選んだものでない | `InvalidArgument` | `an_entry_point_of_another_module_is_an_invalid_argument` |
| `previous` がフラグメント、または `fragment` がフラグメントでない | `InvalidArgument` | `an_entry_point_of_a_wrong_stage_is_an_invalid_argument` |
| どちらかのモジュールが検証を通らない | [検証](wgsl-validation.md)が返す値のまま | `modules_that_fail_validation_are_returned_before_the_comparison` |
| 合わない入力がある | `ArtifactRejected`（`kind` は `wgsl`） | 下の表 |

## 合わない入力の診断

診断は重大度 `Error` の 1 件で、位置は `fragment` に渡したモジュールのソースの、入力の名前を指す。

| 文の頭 | 試験（前段が頂点） |
| ------ | ------------------ |
| `fragment input has no matching output` | `an_input_without_an_output_is_rejected` |
| `fragment input interpolation mismatch` | `an_interpolation_mismatch_is_rejected` |
| `fragment input sampling mismatch` | `a_sampling_mismatch_is_rejected` |
| `fragment input type mismatch` | `a_type_mismatch_is_rejected` |
| `fragment input per_primitive mismatch` | `a_per_primitive_mismatch_is_rejected` |

文の頭の後ろは `: @location(1) uv` のように続く。前段が mesh の組は `mesh_vertex_output_mismatches_are_rejected` と `mesh_primitive_output_mismatches_are_rejected` が、同じ 5 つの文を照らす。

細かい動きは、次の試験が入力と期待する値で示す。

| 見たいこと | 試験 |
| ---------- | ---- |
| 違いが重なったときに返る 1 件 | `overlapping_differences_are_returned_one_at_a_time_in_order` |
| 入力が 2 件以上あるときに返る 1 件 | `inputs_are_visited_in_declaration_order` |
| `@interpolate` の書き方と、同じとみなす組・違うとみなす組 | `interpolations_written_differently_but_equal_are_accepted`・`an_omitted_interpolation_differs_from_other_written_ones` |
| `@interpolate(per_vertex)` の入力 | `per_vertex_inputs_ignore_the_interpolation_and_compare_the_element` |
| 載る名前と、長さに替わる名前 | `only_short_ascii_names_are_shown` |
| 前段の側の名前が載らないこと | `rejections_carry_no_name_other_than_the_input` |
| 値の数が多く番号が大きいソース | `many_values_with_large_numbers_are_compared` |

module の中の単体試験は `stage_interface.rs` に 20 件。手数の上限は `steps_grow_with_the_number_of_values` と `mesh_steps_grow_with_the_number_of_outputs` が照らす。

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --features wgsl --test wgsl_stage_interface
cargo test -p fandhe-silicon-core --features wgsl --lib wgsl::stage_interface
```
