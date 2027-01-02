# CUDA の背後実装のテクスチャの作成（TASK-409）の所在と本リポの現状

CUDA の背後実装の device は、`Device::textures()` からテクスチャを作る口を返す。`create_texture`・`destroy_texture` が動き、作成の鍵 `API_DEVICE_CREATE_TEXTURE` に値を返す。その所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-409。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| テクスチャの口 | `crates/contract/src/backend_cuda/texture.rs` の `impl TextureOps for CudaDevice`。子モジュールは非公開 | 同ファイル |
| cfg | feature `backend-cuda`、かつ `not(target_arch = "wasm32")` | `crates/contract/src/lib.rs` |
| 作る形の照らし | 同じファイルの `plan_array`（形式の表 `FORMATS`・用途・サンプル数・mip・`view_formats`） | 同ファイル |
| 作成 | 同じファイルの `check_texture_request`・`create_and_register`・`texture_failure` | 同ファイル |
| 下位の呼び出し | 同じファイルの `ArrayCalls` と、その実物の `CudaArrayCalls`。`unsafe` はこの実物の中だけにある | 同ファイル |
| テクスチャの表 | 同じファイルの `TextureTable`。`CudaDevice` の欄 `textures` に、バッファの表とは別の錠で置く | `grep -n 'textures:' crates/contract/src/backend_cuda.rs` |
| `textures()` | `crates/contract/src/backend_cuda.rs` の `impl Device for CudaDevice` | 同ファイル |
| 作成の鍵 | 同ファイルの `cuda_capability_of` の先頭と、`texture::create_texture_query` | 同ファイル |
| 試験 | `backend_cuda::texture::tests`。device に触らない | 下の「完了の条件の確かめ（3/3）」 |
| unsafe の個数 | `crates/contract/tests/backend_cuda_unsafe_count.rs` の `src/backend_cuda/texture.rs` の行 | `cargo test -p fandhe-silicon-contract --test backend_cuda_unsafe_count` |

## テクスチャの作成と作成の鍵（1/3）

### 作成で照らす順と返す値

| 順 | 照らすこと | 返す値 |
| -- | ---------- | ------ |
| 1 | ロストの後 | `DeviceLost`（呼んだ時点の世代） |
| 2 | core の `validate_texture_descriptor`（辺・層数の上限は `u32::MAX`） | その検査のエラーをそのまま返す |
| 3 | 作らない形式・形（下の一覧） | `Unsupported { op: "create_texture", backend: Cuda }` |
| 4 | バイト数（1 テクセルのバイト数 × 幅 × 高さ × 奥行きまたは層数）のあふれ | `InvalidArgument` |
| 5 | 下位の作成の失敗 | メモリ不足は `AllocationFailed`、`CUDA_ERROR_INVALID_VALUE` は `InvalidArgument`（記述子の値を載せる）、ほかは `BackendFailure` |

下位の失敗が sticky error なら device はロストへ移る。拒否と失敗の後は、表も識別子も変わらない。識別子は 1 から払い出し、再利用しない。尽きたときは下位を呼ばずに `AllocationFailed`。

### 作らない形式

- 形式は 30 形式だけ作る。`R8`・`Rg8`・`Rgba8` の `Unorm`・`Snorm`・`Uint`・`Sint`（sRGB を除く）、`R16`・`Rg16`・`Rgba16` の `Uint`・`Sint`・`Float`、`R32`・`Rg32`・`Rgba32` の `Uint`・`Sint`・`Float`。ほかの形式は別の形式に代えずに `Unsupported`
- 用途は `COPY_SRC`・`COPY_DST`・`TEXTURE_BINDING`・`STORAGE_BINDING` の組み合わせだけ。`RENDER_ATTACHMENT`・`TRANSIENT_ATTACHMENT`・`STORAGE_ATOMIC` を含むと `Unsupported`
- サンプル数 1・mip の段数 1 だけ。`view_formats` は元の形式だけ

### 作る資源

| 欄 | 値 |
| -- | -- |
| 形式 | `FORMATS` の 1 対 1 の表で CUDA の配列の形式と成分数に写す。成分数は、どの形式でもそのまま `NumChannels` に渡す。CUDA の値は公開しない |
| Width・Height・Depth | 1 次元は Height・Depth が 0、2 次元は Depth が 0、層ありの 2 次元は Depth が層数、3 次元は Depth が奥行き |
| Flags | `STORAGE_BINDING` があれば `CUDA_ARRAY3D_SURFACE_LDST`、層数が 2 以上の 2 次元なら `CUDA_ARRAY3D_LAYERED` |
| handle | `TextureHandle::__backend_new`。問い合わせは作成の記述子の値を返す |

texture object・surface object は作らない。作成時に内容は埋めない。

### 作成の鍵

`API_DEVICE_CREATE_TEXTURE` は、常に `S2`・理由なし・根拠なし（能力の捕捉は device の作成時に必ず得られるので、`S0` の分岐には CUDA の背後実装からは到達しない）。`API_DEVICE_CREATE_SAMPLER` は表に行が無いままの値を返す。`limits().max_texture_size` は変わらない。

### 破棄ほか

- `destroy_texture` はこの device の表のテクスチャだけを外して破棄する。別の device の handle・表に無い handle は何もしない。ロストの後も呼べる
- device の破棄は、stream の同期を確かめた後に、表に残る配列を破棄する。同期を確かめられなければ破棄せずに手放す
- `destroy_view` は何もしない。`create_view` は `Unsupported { op: "create_view", backend: Cuda }`。`create_external_texture` は `Unsupported { op: "create_external_texture", backend: Cuda }` で、`destroy_external_texture` は何もしない（TASK-373）。`create_sampler` は `Unsupported { op: "create_sampler", backend: Cuda }`。`graphics()` は `None`

## device の要る試験（2/3）

`crates/contract/tests/backend_cuda_texture.rs`（`required-features` は `backend-cuda` と `fault-injection`）。公開の口（`CudaDeviceProvider::request` から `Device::textures()`）だけを呼ぶ。どれも `#[ignore = "requires a CUDA device"]` で、`--ignored` を付けたときだけ走る。

| 試験 | 確かめること |
| ---- | ------------ |
| `compute_only_device_has_textures_and_answers_the_create_texture_key` | `textures()` が `Some`、作成の鍵が S2（理由・根拠なし）、サンプラーの鍵が表に行が無いときの値。`graphics()` が `None` であることの照らしは feature `graphics` を足したビルドでだけ入る |
| `creation_after_a_simulated_loss_is_device_lost` | 模擬のロストの後の作成が `DeviceLost`（世代は device の値）、ロストの前の handle の問い合わせは記述子のまま、ロストの後も破棄できる |
| `the_thirty_formats_create_a_2d_texture_and_answer_the_queries` | 30 形式のそれぞれで 2 次元のテクスチャを作れて、9 つの問い合わせが記述子と等しい |
| `queries_return_the_creation_values_for_each_dimension` | 1 次元・層ありの 2 次元・3 次元・`STORAGE_BINDING` つきの作成で 9 つの問い合わせが記述子と等しく、識別子が 1 から続き、device の識別子と世代がバッファと等しい。`create_view` と `create_external_texture` は `Unsupported` |
| `shapes_that_are_not_created_are_rejected_without_using_an_identifier` | 作らない 8 形式・描画先の用途・mip 2・サンプル 4 は `Unsupported`、拒んだ作成で識別子が飛ばない |

件数だけを確かめるコマンド（`5 ignored` で通る）:

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --test backend_cuda_texture
```

## 完了の条件の確かめ（3/3）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-409。ポインタのみ）。

### device に触らない試験

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::texture
cargo test -p fandhe-silicon-contract --features backend-cuda,graphics --lib backend_cuda::texture
cargo test -p fandhe-silicon-contract --test backend_cuda_unsafe_count
```

通るときの出力で見るところ:

- 先の 2 本は `test result: ok.` の行で `failed` が 0、`passed` が 11（`backend_cuda::texture::tests` の `#[test]` の数）。フィルタは部分一致なので、試験の名前がすべて `backend_cuda::texture::tests::` で始まることも見る
- 後の 1 本は `test result: ok. 1 passed; 0 failed`（この試験は `required-features` を持たない）

### device の要る試験の件数

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --test backend_cuda_texture
```

通るときの出力は `0 passed; 0 failed; 5 ignored`。

### device の要る 5 本

どれも `#[ignore = "requires a CUDA device"]` で、`--ignored` を付けたときだけ走る。先頭の 1 本の `graphics()` が `None` の照らしは feature `graphics` を足したビルドでだけ入るので、流すコマンドには `graphics` を足す。

5 本をまとめて流す。

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,graphics --test backend_cuda_texture -- --ignored
```

通るときの出力は `5 passed; 0 failed`。

1 本ずつ流す。通るときの出力は `1 passed`。

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,graphics --test backend_cuda_texture -- --ignored --exact compute_only_device_has_textures_and_answers_the_create_texture_key
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,graphics --test backend_cuda_texture -- --ignored --exact creation_after_a_simulated_loss_is_device_lost
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,graphics --test backend_cuda_texture -- --ignored --exact the_thirty_formats_create_a_2d_texture_and_answer_the_queries
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,graphics --test backend_cuda_texture -- --ignored --exact queries_return_the_creation_values_for_each_dimension
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,graphics --test backend_cuda_texture -- --ignored --exact shapes_that_are_not_created_are_rejected_without_using_an_identifier
```
