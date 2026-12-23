# Vulkan の描画パイプラインの生成の照らし（TASK-871）

Vulkan の背後実装の `create_render_pipeline`・`create_render_pipeline_with_depth` の照らしを置く頁。
private spec 側の記録に従う（ポインタのみ）。

## 所在

- `crates/contract/src/backend_vulkan/render_pipeline.rs`。照らしと計画の関数、`VulkanDevice` の `make_render_pipeline`
- `crates/contract/src/backend_vulkan/graphics.rs`。`GraphicsOps` の 2 つの口は `make_render_pipeline` を呼ぶ

## 照らす順と返す値

上の行から順に照らし、当たった行の値を返す。`op` は呼んだ操作の名前。パイプラインの作成の下位の API は呼ばない。
1 行目のロストの確認は、未回収の投入の fence の状態を下位の API で取得し、ロストを観測すれば device をロストへ移すことがある。

| 順 | 照らすもの | 返す値 |
| -- | ---------- | ------ |
| 1 | device のロストの後 | `DeviceLost { generation }` |
| 2 | 頂点の入力の種類 | `Wgsl`・`WgslWithOptions` は `Unsupported { op, backend: Vulkan }`、`SpirV`・`Wgsl`・`WgslWithOptions` のほかの 8 種は `ArtifactRejected { kind: "unsupported-input" }` |
| 3 | フラグメントの入力の種類 | 同上 |
| 4 | `slots` の重複 | `InvalidArgument` |
| 5 | `slots` の数が上限を超える | `InvalidArgument` |
| 6 | `slots` の番号が 30 を超えるか、device の `maxPerSetDescriptors` 以上 | `InvalidArgument` |
| 7 | `slots` に番号 0 が無い（空を含む） | `InvalidArgument("binding layout must contain slot 0 for the vertex buffer")` |
| 8 | 頂点の入口名が NUL を含む | `InvalidArgument` |
| 9 | フラグメントの入口名が NUL を含む | `InvalidArgument` |
| 10 | 実効の Vulkan の版が 1.3 より古い | `Unsupported { op, backend: Vulkan }` |
| 11 | 上の全部を通った入力 | `Unsupported { op, backend: Vulkan }` |

2・3・8・9 の行の `ArtifactRejected` の理由と `InvalidArgument` の文は、頭に `vertex stage: `・`fragment stage: ` が付く。
`slots` の誤り（4〜7）には段の名前が付かない。両方の段の入力が悪いときは頂点の段の値を返す。

`_with_requirements` の 2 つの口は契約の既定の本体で、宣言が空なら上の 2 つの口と同じ値を返す。

## 試験

device に触らない試験は `render_pipeline.rs` の `mod tests`。版の照らし（10 行目）とロストの確認の順は、次の 3 本で確かめる。

| 試験 | 確かめること |
| ---- | ------------ |
| `the_loss_check_comes_first` | ロストの確認の値が、受ける形・受けない入力・重複した `slots`・古い版のどれより先に返る |
| `the_version_is_checked_after_the_plan` | 古い版でも入力の誤りはその値を返し、受ける形だけが `Unsupported` |
| `a_passing_request_returns_the_plan_after_one_loss_check` | 全部を通ると計画が返り、ロストの確認は 1 回 |

同じ `mod tests` のほかの試験は、入力の種類・`slots`・入口名の拒否の値と順を確かめる。

device の要る試験は `crates/contract/tests/backend_vulkan_render_pipeline.rs`（どれも `--ignored` のときだけ走る）。

| 試験 | 確かめること |
| ---- | ------------ |
| `accepted_shapes_are_unsupported_through_both_entry_points` | `slots` が `[0]`・`[0, 1]` の `SpirV` の組が呼んだ操作の名前の `Unsupported` で、その後も描画先を作れる |
| `other_inputs_are_rejected_with_the_stage` | ほかの 8 種は段の名前を持つ拒否、`Wgsl` は `Unsupported`、両方悪いときは頂点の段の値 |
| `layouts_without_slot_zero_are_invalid` | `[]`・`[1]`・`[0, 0]` が `InvalidArgument` |
| `empty_requirements_reach_the_same_checks` | 宣言が空の `_with_requirements` の 2 つが同じ値を返す |
| `creation_after_the_loss_returns_device_lost` | 模擬のロストの後は `DeviceLost` |

## コマンド

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,fault-injection --lib backend_vulkan::render_pipeline
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,fault-injection --test backend_vulkan_render_pipeline
```

device の要る試験を流すときは `-- --ignored` を足す。
