# 下-2 の経路の問い合わせと、ロストした device の扱いの所在（TASK-920）

`Exec::query_route`・`Exec::query_route_small_matmul` が、ロストへ移った device に何を返すかと、
その判定に使う `Device::lost_generation` の所在と動きをまとめる。
記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-920。ポインタのみ）。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| 口 | `crates/core/src/device.rs` の `Device::lost_generation` |
| 照らし | `crates/exec/src/entry.rs` の `Exec::check_query_device`（非公開。2 つの問い合わせが呼ぶ） |
| 下-2 の試験 | `crates/exec/tests/route_query_lost.rs`、`crates/exec/tests/native_probe_routes.rs`（feature `native-blocking-wait`） |
| 上書きの漏れの試験 | `crates/contract/tests/device_lost_generation_overrides.rs` |

## 口の約束

- `Some` はロストへ移した後で、値は呼んだ時点の `generation()` と同じ
- `None` はロストと分かっていないことを表す。device が使えることは表さない
- 下位の API を呼ばず、通知の関数を呼ばず、投入の完了を待たず、ロストへ移すこともしない。まだ見つけていないロストは分からない
- 既定の本体は `None`

## 実装ごとの動き

| 実装 | 返し方 |
| ---- | ------ |
| `MetalDevice`・`VulkanDevice`・`CudaDevice` | ロストの状態の印を先に読み、印があれば後から世代を読む |
| `GlDevice` | 同じ順。GL を呼ばない |
| `StubDevice` | ロストの状態を持たないので常に `None`（`simulate_native_kernels_lost` の後も同じ） |
| `SharedDevice`・`SharedMetalDevice`・`ScopedDevice`・`ValidationLayer`・呼び出しの数えの型 | 中の device の値を渡す |

Vulkan は、失敗の印（`loss_seen`）だけが立ち、まだロストへ移していない間は `None`。

## 問い合わせの順

| 順 | 照らし | 返し |
| -- | ------ | ---- |
| 1 | 引数の誤り（操作の取り違え、m・k・n の検査） | `Err(InvalidArgument)` |
| 2 | 経路を持たない 5 つの操作 | `Ok`（経路なしの報告） |
| 3 | `lost_generation` が `Some` | `Err(DeviceLost { generation })`。`query_ex` も試しの実行も呼ばない |
| 4 | それ以外 | 今までの経路の選び方 |

- 覚えた判定があっても、3 が先に当たる。覚えた値は消さない
- `poll_device` の値と世代の比較では判定しない。待ちの失敗の後の生きた device でも `poll_device` が `Lost` を返すことがある
  （[vulkan-wait-blocking](vulkan-wait-blocking.md)・[cuda-device-wide-wait](cuda-device-wide-wait.md)）
- 実行の入口はこの照らしを持たない。ロストの device で、host の列の CPU の経路や経路なしの入口は `Ok` を返すことがある

## 確かめ方

```bash
cargo test -p fandhe-silicon-exec --test route_query_lost
cargo test -p fandhe-silicon-exec --features native-blocking-wait --test native_probe_routes
cargo test -p fandhe-silicon-contract --test device_lost_generation_overrides
```

背後実装ごとのロストの前と後の値の試験は、device の要るものに `#[ignore]` を付けている。
Metal は `backend_metal.rs`、Vulkan と CUDA は各ファイルの `device_wide_device_tests` の中の
`the_lost_generation_` で始まる試験。GL は `backend_gl/device.rs` の模擬の呼び出しの試験で、device が要らない。
