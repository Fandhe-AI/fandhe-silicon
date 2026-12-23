# 試験用の device（TASK-156）の今の値の補い

[stub-device.md](stub-device.md) の今の値の補いの節を、1 ファイルの大きさの上限のために主題で分けて移した。節の本文は原文のまま。本文の「上の」や節の名前で指す節がこの頁に無いときは、stub-device.md か [stub-device-checks.md](stub-device-checks.md) の節を指す。「〜の行（`:101`）」のような頁の行番号は、分ける前の頁の行番号。今の値の補いを足すときは、この頁の末尾に置く。

## 今の値の補い（base 6b35dd9）

上の「既存の検査の結果」の表と、その前の `ci.yml` の行番号の補いは記録時点の値で、書き換えない。今の `.github/workflows/ci.yml` の `run:` の行は次のとおり（`grep -nE 'run: make ' .github/workflows/ci.yml`）。

| 検査 | ジョブ | 今の `run:` の行 |
| ---- | ------ | ---------------- |
| `make verify` | `verify` | `:177` |
| `make build-profiles` | `verify` | `:181` |
| `make deny` | `deny` | `:260` |
| `make upper-layer-check` | `deny` | `:268` |
| `make wasm-verify` | `deny` | `:276` |
| `make public-api-check` | `deny` | `:326` |
| `make public-name-check` | `deny` | `:341` |
| `make public-api-sdk-check` | `deny` | `:347` |
| `make core-deps-check` | `deny` | `:353` |
| `make public-api-webgpu-check` | `deny` | `:371` |

## 今の値の補い（base 25d8dc2）

上の表と文は記録時点の値で、書き換えていない。今の値は次のとおり。

| 節 | 記録の値 → 今の値 | 測ったコマンド |
| -- | ----------------- | -------------- |
| 試験用の device に当たる型の有無の表の `DeviceFaultHooksGate` | `crates/contract/src/cfg_gate_doctest.rs:70`（今は `:95`）→ 今は `:96` | `grep -n 'pub struct DeviceFaultHooksGate' crates/contract/src/cfg_gate_doctest.rs` |
| 同じ表の `Device`・`DeviceProvider` | `crates/core/src/device.rs:101`・`:151`（今は `:127`・`:192`）→ 今は `:127`・`:199` | `grep -n 'pub trait Device\b\|pub trait DeviceProvider' crates/core/src/device.rs` |
| 同じ表の `CommandQueue` | `crates/core/src/execution/submit.rs:216` → 今は `:277` | `grep -n 'pub trait CommandQueue' crates/core/src/execution/submit.rs` |
| 同じ節の `git grep` の出力 | 12 件 → 17 件。表に無かった当たりは `StubDevice`（`crates/core/src/stub_device.rs:1093`）、`StubDeviceProvider`（同 `:1202`）、`UpperDevice`（`crates/upper/src/device.rs:26`）、`Queue`（同 `:56`）、`DeviceGraphicsGate`（`crates/contract/src/cfg_gate_doctest.rs:118`） | `git grep -nE 'pub (trait\|struct) [A-Za-z]*(Device\|Queue\|Stub)' -- crates wasm` |

## 今の値の補い（base 2f36d3d）

上の節の表と文は記録時点の値で、書き換えていない。今の値は次のとおり（実行環境は GPU なしの Linux）。

`stub_device.rs` の変更 #7923（mesh shader の描画の 4 操作の試験用の device の返し。[draw-ops-types.md](draw-ops-types.md)）は、上の「再実行の契機」の最初の項目に当たる。最後の流し直しは `f72b280` だったので、上の表の方法を流し直した。値が変わった所だけを次に書く。ほかの行（公開 API の検査の `wgpu_*`・`*_hits_total`・`sdk_*`・`unexpected`・`missing`・`forward_violations`・`forbidden_features` の 0、`make deps-check`・`make wasm-verify` の終了コード 0）は `f72b280` のときと同じ。

| 節 | 記録の値 → 今の値 | 測ったコマンド |
| -- | ----------------- | -------------- |
| 上の # 2（直前の流し直し `f72b280`） | `--features test-support` の lib は 11 → 26。compute 10・memory 11・queue 9・request 9 は同じ（すべて `ok`、failed 0、ignored 0） | `cargo test -p fandhe-silicon-core --features test-support --test stub_device_compute --test stub_device_memory --test stub_device_queue --test stub_device_request`、`... --lib stub_device` |
| 上の # 3 | `--all-features` の lib は 14 → 48。compute 10・memory 12・queue 10・request 9 は同じ | 同じ組を `--all-features` で流す |
| 上の # 4・5 | `device.rs - device (line 13)` の行を含む実行の passed は、feature なしが 39 → 63（`compile fail ... ok`）、`--features test-support` が 51 → 81、`--all-features` が 62 → 109（どちらも `ok`）。`--doc` は 2 つの実行に分かれ、`device.rs - device (line 13)` を含まないもう一方の実行は feature なしが 68、`--features test-support` が 67、`--all-features` が 95 passed | `cargo test -p fandhe-silicon-core --doc`、`... --features test-support --doc`、`... --all-features --doc` |
| 上の # 6 | `make public-api-check` の `public_items_total` は 11752 → 15244（`documents=10 wgpu_type_refs_total=0 wgpu_other_refs_total=0`） | `make public-api-check` |
| 上の # 7〜11 | `public-name-check` は `documents=10 public_items_total=13111 name_hits_total=0 source_hits_total=0 field_hits_total=0`、`public-api-webgpu-check` は `documents=2 public_items_total=3814 blocking_wait_names_total=0 webgpu_names_total=0`、`public-api-sdk-check` は `public_items_total=13111 sdk_type_refs_total=0 common_declared_deps=0`、`core-deps-check` は `unexpected=0 missing=0 forward_violations=0`、`upper-layer-check` は `forbidden_features=0`。5 本とも終了コード 0 | `make public-name-check`、`make public-api-webgpu-check`、`make public-api-sdk-check`、`make core-deps-check`、`make upper-layer-check` |
| 上の # 12 | `stub_device.rs` の `backend-` は 0 件、4 本の試験の `#[ignore` は 0 → 同じ。`crates/core/tests/stub_device_*.rs` は今は 8 ファイル（`textures`・`samplers`・`graphics`・`unsubmitted` が加わった）で、`#[ignore` はどれも 0 | `git grep -n 'backend-' -- crates/core/src/stub_device.rs`、`grep -c '#\[ignore' crates/core/tests/stub_device_*.rs` |

落ちたものは無い。`make wasm-verify`・`make deps-check` は終了コード 0。`make verify` も終了コード 0（`test result:` は 221 行、2234 passed・0 failed・7 ignored）。`make deny`・`make build-profiles` は流していない（CI の `deny`・`verify` ジョブで流れる）。

## 今の値の補い（base 70ab958）

（注: 2026-11-30 に `wasm-macos`〔macos-latest〕は `wasm-arm64`〔ubuntu-24.04-arm〕に置き換えた。以下の記録の `wasm-macos`・check 名 `wasm32 build + size + node (macos-latest)` は当時のジョブ名）

記録時点の表と既存の節は書き換えない。以下は base `70ab958` で観測した今の値（実行環境は GPU なしの Linux）。

訂正: 「試験」の表の `query_is_unsupported_for_any_feature` の行の「どの `FeatureId` でも `query` は `Unsupported`」は、試験が回す `feature_ids()`（空の ID・`any-feature`・`feature:TEXTURE_COMPRESSION_BC`・WebGPU の口の 2 鍵の 5 件）についての記述である。`API_DEVICE_CREATE_TEXTURE`・`API_DEVICE_CREATE_SAMPLER` の 2 鍵には、`query` は `CapabilityLevel::S2`、`query_ex` は `CapabilityQuery { level: CapabilityLevel::S2, unsupported_reason: None, evidence: None }` を、バックエンドとプロファイルによらず返す（[device-textures.md](device-textures.md)）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「所在」の表の `Device` の行・`DeviceProvider` の行 | `device.rs:101`・`:151`（今は `:127`・`:192`）→ `Device` は `:127`、`DeviceProvider` は `:213` | `grep -n 'pub trait Device\b\|pub trait DeviceProvider' crates/core/src/device.rs` |
| 同じ行の `Capabilities`・`BackendKind`・`LimitsTable`（`capability.rs:114`・`:32`・`:102`） | 今は `:118`・`:36`・`:106`（段落の「今は」と同じ） | `grep -nE 'pub trait Capabilities\|pub enum BackendKind\|pub struct LimitsTable' crates/core/src/capability.rs` |
| 「補い（TASK-150 の後）」の `DeviceProvider` の `:199`、`Device` の既定の本体を持つ method の並び | `:199` → `:213`。`external_interop`・`physical_gpu_id`・`fault_hooks`・`compute`・`graphics`・`textures` に加えて `destroy`（`self: Box<Self>` を取る。既定の本体あり）がある。所在は `compute` `:149`・`graphics` `:157`・`external_interop` `:166`・`physical_gpu_id` `:175`・`fault_hooks` `:184`・`textures` `:191`・`destroy` `:205` | `grep -nE '^    fn (compute\|graphics\|external_interop\|physical_gpu_id\|fault_hooks\|textures\|destroy)' crates/core/src/device.rs` |
| 「今の値の補い（base 25d8dc2）」の `Device`・`DeviceProvider` の行（今は `:127`・`:199`） | `DeviceProvider` は `:199` → `:213`（`Device` は `:127` のまま） | `grep -n 'pub trait DeviceProvider' crates/core/src/device.rs` |
| 「今の値の補い（base 25d8dc2）」の `CommandQueue`（`:277`） | 同じ（`:277`） | `grep -n 'pub trait CommandQueue' crates/core/src/execution/submit.rs` |
| 「今の値の補い（base 6b35dd9）」の `ci.yml` の行（`make verify` `:177`・`make build-profiles` `:181`・`make wasm-verify` `:276`） | `make verify` `:177`（同じ）・`make build-profiles` `:181`（同じ）・`make wasm-verify` `:276` → `:282` | `grep -nE 'run: make (verify\|build-profiles\|wasm-verify)$' .github/workflows/ci.yml`（`verify-macos` の `:520`・`:523` と `wasm-macos` の `:481` も出る） |

## 今の値の補い（base 2b3b38b）

記録時点の表と既存の節は書き換えない。以下は base `2b3b38b` で観測した今の値（実行環境は GPU なしの Linux）。

「再実行の契機」の `CommandQueue` に必須の method が増えたときに当たる。`CommandQueue` の必須のメソッドに `max_buffer_bytes` が加わり、試験用の device の queue は `limits()` の `max_buffer_bytes` と同じ値を返す（[dispatch-checked-default.md](dispatch-checked-default.md)、TASK-569）。「所在」の表の `CommandQueue` の「必須は …」の行は記録時点の値で、書き換えない。試験は `stub_device_dispatch_checked` が加わって 5 本になった。

| コマンド | `test result:` の行 |
| -------- | ------------------- |
| `cargo test -p fandhe-silicon-core --features test-support --test stub_device_request` | `ok. 9 passed; 0 failed` |
| `cargo test -p fandhe-silicon-core --features test-support --test stub_device_memory` | `ok. 11 passed; 0 failed` |
| `cargo test -p fandhe-silicon-core --features test-support --test stub_device_queue` | `ok. 9 passed; 0 failed` |
| `cargo test -p fandhe-silicon-core --features test-support --test stub_device_compute` | `ok. 10 passed; 0 failed` |
| `cargo test -p fandhe-silicon-core --features test-support --test stub_device_dispatch_checked` | `ok. 5 passed; 0 failed` |
| `cargo test -p fandhe-silicon-core --features test-support --lib stub_device` | `ok. 28 passed; 0 failed`（237 filtered out） |

## 今の値の補い（base 3cd4a0c）

記録時点の表と既存の節は書き換えない。以下は base `3cd4a0c` で観測した今の値（実行環境は GPU なしの Linux）。

`Device` の既定の本体を持つ method の並びに、feature `artifact-inspection` の裏の `artifact_hooks`（既定は `None`）が加わった。試験用の device は上書きしない。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「今の値の補い（base 70ab958）」の `destroy` の `:205` | `:205` → `:213` | `grep -nE '^    fn (compute\|graphics\|external_interop\|physical_gpu_id\|fault_hooks\|textures\|artifact_hooks\|destroy)' crates/core/src/device.rs` |
| 同じ節の `DeviceProvider` の `:213` | `:213` → `:221` | `grep -n 'pub trait DeviceProvider' crates/core/src/device.rs` |
| 既定の本体を持つ method の所在 | `compute` `:149`・`graphics` `:157`・`external_interop` `:166`・`physical_gpu_id` `:175`・`fault_hooks` `:184`・`textures` `:191`（どれも変わらない）に加えて、`artifact_hooks` `:199` | 同上 |

## 今の値の補い（`backend-metal,fault-injection` の組を足した後）

上の表と文は記録時点の値で、書き換えていない。`scripts/build-profiles.sh` の `NATIVE_SETS` に 1 組が加わり、その後ろの行が 1 行ずれた。今の行番号は次のとおり。

| 表の行 | 記録の値 → 今の値 | 測ったコマンド |
| ------ | ----------------- | -------------- |
| 「`make build-profiles`」の行（`:101`）の core を feature なしで流す段 | `:85`〜`:86` → clippy が `:91`、test が `:92` | `grep -nE 'CORE_PKG\}"( --all-targets -- -D warnings)? *$' scripts/build-profiles.sh` |
| 同じ行の `test-support` だけの clippy と test | `:89`・`:90` → `:95`・`:96` | `grep -n 'features test-support' scripts/build-profiles.sh` |
| 同じ行の contract の `test-support` 単独の組・`backend-metal,test-support` の組 | `:39`・`:40` → `:43`・`:44` | `grep -n '"test-support"\|"backend-metal,test-support"' scripts/build-profiles.sh` |
| 「feature なし」の行（`:234`）の `cargo test -p fandhe-silicon-core` | `:86` → `:92` | `grep -nE 'cargo test -p "\$\{CORE_PKG\}" *$' scripts/build-profiles.sh` |

## 今の値の補い（base b410c450）

記録時点の表と既存の節は書き換えない。以下は base `b410c450` に対する、`BackendKind::Gl` を試験の並びに足した後の今の値。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「device の口と部品」の `BackendKind` | 4 つ → `Gl` を足した 5 つ | `cargo test -p fandhe-silicon-core --test device_capability_non_exhaustive` |
| 「対応するテスト」の `request_succeeds_for_every_backend_profile_ownership` | 4 つの backend の 36 組 → 5 つの backend の 45 組 | `cargo test -p fandhe-silicon-core --features test-support --test stub_device_request` |
| 同じ表の `query_ex_returns_webgpu_port_value_and_passes_shared_check` | 4 つの backend → 5 つの backend | 同上 |
| 同じ表の `dispatch_ex_and_dispatch_are_unsupported` | 4 つの backend → 5 つの backend | `cargo test -p fandhe-silicon-core --features test-support --test stub_device_queue` |
