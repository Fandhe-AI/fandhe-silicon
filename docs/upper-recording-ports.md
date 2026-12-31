# 上の層の追加の記録の口（TASK-2394）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-2394。

## 口

| 型 | 口 |
| -- | -- |
| `CommandEncoder`（`crates/upper/src/encoder.rs`） | `copy_buffer_to_buffer`・`clear_buffer`・`resolve_query_set`・`write_timestamp` |
| `ComputePass`・`ComputePassWithPipeline`・`ComputePassReady`（`crates/upper/src/pass.rs`） | `write_timestamp` |
| `QuerySet`（`crates/upper/src/query_set.rs`） | `create`・`ty`・`count`・`destroy` |

## 試験

doctest は `QuerySet` の型と `QuerySet::destroy` の rustdoc にある。

### `crates/upper/tests/upper_copy_clear.rs`

- `copy_buffer_to_buffer_passes_the_arguments_and_returns_the_contract_value`
- `clear_buffer_passes_the_arguments_and_returns_the_contract_value`
- `copy_buffer_to_buffer_returns_each_contract_value_as_is`
- `clear_buffer_returns_each_contract_value_as_is`
- `copy_buffer_to_buffer_does_not_check_the_arguments_itself`
- `clear_buffer_does_not_check_the_arguments_itself`

### `crates/upper/tests/upper_query_set.rs`

- `create_calls_the_contract_once_and_keeps_the_type_and_count`
- `create_returns_the_contract_error`
- `resolve_query_set_passes_the_arguments_and_returns_the_contract_value`
- `resolve_query_set_returns_the_contract_error`
- `write_timestamp_passes_the_arguments_and_returns_the_contract_value`
- `write_timestamp_returns_the_contract_error_and_keeps_the_recording_usable`
- `write_timestamp_on_each_stage_accepts_calls_after_an_error`
- `destroy_passes_the_handle_to_the_contract`
- `destroy_with_the_set_of_another_device_does_nothing`
- `dropping_a_query_set_does_not_destroy_it`
- `create_returns_the_scripted_handle_and_errors_as_is`
- `resolve_query_set_returns_each_scripted_value_as_is`
- `write_timestamp_on_each_stage_returns_each_scripted_value_as_is`

## 確かめ方

```text
cargo test -p fandhe-silicon-upper --locked --test upper_copy_clear
cargo test -p fandhe-silicon-upper --locked --test upper_query_set
RUSTC_BOOTSTRAP=1 cargo test -p fandhe-silicon-upper --locked --doc
```

どの試験もスタブの上で走り、GPU は要らない。
