# シェーダーのログの能力の鍵（TASK-1569）

シェーダー（カーネル）の中から出したログを、診断の口で受け取れるかを能力の問合せで問う鍵と、CUDA・Metal の背後実装が返す値の所在を置く。診断の口とメッセージの型は [diagnostic-message](diagnostic-message.md)、ログを受け取る指定は [shader-log-request](shader-log-request.md)。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| 鍵 | `crates/core/src/diagnostic_message.rs` の `SHADER_LOG`（`cap:SHADER_LOG`）。公開のパスは `fandhe_silicon_core::diagnostic_message::SHADER_LOG`（feature の条件なし） |
| Metal の値 | `crates/contract/src/backend_metal.rs` の `METAL_FEATURE_TABLE` の 1 行。規則は `MetalRule::AppleFamilyAndMsl` |
| CUDA の値 | `crates/contract/src/backend_cuda.rs` の `preset_query`。`cuda_capability_of` が能力の表を引く前に呼ぶ |

- 鍵は `FEATURE_QUERY_KEYS` に入らない。値を持たず能力の表を引いて答える背後実装は、表に行の無い鍵と同じ `Unsupported`・`UnknownFeature` を返す
- `STRICT_WEBGPU_COMPLIANCE` の旗を持たせた device では `Unsupported`・`NotSupported` になる

## CUDA の値

| 鍵 | 段階 | 理由 | 根拠 |
| -- | ---- | ---- | ---- |
| `SHADER_LOG` | `Unsupported` | `NoApi` | なし |

device を作る時点で捕捉した値と probe の結果を読まない。段階は行の無い鍵と同じ `Unsupported` で、理由は行の無い鍵の `UnknownFeature` と異なる。

## Metal の値

捕捉した Apple の GPU family の世代と、OS の版から決まる MSL の版で答える。

| 捕捉した値 | 段階 | 理由 | 根拠 |
| ---------- | ---- | ---- | ---- |
| 世代が 6 以上で、MSL が 3.2 以上 | `S2` | なし | `RuntimeApi` |
| どちらかが届かない、または読めない | `Unsupported` | `NotSupported` | `RuntimeApi` |
| 捕捉に失敗した | `S0` | なし | なし |

閾値は Metal Feature Set Tables の Shader logging の行と、Metal Shading Language Specification の `os_log` の節による。
試験は `crates/contract/src/backend_metal/shader_log.rs` の `the_key_and_the_request_agree_for_every_family_and_version`。

## 失敗のログの観察

`crates/contract/src/cuda_shader_log_device_tests.rs` の device の要る試験 1 本は、カーネルの `printf` の文が、環境変数 `CUDA_LOG_FILE` で指したファイルに出るかを見る。

- 親は試験のバイナリ自身を子のプロセスとして起こし、環境変数を子にだけ渡す。ファイルは一時のディレクトリに置き、終わりに消す
- 子は、壊れた PTX のパイプラインの作成（失敗する）・`vprintf` を呼ぶカーネルの投入と完了の待ち・同じ失敗の順に行う
- 親は、文が子の標準出力に出たことと、ファイルに空でない行が 1 行以上あることを必須にする。どちらかが欠ければ失敗する
- 2 つがそろえば、文がファイルに出たかを次の 1 行で書き出す。`mark_in_log` の値は合否にしない

```text
shader-log: printed=true log_lines=<行の数> mark_in_log=<true または false>
```

## 試験

| ファイル | 内容 |
| -------- | ---- |
| `crates/core/src/diagnostic_message.rs`（doctest） | 鍵の文字列 |
| `crates/core/tests/shader_log_capability_key.rs` | ほかの鍵の一覧に入らないこと・旗を立てたときの値 |
| `crates/contract/src/backend_cuda.rs` の `preset_query_tests` | compute capability・属性・probe の結果の 54 通りで値が上の表のとおり・共通の規則の検査（feature `test-support`）・表と重ならないこと・名前の近い ID に値が広がらないこと |
| 同じファイルの `preset_query_device_tests` | 開いた device で値が上の表のとおりで、`Device::dropped_logs` が `None`（`the_shader_log_key_over_the_device`。`#[ignore = "requires a CUDA device"]`） |
| `crates/contract/src/cuda_shader_log_device_tests.rs` の `pure_tests` | 結果の決め方・前提が欠けた回・子の役の照合・PTX のテキストの中身 |
| 同じファイルの `device` | 失敗のログの観察（`printf_text_and_the_driver_error_log`。`#[ignore = "requires a CUDA device"]`） |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --doc diagnostic_message::SHADER_LOG
cargo test -p fandhe-silicon-core --test shader_log_capability_key
cargo test -p fandhe-silicon-contract --features backend-cuda,test-support --lib backend_cuda::preset_query
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib cuda_shader_log_device_tests::pure_tests
```

CUDA の device のある環境では、次を足す。

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::preset_query_device_tests::the_shader_log_key_over_the_device -- --exact --ignored --nocapture
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib cuda_shader_log_device_tests::device::printf_text_and_the_driver_error_log -- --exact --ignored --nocapture
```
