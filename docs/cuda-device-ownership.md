# CUDA の背後実装の device の所有形態

CUDA の背後実装の `DeviceProvider::request` が `DeviceOwnership` を扱う動きの所在と、本リポで観測できる事実を置く。
private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-172。device の取得の全体は [cuda-device-request](cuda-device-request.md) にある。

## 所在

| 項目 | 事実 |
| ---- | ---- |
| 実装 | `crates/contract/src/backend_cuda.rs` の `check_request`・`adopt_payload`・`open_device_with` と `impl Drop for CudaDevice` |
| cfg | feature `backend-cuda` かつ `not(target_arch = "wasm32")` |
| 契約の文 | `CudaDeviceProvider` の rustdoc |

## `Imported`

| 項目 | 事実 |
| ---- | ---- |
| 受ける中身 | `NativeDeviceHandle::new` に包んだ `Arc<cudarc::driver::CudaContext>`。版の違う cudarc の型は別の型なので受けない |
| 拒む中身 | 型の違うものと、`CudaContext::is_event_tracking` が偽の context。device を作る前に `InvalidCombination` を返す |
| 照らす順 | 背後実装、プロファイル、所有形態の中身、driver の版。先に当たったものが返る |
| 組み立て | context は作り直さず、渡されたものの上に stream を新しく作る。渡した側の stream は取り込まない |
| 共有 | しない。同じ context を渡しても `request` のたびに別の device になり、互いのバッファは `DeviceMismatch` |
| 落とすとき | 積んだ仕事の終わりを確かめてから device が作った物を片づけ、context への参照を手放す |

### cudarc が context ごとに覚える失敗

cudarc は、値を返せない所（`Drop` など）で起きた失敗を context ごとに 1 つ覚え、その context の次の呼び出しが取り出して返す（`CudaContext::record_err`・`check_err`）。覚えた失敗は、渡した側と device のどちらのものかを区別しない。

| 渡した側の失敗が残っているとき | 動き |
| ------------------------------ | ---- |
| `request` | `DeviceUnavailable`。失敗は取り出されるので、次の `request` は通る |
| device の操作 | その失敗を自分の失敗として返すことがある。取り出された失敗は、渡した側にはもう返らない |
| device を落とすとき | 失敗を先に取り出してから stream を同期するので、device が作った物は残らない |

## 試験

device に触らないもの:

| 試験 | 確かめること |
| ---- | ------------ |
| `an_imported_payload_of_another_type_is_an_invalid_combination`（`crates/contract/tests/backend_cuda_request.rs`） | `u8`・`Arc<u8>`・`Option<Arc<CudaContext>>`・`Weak<CudaContext>` が `InvalidCombination` で、文言が受ける型を名指す |
| `the_request_checks_come_before_an_injected_failure`（`crates/contract/tests/backend_cuda_fault.rs`、feature `fault-injection`） | 型の違う中身は、差し込みの入口でも本物と同じ値 |
| `a_payload_of_the_asked_type_is_adopted_as_given`（`backend_cuda.rs` の `imported_payload_tests`。下の 3 つも同じ） | 合う中身は、渡された参照がそのまま使われる |
| `a_payload_of_another_type_is_refused_without_asking_it` | 型が違えば、event の記録の有無を聞かずに拒む |
| `a_payload_that_stopped_event_tracking_is_refused` | 記録を止めたものは拒み、参照を残さない |
| `a_refused_payload_does_not_reach_the_driver` | 拒む中身は driver の確かめに届かない。合わないプロファイルは中身より先に拒む |

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda --test backend_cuda_request
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --test backend_cuda_fault
cargo test -p fandhe-silicon-contract --features backend-cuda --lib imported_payload_tests
```

device の要るものは `crates/contract/tests/backend_cuda_imported.rs`（feature `backend-cuda`）に置く。どれも `#[ignore = "requires a CUDA device"]` を付けていて、`--ignored` を付けたときだけ走る。

| 試験 | 確かめること |
| ---- | ------------ |
| `an_imported_device_adopts_the_given_context_and_round_trips_bytes` | `ownership()` が `Imported`、`adapter_name` が渡した context の名前で始まり、書いた値を読み戻せる |
| `dropping_an_imported_device_releases_what_it_made_and_keeps_the_given_context` | 投入を待たずに落とした後、context への参照の数が渡す前に戻り、渡した側の stream とバッファが使える |
| `destroying_an_imported_device_releases_what_it_made_and_keeps_the_given_context` | `destroy` でも同じ |
| `a_failure_of_the_given_side_does_not_keep_what_the_device_made` | 渡した側の失敗が残っていても同じ |
| `devices_on_one_given_context_do_not_share` | 同じ context の 2 つの `Imported` と `ProductIndependent` は世代が違い、互いのバッファが `DeviceMismatch` |
| `a_failure_left_before_the_request_fails_it_once` | 残った失敗で `request` が 1 回だけ `DeviceUnavailable` になる |
| `a_failure_of_the_given_side_is_returned_by_the_next_operation` | 残った失敗を次の `upload` が返し、その次は通る |
