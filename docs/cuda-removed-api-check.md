# CUDA Toolkit で無くなる名前の確かめと、古い compute capability の問合せの値（TASK-1498）

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-1498。

## 無くなる名前が無いことの試験（2/4）

### 所在

| 項目 | 内容 |
| ---- | ---- |
| 試験のファイル | `crates/contract/tests/cuda_removed_api_names.rs`（feature の条件は無い。ソースの文字列だけを読む） |
| 読むファイル | `crates/contract` の `src/` と `tests/` の下で、相対パスに `cuda` を含む `.rs` と `.cu`。カーネルの文字列とコメントも含む。この試験のファイルは除く |
| device の情報の名前 | `cudaDeviceProp`・`cudaGetDeviceProperties`・`cuDeviceGetProperties`・`CUdevprop`・`CUdevprop_st` と、`clockRate`・`computeMode` などの欄の名前 8 つ |
| ベクトル型の名前 | `double4`・`long4`・`ulong4`・`longlong4`・`ulonglong4` と、`make_` を付けた形、`_16a`・`_32a` を付けた形（整列の語尾の形は無くなる名前ではないが、基盤のカーネルでは使わない） |

compute capability・グリッドの寸法・スレッドの上限などの device の情報は、`backend_cuda.rs` の `open_device_with` が device の属性の問合せで読む。下位の束縛の crate の feature は `crates/contract/tests/loader_features.rs` が固定する。

### 試験

| 試験 | 確かめること |
| ---- | ------------ |
| `cuda_sources_do_not_use_removed_names` | 上の名前が 1 つも無い。背後実装の本体・カーネルのソース・子のモジュール・統合試験を読んでいる |
| `only_the_checked_sources_call_the_driver_crate` | 下位の束縛の crate を呼ぶのは上の試験が読むファイルだけで、Runtime API の module を呼ぶファイルは無い |
| `a_removed_name_is_found_in_any_form` | 名前を 1 つ足した入力では見つかり、似た別の名前では見つからない |

### 確かめ方

```sh
cargo test -p fandhe-silicon-contract --test cuda_removed_api_names
```

## 古い compute capability の問合せの値（3/4）

試験は `crates/contract/src/backend_cuda.rs` の `tests` の中にある。compute capability の値を差し替えて問合せの純粋な関数を呼び、device には触らない。値は 5.0・5.2・5.3・6.0・6.1・6.2・7.0・7.2・7.4 の 9 つ。

| 試験 | 確かめること |
| ---- | ------------ |
| `old_compute_capabilities_are_not_supported_in_every_row_with_an_api` | 表の行のうち、API のある行は全部 `Unsupported`・`NotSupported`・`RuntimeApi`。API の無い行と Vulkan の背後実装が受け持つ行の値は、7.5 の device と同じ。ホストメモリのマップの可否と、probe の結果にはよらない |
| `keys_without_a_row_do_not_depend_on_the_compute_capability` | 鍵の一覧のうち表に行の無い鍵の値は、7.5 の device と同じ |

### 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib old_compute_capabilities
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib keys_without_a_row_do_not_depend
```
