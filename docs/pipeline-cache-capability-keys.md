# パイプラインの作成とキャッシュまわりの能力の鍵（TASK-1705）

パイプラインの作成とキャッシュまわりの 4 つの機能を能力の問合せで問う鍵と、CUDA の背後実装が返す値の所在を置く。入れ物と操作は [pipeline-cache-object](pipeline-cache-object.md)。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| 鍵と一覧 | `crates/core/src/pipeline_cache/capability_key.rs`。公開のパスは `fandhe_silicon_core::pipeline_cache`（feature の条件なし） |
| CUDA の値 | `crates/contract/src/backend_cuda.rs` の `preset_query`。`cuda_capability_of` が能力の表を引く前に呼ぶ |

## 鍵

一覧 `PIPELINE_CACHE_CAPABILITY_KEYS` は次の順。

| 定数 | 文字列 | 問うこと |
| ---- | ------ | -------- |
| `PIPELINE_CACHE_HIT_REQUIRED` | `cap:PIPELINE_CACHE_HIT_REQUIRED` | キャッシュに無ければ、作らずに失敗を返す指定でパイプラインを作れるか |
| `PIPELINE_CREATION_REPORT` | `cap:PIPELINE_CREATION_REPORT` | 作成にかかった時間と、キャッシュの物を使えたかを報告できるか |
| `PIPELINE_FROM_IDENTIFIER` | `cap:PIPELINE_FROM_IDENTIFIER` | 成果物を渡さず、その短い識別子だけでパイプラインを作れるか |
| `PIPELINE_COMPILED_BYTES` | `cap:PIPELINE_COMPILED_BYTES` | パイプライン 1 つ分のコンパイル済みのバイト列を取り出し、差し込めるか |

- 鍵は `FEATURE_QUERY_KEYS` に入らない。値を持たず能力の表を引いて答える背後実装は、表に行の無い鍵と同じ `Unsupported`・`UnknownFeature` を返す
- キャッシュの入れ物を作って中身を取り出せるかは、別の鍵 `feature:PIPELINE_CACHE` で問う
- `STRICT_WEBGPU_COMPLIANCE` の旗を持たせた device では、4 つとも `Unsupported`・`NotSupported` になる

## CUDA の値

device を作る時点で捕捉した値と probe の結果を読まない。段階はどれも `Unsupported`、根拠は無い。

| 鍵 | 理由 |
| -- | ---- |
| `PIPELINE_CACHE_HIT_REQUIRED` | `NoApi` |
| `PIPELINE_CREATION_REPORT` | `NotSupported` |
| `PIPELINE_FROM_IDENTIFIER` | `NoApi` |
| `PIPELINE_COMPILED_BYTES` | `NotSupported` |

## 試験

| ファイル | 内容 |
| -------- | ---- |
| `crates/core/tests/pipeline_cache_capability_keys.rs` | 鍵の文字列と並び・ほかの一覧と重ならないこと・旗を立てたときの値 |
| `crates/contract/src/backend_cuda.rs` の `preset_query_tests` | compute capability・属性・probe の結果の 54 通りで値が上の表のとおり・共通の規則の検査（feature `test-support`）・表と重ならないこと・名前の近い ID に値が広がらないこと |
| 同じファイルの `preset_query_device_tests` | 開いた device で値が上の表のとおり（`the_four_keys_over_the_device`。`#[ignore = "requires a CUDA device"]`） |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --test pipeline_cache_capability_keys
cargo test -p fandhe-silicon-core --doc pipeline_cache::capability_key
cargo test -p fandhe-silicon-contract --features backend-cuda,test-support --lib backend_cuda::preset_query
```

CUDA の device のある環境では、次を足す。

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::preset_query_device_tests -- --ignored --nocapture --test-threads=1
```
