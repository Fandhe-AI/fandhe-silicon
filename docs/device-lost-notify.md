# ロストの通知先の関数の型の確かめ（TASK-138）の所在と本リポの現状

TASK-138 の作業の所在と、本リポの現状の事実を置く。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-138。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 現状の形

コードと公開テストが示す事実だけを置く。

| 項目 | 事実 | 試験 |
| ---- | ---- | ---- |
| 通知先の口 | `core::device_lost` に `DeviceLostNotify`（`set_lost_callback`。`dyn` で使える）と関数の型 `LostCallback` | `crates/core/tests/device_lost_notify.rs` の `send_closure_is_accepted_through_dyn_and_receives_the_reason` |
| native の型 | `Box<dyn FnOnce(DeviceLostReason) + Send>`。`Send` でない関数（`Rc` を捕まえる）はコンパイルできない | 同上の `native_callback_type_is_send`、`device_lost` モジュールの `compile_fail` の例（同じ形で `Arc` にした通る例と対にしてある） |
| wasm32 の型 | `Box<dyn FnOnce(DeviceLostReason)>`（`Send` なし）。`Rc` を捕まえる関数が通る | 同上の `wasm32_accepts_a_closure_that_is_not_send`（`cargo check --target wasm32-unknown-unknown`）、`wasm/crates/glue` の同名の試験。どちらも CI で効く: glue の試験は `make wasm-verify` の wasm32 の clippy が型検査し、core 側の試験は同じ `make wasm-verify`（`scripts/wasm-verify.sh`）の `cargo check -p fandhe-silicon-core --tests --target wasm32-unknown-unknown`（既定の feature と `--all-features` の 2 回）が型検査する（実行はしない） |
| 既存の型 | `fault::stub::LostCallback` は同じ型の再公開。`FaultStub` は `DeviceLostNotify` も実装する。wasm32 では登録された関数が `Send` でないので `FaultStub` は `Send` でない（native は `Send + Sync`） | `fault_stub_lost.rs` の `lost_is_notified_through_the_dyn_notify` |
| `Device` から届く口 | `Device::lost_notify`（既定は `None`）。持つ実装だけが上書きし、`ScopedDevice`・`ValidationLayer`・`SharedDevice`・`SharedMetalDevice`・`CallProbe` は中の device の口をそのまま返す。Metal・Vulkan・CUDA・GL の背後実装の device と `StubDevice` は上書きしない | `crates/contract/tests/device_lost_generation_overrides.rs` の `wrapping_devices_forward_lost_notify_and_others_do_not_override_it`、`crates/core/tests/device_lost_notify_wrappers.rs`、`crates/contract/src/shared_device.rs` の `a_lost_callback_is_registered_on_the_shared_device`（TASK-2397） |
| 上の層の登録 | `UpperDevice::set_device_lost_callback` は口の `set_lost_callback` を 1 回呼ぶ。口の無い device では `Unsupported`（`op` は `set_device_lost_callback`）を返し、関数は呼ばずに落とす | `crates/upper/tests/upper_device_lost.rs` |
| 依存・unsafe | 外部依存は足していない（`wasm/` の glue に試験用の `core` への path 依存を足した）。`core` は `#![forbid(unsafe_code)]` | `make deps-check`・`make wasm-verify` |

## 確かめ方

- `cargo test -p fandhe-silicon-core --test device_lost_notify`・`cargo test -p fandhe-silicon-core --doc device_lost`
- `cargo check -p fandhe-silicon-core --target wasm32-unknown-unknown --test device_lost_notify`
- `make wasm-verify`
