# CUDA の背後実装が device を作る driver の版の下限（TASK-1497）

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-1497。

## 版の下限の確かめ（2/6）

### 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 版の下限 | `MIN_DRIVER_VERSION`（12060）。`cuDriverGetVersion` の値と整数で比べる | `grep -n 'MIN_DRIVER_VERSION: i32' crates/contract/src/backend_cuda.rs` |
| 確かめの本体 | `check_driver`。ライブラリの有無・`cuInit`・版の問合せを閉包で受ける | `grep -n 'fn check_driver<' crates/contract/src/backend_cuda.rs` |
| 実の driver を通す関数 | `checked_driver_version`。`open_device_with` に渡す | `grep -n 'checked_driver_version' crates/contract/src/backend_cuda.rs` |

### 順序と返す値

`request` は要求の検査（[cuda-device-request](./cuda-device-request.md) の「request の検査（1/5）」）の後、context を作る前に次の順で確かめる。失敗した段より後は呼ばない。

| 順 | 確かめ | 失敗のときの値 |
| -- | ------ | -------------- |
| 1 | driver の共有ライブラリが読み込める | `DeviceUnavailable` |
| 2 | `cuInit` が成功する | `DeviceUnavailable`（文字列は `cuInit: ` で始まる） |
| 3 | `cuDriverGetVersion` が成功する | `DeviceUnavailable`（文字列は `cuDriverGetVersion: ` で始まる） |
| 4 | 版の値が 12060 以上 | `DeviceUnavailable`（文字列は `cuDriverGetVersion: ` で始まり、今の版と 12060 の両方を持つ） |

- 2 と 3 の閉包の panic も `DeviceUnavailable` に写す
- device は、3 で得た版の値を保持する。`cuDriverGetVersion` を context の後にもう一度は呼ばない

### ビルドの版との対応

- `cudarc` は feature `cuda-12060` で宣言する（`crates/contract/tests/loader_features.rs` が固定する）。下限は、その `cudarc` の `CUDA_VERSION` と同じ値
- CUDA toolkit の無い環境でリンクまで通ることの確かめは [all-features-link-check](./all-features-link-check.md)

### 試験

`backend_cuda.rs` の `tests` の中にある。どれも device に触らない。

| 試験 | 確かめること |
| ---- | ------------ |
| `the_minimum_driver_version_is_the_declared_cuda_version` | 下限が 12060 で、`cudarc` の `CUDA_VERSION` と等しい |
| `a_driver_older_than_the_minimum_is_device_unavailable` | 差し替えた版が 12060 以上ならその値を返す。12059 以下・0・負の値は、今の版と 12060 の両方を載せた `DeviceUnavailable` で、失敗の種類は初期化 |
| `the_driver_check_stops_at_the_first_failing_step` | 上の表の順に呼び、失敗した段より後を呼ばない。`cuInit` の閉包の panic は `DeviceUnavailable` |
| `an_old_driver_fails_the_request_before_a_context_is_made` | 版を 12050 に差し替えた `open_device_with` が版の失敗を返し、NVRTC の版の問合せへ進まない。`Graphics` の要求は、版の確かめより先に `InvalidCombination` で拒む |

最後の試験は、CUDA のライブラリの無い環境では、context を作る経路に入ると別の文字列の失敗になるので、順序の違いも見つける。

### 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::tests
```

## device の要る試験（4/6）

`#[ignore = "requires a CUDA device"]` が付き、本体を別のスレッドで流して 30 秒で打ち切る。

| 試験 | 確かめること |
| ---- | ------------ |
| `backend_cuda.rs` の `driver_minimum_device_tests::the_real_driver_passes_the_minimum_version_check` | 実の driver が context を作る前の確かめを通り、版が 12060 以上。版を 12050 に差し替えた作成は失敗し、その後も device を作れる。device が保持する版は確かめの値と同じ。`driver_version=<値> nvrtc_version=<値> compute_capability=<値>` を 1 行で出す |

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::driver_minimum_device_tests
```

`0 passed; 0 failed; 1 ignored` になる。`-- --ignored --nocapture` を付けると、CUDA の device のある環境で流せる。
