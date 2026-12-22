# Vulkan の compute パイプラインの生成の門（TASK-790）

Vulkan の背後実装の compute の口と `create_pipeline` の照らし、本リポの現状の事実を置く頁。
private spec 側の記録に従う（ポインタのみ）。

## 所在

- `crates/contract/src/backend_vulkan/compute.rs`。`VulkanDevice` の `ComputeOps`・計画の関数・生成の門 `PIPELINE_CREATION_ENABLED`（値は `false`）
- `crates/contract/src/backend_vulkan.rs`。`Device::compute()` と `Device::accepted_pipeline_inputs` の上書き

## device の値

| 口 | 値 |
| -- | -- |
| `Device::compute()` | `Some` |
| `Device::accepted_pipeline_inputs()` | 空 |
| `compute_extension_values` | `ComputeExtensionValues::new()` |

`ComputeOps` の既定の本体を持つメソッドは上書きしない。

## `create_pipeline` の照らす順と返す値

上の行から順に照らし、当たった行の値を返す。どの行もパイプライン生成の下位の API を呼ばない。
1 行目のロストの確認は、未回収の投入の fence の状態を下位の API で取得し、ロストを観測すれば device をロストへ移すことがある。

| 順 | 照らすもの | 返す値 |
| -- | ---------- | ------ |
| 1 | device のロストの後 | `DeviceLost { generation }` |
| 2 | 入力が `Wgsl` か知らない variant | `Unsupported { op: "create_pipeline", backend: Vulkan }` |
| 2 | 入力が `SpirV`・`Wgsl` のほかの 8 種 | `ArtifactRejected { kind: "unsupported-input" }` |
| 3 | `slots` の重複 | `InvalidArgument` |
| 4 | `slots` の数が上限を超える | `InvalidArgument` |
| 5 | 入口名が NUL を含む | `InvalidArgument` |
| 6 | 生成の門（上の全部を通った入力） | `Unsupported { op: "create_pipeline", backend: Vulkan }` |

上限は、物理 device の `maxPerStageDescriptorStorageBuffers`・`maxDescriptorSetStorageBuffers`・`maxPerStageResources` の最小で、
`request` の中で 1 回だけ読む。拒否の理由にソース・語の列・入口名は載らない。SPIR-V の語の列の中身は照らさない。

## 試験

device に触らない試験は `crates/contract/src/backend_vulkan/compute.rs` の `mod tests`。

device の要る試験は `crates/contract/tests/backend_vulkan_create_pipeline.rs`（どれも `#[ignore]`）。

| 試験 | 確かめること |
| ---- | ------------ |
| `compute_port_is_present_and_accepts_no_inputs` | `compute()` が `Some`、受け付ける種類が空、`compute_extension_values` が `ComputeExtensionValues::new()` |
| `spirv_and_wgsl_are_unsupported` | `SpirV` と `Wgsl` が `Unsupported` で、その後も確保できる |
| `other_inputs_are_rejected_as_artifacts` | 残り 8 種が `ArtifactRejected`。10 種とも問合せの値と成否が一致する |
| `layout_and_entry_point_are_checked_before_the_gate` | 重複した `slots` と NUL を含む入口名の拒否、入力の種類が重複より先 |
| `create_pipeline_after_the_loss_returns_device_lost` | 模擬のロストの後は `DeviceLost` |

## コマンド

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection --lib backend_vulkan::compute
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection --test backend_vulkan_create_pipeline
```

2 つ目は device の要る試験が全部 `ignored` になる。device の要る試験を流すときは `-- --ignored` を足す。
