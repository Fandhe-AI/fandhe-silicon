# Metal の背後実装の `dispatch_ex` を含む投入の `gpu_timing` の試験（TASK-596）の所在と本リポの現状

TASK-596 の作業のうち、`dispatch_ex` を含む投入の `gpu_timing` の試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-596。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 試験のファイル | `crates/contract/src/metal_gpu_timing_dispatch_device_tests.rs` | 同左 |
| cfg | `test`・`target_os = "macos"`。macOS 以外では 0 件 | `crates/contract/src/lib.rs` |
| feature | `backend-metal`・`native-blocking-wait` | `crates/contract/src/lib.rs` |
| `gpu_timing` のほかの device の試験 | `crates/contract/tests/backend_metal_device.rs` の `gpu_timing_` で始まる試験 | `grep -n "fn gpu_timing_" crates/contract/tests/backend_metal_device.rs` |

## 試験（3/4）

入口は `MetalDeviceProvider::request`（`Metal`・`ComputeOnly`・`ProductIndependent`）で作った device。
入力は 16 要素の `u32`（先頭が 0、末尾が `u32::MAX`）で、各要素に 1 を足すカーネルを `dispatch_ex` で 1 回記録して `submit` する。
device の要る 3 本には `#[ignore]` が付き、出力のバッファを `download_blocking` で取り、CPU の参照とバイトで比べる。

| 試験の名前 | 呼ぶ口 | 入力 | 照らす値 |
| ---------- | ------ | ---- | -------- |
| `metal_gpu_timing_dispatch_reference_wraps_and_handles_empty` | なし（device に触らない） | 空の列、0 と `u32::MAX` を含む列 | 各要素に 1 を足した列（`u32::MAX` は 0） |
| `metal_gpu_timing_dispatch_is_available_after_wait_blocking` | `create_pipeline`・`allocate`・`upload`・`create_encoder`・`dispatch_ex`・`submit`・`wait_blocking(token, None)`・`gpu_timing`・`download_blocking`・`free` | 16 要素 | `Available` で開始が 0 より大きく終了が開始以上、続けて 2 回の `gpu_timing` が同じ値、出力が参照とバイト一致 |
| `metal_gpu_timing_dispatch_is_available_after_a_sleep_then_wait_blocking` | 同上。`submit` の後に 50 ms 置く | 16 要素 | `Available` で終了が開始以上、出力が参照とバイト一致 |
| `metal_gpu_timing_dispatch_drops_the_oldest_after_1025_waits` | 同上。pipeline は 1 回だけ作り、1 回ごとにバッファを解放する | 16 要素を 1025 回 | 最初の印が `Reclaimed`、最後の印が `Available`（終了が開始以上）、毎回の出力が参照とバイト一致 |

時刻の大きさは固定しない。

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait --lib metal_gpu_timing_dispatch
cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --features backend-metal,native-blocking-wait -- -D warnings
```

1 本目は macOS 以外では `running 0 tests`、macOS では 1 passed・3 ignored になる。
