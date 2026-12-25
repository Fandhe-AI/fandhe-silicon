# 描画パイプラインからの配置の取り出し（TASK-840）の所在と本リポの現状

描画パイプラインを作ったときの `BindingLayout` を取り出す操作の所在と、本リポの現状の事実を置く。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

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

## 関連

- 描画パスの問合せの操作は [render-query-ops.md](render-query-ops.md)、デバッグ用の操作は [render-debug-types.md](render-debug-types.md)（どちらも TASK-840）
- 試験用の device は [stub-device.md](stub-device.md)
