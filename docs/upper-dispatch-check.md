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

## 確かめ方

```sh
cargo test --manifest-path measure/Cargo.toml -p measure-upper-dispatch
make measure-verify
make upper-layer-check
```

`make upper-layer-check` の `record:` の行の今の値（base 9b7b7fb7）: `measure_pkgs=7`・`measure_contract_pkgs=3`・`measure_forbidden=0`。
