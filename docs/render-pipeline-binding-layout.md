# compute・描画のパイプラインからの配置の取り出し（TASK-778・TASK-840）の所在と本リポの現状

compute と描画のパイプラインを作ったときの `BindingLayout` を取り出す操作の所在と、本リポの現状の事実を置く。compute の口は末尾の「compute のパイプライン」の節。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 所在

| 内容 | 場所 |
| ---- | ---- |
| 必須の操作 `render_pipeline_binding_layout`（既定の本体は無い。feature `graphics`） | `crates/core/src/graphics.rs` の `GraphicsOps` |
| 試験用の device の返し | `crates/core/src/stub_device.rs` の `StubGraphics` |
| 包む層の転送 | `crates/core/src/scoped_device/graphics.rs`・`crates/core/src/validation_layer/graphics.rs` |
| Metal・Vulkan の返し | `crates/contract/src/backend_metal.rs`・`crates/contract/src/backend_vulkan/graphics.rs` |

署名は `(&self, &PipelineHandle) -> Result<BindingLayout, ContractError>`。番号は受けず、配置の全体の写しを返す。

## 返し

| 口 | 返し |
| -- | ---- |
| 試験用の device | 印の device の識別子（違えば `DeviceMismatch`）、描画パイプラインの表（無ければ `InvalidArgument`）の順に照らし、作ったときの配置と等しい写しを返す |
| Metal・Vulkan | 引数を照らさず `Unsupported { op: "render_pipeline_binding_layout", .. }` |
| CUDA | `Device::graphics()` が `None` なので口が無い |

試験用の device は、compute と描画のパイプラインの通し番号を 1 つの源から払い出す。同じ device の compute のパイプラインを渡すと、描画パイプラインの表に無いので `InvalidArgument` になる。

## 試験

`crates/core/tests/graphics_binding_layout_stub.rs`（feature `test-support`・`graphics`）。

| 試験 | 確かめること |
| ---- | ------------ |
| `binding_layout_op_signature_has_listed_types` | 引数と戻り値の型 |
| `every_create_operation_keeps_its_layout` | 描画パイプラインを作る 4 操作のそれぞれで、渡した配置と等しい値が返る |
| `the_returned_layout_is_a_copy` | 渡した値・返した値を書き換えても次の答えが変わらず、何度呼んでも等しい |
| `a_pipeline_of_another_device_is_rejected_first` | 別の device の印は、番号が表にあっても無くても `DeviceMismatch` |
| `a_pipeline_that_was_not_created_is_rejected` | 作っていない番号の印は、操作の名前を載せた `InvalidArgument` |
| `a_compute_pipeline_is_rejected` | compute のパイプラインは描画のパイプラインと番号が重ならず、`InvalidArgument` |

`crates/core/tests/graphics_ops_doctest_shape.rs` が必須の操作の数と `compile_fail,E0046` の例を、`crates/core/tests/scoped_device_forward.rs`・`validation_layer_forward.rs` が、印と返る配置が包む層で変わらないことを確かめる。

```sh
cargo test -p fandhe-silicon-core --features test-support,graphics --test graphics_binding_layout_stub
cargo test -p fandhe-silicon-core --features graphics --test graphics_ops_doctest_shape --test graphics_types
cargo test -p fandhe-silicon-core --all-features --test scoped_device_forward --test validation_layer_forward
cargo test -p fandhe-silicon-core --features graphics --doc graphics
make doctest-error-code-check
```

## compute のパイプライン

| 内容 | 場所 |
| ---- | ---- |
| 必須の操作 `pipeline_binding_layout`（既定の本体は無い） | `crates/core/src/execution/compute.rs` の `ComputeOps` |
| 試験用の device の返し | `crates/core/src/stub_device.rs` の `StubCompute` |
| 包む層の転送 | `crates/core/src/scoped_device/ops.rs`（検証の層は中の device の口をそのまま返す） |
| Metal・Vulkan・CUDA の返し | `crates/contract/src/backend_metal.rs`・`crates/contract/src/backend_vulkan/compute.rs`・`crates/contract/src/backend_cuda.rs` |

署名は `(&self, &PipelineHandle) -> Result<BindingLayout, ContractError>`。作ったときに渡した配置の写しを返す（並び・重なり・空も同じ）。手元の表を読むだけで、下位の API を呼ばず、GPU を待たない。ロストは記録済みの状態だけを読む。中身を差し替えても、作ったときの配置を返す。

| 照らす順 | 返し |
| -------- | ---- |
| ロスト（Metal・Vulkan・CUDA。試験用の device はロストの状態を持たない） | `DeviceLost`（呼んだ時点の世代） |
| 別の device のパイプライン | `DeviceMismatch` |
| compute のパイプラインの表に無い（描画のパイプラインを含む） | `InvalidArgument` |
| Metal の feature `artifact-inspection` の、配置を受けない 3 つの入口で作った | `InvalidArgument` |

試験は `crates/core/tests/compute_binding_layout_stub.rs`（feature `test-support`。描画のパイプラインを渡す場合は `graphics`、検証の層を通す場合は `api-validation` も）。
背後実装に依らない確かめの本体は `crates/contract/src/binding_layout_cases.rs` の `check_binding_layout`（契約の crate の試験のビルドの中だけ）。

| 試験 | 流す所 | 確かめること |
| ---- | ------ | ------------ |
| `the_stub_device_passes_the_shared_checks` | `binding_layout_cases.rs`（device は要らない） | 順不同の配置と空が等しく返り、2 回呼んで同じ。番号が同じ別の device のパイプラインは `DeviceMismatch`、作っていない番号は `InvalidArgument` |
| `the_metal_device_passes_the_shared_checks` | `metal_binding_layout_device_tests.rs` | 上と同じ本体を Metal の device で流す |
| `a_render_pipeline_is_not_in_the_compute_table`（`graphics`） | 同上 | 描画のパイプラインは `InvalidArgument` |
| `pipelines_made_without_a_caller_layout_are_rejected`（`artifact-inspection`・`native-blocking-wait`） | 同上 | 配置を受けない 3 つの入口で作った分は `InvalidArgument` |
| `a_replaced_pipeline_keeps_the_layout_it_was_made_with`（`hot-reload`） | 同上 | 差し替えの後も、作ったときの配置が返る |
| `a_lost_device_answers_device_lost_before_the_other_refusals`（`fault-injection`） | 同上 | 模擬のロストで記録した後は、自分の物・別の device の物・作っていない番号のどれも `DeviceLost` |

Metal の試験は `#[ignore]` を付けていて、device のある Mac でだけ流す。Vulkan・CUDA の返しは、上の試験では走らない。

```sh
cargo test -p fandhe-silicon-core --all-features --test compute_binding_layout_stub
cargo test -p fandhe-silicon-contract --features test-support --lib binding_layout_cases
# device のある Mac で
cargo test -p fandhe-silicon-contract --all-features --lib metal_binding_layout_device_tests -- --ignored --test-threads=1
```

## 関連

- 描画パスの問合せの操作は [render-query-ops.md](render-query-ops.md)、デバッグ用の操作は [render-debug-types.md](render-debug-types.md)（どちらも TASK-840）
- 試験用の device は [stub-device.md](stub-device.md)
