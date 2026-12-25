# Vulkan の `create_pipeline_checked` の引数の宣言の照らし（TASK-447）

Vulkan の背後実装の `ComputeOps::create_pipeline_checked` の動きと、それを確かめる試験を置く頁。
private spec 側の記録に従う（ポインタのみ）。

## 所在と動き

- 口は `crates/core/src/execution/compute.rs` の `ComputeOps::create_pipeline_checked` の既定の本体。`crates/contract/src/backend_vulkan/compute.rs` の `impl ComputeOps for VulkanDevice` は上書きしない
- 照らしは `crates/core/src/execution/declared_check.rs` の `validate_declared_operands`

| 順 | 照らすもの | 返す値 |
| -- | ---------- | ------ |
| 1 | `declared` の件数が `layout.slots` の件数と違う | `InvalidArgument`。文の先頭は `C1:` |
| 2 | `shape` と `stride` の次元数が違う宣言がある | `InvalidArgument`。文の先頭は `C3:` で、最初に当たった宣言の `slot` を持つ |
| 3 | 1・2 を通る | `create_pipeline` の値（[vulkan-create-pipeline.md](vulkan-create-pipeline.md)） |

1・2 の拒否は、入力の種類・入口名・生成の門の照らしより先に返り、パイプラインを作らず、識別子も払い出さない。

## 試験

どれも `#[ignore]` の付いた、device の要る試験。

| ファイル | 試験 | 確かめること |
| -------- | ---- | ------------ |
| `crates/contract/tests/backend_vulkan_create_pipeline_checked.rs`（門が閉じたビルド） | `mismatched_declarations_are_rejected_before_the_input_is_looked_at` | 件数の違い 4 通りと次元数の違い 2 通りの文の全体。3 種の入力のどれでも同じ値 |
| 同じ | `after_the_declaration_check_the_values_are_those_of_create_pipeline` | 宣言が合えば、`create_pipeline` の `Unsupported`・`InvalidArgument`・`ArtifactRejected` が返る |
| `crates/contract/src/backend_vulkan/compute.rs` の `mod checked_pipeline_device_tests`（契約の crate の単体試験のビルド） | `a_matching_declaration_creates_the_pipeline` | 宣言が合う `SpirV` で `Ok`。表に 1 件入り、`slots` が渡したものと同じ |
| 同じ | `a_mismatched_declaration_creates_no_pipeline` | 門が通す入力でも、件数か次元数が違えば表の件数と最後の識別子が変わらない |

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::compute::checked_pipeline_device_tests -- --ignored --test-threads=1
cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_create_pipeline_checked -- --ignored --test-threads=1
```
