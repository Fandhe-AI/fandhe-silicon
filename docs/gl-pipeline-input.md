# GL の背後実装が受けるパイプラインの入力の種類（TASK-2656）

`backend-gl` の、作る操作に渡る入力の種類を照らすところ。仕様の要点と理由は private spec 側の記録に従う（ポインタのみ）。

## 所在と動き

`crates/contract/src/backend_gl/pipeline_input.rs` にある（TASK-2656 のポインタ）。`#![forbid(unsafe_code)]` で、GL を呼ばず、物を作らない。GL の device の作る操作は、まだこの子を呼ばない。

| 事実 | 確かめ方（試験） |
| ---- | ---------------- |
| `Wgsl` は、ソースと入口の名前を借りたまま返す | `wgsl_is_accepted_as_borrowed_text` |
| MSL の 4 種類・`SpirV`・`Dxil`・CUDA C の 2 種類・`Ptx` は、種類の名前を載せた `ArtifactRejected`（`kind` は `unsupported-input`） | `artifacts_of_other_kinds_are_rejected_by_name` |
| `WgslWithOptions` は、呼んだ操作の名前を載せた `Unsupported`。知らない種類も同じ扱いで、こちらは試験が無い | `wgsl_with_runtime_check_options_is_unsupported_under_the_calling_operation` |

## 関連

- [gl-backend-skeleton](gl-backend-skeleton.md)
