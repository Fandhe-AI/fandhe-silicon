# WGSL の compute の入口点の解決（TASK-1622）

private spec 側の記録に従う（ポインタのみ）。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| ファイル | `crates/core/src/wgsl/` の `entry_point.rs`・`reachable.rs`・`implicit_types.rs`・`workgroup_size.rs`・`override_expressions.rs` |
| 公開のパス | `fandhe_silicon_core::wgsl`。feature `wgsl` の裏 |
| 公開しないもの | `reachable.rs` は crate の中だけで使う |

## 入口点の選択

| 項目 | 内容 |
| ---- | ---- |
| 公開の名前 | `resolve_compute_entry`・`check_entry_point_name`・`ComputeEntry`（`name()`） |
| 入力 | 検査を通したモジュール（`CheckedModule`）・名前・`BackendKind` |
| 名前の検査 | NUL を含めば `InvalidArgument`。空文字列は通る |
| 照らす順 | NUL の検査、全部の入口点の定数の `@workgroup_size`、名前の探索、段の判定 |
| 見つからない | 位置なしの `ArtifactRejected`（`kind` は `wgsl`）。空文字列でも自動では選ばない |
| 段の無い関数・compute でない段 | 関数名の位置つきの `ArtifactRejected` |
| 描画の段 | 渡した背後実装が描画の段を扱わないときだけ `Unsupported`。ほかは位置つきの `ArtifactRejected` |
| 作り方 | 外から構造体式では作れない（`compile_fail` の doctest）。`Debug` は名前を出さない |

## 入口点から届く `override`

| 項目 | 内容 |
| ---- | ---- |
| 公開の名前 | `ComputeEntry::overrides()` |
| 返し | 昇順・重複なしの `OverrideIndex`。`resolve_overrides` の集合にそのまま渡せる |
| 届く集合の求め方 | `reachable.rs` が名前解決の参照をたどる。`override` の初期値の先はたどらない |
| 手数 | 再帰を使わず、範囲外の添字は無視する |

## 暗に入る型の能力の判定

| 項目 | 内容 |
| ---- | ---- |
| 公開の名前 | `check_implicit_types` |
| 入力 | 検査を通したモジュールと能力の問合せの口 |
| 対象 | f16 の `frexp` の結果（スカラー・ベクトル）が持つ i16 のメンバー。ソースに `i16` の綴りが無くても能力を引く |
| 見る範囲 | 入口点から届かない関数の中も見る。`enable` の宣言は見ない |
| 返し | 該当が無ければ能力を問い合わせず `Ok`。あれば 1 回だけ引き、足りなければ最も前の該当の位置つきの `ArtifactRejected` |
| 型を引けない式 | 拒否する |

## `@workgroup_size` の検査

| 項目 | 内容 |
| ---- | ---- |
| 公開の名前 | `resolve_workgroup_size` |
| 定数の分 | 全部の compute・task・mesh の関数で、型は整数（i32・u32・抽象の整数）、定数または `override` の式、値は 1 以上 16384 以下を照らす。`resolve_compute_entry` の中で呼ばれる |
| 代入した後の分 | 選んだ入口点の引数を `override` の値を代入して評価し、`[u32; 3]` で返す。省いた次元は 1 |
| 照らす順 | `resolve_overrides` の誤り、引数の評価、範囲 |
| 別のモジュールの入口点 | `InvalidArgument` |
| 誤りの形 | 固定の英語の句と引数の位置。識別子やソースの断片は載せない |

## `override` を使う式の評価

| 項目 | 内容 |
| ---- | ---- |
| 公開の名前 | `resolve_override_expressions`・`OverrideEvaluation`（`workgroup_size()`・`overrides()`） |
| 評価する式 | 代入した後の `@workgroup_size`、届く `workgroup` 変数の配列の個数、届く `private` 変数の初期値、届く関数の本体の式 |
| 照らす順 | 入口点の所属（`InvalidArgument`）、`resolve_overrides` の誤り、代入した後の `@workgroup_size`、届く宣言（宣言の順）、届く関数の本体 |
| 失敗 | `ArtifactRejected`。0 での除算・あふれ・範囲外の変換（浮動小数から整数への変換は境界の値に寄せ、拒否しない）・1 未満の配列の個数 |
| 評価しないもの | 届かない宣言と、値を渡した `override` の初期値 |
| 作り方 | 外から構造体式では作れない（`compile_fail` の doctest） |
| 手数 | 型は作業列でたどり再帰しない。評価の手数の上限は入口点 1 つの評価の全体で 1 つ |

## 入口点の解決の試験

所在は `crates/core/tests/wgsl_entry_point.rs`（`crates/core/Cargo.toml` の `[[test]]`、feature `wgsl` が要る）。

| 試験 | 入力と返し |
| ---- | ---------- |
| `only_the_named_compute_entry_is_selected` | 名前で指した compute だけが選ばれる |
| `missing_entry_names_are_rejected_without_location` | 見つからない名前は位置なしで拒否される |
| `function_without_stage_is_rejected_at_its_name` | 段の無い関数は関数名の位置で拒否される |
| `render_stages_are_unsupported_only_where_the_backend_says_so` | 描画の段は、渡した背後実装によって `Unsupported` か拒否になる |
| `ray_stages_are_rejected_on_every_backend` | レイの段はどの背後実装でも拒否される |
| `nul_in_the_name_is_an_invalid_argument_first` | NUL を含む名前は先に `InvalidArgument` になる |
| `constant_workgroup_size_errors_precede_name_resolution` | 定数の `@workgroup_size` の誤りは名前の探索より先に返る |
| `constant_workgroup_size_boundaries` | 1 と 16384 の境界と、型の混在・省いた次元の返し |
| `override_errors_follow_name_resolution_in_order` | `override` の誤りは名前の探索の後に返る |
| `override_in_one_entry_does_not_affect_another` | 別の入口点の `override` は影響しない |
| `reached_overrides_do_not_follow_initializers` | 届く `override` は初期値の先をたどらない |
| `overrides_are_reached_through_declarations_and_calls` | 宣言と呼び出しを通して届く |
| `workgroup_size_with_override_values` | 値を代入した後の大きさと範囲 |
| `expressions_over_reached_declarations_are_evaluated` | 届く宣言の式が評価される |
| `unreached_and_given_overrides_are_not_evaluated` | 届かない宣言と値を渡した `override` の初期値は評価されない |
| `evaluation_matches_resolved_overrides` | 評価の `overrides()` が `resolve_overrides` と一致する |
| `implicit_i16_needs_the_capability` | f16 の `frexp` は i16 の能力を 1 回引く |
| `implicit_i16_forms_and_unreached_functions_are_rejected` | 結果の形と届かない関数の中も拒否される |
| `other_calls_do_not_query_the_capability` | ほかの呼び出しは能力を問い合わせない |
| `entry_from_another_module_is_an_invalid_argument` | 別のモジュールの入口点は `InvalidArgument` |
| `failures_do_not_carry_names_from_the_input` | 失敗の句に入力の名前を載せない |

## 契約の crate の feature 越しの試験

所在は `crates/contract/tests/wgsl_entry_point_front.rs`（`crates/contract/Cargo.toml` の `[[test]]`、feature `wgsl` が要る）。device・背後実装には触れない。

| 試験 | 入力と返し |
| ---- | ---------- |
| `entry_point_table_is_identical_across_feature_sets` | 同じ入力の結果が feature の組に依らずバイトで同じ |
| `pipeline_input_entry_point_matches_direct_call` | `PipelineInput` の `Wgsl` から取り出した入口点の名前で解決した結果が、直接の呼び出しと一致する |
| `messages_never_echo_input` | 失敗の句に入力の名前を載せない |

## 完了の条件の確かめ

下の値は、`a4f6dc48f0f6f7d404b6d69946e7ddc33263d7a6`（`origin/main`）で取った出力。private spec 側の記録に従う（ポインタのみ）。

### 所在

2/9 から 8/9 までの 7 件の squash のうち、公開の名前を足したのは 5 件（2/9・3/9・4/9・5/9・6/9）。次の一覧は `git grep -noE '^ *pub (fn|struct|enum|const) [A-Za-z_0-9]+' <base> -- <ファイル>` の出力を、ファイルごとに 1 行へ並べ直した要約で、出力そのままではない（`fn` だけの行は `impl` の中の method）。`mod.rs` の `pub use` の行は 1 つずつ別に引いた。

```text
wgsl/entry_point.rs:35  pub struct ComputeEntry   :44 fn name   :61 fn overrides
wgsl/entry_point.rs:122 pub fn check_entry_point_name
wgsl/entry_point.rs:146 pub fn resolve_compute_entry
wgsl/implicit_types.rs:59 pub fn check_implicit_types
wgsl/workgroup_size.rs:172 pub fn resolve_workgroup_size
wgsl/override_expressions.rs:40  pub struct OverrideEvaluation   :49 fn workgroup_size   :54 fn overrides
wgsl/override_expressions.rs:109 pub fn resolve_override_expressions
wgsl/mod.rs:65 pub use entry_point::{ComputeEntry, check_entry_point_name, resolve_compute_entry}
wgsl/mod.rs:71 pub use implicit_types::check_implicit_types
wgsl/mod.rs:72 pub use override_expressions::{OverrideEvaluation, resolve_override_expressions}
wgsl/mod.rs:82 pub use workgroup_size::resolve_workgroup_size
```

### 件数

公開でない名前と試験の関数は名前を並べず、`git grep -c` の出力だけを載せる。

| 数えたもの | コマンドの形 | ファイルごとの件数 |
| ---------- | ------------ | ------------------ |
| `pub(crate)`・`pub(super)` | `-cE '^ *pub\((crate\|super)\) '` | entry_point 2・reachable 2・implicit_types 0・workgroup_size 7・override_expressions 1・check 4・typecheck 31・typecheck_stmt 5 |
| module の中の `#[test]` | `-c '#\[test\]'` | entry_point 8・reachable 10・implicit_types 11・workgroup_size 9・override_expressions 13・check 9・typecheck 15・typecheck_stmt 17 |
| 統合試験の `fn` | `-cE '^ *fn [a-z0-9_]+\('` | core の tests/wgsl_entry_point 34・contract の tests/wgsl_entry_point_front 10 |
| 統合試験の `#[test]` | `-c '^#\[test\]'` | core の tests/wgsl_entry_point 21・contract の tests/wgsl_entry_point_front 3 |

`fn` の数には試験でない補助を含む。

### 試験

| コマンド | passed | failed | ignored |
| -------- | ------ | ------ | ------- |
| `cargo test -p fandhe-silicon-core --features wgsl --test wgsl_entry_point` | 21 | 0 | 0 |
| `cargo test -p fandhe-silicon-contract --features wgsl --test wgsl_entry_point_front` | 3 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --features wgsl --lib wgsl::` | 398 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --features wgsl --doc wgsl`（通常の doctest） | 40 | 0 | 0 |
| 同上（`compile_fail` の doctest） | 10 | 0 | 0 |

`--lib wgsl::` は名前の部分一致で絞るので、ほかの wgsl の module の試験も含む。`compile_fail` の 10 件には `ComputeEntry`・`OverrideEvaluation` の各 1 件を含み、ほかの wgsl の型の分も含む。`make doctest-error-code-check` は `doctest error codes ok`。

### `#[ignore]`

`git show <base>:<f> | grep -cE '^[[:space:]]*#\[ignore'` は、`crates/core/tests/wgsl_entry_point.rs`・`crates/contract/tests/wgsl_entry_point_front.rs`・`entry_point.rs`・`reachable.rs`・`implicit_types.rs`・`workgroup_size.rs`・`override_expressions.rs` のどれも 0。

### 依存と unsafe

各 squash の `git show --format= -U0 <sha> -- crates` で、変更行（`---`・`+++` を除く）のうち `unsafe` を含む行は 7 件とも 0。`Cargo.lock`・`deps-approved.toml`・`Cargo.toml` の `[dependencies]` の行の増減も 7 件とも 0。`[[test]]` の追加は 7/9（`crates/core/Cargo.toml`）と 8/9（`crates/contract/Cargo.toml`）の各 1 項目。`#[ignore` の行の増減は 7 件とも 0。

### CI の run

`a4f6dc48f0f6f7d404b6d69946e7ddc33263d7a6`（8/9）を head にする main の push の CI は success の run 50638610657。この head は上の base と同じ。
