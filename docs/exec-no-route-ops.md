# 下-2 の計算の経路を持たない 2 つの入口の所在（TASK-927）

下-2（`crates/exec`）の `Exec::integer_dot_product`・`Exec::atomic_outside_add` と、理由の値 `UnavailableReason::OutsideVocabulary` の所在と動きをまとめる。
private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-927（親の Issue は #2771）。
「7 つの入口」（`f16_fma` など）とは別の、計算の経路を持たない 2 つの入口として数える。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| 入口 | `crates/exec/src/entry.rs` の `Exec::integer_dot_product`・`Exec::atomic_outside_add` |
| 報告の組み立て | 同じファイルの `no_route_report`（`pub(crate) ではない非公開の関数。2 入口と `query_route` が共有） |
| 操作の識別子 | `crates/exec/src/route.rs` の `OpId::IntegerDotProduct`・`OpId::AtomicOutsideAdd` |
| 理由の値 | 同じファイルの `UnavailableReason::OutsideVocabulary` |
| 試験 | `crates/exec/tests/no_route_ops.rs`・`crates/exec/src/entry.rs` の単体試験・`Exec` の doctest |
| 公開の面の検査 | `scripts/exec-surface-check.sh` の `OP_FNS`（9 件） |

## 入口の返り値

引数は `opt_in: Option<OptIn>` だけで、返り値は `Result<Outcome, ContractError>`。能力・`opt_in`・device の状態によらず、いつも次を返す。

| 返り値 | 内容 |
| ------ | ---- |
| `Ok(Outcome::Unavailable { report })` | 計算はしない。`report` は下の表 |

下-1 の `query`・`query_ex`・`memory()`・`queue()`・`native_kernels()` を呼ばない。代わりの計算もしない。

## 報告の欄

2 入口と `Exec::query_route` は同じ報告を返す。

| 欄 | 値 |
| -- | -- |
| `op` | その操作 |
| `route` | `None` |
| `native_reason`・`fallback_reason` | どちらも `Some(UnavailableReason::OutsideVocabulary)` |
| `observed_level`・`f32_denormal` | `None` |

## 試験用の口との関係

feature `fault-injection` の `Exec::force_unsupported`・`Exec::inject_denormal` にこの 2 つの操作を渡しても、どの操作の報告も変わらない（理由は `ForcedUnsupported` にならない）。

## 任意のシェーダーを引数に取れないこと

`Exec` の rustdoc に doctest が 2 つある。1 つは `F16FmaOperands` を渡す呼び出しが通る例、もう 1 つは同じ形で引数の型だけを `PipelineInput` にした `compile_fail,E0308` の例。

## 試験

| 試験 | 内容 |
| ---- | ---- |
| `entries_return_unavailable_report` | 2 入口 ×（`None` と `Some` の 4 通り）× 既定の印の 4 通りで、報告の 6 欄が上の表と一致する |
| `reports_do_not_depend_on_capability` | `query_ex` の返りを 5 通りに変えても報告が等しい |
| `query_route_equals_entry_report` | `query_route` が `Ok` で入口の報告と等しい |
| `lower_layer_is_not_touched` | `query_ex`・`memory`・`queue` の呼び出しが 0 回 |
| `other_ops_are_unaffected` | 2 入口を呼んだ後の `f16_fma` の出力と報告が、呼ばない場合と等しい |
| `values_are_distinct` | 足した値が既存の値と互いに異なる |
| `test_ports_leave_no_route_ops_alone`（feature `fault-injection`） | 試験用の口を掛けても 2 入口と既存の 4 操作の報告が変わらない |

`make exec-surface-check` の `record:` の `op_fns` は 9、`op_fns_with_report` は 9。

## 段

| 段 | 内容 |
| -- | ---- |
| 1/2 | 2 つの入口・理由の値・`query_route`・試験・公開の面の検査の一覧 |
| 2/2 | 公開の引数の型の走査と完了の条件の確かめ |
