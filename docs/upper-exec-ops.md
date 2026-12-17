# 上の層の下-2 の窓口の型の所在（TASK-2398）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-2398。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| 型 | `UpperExec<'d>`（`crates/upper/src/exec_ops.rs`。`lib.rs` から `pub use`）。欄は下-2 の `Exec<'d>` が 1 つだけで、公開の欄は無い |
| 作る関数 | `UpperDevice::exec`・`UpperDevice::exec_with_default`（`crates/upper/src/device.rs`） |
| 読む関数 | `UpperExec::default_opt_in` |
| 操作と問合せ | `UpperExec::query_route`・`f16_fma`・`subgroup_sum_u32`・`subgroup_sum_f32`・`atomic_add`・`external_interop_shared_memory`・`hardware_ray_tracing`・`unified_memory_sharing`（`exec_ops.rs`） |
| 試験 | `crates/upper/tests/upper_exec_ops.rs` |
| 試験用の device | `Recorder`（`crates/upper/tests/common/mod.rs`）。`Overrides::query_ex` で能力の問合せの値を、どの鍵にも同じ値で差し替えられる |

## 関数ごとの動き

| 関数 | 動き |
| ---- | ---- |
| `UpperDevice::exec` | `Exec::deny_by_default` で作る。既定の opt-in は `OptIn::default()`（両方偽） |
| `UpperDevice::exec_with_default` | 渡した `OptIn` を既定にして `Exec::new` で作る |
| `UpperExec::default_opt_in` | 作るときに決めた既定を返す。既定を変える関数は無い |
| 操作と問合せの 8 つ | 下-2 の `Exec` の同名の関数を 1 回呼び、引数と結果（`Err` を含む）をそのまま返す。分岐・既定の補い・報告の作り直しは無い |

- 作る関数は呼ぶたびに新しい値を作り、契約の操作を呼ばない。同じ device から既定の違う値を同時に持てる。
- f32 の非正規化数の判定は `Exec` の値ごとに保持されるので、1 つ作って使い回す。
- `UpperDevice` と `Queue` の欄は `&dyn Device` の 1 つのまま。

## 試験

| 試験 | 入力 | 期待 |
| ---- | ---- | ---- |
| `exec_denies_by_default` | `exec()` | `default_opt_in()` が両方偽で、`OptIn::default()` と等しい |
| `exec_with_default_keeps_the_given_value` | 4 通りの `OptIn` で 4 つの値を同時に持つ | 全部作った後に読んでも、それぞれ渡した値と等しい |
| `cpu_route_operations_write_the_expected_values` | 上書き「CPU だけ」で `f16_fma`・`subgroup_sum_u32`・`subgroup_sum_f32`・`atomic_add` を host の小さい列で呼ぶ | 4 つとも `Outcome::Ran`（`Route::Cpu`）で、出力がリテラルの期待と一致 |
| `creating_exec_calls_no_contract_operation` | `exec()` と `exec_with_default` の 4 通りを作って `default_opt_in()` を読む | `Recorder` の呼び出しの記録が空 |
| `constant_unavailable_operations_report_no_route` | 4 通りの `OptIn` で定数の 3 入口を呼ぶ | 3 つとも `Unavailable`（経路なし）で、`query_route` の報告と等しい |
| `query_route_matches_the_cpu_route_of_an_operation` | 上書き「CPU だけ」で `subgroup_sum_u32` の `query_route` | 経路が `Route::Cpu` |
| `operation_errors_pass_through_unchanged` | 長さの合わない列で `f16_fma` を呼ぶ | `Err` がそのまま返る |
| `default_exec_denies_fallback_without_override` | 非対応の device で `exec()` と上書きなしの 4 操作 | 4 つとも `Unavailable`（経路なし・`OptInNotGiven`）で、出力は変わらず、`submit` の記録が無い |
| `deny_override_never_runs_a_fallback` | 非対応の device で既定 4 通りに上書き（両方偽）の 4 操作 | 4 つとも `Unavailable` で、出力は変わらない |
| `opt_in_results_match_direct_exec` | 既定 4 通り × 上書き 5 通り × 能力 3 通り × 4 操作を、窓口と `Exec::new` の直接で呼ぶ | 結果・出力・呼び出しの記録が等しく、記録は能力の問合せ 1 回。結果の内訳は `Unavailable` 40・`Ran` 40・`Err` 160 |
| `override_applies_to_one_call_only` | 既定が両方偽で、上書きなし・CPU だけ・上書きなしの順に呼ぶ | `Unavailable`・`Ran`・`Unavailable`。各回の後も `default_opt_in()` は同じ |
| `deny_override_wins_over_permissive_default` | 既定が CPU だけで、上書き（両方偽）の次に上書きなし | `Unavailable`、次は `Ran` |
| `query_route_reports_match_direct_exec` | 既定 4 通り × 上書き 5 通り × 能力 3 通り × 4 操作の `query_route` を、窓口と `Exec::new` の直接で呼ぶ | 報告（`Err` を含む）と呼び出しの記録が等しく、記録は能力の問合せ 1 回。経路の内訳は、なし・`Native`・`GpuEmulated`・`Cpu` が各 40、`Err` が 80 |
| `query_route_reports_gpu_emulated_for_f16_fma` | 非対応の device で、上書き「GPU だけ」の `f16_fma` の `query_route` | 経路が `GpuEmulated`、`native_reason` が `CapabilityUnsupported(Some(NotSupported))`、`fallback_reason` と `f32_denormal` が無く、`observed_level` が `Unsupported` |
| `native_reason_and_observed_level_pass_through` | 非対応（理由 4 通り）と段階 S0・S1 で、上書き（両方偽）と「CPU だけ」の 4 操作を `query_route` と入口で呼ぶ | 両方の報告で、`native_reason` は非対応なら渡した理由、S0・S1 なら `CapabilityUnknown`。`observed_level` は差し替えた段階のままで、経路は `None` と `Cpu` |
| `operation_reports_match_query_route` | 既定 4 通り × 上書き 5 通り × 能力 3 通り × 4 操作を、同じ窓口の `query_route`、入口の順に呼ぶ | 入口が `Ok` の組は報告が `query_route` の報告と等しく、`Ran` は経路あり、`Unavailable` は経路なし。件数は一致 80・`Err` 160 |
| `zero_elements_error_matches_direct_exec` | 要素数 0 で、既定 4 通り × 上書き 5 通り × 4 操作を呼ぶ | `Err(InvalidArgument(_))` で直接と等しく、出力は変わらず、呼び出しの記録が空 |
| `gpu_only_error_matches_direct_exec` | 非対応の device で、上書き「GPU だけ」の 4 操作 | 操作名と `Metal` を持つ `Err(Unsupported { .. })` で直接と等しく、出力は変わらない |
| `constant_unavailable_operations_ignore_opt_in_and_capability` | 既定 4 通り × 上書き 5 通り × 能力（非対応・S2）で定数の 3 入口を呼ぶ | 3 つとも `Unavailable`（経路なし）で、`native_reason` と `fallback_reason` が `SemanticsNotPreservable`、`observed_level` が無く、呼び出しの記録が空 |

## 確かめ方

```text
cargo test -p fandhe-silicon-upper --test upper_exec_ops
make upper-source-check
make upper-layer-check
```
