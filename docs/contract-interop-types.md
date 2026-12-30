# 相互運用の公開の型と `ExternalInterop`（TASK-717）の所在と本リポの現状

TASK-717 の作業の所在と、本リポの現状の事実を置く。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-717。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 公開に足した名前

下の表の名前はすべて feature `ext-interop` の裏。場所は `crates/core/src/interop.rs`（`interop` モジュール）、`crates/core/src/interop/drm.rs`・`crates/core/src/interop/ipc.rs`・`crates/core/src/interop/shared_event.rs`（どれも `interop` から再公開）、`crates/core/src/device.rs`。

| 名前 | 種類 |
| ---- | ---- |
| `PhysicalGpuId` | 構造体（`device_uuid`・`driver_uuid: Option<..>` が公開。`Clone`・`Copy`） |
| `ExternalMemoryHandle`・`ExternalSemaphoreHandle`・`ExternalImageHandle` | 構造体（フィールド非公開。`Clone`・`Copy` なし。unix では `OwnedFd`、Windows では `OwnedHandle` を持つ） |
| `NtHandleKind`（TASK-2129） | Windows だけ。`#[doc(hidden)]`・`#[non_exhaustive]` の enum（`OpaqueNt`・`D3D12Resource`・`D3D12Heap`） |
| `ExportedImageHandle` | 構造体（識別子だけ。`Clone`・`Copy`） |
| `ImportedImageHandle` | 構造体（識別子だけ。`Clone`・`Copy` なし。`import_image` の戻り値） |
| `ExternalImageDescriptor`・`DedicatedInfo` | 構造体（公開の欄。`Clone`・`Copy`） |
| `ExternalImageFormat`・`ExternalImageTiling`・`ExternalImageLayout` | enum（`#[non_exhaustive]`） |
| `ExternalInterop` | trait（必須は `export_memory`・`import_memory`・`export_semaphore`・`import_semaphore`。拡張は `export_image`・`import_image`・`export_semaphore_timeline`・`import_semaphore_timeline`・`drm_format_modifiers`・`drm_node`・`export_ipc_event`・`export_shared_event`・`import_shared_event` と、unix だけの `export_image_drm`・`export_memory_dma_buf`・`export_memory_shareable`。拡張はどれも既定の本体を持つ） |
| `Device::external_interop`・`Device::physical_gpu_id` | `Device` の既定の本体を持つメソッド（どちらも既定は `None`） |
| `DrmFormatModifier`・`DrmDeviceNumber`・`DrmNode`（TASK-2129） | 構造体（公開の欄・`#[non_exhaustive]`・`new`。`Clone`・`Copy`） |
| `DrmPlaneLayout`（TASK-2129） | unix だけ。構造体（公開の欄・`#[non_exhaustive]`・`new`。`Clone`・`Copy`） |
| `ExternalDmaBufHandle`・`ExternalDrmImageHandle`・`ShareableMemoryHandle`（TASK-2129） | unix だけ。構造体（フィールド非公開。`Clone`・`Copy` なし。fd を必ず 1 つ持ち、`into_fd` で取り出す）。読み出しは、dma-buf と共有メモリが `byte_len`・`allocation_size`、画像が `modifier`・`planes` |
| `IpcEventHandle`（TASK-2129） | 全 target。構造体（フィールド非公開。`Clone`・`Copy` なし。`into_bytes` で 64 バイトを取り出す。`Debug` は 64 バイトを出さない） |
| `ExternalSharedEventHandle`（TASK-2129） | 全 target。構造体（フィールド非公開。`Clone`・`Copy` なし。中身は型を消して持つ。`Debug` は中身を出さない） |

`ImportedSemaphoreHandle` は `crates/core/src/execution.rs` にあるものを使い、動かしていない。

関係する名前のうち `BufferUsage::EXPORTABLE_DMA_BUF`（[buffer-usage-check](buffer-usage-check.md)）と `external_sync_key` モジュールは、feature `ext-interop` の裏に無い（TASK-2129）。
`AdapterLuid` も feature の裏に無い（TASK-2129）。全 target で、`crates/core/src/adapter.rs` の `adapter` モジュールにある。構造体（8 バイト。フィールド非公開。`Clone`・`Copy`・`Eq`・`Hash`）。

## 本リポの現状

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 組み立ての口 | 4 種のハンドルとも `__backend_new`（`#[doc(hidden)]`・safe）。unix では fd を `__backend_with_fd` で載せ、`__backend_take_fd` で 1 回だけ取り出す。fd の口と Windows の NT ハンドルの口のほかは全 target で使える | `crates/core/tests/interop_types.rs` |
| TASK-2129 のハンドルの組み立てと取り出し | 5 種とも `__backend_new`（`#[doc(hidden)]`・safe）で組み立てる。unix の 3 種は fd を `__backend_new` で受けて `into_fd` で渡し、`IpcEventHandle` は `into_bytes` で渡す。`ExternalSharedEventHandle` の中身は `__backend_into_payload`（`#[doc(hidden)]`）がハンドルを消費して取り出し、型が違えば `None` を返して中身を drop する。`IpcEventHandle`・`ShareableMemoryHandle`・`ExternalSharedEventHandle` は export 元の `Option<PhysicalGpuId>` を非公開の欄に持つ | `crates/core/tests/interop_types.rs` |
| Windows の NT ハンドル（TASK-2129） | `ExternalMemoryHandle`・`ExternalSemaphoreHandle`・`ExternalImageHandle` は Windows の target でだけ `Option<OwnedHandle>` の非公開の欄を持つ。`__backend_with_nt` で載せ、`__backend_take_nt` で 1 回だけ取り出す（どちらも `#[doc(hidden)]`）。`ExternalMemoryHandle` は種類と組で持つ | `crates/core/tests/interop_types.rs` の `nt_ownership`（Windows の target でだけコンパイルする。`make gl-windows-clippy` が型検査する） |
| adapter の LUID の欄（TASK-2129） | `ExternalMemoryHandle` が export 元の `Option<AdapterLuid>` を非公開の欄に持つ（`__backend_with_exporter_luid`・`__backend_exporter_luid`。全 target） | `crates/core/tests/interop_types.rs` |
| 識別子の運び方 | `ExternalMemoryHandle`・`IpcEventHandle`・`ShareableMemoryHandle`（unix）・`ExternalSharedEventHandle` が export 元の `Option<PhysicalGpuId>` を非公開の欄に持つ。trait の既定の本体と包む型の転送は照合しない（照らしてから取り込む関数は「同一 GPU の判定」の節の表の物だけ） | 同上 |
| 拡張の操作 | 上書きしない型では `UnsupportedExtensionDefault { op }`（`op` は操作の名前）を返す。`export_shared_event` の `Ok` の組は、1 つ目がハンドル、2 つ目がイベントの値（`u64`） | `crates/core/tests/interop_extension_defaults.rs`、`crates/core/tests/interop_types.rs`（`export_image` から `import_semaphore_timeline` までの 4 操作） |
| `Device` の口 | 既定は `None`。`Box<dyn Device>` 越しに上書きした値が届く。既存の `Device` の実装は変更不要 | `crates/core/tests/interop_device_accessors.rs` |
| feature | `ext-interop` を外した構成では名前が現れない。`contract` の同名 feature が転送する | `make public-api-webgpu-check`、`make core-deps-check` |
| 範囲の外 | `check_same_physical_gpu` と取り込み前の照合は、この節の型の範囲に含めない（「同一 GPU の判定」の節。同じ feature の裏にある） | `crates/core/tests/interop_same_gpu.rs` |
| 外部依存・unsafe | 足していない | `make deps-check`、`#![forbid(unsafe_code)]` |

## 対応するテスト

| テスト | 内容 |
| ------ | ---- |
| `ExternalMemoryHandle` の rustdoc（`compile_fail,E0382`） | 同じハンドルを `import_memory` に 2 回渡す書き方が拒まれること。同じ前置きで 1 回だけの取り込みが通ること |
| `ExternalSemaphoreHandle` の rustdoc（`compile_fail,E0599`） | `.clone()` が拒まれること |
| `ExternalDmaBufHandle`・`ExternalDrmImageHandle`・`IpcEventHandle`・`ShareableMemoryHandle`・`ExternalSharedEventHandle` の rustdoc（`compile_fail,E0599`） | `.clone()` が拒まれること |
| `crates/core/tests/interop_types.rs` | `dyn ExternalInterop`、必須の 4 操作だけの実装、拡張の操作の既定の値、`Copy` の有無、識別子の保持、unix の fd の所有 |
| `crates/core/tests/interop_types.rs`（TASK-2129 の型） | 欄の保持、unix の fd の所有（drop で閉じる、`into_fd` で移る）、`IpcEventHandle` の 64 バイトの取り出しと `Debug` |
| `crates/core/tests/interop_types.rs`（共有イベントのハンドル） | 中身が 1 回だけ drop される、同じ型で取り出せる、違う型は `None` で中身が drop される、`Debug` が中身を出さない、識別子の保持、`Send + Sync` |
| `crates/core/tests/interop_device_accessors.rs` | `Device` の 2 つの口の既定と上書き |
| `crates/core/tests/interop_extension_defaults.rs`（上書きの有無ごと） | 拡張の操作の返し。上書きしない型は操作ごとに `UnsupportedExtensionDefault { op: <操作の名前> }`、上書きした試験用の型は `Unsupported { op, backend }`、一部だけ上書きした型は上書きした操作だけが変わること。実際の背後実装の返しは含まない |
| `crates/core/tests/interop_extension_defaults.rs`（`dyn` 越し） | 必須の 4 操作だけの型が `Box<dyn ExternalInterop>` 越しで、拡張の操作に既定の値を返すこと |
| `crates/core/tests/interop_extension_defaults.rs`（片方だけの上書き） | `drm_queries_are_extension_defaults`・`export_operations_are_extension_defaults`（unix）・`process_exports_are_extension_defaults`（unix）・`shared_event_ops_are_extension_defaults`。組の片方だけを上書きしても、もう片方は既定の値のままであること |
| `crates/contract/tests/interop_extension_defaults.rs` | 上の 3 行と同じ確かめを契約の crate の側から行う。feature `ext-interop` の裏。`cargo test -p fandhe-silicon-contract --features ext-interop --test interop_extension_defaults` |
| `crates/core/tests/scoped_device_forward.rs`・`crates/core/tests/validation_layer_forward.rs` | 包む型の転送。`drm_queries_reach_the_wrapped_device`・`dma_buf_exports_reach_the_wrapped_device`（unix）・`process_exports_reach_the_wrapped_device`・`shared_events_reach_the_wrapped_device` |

## 同一 GPU の判定（TASK-145）

feature `ext-interop` の裏。場所は `crates/core/src/interop/same_gpu.rs`（`interop` から再公開）。どちらも SDK を呼ばない純粋な関数。

| 名前 | 振る舞い |
| ---- | -------- |
| `check_same_physical_gpu(left, right)` | `Option<&PhysicalGpuId>` を 2 つ受ける。どちらかが `None` は `DeviceIdentityMismatch { reason: Undeterminable }`。`device_uuid` が違う、または両方の `driver_uuid` が `Some` で違うと `Mismatch`。`driver_uuid` が片方でも `None` なら比べず `device_uuid` の一致で `Ok(())` |
| `import_memory_checked(interop, target_gpu, handle, byte_len, usage)` | ハンドルが運ぶ export 元の識別子と `target_gpu` を `check_same_physical_gpu` で照らし、`Ok` のときだけ `interop.import_memory` を呼ぶ。拒否のときは呼ばず、ハンドルは消費される |
| `import_image_checked(interop, source_gpu, target_gpu, external, desc)` | `ExternalImageHandle` は export 元の識別子を運ばないので、export 元の識別子 `source_gpu` を引数で受ける（export 元 device の `Device::physical_gpu_id` の値を渡す前提）。`check_same_physical_gpu(source_gpu, target_gpu)` が `Ok` のときだけ `interop.import_image` を呼ぶ。拒否のときは呼ばず、ハンドルは消費される |
| `import_semaphore_checked(interop, source_gpu, target_gpu, external)` | 同じ形で `interop.import_semaphore` の前に照らす |
| `import_semaphore_timeline_checked(interop, source_gpu, target_gpu, external, wait_value)` | 同じ形で `interop.import_semaphore_timeline` の前に照らす |
| `check_same_adapter_luid(left, right)`（TASK-2129） | `Option<&AdapterLuid>` を 2 つ受ける。一致は `Ok(())`、不一致は `DeviceIdentityMismatch { reason: Mismatch }`、どちらかが `None` は `Undeterminable`。上の取り込みの入口はこの関数を呼ばない |

判定されない経路と信頼の水準は入口ごとに違う。
- `import_memory_checked`: 照らす export 元の識別子は、ハンドルが運ぶ値（export 元が付けた値）。この関数は真正性を確かめない。
- `import_image_checked`・`import_semaphore_checked`・`import_semaphore_timeline_checked`: 照らす export 元の識別子は、呼び出し側が引数で渡す申告の値。取り込み先と同じ値を渡せば常に通り、真正性は確かめない。export 元 device の `Device::physical_gpu_id` の値を渡す前提で、ハンドルの側に裏づけはない。
- どの入口も使わずに `ExternalInterop` の取り込みを直接呼ぶ呼び出しは、判定されない。
- `driver_uuid` が片方でも `None` の組は driver の違いを検出しない。`device_uuid` は全ゼロでも一致として扱う。

対応するテスト: `crates/core/tests/interop_same_gpu.rs`（UUID を 1 バイト変えた組、`None` の組、計数つきのスタブで一致 1 回・拒否 0 回、`driver_uuid` の規則、unix での拒否後の fd の閉鎖）。

同じファイルの追加の試験（TASK-719）: `device_uuid` の 16 バイトすべてが違う組が引数の順によらず `Mismatch` になること、第 1 引数だけ・第 2 引数だけ・両方が `None` の 3 通りがそれぞれ `Undeterminable` になること。`driver_uuid` の組は上の行の試験が受け持つ。

同じファイルの追加の試験（取り込みの入口の照らし）: 計数つきのスタブが 4 つの取り込み（`import_memory`・`import_image`・`import_semaphore`・`import_semaphore_timeline`）を数え、`Mismatch`・取り込み先が `None`・export 元が `None` の拒否のそれぞれで、4 つの入口が同じ `DeviceIdentityMismatch { reason }` を返し 4 つとも 0 回であること、一致では 3 つの入口がそれぞれ自分の取り込みを 1 回だけ呼ぶこと、unix で拒否された image・semaphore・timeline semaphore のハンドルの fd が閉じること。

同じファイルの追加の試験（TASK-2129）: `adapter_luids_match_only_when_every_byte_is_equal`・`a_missing_adapter_luid_is_undeterminable`・`import_memory_checked_does_not_consult_the_exporter_luid`。

```bash
cargo test -p fandhe-silicon-core --features ext-interop --test interop_same_gpu
```

契約の crate の側の試験: `crates/contract/tests/interop_same_gpu.rs`。feature `ext-interop` の裏。

```bash
cargo test -p fandhe-silicon-contract --features ext-interop --test interop_same_gpu
```

## 確かめ方

```bash
cargo test -p fandhe-silicon-core --features ext-interop
cargo test -p fandhe-silicon-core --all-features
cargo build -p fandhe-silicon-core --target wasm32-unknown-unknown --features ext-interop
make verify && make check && make deny
make public-api-check && make public-name-check && make public-api-webgpu-check && make public-api-sdk-check && make core-deps-check
```
