# 下-2 の共有・レイトレーシング・統合メモリの 3 つの入口の所在（TASK-926）

下-2（`crates/exec`）の `Exec::external_interop_shared_memory`・`Exec::hardware_ray_tracing`・`Exec::unified_memory_sharing` と、定数 `SEMANTICS_NOT_PRESERVABLE` の所在と動きをまとめる。
private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-926。
`docs/exec-skeleton-types.md`・`docs/exec-fault-injection.md`・`docs/exec-cpu-route.md` にある、3 つの入口が `Unsupported` を返すという行は記録した時点の値で、今の値はこの頁。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| 入口 | `crates/exec/src/entry.rs` の `Exec::external_interop_shared_memory`・`Exec::hardware_ray_tracing`・`Exec::unified_memory_sharing` |
| 報告の組み立て | 同じファイルの `no_route_report`（非公開の関数。3 入口・計算の経路を持たない 2 つの入口・`query_route` が共有） |
| 操作の識別子 | `crates/exec/src/route.rs` の `OpId::ExternalInteropSharedMemory`・`OpId::HardwareRayTracing`・`OpId::UnifiedMemorySharing`（この順） |
| 識別子の一覧 | 同じファイルの `pub const SEMANTICS_NOT_PRESERVABLE: &[OpId]`（上の 3 値をこの順に持つ。`lib.rs` から再公開） |
| 理由の値 | 同じファイルの `UnavailableReason::SemanticsNotPreservable` |
| 試験 | `crates/exec/tests/three_entries.rs` と、`crates/exec/src/entry.rs` の単体試験 `tests::constant_lists_exactly_the_semantics_reason_ops`・`crates/exec/tests/fault_injection_ports.rs` の `ports_on_three_entry_ops_leave_reports_and_query_ex_untouched`・`crates/exec/tests/no_route_ops.rs` の `semantics_not_preservable_lists_three_ops_in_order` |

## 入口の返り値

引数は `opt_in: Option<OptIn>` だけで、返り値は `Result<Outcome, ContractError>`。能力・`opt_in`・device の状態によらず、いつも次を返す。

| 返り値 | 内容 |
| ------ | ---- |
| `Ok(Outcome::Unavailable { report })` | 計算はしない。`report` は下の表 |

device の関数を呼ばず、代わりの計算もしない。

## 報告の欄

3 入口と `Exec::query_route` は同じ報告を返す。

| 欄 | 値 |
| -- | -- |
| `op` | その入口の識別子 |
| `route` | `None` |
| `native_reason`・`fallback_reason` | どちらも `Some(UnavailableReason::SemanticsNotPreservable)` |
| `observed_level`・`f32_denormal` | `None` |

`Exec::query_route` にこの 3 つの識別子を渡すと、`query_ex` を呼ばずに入口と等しい報告を `Ok` で返す。

## 試験用の口との関係

feature `fault-injection` の `Exec::force_unsupported`・`Exec::inject_denormal` にこの 3 つの識別子を渡しても、どの操作の報告も変わらない（理由は `ForcedUnsupported` にならない）。

## 期待を変えた既存の試験

| ファイル | 試験 |
| -------- | ---- |
| `crates/exec/src/entry.rs` | `tests::three_entries_are_unavailable_for_any_opt_in`（旧名 `three_entries_are_unsupported_for_any_opt_in`） |
| `crates/exec/src/entry.rs` | `forced_tests::force_does_not_touch_three_entries` |
| `crates/exec/tests/fault_injection_ports.rs` | `ports_do_not_touch_three_entries`（補助関数 `call_three_entries`） |
| `crates/exec/tests/opt_in_default.rs` | `chosen_route_does_not_write_output` の 3 つの入口の行 |
| `crates/exec/tests/unsupported_fields.rs` | `unsupported_carries_entry_name_and_device_backend` の 3 つの入口の呼び出し |

どれも報告の 6 欄を上の表の値と 1 欄ずつ照らす。

## 試験

`crates/exec/tests/three_entries.rs` は、`Device`・`Capabilities` の呼び出しを 1 つの数で数える device（中は `StubDevice`）を使う。
3 入口 × 既定の印 4 通り × 上書き 5 通り × 能力の答え 5 通りを回す。

| 試験 | 流れる feature | 内容 |
| ---- | -------------- | ---- |
| `entries_return_fixed_report` | すべて | 報告の 6 欄が上の表の値 |
| `query_route_equals_entry_report` | すべて | `Exec::query_route` が `Ok` で、入口の報告と等しい |
| `entries_do_not_call_device` | すべて | 入口と `query_route` の呼び出しの前後で数の増えが 0。対照の `subgroup_sum_u32` では増える |
| `constant_matches_entry_reports` | すべて | `SEMANTICS_NOT_PRESERVABLE` が 3 値とこの順で等しく、3 入口の報告の `op` の並びと等しい |
| `lower_layer_results_are_unchanged` | すべて | 入口の呼び出しの前後で、`StubDevice` を直に呼んだ結果（能力の問合せ・`max_buffer_bytes`・`compute()` の有無・空の記録の投入と `poll`）が等しい |
| `fault_injection::test_ports_do_not_change_reports` | `fault-injection` | `force_unsupported`・`inject_denormal` を 3 値にかけても、3 入口と `query_route` の報告が変わらない。4 つの操作の `query_route` も同じ |
| `native_blocking_wait::entries_write_nothing_and_run_nothing` | `native-blocking-wait` | 出力と印の buffer が変わらず、`native_kernel_requests()` が増えず、`Outcome::Ran` が 0 件 |
| `native_blocking_wait::forced_entries_write_nothing_and_run_nothing` | `native-blocking-wait` かつ `fault-injection` | 3 つの操作へ `force_unsupported` をかけた `Exec` でも、出力と印の buffer が変わらず、`native_kernel_requests()` が増えない（強制なしの `entries_write_nothing_and_run_nothing` と同じ確かめを共有） |
| `native_blocking_wait::entries_are_unchanged_after_lost` | `native-blocking-wait` | `simulate_native_kernels_lost()` の後も報告が変わらず、数の増えが 0。対照の `subgroup_sum_f32` は `DeviceLost` |
| `entry::tests::constant_lists_exactly_the_semantics_reason_ops` | すべて（crate の中） | すべての `OpId` で、報告の理由が `SemanticsNotPreservable` であることと定数に入っていることが一致する |
| `fault_injection_ports.rs` の `ports_on_three_entry_ops_leave_reports_and_query_ex_untouched` | `fault-injection` | 3 値への `force_unsupported`・差し込みの前後で、`query_route` の報告が変わらず、`query_ex` の呼び出しが 0 回 |
| `no_route_ops.rs` の `semantics_not_preservable_lists_three_ops_in_order` | すべて | `SEMANTICS_NOT_PRESERVABLE` が 3 値をこの順で持つ |

## 完了の条件の確かめ

PR #22404（`dc5ffc2bf77f0fc08afcab69aa5988fa15793d31`）と PR #22410（`a3f1e166fc970f9f2e01bf13cee1eadd2728e64c`）が足した名前の所在、試験の件数、`#[ignore` の数、依存と `unsafe` の差、検査の出力、CI の run を、コマンドと出力だけで残す。測った main は `321951276c5e64f84dda6e120b77985b8b897d7f`。

| 段 | PR | squash |
| -- | -- | ------ |
| 2/4 | #22404 | `dc5ffc2bf77f0fc08afcab69aa5988fa15793d31` |
| 3/4 | #22410 | `a3f1e166fc970f9f2e01bf13cee1eadd2728e64c` |

### 足した名前の所在

```text
$ git grep -n -E '^ +(ExternalInteropSharedMemory|HardwareRayTracing|UnifiedMemorySharing),|pub const SEMANTICS_NOT_PRESERVABLE|pub use route::SEMANTICS' -- crates/exec/src/route.rs crates/exec/src/lib.rs
crates/exec/src/lib.rs:54:pub use route::SEMANTICS_NOT_PRESERVABLE;
crates/exec/src/route.rs:36:    ExternalInteropSharedMemory,
crates/exec/src/route.rs:38:    HardwareRayTracing,
crates/exec/src/route.rs:40:    UnifiedMemorySharing,
crates/exec/src/route.rs:44:pub const SEMANTICS_NOT_PRESERVABLE: &[OpId] = &[
```

```text
$ git grep -n -E 'fn (three_entries_are_unavailable_for_any_opt_in|ports_on_three_entry_ops_leave_reports_and_query_ex_untouched|semantics_not_preservable_lists_three_ops_in_order|constant_lists_exactly_the_semantics_reason_ops|entries_return_fixed_report|query_route_equals_entry_report|entries_do_not_call_device|constant_matches_entry_reports|lower_layer_results_are_unchanged|test_ports_do_not_change_reports|entries_write_nothing_and_run_nothing|entries_are_unchanged_after_lost)\(' -- crates/exec
crates/exec/src/entry.rs:882:    fn three_entries_are_unavailable_for_any_opt_in() {
crates/exec/src/entry.rs:1167:    fn constant_lists_exactly_the_semantics_reason_ops() {
crates/exec/tests/fault_injection_ports.rs:605:fn ports_on_three_entry_ops_leave_reports_and_query_ex_untouched() {
crates/exec/tests/no_route_ops.rs:119:fn query_route_equals_entry_report() {
crates/exec/tests/no_route_ops.rs:213:fn semantics_not_preservable_lists_three_ops_in_order() {
crates/exec/tests/three_entries.rs:236:fn entries_return_fixed_report() {
crates/exec/tests/three_entries.rs:251:fn query_route_equals_entry_report() {
crates/exec/tests/three_entries.rs:269:fn entries_do_not_call_device() {
crates/exec/tests/three_entries.rs:303:fn constant_matches_entry_reports() {
crates/exec/tests/three_entries.rs:342:fn lower_layer_results_are_unchanged() {
crates/exec/tests/three_entries.rs:393:    fn test_ports_do_not_change_reports() {
crates/exec/tests/three_entries.rs:506:    fn entries_write_nothing_and_run_nothing() {
crates/exec/tests/three_entries.rs:559:    fn entries_are_unchanged_after_lost() {
```

### `cargo test -p fandhe-silicon-exec --locked` の件数

| feature | 終了コード | passed | failed | ignored | `--test three_entries` の passed |
| ------- | ---------- | ------ | ------ | ------- | -------------------------------- |
| なし | 0 | 139 | 0 | 0 | 5 |
| `native-blocking-wait` | 0 | 184 | 0 | 0 | 7 |
| `fault-injection` | 0 | 177 | 0 | 0 | 6 |
| `--all-features` | 0 | 222 | 0 | 0 | 8 |

### `#[ignore` の数（行頭の属性の行）

```text
$ git grep -h '^ *#\[ignore' -- crates/exec | wc -l
0
```

### 依存と `unsafe` の差（各 squash そのものの差）

どちらの squash も、依存のファイルの差の行数・`unsafe` を含む行の差の数・足した `#[ignore` の行の数は 0。

```text
$ git diff --stat <squash>^..<squash> -- Cargo.toml Cargo.lock deps-approved.toml crates/exec/Cargo.toml | wc -l
0
$ git diff -U0 <squash>^..<squash> -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe
0
$ git diff -U0 <squash>^..<squash> | grep -c '^+ *#\[ignore'
0
```

### `make exec-surface-check`

```text
$ make exec-surface-check
record: commit=321951276c5e64f84dda6e120b77985b8b897d7f rs_files=35 build_rs=no env_fs=0 items_default=464 items_all=516 port_names_default=0 port_names_all=6 port_names_missing_all=0 op_fns=9 op_fns_with_report=9 other_fns=5 unlisted_fns=0 shader_inputs=0
ok: exec surface check passed
```

### CI の run

PR #22410 を祖先に持つ main の push の run。

```text
$ gh run view 50104781112 --json headSha,conclusion,workflowName
{"conclusion":"success","headSha":"c11c54936f34a3f3bd5910e75edf94e50fcb3b97","workflowName":"CI"}
$ git merge-base --is-ancestor a3f1e166fc970f9f2e01bf13cee1eadd2728e64c c11c54936f34a3f3bd5910e75edf94e50fcb3b97 && echo ancestor
ancestor
```
