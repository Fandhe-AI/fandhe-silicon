# CUDA の背後実装の sticky error を受けたときのロストへの移し（TASK-194）の所在と本リポの現状

TASK-194 の作業のうち、CUDA の背後実装が CUDA の呼び出しの sticky error を受けたときに device をロストへ移す経路の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-194。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装のファイル | `crates/contract/src/backend_cuda.rs` | 同左 |
| sticky error の判定 | `sticky_error_description`。11 の値に説明を返し、ほかは `None`。driver を呼ばない | `git grep -n -F "fn sticky_error_description(" -- crates/contract/src/backend_cuda.rs` |
| ロストの理由 | `sticky_lost_reason`。`Unrecoverable("<CUresult の名前>: <説明>")` | `git grep -n -F "fn sticky_lost_reason(" -- crates/contract/src/backend_cuda.rs` |
| ロストへ移す 1 か所 | `CudaDevice::enter_lost_if_sticky` | `git grep -n -F "fn enter_lost_if_sticky(" -- crates/contract/src/backend_cuda.rs` |
| 通知を錠の外で呼ぶ所 | `CudaDevice::deliver_lost`。操作の先頭で作る `LostDelivery` と `drive_callbacks` から呼ばれる | `git grep -n -F -e "fn deliver_lost(" -e "struct LostDelivery" -- crates/contract/src/backend_cuda.rs` |
| ロストの後の操作の拒否 | [cuda-device-lost](cuda-device-lost.md) | 同左 |

## sticky error の判定とロストへの移し（1/2）

sticky error に当たる値は次の 11。

`CUDA_ERROR_ILLEGAL_ADDRESS`・`CUDA_ERROR_LAUNCH_TIMEOUT`・`CUDA_ERROR_ASSERT`・`CUDA_ERROR_HARDWARE_STACK_ERROR`・`CUDA_ERROR_ILLEGAL_INSTRUCTION`・`CUDA_ERROR_MISALIGNED_ADDRESS`・`CUDA_ERROR_INVALID_ADDRESS_SPACE`・`CUDA_ERROR_INVALID_PC`・`CUDA_ERROR_LAUNCH_FAILED`・`CUDA_ERROR_MPS_CLIENT_TERMINATED`・`CUDA_ERROR_EXTERNAL_DEVICE`

| 場面 | 動き |
| ---- | ---- |
| sticky error を受けた呼び出し | 世代を取り直してからロスト済みにし、その時点で登録されていた通知先を取り出す。受けた呼び出しは移した後の世代の `DeviceLost { generation }` を返す（`poll` は `Lost`） |
| 通知 | 操作が device の錠を放してから、通知先を `Unrecoverable` の理由で 1 回呼び、登録の世代が古い完了の callback を `Lost` で 1 回ずつ呼ぶ |
| sticky error でない失敗 | 今までの値のまま（`submit` の `record_event` の `CUDA_ERROR_INVALID_VALUE` は `BackendFailure`）。ロスト済みにならず、世代は変わらず、通知は届かない |
| ロストの後の操作 | 今の世代の `DeviceLost`（`poll` は `Lost`）。世代は動かず、通知は増えない |

device に触らない試験（`sticky_error_tests`）:

| 試験 | 照らす値 |
| ---- | -------- |
| `sticky_error_description_covers_the_eleven_codes_and_not_the_others` | 11 の値は空でない 1 行の英語の説明、成功・引数・メモリ不足・成果物・context・起動の資源・不明などの 16 の値は `None` |
| `sticky_lost_reason_carries_the_name_and_the_description` | 11 の値の理由が `Unrecoverable("<名前>: <説明>")`。`CUDA_ERROR_ILLEGAL_ADDRESS` は `"CUDA_ERROR_ILLEGAL_ADDRESS: a kernel accessed an invalid memory address"`。16 の値は `None` |
| `mark_keeps_the_callback_until_the_notice_is_taken` | 別の錠を持ったまま移しても通知先は呼ばれず、世代は源の値に進む。通知を取り出して呼ぶと 1 回届き、2 回目の取り出しは `None` |
| `mark_is_once_and_a_later_callback_is_not_noticed` | 2 回目の移しは `Ok(false)` で世代と通知を変えない。移した後に登録した通知先は通知に入らない |
| `mark_with_an_exhausted_source_changes_nothing` | 源が尽きていれば `Err` で、ロスト済みにならず世代も通知も変わらない。登録は残る |
| `injection_replaces_one_matching_result_only` | 試験のビルドの差し替えは、名前の合う呼び出しの結果を 1 回だけ仕込んだ値の失敗にする |

device の要る試験（`sticky_error_device_tests`）。どの試験も CUDA の device に触るので `#[ignore]` を付け、通常の確認では走らず `ignored` になる。どの試験も本体を別のスレッドで流し、60 秒以内に終わらなければ失敗とする。CUDA の呼び出しの結果を試験のビルドの差し替えで置き換える。

| 試験 | 差し込む所 | 照らす値 |
| ---- | ---------- | -------- |
| `a_sticky_error_on_each_call_path_returns_device_lost_and_notifies_once` | `allocate` の `alloc_zeros`・`synchronize`、`upload` の `memcpy_htod`、`download_blocking` の `memcpy_dtoh`・`synchronize`、`create_pipeline` の `bind_to_thread`・`cuModuleLoadData`・`cuModuleGetFunction`、`submit` の `record_event`、dispatch を記録した `submit` の `bind_to_thread`・`cuFuncGetParamInfo`・`device_ptr`・`cuLaunchKernel`、コピーの `submit` の `memcpy_dtod`、クリアの `submit` の `memset_zeros`、門を仕込んだ `submit` の `launch_host_function`、門で止めた投入の `wait_blocking` の `event_synchronize`（`CUDA_ERROR_ILLEGAL_ADDRESS`） | 17 通りとも `Err(DeviceLost { generation: generation() })` で、世代が前より大きく、通知の列が `CUDA_ERROR_ILLEGAL_ADDRESS` の理由の 1 件 |
| `a_sticky_error_while_freeing_loses_the_device` | `free` の `memset_zeros`・`record_event`（`CUDA_ERROR_ILLEGAL_ADDRESS`） | `free` の後に、世代が前より大きく、ロスト済みで、通知の列がその理由の 1 件。その後の `allocate` は `DeviceLost` |
| `after_a_sticky_error_every_operation_returns_device_lost` | `submit` の `record_event`（`CUDA_ERROR_LAUNCH_FAILED`） | 受けた投入は `DeviceLost`。門で止めた前の投入に登録した完了の callback は、通知の後に `Lost` を 1 回受ける。その後の `allocate`・`upload`・`download_blocking`・`create_pipeline`・`submit`・`wait_blocking` は同じ世代の `DeviceLost`、`poll` は `Lost`、`on_complete` は `Lost` を 1 回。2 回繰り返しても世代と通知の列は変わらない |
| `a_sticky_error_from_the_event_query_loses_the_device` | 門で止めた投入の `poll` の完了の問い合わせ（`CUDA_ERROR_MISALIGNED_ADDRESS`） | `poll` は `Lost`、世代が前より大きく、通知の列がその理由の 1 件、その後の `allocate` は `DeviceLost` |
| `every_sticky_code_is_reported_with_its_own_name` | `submit` の `record_event`（11 の値を 1 つずつ） | どれも `DeviceLost` で、通知の列がその値の理由の 1 件 |
| `a_non_sticky_error_keeps_the_device` | `submit` の `record_event`（`CUDA_ERROR_INVALID_VALUE`） | `BackendFailure { op: "record_event", backend: Cuda }` で、ロスト済みにならず、世代が変わらず、通知は届かず、次の投入と `wait_blocking` が通る |

| 置き場 | cfg・feature |
| ------ | ------------ |
| `crates/contract/src/backend_cuda.rs` の `sticky_error_tests` | `test` |
| `crates/contract/src/backend_cuda.rs` の `sticky_error_device_tests` | `test`・`fault-injection`・`native-blocking-wait` |

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::sticky_error_tests
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait --lib backend_cuda::sticky_error_device_tests
```

1 行目は 6 件が通り、2 行目は 6 件が `ignored` になる。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/2 | sticky error を受けた呼び出しで device をロストへ移し、device の要る試験を足す | #3872 |
