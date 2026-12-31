# WGSL の描画の入口点の解決（TASK-1734）

private spec 側の記録に従う（ポインタのみ）。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| ファイル | `crates/core/src/wgsl/render_entry.rs` |
| 公開のパス | `fandhe_silicon_core::wgsl`。feature `wgsl` の裏 |
| 統合試験 | `crates/core/tests/wgsl_render_entry.rs`（`crates/core/Cargo.toml` の `[[test]]`、feature `wgsl` が要る） |

## 入口点の選択

| 項目 | 内容 |
| ---- | ---- |
| 公開の名前 | `resolve_render_entry`・`RenderStage`（`Vertex`・`Fragment`・`Mesh`。`#[non_exhaustive]`）・`RenderEntry`（`name()`・`stage()`） |
| 入力 | 検査を通したモジュール（`CheckedModule`）・段・`Option<&str>` の名前 |
| 照らす順 | 名前の NUL の検査（`None` では照らさない）、全部の入口点の定数の `@workgroup_size`、名前の引き当てか段ごとの数え上げ、段の判定 |
| 名前の NUL | `InvalidArgument` |
| 定数の `@workgroup_size` | `resolve_compute_entry` と同じ `reason` で拒否する。名前を指定しても `None` でも先に照らす |
| 名前を指定・見つからない | 空文字列を含めて、位置なしの `ArtifactRejected`。空文字列を「指定なし」にはしない |
| 名前を指定・段の属性が無い関数 | 関数名の位置つきの `ArtifactRejected` |
| 名前を指定・宣言の段が違う | 関数名の位置つきの `ArtifactRejected`。`reason` に宣言の段と要る段の両方が入る |
| 名前を指定しない | 要る段の入口点だけを数える。ちょうど 1 件ならそれを選ぶ。0 件と 2 件以上は位置なしの `ArtifactRejected` |
| 名前を指定しない・0 件と 2 件以上の区別 | `reason` の先頭の固定の英語の句で分かれる（見つからない場合と合わせた 3 つも句で分かれる） |
| 失敗の形 | `kind` は `wgsl`。`reason` は ASCII で 128 バイト以下。渡した名前・ソースの断片は載せない |
| 作り方 | `RenderEntry` は外から構造体式では作れない（`compile_fail` の doctest）。`Debug` は名前を出さない |
| 手数 | device を使わない純粋な関数。宣言の並びを 1 回なめる |

## 試験

所在は `crates/core/tests/wgsl_render_entry.rs`。頂点とフラグメントの両方の段で照らし、mesh の段は `mesh_entry_points_are_selected_by_the_same_rules` で照らす。

| 試験 | 入力と返し |
| ---- | ---------- |
| `a_given_name_selects_only_that_entry_point` | 名前で指した入口点だけが選ばれる（`name()`・`stage()`） |
| `missing_and_empty_names_are_not_found_without_a_position` | 存在しない名前と空文字列は位置なしで拒否される |
| `a_different_stage_is_rejected_with_both_stages_and_a_position` | 段の違う入口点は、宣言の段と要る段を含む位置つきの句で拒否される |
| `a_function_without_a_stage_attribute_is_not_an_entry_point` | 段の属性の無い関数は位置つきで拒否される |
| `no_name_and_no_entry_point_of_the_stage_is_rejected_without_a_position` | 名前なしで要る段の入口点が 0 件なら位置なしで拒否される |
| `no_name_and_several_entry_points_of_the_stage_is_rejected_without_a_position` | 名前なしで要る段の入口点が 2 件以上なら位置なしで拒否される |
| `no_name_counts_only_the_requested_stage` | 名前なしでは要る段の入口点だけを数える |
| `a_nul_in_the_name_is_an_invalid_argument_before_anything_else` | NUL を含む名前は先に `InvalidArgument` になる |
| `constant_workgroup_size_errors_precede_name_resolution` | 定数の `@workgroup_size` の誤りは名前の引き当てより先に返る |
| `rejections_never_carry_the_given_or_source_names` | 拒否の `reason` に渡した名前・ソースの名前を載せない |
| `mesh_entry_points_are_selected_by_the_same_rules` | mesh の段で、名前の有無のそれぞれの選択と、0 件・2 件以上・段の違い・存在しない名前の拒否が、ほかの段と同じ形になる（TASK-1737） |

module の中の単体試験は `render_entry.rs` に 9 件。

## 完了の条件の確かめ

下の値は、`af9345d42c4a0ed5b91205ba1fc8e8a6099c3b5c`（`origin/main`）で取った出力。private spec 側の記録に従う（ポインタのみ）。

### 所在

`git log --oneline <base> --grep='TASK-1734'` は 2 件: `7387eb63`（2/4、#22703）・`af9345d4`（3/4、#22705）。

公開の名前を `git grep -nE '^ *pub (fn|enum|struct) <名前>\b' <base> -- crates/core/src/wgsl/render_entry.rs` で 1 つずつ引いた件数は次のとおり。

| 名前 | 件数 | 行 |
| ---- | ---- | -- |
| `resolve_render_entry` | 1 | `pub fn` |
| `RenderStage` | 1 | `pub enum` |
| `RenderEntry` | 1 | `pub struct` |
| `name`・`stage` | 各 1 | `RenderEntry` の `pub fn` |
| `wgsl/mod.rs` の `pub use render_entry::{RenderEntry, RenderStage, resolve_render_entry}` | 1 | `git grep -n 'pub use render_entry::'` |

### 試験

| コマンド | passed | failed | ignored |
| -------- | ------ | ------ | ------- |
| `cargo test -p fandhe-silicon-core --features wgsl --test wgsl_render_entry` | 10 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --features wgsl --lib wgsl::render_entry` | 8 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --features wgsl --doc render_entry`（通常の doctest） | 1 | 0 | 0 |
| 同上（`compile_fail` の doctest。`RenderEntry`） | 1 | 0 | 0 |

### `#[ignore]`

`git show <base>:<f> | grep -cE '^[[:space:]]*#\[ignore'` は、`crates/core/src/wgsl/render_entry.rs`・`crates/core/tests/wgsl_render_entry.rs` のどちらも 0。2 件の squash で `#[ignore` の行の増減は 0。

### 依存と unsafe

各 squash の `git show --format= -U0 <sha> -- crates` で、変更行（`---`・`+++` を除く）のうち `unsafe` を含む行は 2 件とも 0。`Cargo.lock`・`deps-approved.toml`・`Cargo.toml` の `[dependencies]` の行の増減も 2 件とも 0。`[[test]]` の追加は 3/4 の `crates/core/Cargo.toml` の 1 項目だけ。

### CI の run

`af9345d42c4a0ed5b91205ba1fc8e8a6099c3b5c`（3/4）を head にする main の push の CI は success の run 50790331582。この head は上の base と同じ。
