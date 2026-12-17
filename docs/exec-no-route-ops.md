# 下-2 の計算の経路を持たない 2 つの入口の所在（TASK-927）

下-2（`crates/exec`）の `Exec::integer_dot_product`・`Exec::atomic_outside_add` と、理由の値 `UnavailableReason::OutsideVocabulary` の所在と動きをまとめる。
private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-927（親の Issue は #2771）。
「7 つの入口」（`f16_fma` など）とは別の、計算の経路を持たない 2 つの入口として数える。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| 入口 | `crates/exec/src/entry.rs` の `Exec::integer_dot_product`・`Exec::atomic_outside_add` |
| 報告の組み立て | 同じファイルの `no_route_report`（非公開の関数。2 入口と `query_route` が共有） |
| 操作の識別子 | `crates/exec/src/route.rs` の `OpId::IntegerDotProduct`・`OpId::AtomicOutsideAdd` |
| 理由の値 | 同じファイルの `UnavailableReason::OutsideVocabulary` |
| 試験 | `crates/exec/tests/no_route_ops.rs`・`crates/exec/src/entry.rs` の単体試験・`Exec` の doctest |
| 公開の面の検査 | `scripts/exec-surface-check.sh` の `OP_FNS`（9 件）と、公開の引数・戻り値・欄に現れるシェーダー・成果物の型と引数の `str` の走査 |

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
| `native_blocking_wait::entries_stay_unavailable_after_lost`（feature `native-blocking-wait`） | `simulate_native_kernels_lost()` の後も、2 入口が `Ok` で理由 `OutsideVocabulary` の報告を返し、`query_route` と等しい。対照の `subgroup_sum_f32` は `DeviceLost` |
| `test_ports_leave_no_route_ops_alone`（feature `fault-injection`） | 試験用の口を掛けても 2 入口と既存の 4 操作の報告が変わらない |

`make exec-surface-check` の `record:` の `op_fns` は 9、`op_fns_with_report` は 9、末尾の `shader_inputs` は 0。

`shader_inputs` は、`crate_id` 0 の公開の関数（トレイトのメソッドと実装を含む）の引数・戻り値・型引数の境界と、公開の型の欄に現れる `PipelineInput`・`PipelineHandle`・`SpirvModule`・`NativeKernelRequest` を、default と all-features の和集合で数えた件数。引数（型引数の境界を含む）の `str` も数える。違反は `violation: check=shader-input` の行に出る。

## 完了の条件の確かめ

PR #22392（`7ced62adc576e1f9d65c0dc431cf5f699f7ef721`）が足した名前の所在、`#[ignore` の数、依存と `unsafe` の差、検査の出力、CI の run を、コマンドと出力だけで残す。

### 足した名前の所在

```text
$ git grep -n -E 'pub fn (integer_dot_product|atomic_outside_add|query_route)|fn no_route_report|^ +(IntegerDotProduct|AtomicOutsideAdd|OutsideVocabulary),' -- crates/exec/src
crates/exec/src/entry.rs:82:fn no_route_report(op: OpId) -> RouteReport {
crates/exec/src/entry.rs:272:    pub fn query_route(
crates/exec/src/entry.rs:553:    pub fn integer_dot_product(&self, opt_in: Option<OptIn>) -> Result<Outcome, ContractError> {
crates/exec/src/entry.rs:563:    pub fn atomic_outside_add(&self, opt_in: Option<OptIn>) -> Result<Outcome, ContractError> {
crates/exec/src/route.rs:32:    IntegerDotProduct,
crates/exec/src/route.rs:34:    AtomicOutsideAdd,
crates/exec/src/route.rs:52:    OutsideVocabulary,
```

```text
$ git grep -n -E 'fn (entries_return_unavailable_report|reports_do_not_depend_on_capability|query_route_equals_entry_report|lower_layer_is_not_touched|other_ops_are_unaffected|values_are_distinct|test_ports_leave_no_route_ops_alone)\(' -- crates/exec
crates/exec/src/entry.rs:1464:    fn test_ports_leave_no_route_ops_alone() {
crates/exec/tests/no_route_ops.rs:93:fn entries_return_unavailable_report() {
crates/exec/tests/no_route_ops.rs:107:fn reports_do_not_depend_on_capability() {
crates/exec/tests/no_route_ops.rs:118:fn query_route_equals_entry_report() {
crates/exec/tests/no_route_ops.rs:136:fn lower_layer_is_not_touched() {
crates/exec/tests/no_route_ops.rs:151:fn other_ops_are_unaffected() {
crates/exec/tests/no_route_ops.rs:182:fn values_are_distinct() {
```

### `#[ignore` の数（行頭の属性の行）

```text
$ git grep -h '^ *#\[ignore' -- crates/exec | wc -l
0
```

### 依存と `unsafe` の差（PR #22392 の squash そのものの差）

依存のファイルの差の行数・`unsafe` を含む行の差の数・足した `#[ignore` の行の数。

```text
$ git diff --stat 7ced62ad^..7ced62ad -- Cargo.toml Cargo.lock deps-approved.toml crates/exec/Cargo.toml | wc -l
0
```

```text
$ git diff -U0 7ced62ad^..7ced62ad -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe
0
```

```text
$ git diff -U0 7ced62ad^..7ced62ad | grep -c '^+ *#\[ignore'
0
```

### `make exec-surface-check`

走査を足したコミットの clean な作業ツリーでの出力。

```text
$ make exec-surface-check
record: commit=d935e15cf78d281d01dbfb6521d67218771c2c2f rs_files=34 build_rs=no env_fs=0 items_default=459 items_all=511 port_names_default=0 port_names_all=6 port_names_missing_all=0 op_fns=9 op_fns_with_report=9 other_fns=5 unlisted_fns=0 shader_inputs=0
ok: exec surface check passed
```

### CI の run

PR #22392 を祖先に持つ main の push の run。

```text
$ gh run view 50063585078 --json headSha,conclusion,workflowName
{"conclusion":"success","headSha":"1822975e1699fc39afdce68959b8cf5d34285928","workflowName":"CI"}
```
