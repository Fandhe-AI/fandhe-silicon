# CUDA の背後実装の timeline semaphore の取り込みの照らし（TASK-727）の所在と本リポの現状

TASK-727 の作業のうち、CUDA の背後実装の `import_semaphore_timeline` の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-727。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装のファイル | `crates/contract/src/backend_cuda.rs` | 同左 |
| `import_semaphore_timeline` | `CudaDevice` の `ExternalInterop` の実装。feature `ext-interop` の unix のビルドにある | `git grep -n -F "fn import_semaphore_timeline(" -- crates/contract/src/backend_cuda.rs` |
| ハンドルの照らし | `take_timeline_fd` | `git grep -n -F "fn take_timeline_fd(" -- crates/contract/src/backend_cuda.rs` |
| 相互運用の口のほかの操作 | [cuda-ext-accessors](cuda-ext-accessors.md) | 同左 |

## ハンドルの照らしと試験（1/2）

`import_semaphore_timeline(external, wait_value)` は、ハンドルを照らす前に device がロストしていないかを照らす。ロストしていない device では、ハンドルの種類、fd の有無の順に照らし、最初に当たったものを返す。下の表はロストしていない device での値。

| 入力 | 返す値 |
| ---- | ------ |
| binary のハンドル（fd の有無によらない） | `Err(InvalidArgument("import_semaphore_timeline requires a timeline semaphore handle"))` |
| fd の無い timeline のハンドル | `Err(InvalidArgument("import_semaphore_timeline requires a handle that carries an fd"))` |
| fd を持つ timeline のハンドル | `Err(Unsupported { op: "import_semaphore_timeline", backend: Cuda })` |

| 試験 | 置き場 | 照らす値 |
| ---- | ------ | -------- |
| `a_binary_handle_is_rejected_without_taking_its_fd` | `crates/contract/src/backend_cuda.rs` の `timeline_import_tests` | `take_timeline_fd` が fd を持つ・持たない binary のハンドルをどちらも上の 1 行目の値で返し、fd を持つハンドルの fd は取り出さない |
| `a_timeline_handle_without_an_fd_is_rejected` | 同上 | `take_timeline_fd` が上の 2 行目の値を返す |
| `a_timeline_handle_with_an_fd_passes_and_gives_up_the_fd` | 同上 | `take_timeline_fd` がハンドルの fd（同じ番号）を返し、ハンドルは fd を持たなくなる |
| `an_imported_handle_can_be_written_into_the_submit_wait` | 同上 | `import_semaphore_timeline` が返すハンドルを `submit` の `wait` に渡す関数がコンパイルできる（関数は呼ばない） |
| `import_semaphore_timeline_rejects_a_binary_handle` | `crates/contract/tests/backend_cuda_ext_interop.rs` | `Box<dyn Device>` の `external_interop()` から、fd を持つ・持たない binary のハンドルがどちらも上の表の 1 行目の値 |
| `import_semaphore_timeline_rejects_a_handle_without_an_fd` | 同上 | 同じ口から、fd の無い timeline のハンドルが上の表の 2 行目の値 |
| `import_semaphore_timeline_does_not_import_a_handle_with_an_fd` | 同上 | 同じ口から、fd を持つ timeline のハンドルが上の表の 3 行目の値 |
| `extension_ops_keep_the_trait_defaults` | 同上 | `export_semaphore_timeline` は `UnsupportedExtensionDefault`。fd の無い timeline のハンドルの `import_semaphore_timeline` は、unix のビルドでは上の表の 2 行目の値、それ以外のビルドでは trait の既定の本体の `UnsupportedExtensionDefault` |

`backend_cuda_ext_interop.rs` の試験は CUDA の device に触るので `#[ignore = "requires a CUDA device"]` を付け、通常の確認では走らず `ignored` になる。

| 置き場 | cfg・feature |
| ------ | ------------ |
| `timeline_import_tests` | `test`・`ext-interop`・unix |
| `backend_cuda_ext_interop.rs` の 3 つの新しい試験 | `backend-cuda`・`ext-interop`・unix |

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda,ext-interop --lib backend_cuda::timeline_import_tests
cargo test -p fandhe-silicon-contract --features backend-cuda,ext-interop --test backend_cuda_ext_interop
```

1 つ目は 4 件が通る。2 つ目は 8 件が `ignored` になる。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/2 | timeline semaphore の取り込みのハンドルを照らし、device の要る試験を足す | #5509 |
