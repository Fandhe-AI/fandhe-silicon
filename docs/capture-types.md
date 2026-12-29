# 投入の捕捉の操作と値（TASK-1918）の所在と本リポの現状

投入の捕捉（キャプチャ）を始める 2 つの操作と、出力先・開いた捕捉の値の型の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1918。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 操作

| 操作 | 定義 | 返す値 | 既定の本体 |
| ---- | ---- | ------ | ---------- |
| `CommandQueue::begin_capture` | `crates/core/src/execution/submit.rs` | `CaptureRegion` | `UnsupportedExtensionDefault { op: "begin_capture" }` |
| `Device::start_capture` | `crates/core/src/device.rs` | `DeviceCapture` | `Unsupported { op: "start_capture", backend }`（`backend` は `Device::backend()`） |

どちらも引数は出力先（`&CaptureDestination`）だけで、既定の本体は引数を読まない。feature の条件は無い。

## 型

`crates/core/src/capture.rs`。公開のパスは `fandhe_silicon_core::capture`。

| 型 | 中身 |
| -- | ---- |
| `CaptureDestination` | `DeveloperTools`（開発ツール）と `TraceDocument`（トレースの文書。値は出力のパス）。`#[non_exhaustive]` |
| `CaptureRegion` | 開いた区間。`end_capture` が値を消費して終える |
| `DeviceCapture` | device 全体の捕捉。`stop_capture` が値を消費して終える |

- 終える操作は、背後実装の閉じる口の値をそのまま返す
- 終えずに捨てたときも、閉じる口を 1 回呼ぶ。その失敗は捨てる

## 包む型の転送

| 包む型 | 動き |
| ------ | ---- |
| device を包む型（`crates/core/src/scoped_device.rs`） | 中の同じ操作を 1 回呼ぶ。`Err` の複製を範囲へ入れる。`STRICT_WEBGPU_COMPLIANCE` の旗があれば、中を呼ばずに `Unsupported` を返す（[instance-adapter](instance-adapter.md)） |
| 検証の層（[validation-layer](validation-layer.md)）・試験用の呼び出しの控え（`crates/contract/src/dispatch_call_probe.rs`） | 中の同じ操作を 1 回呼ぶ |
| CUDA・Vulkan の `Shared` の `SharedDevice`（`crates/contract/src/shared_device.rs`）・Metal の `Shared` の `SharedMetalDevice`（`crates/contract/src/backend_metal.rs`） | `start_capture` は中の同じ操作を 1 回呼ぶ。`begin_capture` は `queue()` が中の列を返すので中に届く |

呼び出しの記録（[device-descriptor](device-descriptor.md)）の行の名前は `queue.begin_capture`・`device.start_capture` で、欄は無い。出力先は書かない。捕捉を終えたことは記録に書かず、範囲へも写さない。

## 鍵

`CAPTURE_REGION`・`CAPTURE_DEVICE`（[debug-labels](debug-labels.md)）。

## Metal の動き

`crates/contract/src/backend_metal.rs` の `MetalDevice` が 2 つの操作を上書きし、どちらもいつも `Unsupported { op, backend: Metal }` を返す。`op` は操作の名前。出力先もロストも見ない。
2 つの鍵の答えは、段階が `Unsupported`、理由が `NotSupported`、根拠は無し。Metal の捕捉の API の語は、ソースに無い。

## 試験

| 試験 | 確かめること |
| ---- | ------------ |
| `capture_values` の 3 本 | 終えた時と捨てた時に閉じる口が 1 回呼ばれること、`start_capture` の既定の値 |
| `dispatch_default_impl` の `begin_capture_is_unsupported_by_default` | `begin_capture` の既定の値 |
| `scoped_device_forward`・`validation_layer_forward` の `every_declared_method_is_forwarded` | 包む型が転送すること |
| `scoped_device_strict` の `strict_rejects_only_the_listed_operations_before_the_inner_device` | 旗があるときに中を呼ばずに拒むこと |
| `device_trace_ops` の `a_capture_is_written_without_its_destination` | 記録の行の全文 |
| `backend_metal` の `captures_are_unsupported_with_a_reason_for_every_capture` | Metal の 2 つの鍵と `PIPELINE_SHADER_VALIDATION` の答えと、2 つの操作が使う補助関数 `capture_unsupported` の値（device に触らない） |
| `crates/contract/tests/backend_metal_no_recording.rs` | Metal の捕捉の API の語がソースに無いこと |
| `label_device_tests` の `both_captures_are_unsupported` | 2 つの操作の値（Metal の device が要る。`#[ignore]`） |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --all-features --test capture_values --test dispatch_default_impl --test scoped_device_forward --test scoped_device_strict --test validation_layer_forward --test device_trace_ops
cargo test -p fandhe-silicon-contract --features backend-metal --lib -- captures_are
cargo test -p fandhe-silicon-contract --features backend-metal --test backend_metal_no_recording
```
