# シェーダーのログの能力の鍵（TASK-1569）

シェーダー（カーネル）の中から出したログを、診断の口で受け取れるかを能力の問合せで問う鍵と、CUDA の背後実装が返す値の所在を置く。診断の口とメッセージの型は [diagnostic-message](diagnostic-message.md)。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| 鍵 | `crates/core/src/diagnostic_message.rs` の `SHADER_LOG`（`cap:SHADER_LOG`）。公開のパスは `fandhe_silicon_core::diagnostic_message::SHADER_LOG`（feature の条件なし） |
| CUDA の値 | `crates/contract/src/backend_cuda.rs` の `preset_query`。`cuda_capability_of` が能力の表を引く前に呼ぶ |

- 鍵は `FEATURE_QUERY_KEYS` に入らない。値を持たず能力の表を引いて答える背後実装は、表に行の無い鍵と同じ `Unsupported`・`UnknownFeature` を返す
- `STRICT_WEBGPU_COMPLIANCE` の旗を持たせた device では `Unsupported`・`NotSupported` になる

## CUDA の値

| 鍵 | 段階 | 理由 | 根拠 |
| -- | ---- | ---- | ---- |
| `SHADER_LOG` | `S0` | なし | なし |

device を作る時点で捕捉した値と probe の結果を読まない。値は、行の無い鍵の `Unsupported`・`UnknownFeature` と異なる。

## 試験

| ファイル | 内容 |
| -------- | ---- |
| `crates/core/src/diagnostic_message.rs`（doctest） | 鍵の文字列 |
| `crates/core/tests/shader_log_capability_key.rs` | ほかの鍵の一覧に入らないこと・旗を立てたときの値 |
| `crates/contract/src/backend_cuda.rs` の `preset_query_tests` | compute capability・属性・probe の結果の 54 通りで値が上の表のとおり・共通の規則の検査（feature `test-support`）・表と重ならないこと・名前の近い ID に値が広がらないこと |
| 同じファイルの `preset_query_device_tests` | 開いた device で値が上の表のとおり（`the_shader_log_key_over_the_device`。`#[ignore = "requires a CUDA device"]`） |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --doc diagnostic_message::SHADER_LOG
cargo test -p fandhe-silicon-core --test shader_log_capability_key
cargo test -p fandhe-silicon-contract --features backend-cuda,test-support --lib backend_cuda::preset_query
```

CUDA の device のある環境では、次を足す。

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::preset_query_device_tests::the_shader_log_key_over_the_device -- --exact --ignored --nocapture
```
