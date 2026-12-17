# `Device` から届く範囲と口の部品（TASK-140）

`Device` の必須の読み出し `errors` の所在と、本リポの現状の事実を置く頁。
private spec 側の記録に従う（ポインタのみ）。

## `Device::errors`

- 所在: `crates/core/src/device.rs`。公開のパスは `fandhe_silicon_core::device::Device::errors`（feature の条件なし）
- 署名: `fn errors(&self) -> &ErrorRouter`。既定の本体は無く、必須の method
- 動き: 部品 `ErrorRouter`（[error-scope](error-scope.md)）への参照を返すだけ。範囲の開始・口の登録・取り出しは返った参照から行う
- 操作が返したエラーを範囲へ写すのは実装する側。試験用の `StubDevice` は部品を欄に持つだけで、操作の失敗を範囲へ入れない（3 種類の範囲を開いたまま別の device の handle への `upload` を失敗させると、呼び手に `Err` が返り、3 つの範囲の `pop` は `Ok(None)`）
- device どうしは部品を共有しない（Metal の `Shared` は「背後実装の provider が返す device」の節）。片方で開いた範囲へ、他方に渡したエラーは入らない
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

## 報告の配送と上限つきの列

- 所在: `crates/core/src/error_scope.rs` の `ReportQueue`・`ErrorRouter::deliver_report`・`ErrorRouter::deliver_reports`・`ErrorRouter::with_validation`・`ErrorRouter::report_queue`、試験は `crates/core/tests/error_report_queue.rs`（TASK-140）。機材には触れない
- 配る順: `deliver_report` は、呼んだスレッドの種類が合う最も内側の範囲、`ValidationFailed` なら渡された検証の口、捕捉されなかったエラーの口（未登録なら保持）の順で、最初に受けるところへ 1 件渡す。`DeviceLost` はどこへも入らない
- 検証の口: `ErrorRouter::new()` は検証の口につながない。`with_validation` で作ると、`deliver_reports` が検証の報告をそこへ渡す
- 列: `report_queue` が返す持ち手は別のスレッドへ渡せる。`push` は積むだけで、利用者の関数を呼ばない。`DeviceLost` は積まない。値は `UNCAPTURED_RETENTION_LIMIT` 件まで持ち、超えた分は値を捨てて件数だけ数える。数えた件数は `take_uncaptured_errors` の件数に足される
- 配る時点: `deliver_reports` は呼んだ時点の件数までを古い順に `deliver_report` で配る。配る間に積まれた値は次の呼び出しへ回る。関数はどのロックも持たずに呼ぶ。関数が panic しても、配っていない値は列に残る
- 包む型: 覆う操作と `poll`・`poll_ex` は、中の method から戻った後、返す前に `deliver_reports` を呼ぶ。戻り値の `Err` の複製は、列の報告より先に範囲へ入る。操作の間に積まれた報告は、その操作を囲む範囲へ入る
- `FaultStub` の `simulate_validation_report` は `deliver_report` で配る

### 確かめ方

```sh
cargo test -p fandhe-silicon-core --test error_report_queue
cargo test -p fandhe-silicon-core --test error_report_queue --all-features
cargo test -p fandhe-silicon-core --test scoped_device_scopes --all-features
```

## 背後実装の provider が返す device

- 包む所: `MetalDeviceProvider::request`・`VulkanDeviceProvider::request`（`crates/contract/src/backend_metal.rs`・`backend_vulkan.rs`）と、`crates/contract/src/backend_cuda.rs` の `request_device`（`CudaDeviceProvider::request` が呼ぶ）・`injected_nvrtc_provider!` の `request` が、作った device を `__backend_scoped` に渡して返す（TASK-140）
- 包まない所: feature `fault-injection` の `MetalDefaultDeviceNoneProvider` に、合う中身の `Imported` を渡したとき。差し込みは当たらず、渡された device を使う device が包まれずに返る
- Metal の `Shared`: 返す device は、同じ `MetalDevice` を持つどうしで `errors()` の部品も同じになる（`SharedMetalDevice::errors` が中の device の部品を返す）
- ネイティブの口: feature `native-handles` の `native_device_objects`・`buffer_from_native`・`texture_from_native` は、`__backend_unscoped` を通した device を `as_custom` で照らす
- 具体型: provider の戻りを `as_custom` で具体型へ戻すときは、先に `__backend_unscoped` を通す
- 試験: `crates/contract/tests/scoped_provider_wiring.rs` が、上の包む所と外す所をソースの字句で確かめる。device には触れない

### 確かめ方

```sh
cargo test -p fandhe-silicon-contract --test scoped_provider_wiring
make darwin-clippy
```
