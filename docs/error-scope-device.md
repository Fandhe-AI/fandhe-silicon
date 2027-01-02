# `Device` から届く範囲と口の部品（TASK-140）

`Device` の必須の読み出し `errors` の所在と、本リポの現状の事実を置く頁。
private spec 側の記録に従う（ポインタのみ）。

## `Device::errors`

- 所在: `crates/core/src/device.rs`。公開のパスは `fandhe_silicon_core::device::Device::errors`（feature の条件なし）
- 署名: `fn errors(&self) -> &ErrorRouter`。既定の本体は無く、必須の method
- 動き: 部品 `ErrorRouter`（[error-scope](error-scope.md)）への参照を返すだけ。範囲の開始・口の登録・取り出しは返った参照から行う
- 操作が返したエラーを範囲へ写すのは実装する側。試験用の `StubDevice` は部品を欄に持つだけで、操作の失敗を範囲へ入れない（3 種類の範囲を開いたまま別の device の handle への `upload` を失敗させると、呼び手に `Err` が返り、3 つの範囲の `pop` は `Ok(None)`）
- device どうしは部品を共有しない（Metal・CUDA・Vulkan の `Shared` は「背後実装の provider が返す device」の節）。片方で開いた範囲へ、他方に渡したエラーは入らない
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

- 所在: `crates/core/src/scoped_device.rs`。module は `#[doc(hidden)] pub`、型は非公開。届く口は `__backend_scoped(Box<dyn Device>) -> Box<dyn Device>`（包む）、`__backend_scoped_with_trace(Box<dyn Device>, Option<TraceRecording>) -> Box<dyn Device>`（記録を付けて包む）、`__backend_with_flags(Box<dyn Device>, InstanceFlags) -> Box<dyn Device>`（旗を持たせる。`STRICT_WEBGPU_COMPLIANCE` が無ければそのまま返す）と `__backend_unscoped(&dyn Device) -> &dyn Device`（外側の 1 段を外す。包みでなければそのまま返す）だけ
- 動き: `MemoryOps`・`CommandQueue`・`Capabilities` の method を、中の device の同じ method へ 1 回ずつ渡す。`fault_hooks`・`artifact_hooks` などの口は、中の口をそのまま返す（計算・テクスチャ・束縛・計測・パイプラインのキャッシュ・外部連携・ネイティブ・複素数・描画の口は下の節のとおり包みを返す）。ただし `STRICT_WEBGPU_COMPLIANCE` を持たせた包みは、WebGPU に無い操作と値を中の device を呼ばずに拒む（`allocate`・`allocate_transient`・`submit_exportable`・`submit_with_residency_sets` の一部の呼び出しと、`MemoryOps` の常駐の操作のうち `Result` を返す 6 つと、置き場の操作の 6 つ（[memory-placement](./memory-placement.md)）と、ヒープの操作のうち `Result` を返す 6 つ（[memory-heap](./memory-heap.md)）と、下の節の操作と口の一部）
- `Result` を返す操作が `Err` を返すと、呼び手へ値を変えずに返し、同じ値の複製を中の device の `errors()` の範囲へ入れる。種類は `ErrorFilter::of` で引く
- 包んだ device の具体型は `as_custom` で取り出せない。`__backend_unscoped` を通すと取り出せる
- 包んだ device の `destroy()` は中の device の `destroy()` を呼ぶ

### 確かめ方

```sh
cargo test -p fandhe-silicon-core --test scoped_device_forward
cargo test -p fandhe-silicon-core --test scoped_device_forward --all-features
cargo test -p fandhe-silicon-core --test scoped_device_strict
cargo test -p fandhe-silicon-core --test scoped_device_strict --all-features
```

## 計算・テクスチャ・束縛・計測・パイプラインのキャッシュ・外部連携・ネイティブ・複素数・行列の操作の転送

- 所在: `crates/core/src/scoped_device/ops.rs`。`ComputeOps`・`TextureOps`・`QuerySetOps`・`PipelineCacheOps` と、feature `ext-interop` の `ExternalInterop`、feature `native-blocking-wait` の `NativeKernelOps` を、包む型が実装する（TASK-140）。`BindingOps` も同じく包む型が実装する（TASK-152）。`ComplexOps` も同じ（TASK-2803）。`MatrixOps` も同じ（TASK-2754）
- 口: 上の 9 つの口（`compute`・`textures`・`bindings`・`query_sets`・`pipeline_caches`・`external_interop`・`native_kernels`・`complex`・`matrices`）は、中の口が `Some` のときだけ包みを返し、`None` のときは `None` を返す。`STRICT_WEBGPU_COMPLIANCE` を持たせた包みの `external_interop` は、中の口によらず `None` を返す
- 転送: 各操作は、中の device の口から同じ名前の method を引き、1 回だけ呼ぶ。既定の本体を持つ method も包みが転送する。`STRICT_WEBGPU_COMPLIANCE` を持たせた包みが拒む呼び出しは、中の method を呼ばない
- `Result` を返す操作が `Err` を返すと、値を変えずに返し、同じ値の複製を範囲へ入れる。種類は `ErrorFilter::of` で引く
- 口を取った後に中の口が `None` になったとき: `Result` を返す操作は `Unsupported { op: <method の名前>, backend }` を返し、複製は範囲へ入る。`Result` を返さない操作は panic せず、`compute_extension_values` は `ComputeExtensionValues::new()`、`pipeline_cache_key` は `None` を返し、`destroy_texture`・`destroy_view`・`destroy_external_texture`・`QuerySetOps::destroy` は何もしない

### 確かめ方

```sh
cargo test -p fandhe-silicon-core --test scoped_device_forward
cargo test -p fandhe-silicon-core --test scoped_device_forward --all-features
```

## 描画の操作の転送

- 所在: `crates/core/src/scoped_device/graphics.rs`。feature `graphics` の `GraphicsOps` を、包む型が実装する（TASK-140）
- 口: `graphics` は、中の口が `Some` のときだけ包みを返し、`None` のときは `None` を返す
- 転送: 各操作は、中の device の `graphics()` から同じ名前の method を引き、1 回だけ呼ぶ。既定の本体を持つ 2 つの method も包みが転送する。`STRICT_WEBGPU_COMPLIANCE` を持たせた包みが拒む呼び出しは、中の method を呼ばない。`write_timestamp` は `QuerySetOps` にも同じ名前があるが、描画の操作は描画の口から引く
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
- 入らないもの: `download_async`・`map_async` の callback が受ける `Err`、`fault_hooks`・`artifact_hooks` の口が返す `Err`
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

- 包む所: `VulkanDeviceProvider::request`（`crates/contract/src/backend_vulkan.rs`）と、`crates/contract/src/backend_cuda.rs` の `request_device`（`CudaDeviceProvider::request` が呼ぶ）・`injected_nvrtc_provider!` の `request` が、作った device を `__backend_scoped` に渡して返す（TASK-140）。`MetalDeviceProvider` の 2 つの口は、`finish_request`（`backend_metal/device_request.rs`）が `__backend_scoped_with_trace` に渡して返す（TASK-1423）
- 包まない所: feature `fault-injection` の `MetalDefaultDeviceNoneProvider` に、合う中身の `Imported` を渡したとき。差し込みは当たらず、渡された device を使う device が包まれずに返る
- Metal の `Shared`: 返す device は、同じ `MetalDevice` を持つどうしで `errors()` の部品も同じになる（`SharedMetalDevice::errors` が中の device の部品を返す）
- CUDA・Vulkan の `Shared`: 同じ `CudaDevice`・`VulkanDevice` を持つどうしで `errors()` の部品も同じになる（`SharedDevice::errors` が中の device の部品を返す）
- ネイティブの口: feature `native-handles` の `native_device_objects`・`buffer_from_native`・`texture_from_native` は、`__backend_unscoped` を通した device を `as_custom` で照らす
- 具体型: provider の戻りを `as_custom` で具体型へ戻すときは、先に `__backend_unscoped` を通す
- 試験: `crates/contract/tests/scoped_provider_wiring.rs` が、上の包む所と外す所をソースの字句で確かめる。device には触れない

### 確かめ方

```sh
cargo test -p fandhe-silicon-contract --test scoped_provider_wiring
make darwin-clippy
```

## 完了の条件の確かめ

配線の 1/8〜7/8 の squash が足した関数・型・試験を、base `2177f8d6c8f06811a151d8e2728a2442ef514b74` で 1 つずつ引いた出力と、試験の件数、feature の組の結果、依存・unsafe・`#[ignore]` の差、CI の run を置く（TASK-140）。

| 段 | PR | squash |
| -- | -- | ------ |
| 1/8 | #22376 | `61c0076798c75d542bdb0ed011b18a76717e6b72` |
| 2/8 | #22378 | `f2b91e754ee5d601f902d5cbad595e2a31cac96b` |
| 3/8 | #22380 | `a21d29fa375f68d1d5dc9e17e2350fe93f0ced1b` |
| 4/8 | #22384 | `0683ea2ce2db632211d6ac2598b35ccdba6eee8d` |
| 5/8 | #22386 | `24c1e5caabee66a2e089d322dc0d8357e8e2940e` |
| 6/8 | #22406 | `2e0972176a82e976f99ceb8d77c004cc213235f1` |
| 7/8 | #22387 | `6467aaba404e31141c1add9489c4582cb320d4a9` |

### 関数・試験の所在

各段の squash の差（`git show --format= -U0 <squash> -- crates`）が足した行から、宣言の名前を取った。名前ごとに `git grep -nE '<パターン>' <base> -- <ファイル>` で、ファイルを絞って引いた。出力は `行:宣言`（インデントは落とした）で、パスは各ブロックの前の行に 1 回だけ書いた。パターンは宣言の種類ごとに変えた。fn・struct・enum・trait・type・const・static・mod は `^[[:space:]]*(pub(\([a-z]+\))? )?(const )?(async )?(unsafe )?(fn|struct|enum|trait|type|static|const|mod) <名前>\b`、`impl` は `^impl(<[^>]*>)? <対象> \{`、試験は直前に `#[test]` がある `fn`。名前で引くので、同じ名前の既存の宣言も出る。cfg 違いの 2 版（`download_async`・`on_complete` など）や複数の `impl` にある名前は、実際の件数のまま出る。試験の補助の型・関数（`crates/core/tests/scoped_device/mod.rs` など）は載せていない。

#### 1/8（`61c0076798c75d542bdb0ed011b18a76717e6b72`）

`crates/core/tests/device_errors.rs`

```text
235:fn errors_returns_the_same_router_every_time() {
247:fn the_router_is_reachable_through_dyn_device() {
262:fn two_devices_do_not_share_scopes() {
274:fn stub_device_only_holds_the_router() {
```


`Device` の `errors` の宣言と、`fn errors(&self)` の実装の数。`git grep -nE '^[[:space:]]*fn errors\(&self\)' <base> -- crates/core/src/device.rs` が trait の宣言の 1 行（`crates/core/src/device.rs:192`）を返し、`git grep -cE` が 1/8 の差に入ったファイルごとの数を返した（出力は 0 件のファイルを除く）。

```text
crates/contract/src/backend_cuda.rs:1
crates/contract/src/backend_metal.rs:6
crates/contract/src/backend_vulkan.rs:1
crates/contract/src/dispatch_call_probe.rs:1
crates/contract/src/dispatch_flow.rs:1
crates/contract/tests/backend_metal_custom_ports.rs:1
crates/contract/tests/backend_metal_render_custom_ports.rs:1
crates/core/src/device.rs:1
crates/core/src/stub_device.rs:1
crates/core/tests/device_artifact_hooks.rs:2
crates/core/tests/device_as_custom.rs:1
crates/core/tests/device_cancel_notify.rs:1
crates/core/tests/device_destroy.rs:1
crates/core/tests/device_errors.rs:1
crates/core/tests/device_fault_hooks.rs:2
crates/core/tests/device_trait_shape.rs:1
crates/core/tests/interop_cuda_to_vulkan_flow.rs:1
crates/core/tests/interop_device_accessors.rs:2
crates/core/tests/native_kernel_device_default.rs:1
crates/core/tests/native_probe_stub.rs:1
crates/core/tests/query_set_device_default.rs:1
crates/exec/src/denormal_tests.rs:1
crates/exec/tests/common/memory_probe.rs:1
crates/exec/tests/common/mod.rs:1
crates/exec/tests/native_probe_routes.rs:1
crates/upper/tests/common/mod.rs:1
```

`crates/core/src/device.rs` の 1 は trait の宣言（本体なし）で、ほかは実装。

#### 2/8（`f2b91e754ee5d601f902d5cbad595e2a31cac96b`）

`crates/core/src/lib.rs`

```text
148:pub mod scoped_device;
```

`crates/core/src/scoped_device.rs`

```text
24:struct ScopedDevice {
30:pub fn __backend_scoped(inner: Box<dyn Device>) -> Box<dyn Device> {
36:pub fn __backend_unscoped(device: &dyn Device) -> &dyn Device {
48:impl ScopedDevice {
59:fn run<T>(
74:impl Capabilities for ScopedDevice {
75:fn query(&self, feature: FeatureId) -> CapabilityLevel {
79:fn limits(&self) -> &LimitsTable {
83:fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
87:fn query_list(&self, list: KeyList) -> Vec<(FeatureId, CapabilityQuery)> {
91:fn query_sync_combination(&self, combination: SyncCombination) -> CapabilityQuery {
95:fn texture_format_features(&self, format: TextureFormat) -> TextureFormatFeatures {
100:impl MemoryOps for ScopedDevice {
101:fn allocate(&self, byte_len: u64, usage: BufferUsage) -> Result<BufferHandle, ContractError> {
105:fn upload(
115:fn download_blocking(
125:fn download_async(
138:fn download_async(
150:fn free(&self, buffer: BufferHandle) {
154:fn copy_buffer_to_buffer(
169:fn clear_buffer(
179:fn pending_release_count(&self) -> Option<u64> {
184:impl CommandQueue for ScopedDevice {
185:fn create_encoder(&self) -> CommandEncoder {
189:fn submit(
197:fn submit_many(
206:fn poll(&self, token: SubmitToken) -> CompletionState {
214:fn on_complete(&self, token: SubmitToken, callback: Box<dyn FnOnce(CompletionState) + Send>) {
219:fn on_complete(&self, token: SubmitToken, callback: Box<dyn FnOnce(CompletionState)>) {
224:fn wait_blocking(
232:fn poll_ex(&self, token: SubmitToken) -> CompletionStateEx {
239:fn submit_ex(
249:fn submit_exportable(
258:fn gpu_timing(&self, token: SubmitToken) -> GpuTiming {
262:fn dispatch_ex(
285:fn dispatch(
298:fn max_buffer_bytes(&self) -> u64 {
302:fn dispatch_checked(
328:impl Device for ScopedDevice {
329:fn backend(&self) -> BackendKind {
333:fn ownership(&self) -> &DeviceOwnership {
337:fn generation(&self) -> u64 {
345:fn memory(&self) -> &dyn MemoryOps {
349:fn queue(&self) -> &dyn CommandQueue {
353:fn diagnostics(&self) -> DeviceDiagnostics {
357:fn errors(&self) -> &ErrorRouter {
361:fn compute(&self) -> Option<&dyn crate::execution::ComputeOps> {
46:mod graphics;
368:fn graphics(&self) -> Option<&dyn crate::graphics::GraphicsOps> {
375:fn external_interop(&self) -> Option<&dyn crate::interop::ExternalInterop> {
382:fn physical_gpu_id(&self) -> Option<crate::interop::PhysicalGpuId> {
387:fn fault_hooks(&self) -> Option<&dyn crate::fault::FaultHooks> {
391:fn textures(&self) -> Option<&dyn crate::texture::TextureOps> {
397:fn query_sets(&self) -> Option<&dyn crate::query_set::QuerySetOps> {
404:fn native_kernels(&self) -> Option<&dyn crate::native_kernel::NativeKernelOps> {
411:fn artifact_hooks(&self) -> Option<&dyn crate::artifact::ArtifactHooks> {
415:fn destroy(self: Box<Self>) {
```

`crates/core/tests/scoped_device_forward.rs`

```text
77:fn every_declared_method_is_forwarded() {
162:fn each_call_reaches_the_same_method_once() {
184:fn values_are_returned_unchanged() {
251:fn a_failed_call_is_copied_into_the_matching_scope() {
266:fn wrapping_hides_the_concrete_type() {
279:fn destroy_reaches_the_inner_device() {
304:fn a_returning_call_delivers_pending_errors_first() {
314:fn poll_and_poll_ex_deliver_pending_errors_first() {
```

#### 3/8（`a21d29fa375f68d1d5dc9e17e2350fe93f0ced1b`）

`crates/core/src/scoped_device.rs`

```text
43:mod ops;
50:fn unsupported(&self, op: &'static str) -> ContractError {
```

`crates/core/src/scoped_device/ops.rs`

```text
32:impl ComputeOps for ScopedDevice {
33:fn create_pipeline(
44:fn compute_extension_values(&self) -> ComputeExtensionValues {
51:fn compute_pipeline_extension_values(
67:fn create_pipeline_checked(
79:fn create_pipeline_with_requirements(
91:fn create_pipeline_checked_with_requirements(
106:fn pipeline_cache_key(
116:fn compile_diagnostics(
128:impl TextureOps for ScopedDevice {
129:fn create_texture(&self, desc: &TextureDescriptor<'_>) -> Result<TextureHandle, ContractError> {
136:fn destroy_texture(&self, texture: TextureHandle) {
142:fn destroy_view<'t>(&self, view: TextureView<'t>) {
148:fn create_sampler(&self, desc: &SamplerDescriptor<'_>) -> Result<SamplerHandle, ContractError> {
156:impl QuerySetOps for ScopedDevice {
157:fn create_query_set(
167:fn write_timestamp(
179:fn resolve_query_set(
201:fn destroy(&self, query_set: QuerySetHandle) {
207:fn timestamp_period(&self) -> Result<f64, ContractError> {
216:impl ExternalInterop for ScopedDevice {
217:fn export_memory(&self, buffer: &BufferHandle) -> Result<ExternalMemoryHandle, ContractError> {
224:fn import_memory(
236:fn export_semaphore(
246:fn import_semaphore(
256:fn export_image(
266:fn import_image(
277:fn export_semaphore_timeline(
287:fn import_semaphore_timeline(
300:impl NativeKernelOps for ScopedDevice {
301:fn run(
```

`crates/core/tests/scoped_device_forward.rs`

```text
334:fn optional_ports_follow_the_inner_device() {
362:fn a_port_that_disappears_returns_unsupported() {
```

#### 4/8（`0683ea2ce2db632211d6ac2598b35ccdba6eee8d`）

`crates/core/src/scoped_device.rs`

```text
46:mod graphics;
368:fn graphics(&self) -> Option<&dyn crate::graphics::GraphicsOps> {
```

`crates/core/src/scoped_device/graphics.rs`

```text
22:impl ScopedDevice {
24:fn missing_encoder(&self, op: &'static str) -> RenderEncoder {
29:impl GraphicsOps for ScopedDevice {
30:fn create_render_pipeline(
42:fn create_render_pipeline_with_depth(
55:fn create_render_pipeline_with_requirements(
68:fn create_render_pipeline_with_depth_and_requirements(
88:fn create_offscreen_target(
100:fn create_offscreen_target_with_depth(
113:fn destroy_offscreen_target(&self, target: RenderTargetHandle) {
119:fn create_render_encoder(&self, target: &RenderTargetHandle) -> RenderEncoder {
126:fn create_render_encoder_with_depth(
138:fn draw(
151:fn draw_ex(
171:fn set_pipeline(
182:fn set_vertex_buffer(
196:fn set_index_buffer(
210:fn set_immediates(
222:fn set_viewport(
233:fn set_scissor_rect(
244:fn set_blend_constant(
255:fn set_stencil_reference(
266:fn draw_mesh_tasks(
277:fn draw_mesh_tasks_indirect(
289:fn multi_draw_mesh_tasks_indirect(
304:fn multi_draw_mesh_tasks_indirect_count(
326:fn insert_debug_marker(
337:fn push_debug_group(
348:fn pop_debug_group(&self, encoder: &mut RenderEncoder) -> Result<(), ContractError> {
355:fn write_timestamp(
367:fn begin_pipeline_statistics_query(
379:fn submit_render(
390:fn copy_target_to_buffer(
```

`crates/core/tests/scoped_device_forward.rs`

```text
798:fn a_rejected_encoder_is_copied_when_an_operation_returns() {
```

#### 5/8（`24c1e5caabee66a2e089d322dc0d8357e8e2940e`）

`crates/core/tests/scoped_device_scopes.rs`

```text
89:fn every_operation_copies_one_failure_once() {
119:fn success_copies_nothing() {
132:fn kinds_follow_the_filter() {
184:fn no_scope_leaves_nothing_behind() {
211:fn scopes_belong_to_the_calling_thread() {
237:fn the_download_callback_error_is_not_copied() {
258:fn hooks_are_not_copied() {
331:fn pending_values_are_delivered_at_the_entry() {
358:fn the_callback_can_call_the_same_device() {
386:fn a_panicking_callback_does_not_reach_the_inner_device() {
```

#### 6/8（`2e0972176a82e976f99ceb8d77c004cc213235f1`）

`crates/contract/tests/scoped_provider_wiring.rs`

```text
46:fn each_provider_wraps_the_device_it_returns() {
103:fn native_entries_unwrap_before_the_type_lookup() {
```

6/8 の `crates/contract/src` の 3 ファイルは新しい宣言を足していない。`__backend_scoped` を使う行を `git grep -nE '__backend_scoped' <base> -- crates/contract/src` で引いた。

```text
crates/contract/src/backend_cuda.rs:758:    open_device(req).map(|d| fandhe_silicon_core::scoped_device::__backend_scoped(Box::new(d)))
crates/contract/src/backend_cuda.rs:1404:                    .map(|d| fandhe_silicon_core::scoped_device::__backend_scoped(Box::new(d)))
crates/contract/src/backend_metal.rs:18455:                .map(fandhe_silicon_core::scoped_device::__backend_scoped)
crates/contract/src/backend_vulkan.rs:372:        Ok(fandhe_silicon_core::scoped_device::__backend_scoped(
```

`__backend_unscoped` は `crates/contract/src` の `backend_metal.rs` だけに 17 行ある（`git grep -cE '__backend_unscoped' <base> -- crates/contract/src`）。

#### 7/8（`6467aaba404e31141c1add9489c4582cb320d4a9`）

`crates/core/src/error_scope.rs`

```text
155:struct QueueState {
168:pub struct ReportQueue {
172:impl ReportQueue {
174:fn lock(&self) -> MutexGuard<'_, QueueState> {
295:fn lock(&self) -> MutexGuard<'_, State> {
179:pub fn push(&self, error: ContractError) {
195:fn pop_front_before(&self, limit: u64) -> Option<ContractError> {
211:impl Default for ErrorRouter {
212:fn default() -> Self {
230:pub fn with_validation(validation: Arc<ValidationReporter>) -> Self {
248:pub fn report_queue(&self) -> Arc<ReportQueue> {
259:pub fn deliver_report(&self, validation: Option<&ValidationReporter>, error: ContractError) {
280:pub fn deliver_reports(&self) {
```

`crates/core/tests/error_report_queue.rs`

```text
54:fn reports_follow_the_delivery_order() {
83:fn with_validation_routes_queued_reports() {
104:fn non_validation_reports_skip_the_validation_callback() {
118:fn lost_reports_go_nowhere() {
138:fn a_report_pushed_during_a_call_reaches_the_open_scope() {
160:fn a_report_after_the_scope_closed_goes_to_the_callback() {
176:fn push_from_another_thread_calls_nothing() {
194:fn the_queue_is_bounded() {
219:fn a_panicking_callback_keeps_the_rest() {
246:fn the_returned_error_is_copied_before_the_reports() {
261:fn a_reentrant_delivery_does_not_pull_later_reports_into_the_outer_one() {
```


### 試験の件数

`cargo test` の `test result:` の行の値。passed・failed・ignored の順。

| コマンド | passed | failed | ignored |
| -------- | ------ | ------ | ------- |
| `cargo test -p fandhe-silicon-core --test device_errors` | 3 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --test device_errors --all-features` | 4 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --test scoped_device_forward` | 10 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --test scoped_device_forward --all-features` | 11 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --test scoped_device_scopes` | 9 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --test scoped_device_scopes --all-features` | 10 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --test error_report_queue` | 11 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --test error_report_queue --all-features` | 11 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --test error_scope_rows --features fault-injection` | 13 | 0 | 0 |
| `cargo test -p fandhe-silicon-contract --test scoped_provider_wiring` | 2 | 0 | 0 |

### feature の組

`fandhe-silicon-core` の 5 つの feature（`graphics`・`ext-interop`・`native-blocking-wait`・`fault-injection`・`artifact-inspection`）の 32 通りの組すべてで、`cargo clippy -p fandhe-silicon-core --all-targets --features <組> -- -D warnings` を流した。組は 0〜31 の番号の各ビットに feature を割り当てて作り、`bash` で 8 組ずつ 4 回に分けて流した。通った組は 32、落ちた組は 0。

### 依存と unsafe の差

各段の squash そのものの差で測る。依存の差は `git show --format= <squash> -- Cargo.lock deps-approved.toml Cargo.toml crates/core/Cargo.toml crates/contract/Cargo.toml | wc -l`、unsafe の差は `git show --format= -U0 <squash> -- crates` の変更行（`---`・`+++` を除く）のうち `unsafe` を含む行の数、`#[ignore]` の増減は同じ差の変更行のうち行頭が `#[ignore` の属性の行の、足した数と外した数。

| 段 | squash | 依存の差（行） | unsafe の差（行） | `#[ignore]` の増減（行） |
| -- | ------ | -------------- | ----------------- | ------------------------ |
| 1/8 | `61c00767` | 0 | 0 | +0 / -0 |
| 2/8 | `f2b91e75` | 0 | 0 | +0 / -0 |
| 3/8 | `a21d29fa` | 0 | 0 | +0 / -0 |
| 4/8 | `0683ea2c` | 0 | 0 | +0 / -0 |
| 5/8 | `24c1e5ca` | 0 | 0 | +0 / -0 |
| 6/8 | `2e097217` | 0 | 0 | +0 / -0 |
| 7/8 | `6467aaba` | 0 | 0 | +0 / -0 |

上の所在に挙げたファイルの `#[ignore]` の属性は base で 0 件（`git grep -cE '^[[:space:]]*#\[ignore' <base> -- <ファイル>` が何も返さない）。

### CI の run

6/8 のマージ（`2e0972176a82e976f99ceb8d77c004cc213235f1`）と 7/8 のマージ（`6467aaba404e31141c1add9489c4582cb320d4a9`）の両方を祖先に持つ main の push の run は `50103118039`（head は `2177f8d6c8f06811a151d8e2728a2442ef514b74`、`ci.yml`、結論は success）。
