# 加速構造の作成と非対応の返しを模擬するスタブの所在（TASK-685）

## 所在

| 項目 | 内容 |
| ---- | ---- |
| 実装 | `crates/core/src/fault/ray_tracing.rs` |
| 公開のパス | `fandhe_silicon_core::fault::ray_tracing::{PrepareCallback, RayTracingSupport, StubRayTracing}` |
| feature の条件 | `fault-injection` |

## 動き

背後実装も `Device` も使わない模擬で、`Capabilities` と `FaultHooks` を実装する。

### 作成と解放

- `create_blas` と `create_tlas` は、模擬のロスト（`DeviceLost`）、種類による不在（`Unsupported`）の順に照らし、次に引数の照らしの代わりの `check_arguments` を呼ぶ。ロストか不在なら呼ばない。`check_arguments` の `Err` はそのまま返す。その後、`QueryFailed` は `CapabilityInsufficient` を返す。
- 識別子は BLAS と TLAS で共通の連番で、1 から数え、使い回さない。尽きたら `BackendFailure`。
- `create_tlas` は空の槽を `max_instances` 個持つ値を返し、確保できなければ `AllocationFailed`。上限は照らさない。
- 失敗した作成は、数も識別子も変えない。
- `free_blas` は、別の device・別の世代・知らない識別子の handle には何もしない。圧縮の準備を待っている BLAS では、その callback に `InvalidArgument` を渡してから戻る。模擬のロストの後に `poll` より先に解放した場合も同じで、`DeviceLost` は渡らない。
- `created_count` は、解放していない BLAS の数と、作った TLAS の数の和。TLAS は落としても減らない。

### 圧縮の準備

構築の投入と GPU の終わりは、呼ぶ側が `submit_build`・`end_build` で起こして模擬する。

| 口 | 動き |
| ---- | ---- |
| `submit_build` | 前の構築の結果と準備を消す。準備を待つ callback には、この呼び出しの中で `InvalidArgument` を渡す |
| `end_build` | 最後の構築の結果（圧縮後の大きさかエラー）を覚える。callback は呼ばない。終わっていない構築が無ければ `InvalidArgument` |
| `prepare_compaction` | 断るときと、構築が終わっているときは、その場で callback を呼ぶ。ほかは `poll` を待つ |
| `ready_for_compaction` | 準備が完了したときだけ `Ok(true)`。状態を変えず、callback も呼ばない。`Ok(())` を受けた callback が同じ BLAS をすぐに問い合わせた場合も、それまでにその BLAS の作り直し・解放と模擬のロストが無ければ `Ok(true)` |
| `poll` | 構築が終わった準備の callback を呼ぶ。模擬のロストの後は、待つ callback に `DeviceLost` を渡す |
| `compact` | 準備が完了した BLAS から、新しい BLAS を返す。元は変えない。完了していなければ `InvalidArgument` |

- `prepare_compaction` に渡した callback は、`prepare_compaction`・`poll`・`submit_build`・`free_blas` のどれかから呼ばれる場合、実行が 1 度になる。その時点でスタブは内部の錠を持たないので、callback からスタブの口を呼べる。
- 照らす順は、模擬のロスト（`DeviceLost`）、種類による不在（`Unsupported`）、handle（別の device は `DeviceMismatch`、知らない識別子と別の世代は `InvalidArgument`）、段階の不足（`CapabilityInsufficient`）、状態。段階を照らすのは `prepare_compaction` と `ready_for_compaction` だけ。`QueryFailed` は BLAS を払い出さないので、公開の口から呼ぶと handle のエラーが先に返る。
- `WithoutCompaction`・`NotSupported`・`NotEnabled`・`SameGpuVulkan` では、圧縮の口が `Unsupported` を返す。`submit_build`・`end_build` は、種類による不在（`NotSupported`・`NotEnabled`・`SameGpuVulkan`）を断る。
- `prepare_compaction` が受け付けるのは、準備を始めていない BLAS のうち、圧縮を許して作り、構築を投入したものに限る。ほか（`compact` で作った BLAS を含む）は `InvalidArgument`。
- `end_build` にエラーを渡した構築では callback がそのエラーを受け、大きさ 0 を渡した構築では `BackendFailure` を受ける。次の `submit_build` より前に `prepare_compaction` を呼び直しても、結果は変わらない。

### 問合せ

| 種類 | 作成の 4 つの鍵 | 圧縮の 2 つの鍵 | `blas.rs:handle:189` | 作成 |
| ---- | ---- | ---- | ---- | ---- |
| `Available` | 使える | 使える | 非対応（`NotSupported`） | 作る |
| `WithoutCompaction` | 使える | 非対応（`NotSupported`） | 同左 | 作る |
| `NotSupported` | 非対応（`NotSupported`、根拠 `RuntimeApi`） | 同左 | 非対応（`NotSupported`） | `Unsupported` |
| `NotEnabled` | 使える | 使える | 非対応（`NotSupported`） | `Unsupported` |
| `SameGpuVulkan` | 非対応（`ProvidedBySameGpu { Vulkan }`） | 同左 | 非対応（`NotSupported`） | `Unsupported` |
| `QueryFailed` | `S0`（理由・根拠なし） | 同左 | 同左 | `CapabilityInsufficient` |

- 鍵は `api:wgpu/src/api/` で始まる。作成の 4 つは `blas.rs:new:82`・`blas.rs:set_blas:95`・`device.rs:create_blas:754`・`device.rs:create_tlas:777`、圧縮の 2 つは `blas.rs:prepare_compaction_async:327`・`blas.rs:ready_for_compaction:337`。
- 「使える」は段階 `S2`・根拠 `RuntimeApi`。ほかの鍵は `UNLISTED_FEATURE_QUERY`。
- `limits` は 3 項目とも 0。
- `CapabilityInsufficient` の `feature` は呼んだ口の鍵、`required` は `S2`、`actual` は `S0`。圧縮の準備は callback にその場で渡し、問合せは `Err` で返す。

### 故障の差し込み

`simulate_device_lost` だけを受け、ほかの口は既定の実装のまま。

## 試験

| ファイル | 内容 |
| -------- | ---- |
| `crates/core/tests/ray_tracing_stub.rs` | 作成と解放・スタブの BLAS を指すインスタンス・種類ごとの問合せの値・作れない種類の返し・照らしの順・`QueryFailed` の問合せの値と断り |
| `crates/core/tests/ray_tracing_stub_compaction.rs` | 圧縮の準備の順・callback の回数と値・問合せの値・handle の照らし・模擬のロスト・圧縮できない種類・圧縮 |
| `crates/core/src/fault/ray_tracing.rs`（単体試験） | 識別子と構築の番号が尽きたときの返し・圧縮を許すかの値の保持・`QueryFailed` の圧縮の準備と問合せの断り、識別子を進めないこと |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --features fault-injection --test ray_tracing_stub
cargo test -p fandhe-silicon-core --features fault-injection --test ray_tracing_stub_compaction
cargo test -p fandhe-silicon-core --features fault-injection --lib fault::ray_tracing
make verify
```
