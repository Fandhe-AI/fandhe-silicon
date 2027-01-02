# Vulkan の `download_async`（TASK-331）

## 所在

| 内容 | 場所 |
| ---- | ---- |
| 登録・判定・配達・取り消し | `crates/contract/src/backend_vulkan/readback.rs` |
| 投入・`upload`・`free`・破棄からの呼び出し | `crates/contract/src/backend_vulkan.rs` |
| 公開の口の試験 | `crates/contract/tests/backend_vulkan_download_async.rs` |

## 呼び出しの時点

- 投入の完了を待たずに戻る。feature `native-blocking-wait` の有無で変わらない。device はスレッドをまたげない（`Send` でも `Sync` でもない）ので、`wait_blocking`・`wait_device` の待ちとは重ならない
- 照らす順は `download_blocking` と同じ（ロスト → 別の device → 表に無い・世代違い → 確かめていない解決先 → 用途 `DOWNLOAD` → 範囲）。使用中のバッファは拒まない
- 拒否・長さ 0・待つ投入の無い読み戻しは、呼び出しの中で callback を 1 回呼ぶ。結果の領域は呼び出しの時点で確保し、できなければ `AllocationFailed`。長さ 0 は使用中のバッファでも待たず、バッファの領域に触らずに空の列を渡す
- 待つのは、呼び出しの時点で終わりを確かめていない投入のうち、そのバッファを使った番号。ほかの投入は、終わっていなくても失敗していても待たない
- バッファを最後に使った投入が呼ぶ前に失敗して終わっていれば、内容を渡さず `DeviceLost`（`download_blocking` も同じ）。Vulkan で投入が失敗として終わるのは device のロストだけである。`download_blocking` は、入口の照らしの後に呼び出しの中の回収で失敗が分かったときも `DeviceLost`（長さ 0 は見ない）。試験は `only_a_reclaimed_failure_of_the_last_use_is_reported` と、device の要る `reads_of_a_buffer_whose_last_use_failed_unobserved_are_lost`・`a_blocking_read_does_not_return_bytes_of_a_failure_found_inside_the_call`
- `wait_blocking` の待ちが失敗した投入が使ったバッファの `download_blocking` は、完了を確かめた後も内容を渡さず、`download_async` と同じ `BackendFailure`（長さ 0 は見ない。`download_blocking` の待ちは [vulkan-upload-download](vulkan-upload-download.md)。[vulkan-wait-blocking](vulkan-wait-blocking.md)）
- 問合せの結果の解決先は、解決の投入の完了を確かめていないことの照らしが先なので、`download_blocking`・`download_async` とも `InvalidArgument`

## 配達の点

- `submit`・`submit_many`・`poll`・`poll_ex`・`poll_device`・`allocate`・`on_complete`・`wait_blocking`・`wait_device`（`wait_*` は feature `native-blocking-wait` の下）の中で、呼んだスレッドが呼ぶ。待ちのスレッドは持たない
- ロストへ移る呼び出しの中でも、登録した世代の古い読み戻しに `DeviceLost` を渡す
- 待つ番号のどれかの完了を確かめられないとき（待ちの失敗の印が付いた番号。資源を手放した後も含む）は、内容を読まず `BackendFailure` を渡す
- callback は表の錠を放してから呼ぶ。1 つが panic しても残りを呼び、最初の panic を再送出する

## 待つ間の拒否と取り消し

| 操作 | 結果 |
| ---- | ---- |
| `upload` | `InvalidArgument` |
| そのバッファを使う記録を含む `submit`・`submit_many` | `InvalidArgument`（何も積まない） |
| そのバッファを使う記録を含む `submit_render`（契約の crate の単体試験のビルドに限る。ほかは `Unsupported`） | `InvalidArgument`（何も積まない） |
| 写し先にする `copy_target_to_buffer`（契約の crate の単体試験のビルドに限る。ほかは `Unsupported`） | 記録の時点で `InvalidArgument` |
| ほかの `download_async`・`download_blocking` | この待ちを理由には拒まない |
| `free`・`destroy`（バッファ） | 読み戻しを取り消し、呼び出しの中で `InvalidArgument` を 1 回渡す |

コピー・クリア・dispatch・解決の記録は受け付け、投入の時に拒む。

## device の破棄

- `Device::destroy` は、残る読み戻しに、投入の完了を待たずに `DeviceLost` を渡す
- `Drop` は、queue の仕事を待った後に、残る読み戻しを呼ぶ。完了を確かめたものは内容、ほかは `DeviceLost` か `BackendFailure`

## 確かめ方

device に触らない単体試験:

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::readback
```

Vulkan の device が要る試験（`--ignored`。`native-blocking-wait` を足した組でも同じ試験が走る）:

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection --test backend_vulkan_download_async -- --ignored --test-threads=1
cargo test -p fandhe-silicon-contract --features backend-vulkan,native-blocking-wait,fault-injection --test backend_vulkan_download_async -- --ignored --test-threads=1
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,fault-injection --lib backend_vulkan::readback::device_tests -- --ignored --test-threads=1
```
