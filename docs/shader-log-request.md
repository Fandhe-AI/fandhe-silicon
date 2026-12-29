# シェーダーのログの受け取りの指定（TASK-1567）

シェーダー（カーネル）の中から出したログを診断の口で受け取るための、記述子の欄の所在と動きを置く。
ログを受け取れるかを問う鍵は [shader-log-capability](shader-log-capability.md)、診断の口とメッセージの型は [diagnostic-message](diagnostic-message.md)、Metal の写しと受け皿の表は [metal-shader-log](metal-shader-log.md)。

## 記述子の欄

- 実装: `crates/core/src/instance.rs` の `ShaderLogOptions`。公開のパスは `fandhe_silicon_core::instance::ShaderLogOptions`（feature の条件なし）
- `InstanceDescriptor` の欄 `shader_log` が持つ。`default()` の後に欄へ代入して組み立て、構造体の式では作れない

| 欄 | 型 | 既定 | 受ける範囲 |
| -- | -- | ---- | ---------- |
| `enabled` | `bool` | `false`（受け取らない） | 両方 |
| `buffer_bytes` | `u32` | `DEFAULT_BUFFER_BYTES`（1 MiB） | 1 以上 `MAX_BUFFER_BYTES`（64 MiB）以下 |

`ShaderLogOptions::check` は、`buffer_bytes` が範囲の外なら `enabled` に依らず `InvalidArgument` を返す。

## device の要求

`crates/contract/src/instance.rs` の `request_with` と、`BundledInstance` の adapter からの device の作成が照らす。

| 入口 | 照らすこと | 外れたときの戻り値 |
| ---- | ---------- | ------------------ |
| `BundledInstance::new`・`request_with` | `buffer_bytes` が範囲の中（`enabled` に依らない） | `InvalidArgument`。部品は作らない |
| `request_with` | `enabled` を立てるか `buffer_bytes` を既定から変えたなら、名指した背後実装が `SHADER_LOG_BACKENDS` にある | `Unsupported`（`op` は `request(shader log)`）。部品は作らない |
| adapter からの作成（`request_with` も通る） | 同じ指定なら、adapter の `SHADER_LOG` の段階が `S2` | 同じ `Unsupported`。部品は呼ばず、adapter の値は消費しない |

- `SHADER_LOG_BACKENDS` は Metal だけを持つ。ほかの背後実装を名指した、2 欄のどちらかを既定から変えた要求は `Unsupported`
- ビルドが持つどの背後実装も adapter の部品を持たず、Metal を名指した要求は、2 欄に依らず部品が無いときの値（`DeviceUnavailable`）を返す
- `STRICT_WEBGPU_COMPLIANCE` を立てた記述子では `SHADER_LOG` が `Unsupported` になるので、2 欄のどちらかを既定から変えた要求は断る
- 2 欄とも既定の要求は、`SHADER_LOG` の答えに依らず、この理由では断らない。ログを受け取れる device で `buffer_bytes` だけを変えた要求は通り、ログは受け取らない
- `DeviceProvider::request` は記述子を受けないので、ログは受け取らない

## 試験

| ファイル | 試験 | 確かめること |
| -------- | ---- | ------------ |
| `crates/core/tests/instance_descriptor.rs` | `shader_log_is_off_with_one_mebibyte_by_default` | 既定の 2 欄の値 |
| 同じ | `shader_log_buffer_size_outside_the_range_is_invalid_with_and_without_the_flag` | 範囲の両端と、0・上限の 1 つ上・`u32` の最大。旗の両方で同じ |
| 同じ | `values_differing_in_one_field_are_not_equal` | 欄が 1 つだけ違う値は等しくない |
| `crates/contract/src/instance/tests.rs` | `a_shader_log_request_needs_the_adapter_to_answer_s2` | 2 欄のどちらかを既定から変えた要求は `S2` だけが作れ、`S0`・`S1`・`Unsupported` は断る。`shader_log` の値が部品に届く。2 欄とも既定ならどの答えでも作れ、鍵を問わない |
| 同じ | `a_refused_shader_log_request_does_not_consume_the_adapter` | 断っても adapter の値は消費されず、部品は呼ばれない |
| 同じ | `the_strict_compliance_flag_refuses_a_shader_log_request` | `STRICT_WEBGPU_COMPLIANCE` と組むと断る |
| 同じ | `a_shader_log_buffer_size_outside_the_range_builds_no_part` | 範囲の外は、旗の両方で部品を作らずに断る |
| 同じ（`sync-request`） | `a_named_backend_that_cannot_receive_shader_logs_is_refused_before_its_part` | 集合に無い名指しは部品を作らずに断る |
| `crates/contract/tests/bundled_instance.rs`（`sync-request`） | `a_shader_log_request_to_a_backend_that_cannot_receive_it_is_unsupported` | ビルドが持つ Metal のほかの背後実装で `Unsupported`。Metal は既定の要求と同じ値。大きさが範囲の外なら `InvalidArgument` が先 |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --test instance_descriptor
cargo test -p fandhe-silicon-core --doc instance::ShaderLogOptions
cargo test -p fandhe-silicon-contract --features sync-request --lib instance::
cargo test -p fandhe-silicon-contract --features sync-request,backend-vulkan,backend-cuda,backend-gl --test bundled_instance
```
