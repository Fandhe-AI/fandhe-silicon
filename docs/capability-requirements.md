# 能力の要求の宣言・パイプラインが持つ要求・要求を照らす共通の関数（TASK-2961）の所在と本リポの現状

TASK-2961 の作業を進めるにあたり、記録の所在と本リポの現状の事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。
本書の事実はすべて、本リポのコードと下の「確かめ方」のコマンドの出力から書いている。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-2961。ポインタのみ）。
内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 値 |
| ---- | -- |
| ファイル | `crates/core/src/capability_requirement.rs` |
| 公開のパス | `fandhe_silicon_core::capability_requirement` |
| 公開の条件 | feature の条件なし（`crates/core/src/lib.rs`） |

## 要求の型と共通の関数（1/4）

| 名前 | 種類 | 役割 |
| ---- | ---- | ---- |
| `Requirement` | 構造体（公開の欄 `feature`・`required`） | 機能 1 つと、その機能に要る段階の組 |
| `RequirementRow<K>` | 構造体（公開の欄 `applies`・`requirement`） | 引数の値から要求を引く表の 1 行 |
| `satisfies` | 関数 | `actual` が `required` を満たすか |
| `requirements_from_table` | 関数 | 表を上から見て、当たる行の要求を表の並びで返す |
| `merge_requirements` | 関数 | 表で引いた要求と宣言を 1 つの列にまとめる |
| `check_requirements` | 関数 | 要求の列を能力の問合せに当て、満たさない最初の 1 件を返す |

### 段階の比較（`satisfies`）

| `actual` | `required` | 返し |
| -------- | ---------- | ---- |
| `S1`〜`S6` | `S1`〜`S6` | `S1` から `S6` への順で `actual` が `required` 以上なら `true` |
| `S0`・`Unsupported` | どれでも | `false` |
| どれでも | `S0`・`Unsupported` | `false` |

`CapabilityLevel` に大小の比較は足していない。比較は `capability_requirement.rs` の中の明示の `match` で決める。

### まとめ方（`merge_requirements`）

| 順 | 振る舞い |
| -- | -------- |
| 1 | 宣言（`declared`）を前から照らし、`required` が `S0`・`Unsupported` の最初の宣言で `InvalidArgument` を返す |
| 2 | 表で引いた要求（`derived`）の並び、続けて宣言の並びで積む |
| 3 | 同じ機能は最初に出た位置の 1 件にまとめ、段階は高いほうにする |
| 4 | どちらも空なら空の列 |

### 能力の問合せに当てる（`check_requirements`）

| 入力 | 返し |
| ---- | ---- |
| 空の列 | `query` を呼ばずに `Ok(())` |
| すべて満たす列 | 要求ごとに `query` を 1 回ずつ前から呼び、`Ok(())` |
| 満たさない要求を含む列 | 最初のその要求で止め、`CapabilityInsufficient { feature, required, actual }`。`actual` は `query` の値のまま（`S0`・`Unsupported` を含む）。後ろの要求の `query` は呼ばない |

`Capabilities` を満たす値（`Device` を含む）なら何でも渡せる。

## 対応するテスト

`crates/core/src/capability_requirement.rs` の `mod tests`（20 本）

| 名前 | 確かめること |
| ---- | ------------ |
| `satisfies_follows_the_order_for_every_pair` | 8 値どうしの 64 組の `satisfies` |
| `s0_and_unsupported_satisfy_nothing_and_are_satisfied_by_nothing` | `S0`・`Unsupported` の両側 |
| `rank_orders_s1_to_s6` | `S1`〜`S6` の順 |
| `declared_s0_or_unsupported_is_invalid_argument` | 宣言の `S0`・`Unsupported` の拒否と文言 |
| `declared_s1_to_s6_are_accepted` | 宣言の `S1`〜`S6` |
| `first_invalid_declaration_is_named` | 誤った宣言が 2 件のとき前の 1 件 |
| `merge_keeps_derived_then_declared_order` | 表の要求、続けて宣言の並び |
| `merge_folds_the_same_feature_into_the_first_position_with_the_higher_level` | 同じ機能の 1 件へのまとめ |
| `merge_of_empty_lists_is_empty` | 空どうし |
| `empty_list_passes_without_query` | 空の列で `query` 0 回 |
| `satisfied_list_passes_and_queries_each_once_in_order` | 満たす列で `query` を前から 1 回ずつ |
| `lower_level_names_feature_required_and_actual` | 3 つの欄 |
| `s0_query_gives_actual_s0` | 問合せが `S0` のとき `actual: S0` |
| `unsupported_query_gives_actual_unsupported` | 問合せが `Unsupported` のとき `actual: Unsupported` |
| `first_shortage_is_returned_and_later_ones_are_not_queried` | 不足が複数のとき最初の 1 件、後ろは問い合わせない |
| `same_list_gives_the_same_result_again` | 同じ列で同じ結果 |
| `table_rows_are_taken_in_table_order` | 表の並びと空の表 |
| `table_predicate_is_called_once_per_row` | 行ごとに 1 回 |
| `derived_and_declared_flow_through_merge_and_check` | 表 → まとめ → 照らし |
| `row_debug_shows_the_requirement` | 行の `Debug`・`Copy` |

`crates/core/tests/capability_requirement.rs`（9 本。`required-features` は `test-support`・`fault-injection`）

| 名前 | 確かめること |
| ---- | ------------ |
| `requirements_met_by_the_stub_device_pass` | 試験用の device（3 つの `BackendKind`）の作る操作の行の 2 つの鍵（`S2`）で、満たす列と空の列が通る |
| `a_higher_requirement_names_feature_required_and_actual` | `S3` の要求に `actual: S2`、種類は `Capability` |
| `an_unsupported_feature_gives_actual_unsupported` | 行の無い鍵で `actual: Unsupported` |
| `a_query_failure_gives_actual_s0_for_every_feature` | 筋書き `CapabilityQueryFails` のデコレータで `actual: S0` |
| `an_overridden_level_is_compared_in_order` | 筋書き `CapabilityOverride` で差し替えた段階の比較 |
| `only_the_first_of_several_shortages_is_returned` | 不足が 2 件のとき前の 1 件 |
| `derived_requirements_come_before_declared_ones` | 表の要求が宣言より前 |
| `declared_s0_or_unsupported_is_invalid_argument_before_any_query` | 宣言の誤りは `InvalidArgument` で、種類は `Capability` でない |
| `the_same_list_gives_the_same_result_again` | 同じ列で同じ結果 |

doctest: `Requirement`・`satisfies`・`requirements_from_table`・`merge_requirements`・`check_requirements` の 5 本。

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --lib capability_requirement
cargo test -p fandhe-silicon-core --features test-support,fault-injection --test capability_requirement
cargo test -p fandhe-silicon-core --doc capability_requirement
grep -n 'pub mod capability_requirement' crates/core/src/lib.rs
```
