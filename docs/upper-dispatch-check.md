# 上の層と下-1 の直接を比べる試験の所在

記録の所在: private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-2403。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| 置き場 | `measure/crates/upper-dispatch`（package `measure-upper-dispatch`）。製品の workspace の外（ルート `exclude`）の `measure/` の member |
| 依存 | `crates/core`（feature `test-support`）・`crates/upper`・`crates/contract`（`default-features = false`。macOS は `backend-metal`、feature `cuda` で `backend-cuda`）へ path で依存する。向きは測定 → 製品の一方向だけ |
| 外部 crate | 直接は宣言しない。`unsafe` は書かない（`#![forbid(unsafe_code)]`） |
| 公開する名前 | `Outcome`・`SetupError`・`THREADS_PER_THREADGROUP`・`run_direct`・`run_via_upper` |

## 比べ方

`run_direct` と `run_via_upper` は、同じ `DispatchInput`・同じ `PipelineInput`・同じ大きさのバッファを受け、次の順に進む。

1. `device.compute()` が `None` なら `SetupError::NoCompute`。
2. `input.dispatch_dims(device.limits().max_dispatch_dims)` が `None` なら `SetupError::NoDispatchDims`。
3. パイプラインを作る。`run_direct` は `create_pipeline_checked`、`run_via_upper` は `ComputePipeline::create_checked` を呼ぶ。`Err` ならバッファを確保せず `Outcome { create: Err(..), dispatch: None }` を返す。
4. `input.allocate_buffers` でバッファを確保する（失敗は `SetupError::Allocate`）。
5. dispatch を記録する。`run_direct` は `create_encoder` と `dispatch_checked`、`run_via_upper` は `BindGroup::new`・`UpperDevice`・`dispatch_workgroups`。スレッドグループの大きさは `THREADS_PER_THREADGROUP`（`[1, 1, 1]`）、共有メモリは空。
6. 投入（`submit`）はしない。記録先は投入せずに落とし、確保したバッファは最後に `free` する。
7. `Outcome { create: Ok(()), dispatch: Some(結果) }` を返す。

2 つの `Outcome` を `PartialEq` で比べる。パイプラインの handle は経路ごとに通し番号が違うので `Outcome` に持たない。

## device に触らない試験

`measure/crates/upper-dispatch/tests/stub_device.rs`。試験用の device（`StubDeviceProvider`）で流す。全 target で走り、`#[ignore]` は付かない。

| 試験 | 内容 |
| ---- | ---- |
| `both_paths_agree_on_every_input` | `DISPATCH_INPUTS` の 13 件すべてで、2 つの経路の `Outcome` が等しい。失敗の文に入力の名前が出る |
| `results_match_the_expected_check` | `ExpectedCheck::prefix()` が `Some` の 8 件は `InvalidArgument` で文言が接頭辞で始まる（C1・C3 は作成が `Err`、C4〜C8 は作成が `Ok` で dispatch が `Err`）。`None` の 5 件は作成が `Ok` で、dispatch が `Unsupported { op: "dispatch_ex", .. }` |

## device の要る試験

`measure/crates/upper-dispatch/tests/metal_dispatch.rs`。`#![cfg(target_os = "macos")]` で、macOS 以外では 0 件。試験は 3 本で、どれも `#[ignore = "touches the Metal device; run only in a dedicated device session"]` を付ける。device は試験ごとに取り直す。次の節は 1 本目（入力 10 件の比べ）。

- device: `MetalDeviceProvider::request`（`ComputeOnly`・`ProductIndependent`）を試験の中で 1 回取る。
- カーネル: `PipelineInput::Msl` の 3 つの入口を `layout_slots` で選ぶ。`[0]` は `one_f32`、`[3]` は `one_u32`、`[0, 1, 2, 3]` は `four`。
- 流す入力: `DISPATCH_INPUTS` のうち `expected` が `Pass`・`C4`〜`C8`・`ZeroDispatchDims` の 10 件。

| 入力の名前 | `expected` | 入口 |
| ---------- | ---------- | ---- |
| `pass_base` | `Pass` | `one_f32` |
| `pass_aligned_offset` | `Pass` | `one_f32` |
| `pass_constant_len` | `Pass` | `one_u32` |
| `c4_capacity` | `C4` | `one_f32` |
| `c4_offset_past_end` | `C4` | `one_f32` |
| `c5_alignment` | `C5` | `one_f32` |
| `c6_constant_len` | `C6` | `one_u32` |
| `c7_undeclared_slot` | `C7` | `one_f32` |
| `c8_zero_length` | `C8` | `one_f32` |
| `zero_dispatch_dims` | `ZeroDispatchDims` | `four` |

入力ごとに次を照らす。失敗の文に入力の名前が出る。

- 2 つの経路とも、作成が `Ok(())`。
- 2 つの `Outcome` が等しい。
- `Pass` は dispatch が `Ok(())`。C 系は `InvalidArgument` で、文言が `C4:`〜`C8:` の接頭辞で始まる。`zero_dispatch_dims` は `InvalidArgument` で、文言に `dispatch_dims` を含む。

最後に (`Pass`, C 系, `ZeroDispatchDims`) の件数が (3, 6, 1) であることを照らす。投入（`submit`）はしない。

### 対応しない入力の作成

試験 `unsupported_spirv_input_is_rejected_with_the_same_value_on_both_paths`。宣言の照らしを通る入力 `pass_base` に、`PipelineInput::SpirV`（入口 `one_f32`）を渡す。

- 2 つの `Outcome` が等しく、dispatch は `None`。
- 作成の結果は `ContractError::ArtifactRejected` で、`kind` が `unsupported-input`、`reason` が `SpirV` を含む。
- 下-1 の `create_pipeline_checked` を直接呼んだ `Err` と、`ComputePipeline::create_checked` の `Err` が等しい。

投入はしない。

### 束縛の組の作成と dispatch

試験 `bind_group_creation_checks_nothing_and_the_rejection_comes_from_dispatch`。入力 `c7_undeclared_slot`（宣言に無い slot のバッファ）と `c4_offset_past_end`（バッファの大きさを超える offset）を、入口 `one_f32` で流す。

- 上の層のパイプラインの作成は `Ok`。
- `BindGroup::new` は値をそのまま返す（失敗の経路が無い）。
- 拒否は `dispatch_workgroups` で初めて返り、`InvalidArgument` で文言が `C7:`／`C4:` で始まる。
- 同じ入力の `run_direct` の dispatch の結果と等しい。

記録先は投入せずに落とし、確保したバッファは `free` する。

## 確かめ方

```sh
cargo test --manifest-path measure/Cargo.toml -p measure-upper-dispatch
make measure-verify
make upper-layer-check
# macOS で（device に触る）
cargo test --manifest-path measure/Cargo.toml -p measure-upper-dispatch --test metal_dispatch -- --ignored
# macOS 向けの型の検査（Linux から）
cargo clippy --manifest-path measure/Cargo.toml -p measure-upper-dispatch --target aarch64-apple-darwin --all-targets --locked -- -D warnings
```

`make upper-layer-check` の `record:` の行の今の値（base 9b7b7fb7）: `measure_pkgs=7`・`measure_contract_pkgs=3`・`measure_forbidden=0`。
