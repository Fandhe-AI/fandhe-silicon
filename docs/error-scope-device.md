# `Device` から届く範囲と口の部品（TASK-140）

`Device` の必須の読み出し `errors` の所在と、本リポの現状の事実を置く頁。
private spec 側の記録に従う（ポインタのみ）。

## `Device::errors`

- 所在: `crates/core/src/device.rs`。公開のパスは `fandhe_silicon_core::device::Device::errors`（feature の条件なし）
- 署名: `fn errors(&self) -> &ErrorRouter`。既定の本体は無く、必須の method
- 動き: 部品 `ErrorRouter`（[error-scope](error-scope.md)）への参照を返すだけ。範囲の開始・口の登録・取り出しは返った参照から行う
- 操作が返したエラーを範囲へ写すのは実装する側。試験用の `StubDevice` は部品を欄に持つだけで、操作の失敗を範囲へ入れない（3 種類の範囲を開いたまま別の device の handle への `upload` を失敗させると、呼び手に `Err` が返り、3 つの範囲の `pop` は `Ok(None)`）
- device どうしは部品を共有しない。片方で開いた範囲へ、他方に渡したエラーは入らない
- 範囲を開いたままの `destroy()` は、借用が残るので E0505 で拒まれる（`compile_fail` の doctest）

## wasm32 での `StubDevice`

`ErrorRouter` が wasm32 で `Send`・`Sync` でないので、`StubDevice` も wasm32 では `Send`・`Sync` でない。native では `Send + Sync` のまま。
`stub_device_is_send_and_sync`（`crates/core/src/stub_device.rs`）と `provider_returns_boxed_device_and_stub_is_send_sync`（`crates/core/tests/stub_device_request.rs`）の照らしは native だけで流す。

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --test device_errors
cargo test -p fandhe-silicon-core --test device_errors --features test-support
cargo test -p fandhe-silicon-core --doc --all-features errors
make doctest-error-code-check
make wasm-verify
```

## device を包む型

- 所在: `crates/core/src/scoped_device.rs`。module は `#[doc(hidden)] pub`、型は非公開。届く口は `__backend_scoped(Box<dyn Device>) -> Box<dyn Device>`（包む）と `__backend_unscoped(&dyn Device) -> &dyn Device`（外側の 1 段を外す。包みでなければそのまま返す）だけ
- 動き: `MemoryOps`・`CommandQueue`・`Capabilities` の method を、中の device の同じ method へ 1 回ずつ渡す。`fault_hooks`・`artifact_hooks` などの口は、中の口をそのまま返す（計算・テクスチャ・計測・外部連携・ネイティブ・描画の口は下の節のとおり包みを返す）
- `Result` を返す操作が `Err` を返すと、呼び手へ値を変えずに返し、同じ値の複製を中の device の `errors()` の範囲へ入れる。種類は `ErrorFilter::of` で引く
- 包んだ device の具体型は `as_custom` で取り出せない。`__backend_unscoped` を通すと取り出せる
- 包んだ device の `destroy()` は中の device の `destroy()` を呼ぶ

### 確かめ方

```sh
cargo test -p fandhe-silicon-core --test scoped_device_forward
cargo test -p fandhe-silicon-core --test scoped_device_forward --all-features
```

## 計算・テクスチャ・計測・外部連携・ネイティブの操作の転送

- 所在: `crates/core/src/scoped_device/ops.rs`。`ComputeOps`・`TextureOps`・`QuerySetOps` と、feature `ext-interop` の `ExternalInterop`、feature `native-blocking-wait` の `NativeKernelOps` を、包む型が実装する（TASK-140）
- 口: 上の 5 つの口（`compute`・`textures`・`query_sets`・`external_interop`・`native_kernels`）は、中の口が `Some` のときだけ包みを返し、`None` のときは `None` を返す
- 転送: 各操作は、中の device の口から同じ名前の method を引き、1 回だけ呼ぶ。既定の本体を持つ method も包みが転送する
- `Result` を返す操作が `Err` を返すと、値を変えずに返し、同じ値の複製を範囲へ入れる。種類は `ErrorFilter::of` で引く
- 口を取った後に中の口が `None` になったとき: `Result` を返す操作は `Unsupported { op: <method の名前>, backend }` を返し、複製は範囲へ入る。`Result` を返さない操作は panic せず、`compute_extension_values` は `ComputeExtensionValues::new()`、`pipeline_cache_key` は `None` を返し、`destroy_texture`・`destroy_view`・`QuerySetOps::destroy` は何もしない

### 確かめ方

```sh
cargo test -p fandhe-silicon-core --test scoped_device_forward
cargo test -p fandhe-silicon-core --test scoped_device_forward --all-features
```

## 描画の操作の転送

- 所在: `crates/core/src/scoped_device/graphics.rs`。feature `graphics` の `GraphicsOps` を、包む型が実装する（TASK-140）
- 口: `graphics` は、中の口が `Some` のときだけ包みを返し、`None` のときは `None` を返す
- 転送: 各操作は、中の device の `graphics()` から同じ名前の method を引き、1 回だけ呼ぶ。既定の本体を持つ 2 つの method も包みが転送する。`write_timestamp` は `QuerySetOps` にも同じ名前があるが、描画の操作は描画の口から引く
- `Result` を返す操作が `Err` を返すと、値を変えずに返し、同じ値の複製を範囲へ入れる。種類は `ErrorFilter::of` で引く
- 口を取った後に中の口が `None` になったとき: `Result` を返す操作は `Unsupported { op: <method の名前>, backend }` を返し、複製は範囲へ入る。`destroy_offscreen_target` は何もしない。`create_render_encoder`・`create_render_encoder_with_depth` は、中の device の世代・識別子 0・`Unsupported` を持つ拒否つきの記録先を返し、範囲へは入れない
- 拒否つきの記録先を作った時点では範囲に入らない。その記録先を受けた後の操作が `Err` を返した時に、その値が範囲へ入る

### 確かめ方

```sh
cargo test -p fandhe-silicon-core --test scoped_device_forward
cargo test -p fandhe-silicon-core --test scoped_device_forward --features graphics
cargo test -p fandhe-silicon-core --test scoped_device_forward --all-features
```

## 操作をまたぐ試験

- 所在: `crates/core/tests/scoped_device_scopes.rs`。全 method を自分で持つ試験用の device を包み、操作の全体をまたぐ動きを確かめる（TASK-140）。機材には触れない
- 失敗の写し: `Result` を返す全操作が `Err` を返すと、呼び手へ返り、合う範囲へ 1 件だけ入る。`Ok` のときは何も入らない。種類の振り分けは `ErrorFilter::of` に従う
- 範囲が無いとき: 範囲へも口の関数へも保持の列へも何も入らない
- 範囲は呼んだスレッドのものだけに入る。別のスレッドで開いた範囲には入らない
- 入らないもの: `download_async` の callback が受ける `Err`、`fault_hooks`・`artifact_hooks` の口が返す `Err`
- 配送: 範囲を落とした時点では口の関数は呼ばれない。覆う操作の入口と `poll`・`poll_ex` の入口で、次の呼び出しで渡す列が中の method より先に関数へ渡る。それ以外の操作では渡らない
- 関数の中から同じ device の操作を呼んでも止まらずに返る。関数が panic したとき、その操作は中の device へ届かず、panic は呼び手へ伝わる

### 確かめ方

```sh
cargo test -p fandhe-silicon-core --test scoped_device_scopes
cargo test -p fandhe-silicon-core --test scoped_device_scopes --all-features
```
