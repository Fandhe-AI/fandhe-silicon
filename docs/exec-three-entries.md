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
| 試験 | `crates/exec/tests/three_entries.rs` と、`crates/exec/src/entry.rs` の単体試験 `tests::constant_lists_exactly_the_semantics_reason_ops` |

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
| `native_blocking_wait::entries_are_unchanged_after_lost` | `native-blocking-wait` | `simulate_native_kernels_lost()` の後も報告が変わらず、数の増えが 0。対照の `subgroup_sum_f32` は `DeviceLost` |
| `entry::tests::constant_lists_exactly_the_semantics_reason_ops` | すべて（crate の中） | すべての `OpId` で、報告の理由が `SemanticsNotPreservable` であることと定数に入っていることが一致する |
