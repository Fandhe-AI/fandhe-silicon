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

## 完了の条件の確かめ（4/4）

origin/main のコミット `0970f0ec`（device の要る試験を足したコミット `a7be25d5` を含む）の push の `ci.yml` の run `47880266884`（success）のジョブのログと、同じコミットのソースから観測した。

| # | 確かめる項目 | 方法 | 結果 |
| - | ---- | ---- | ---- |
| (1) | device に触らない試験の宣言 | コマンド 1 | `tests/stub_device.rs` に `#[test]` が 2 本（`both_paths_agree_on_every_input`・`results_match_the_expected_check`）。`#[ignore` は 0 |
| (2) | device の要る試験の宣言 | コマンド 2 | `tests/metal_dispatch.rs` の先頭は `#![cfg(target_os = "macos")]`。`#[test]` が 3 本（`both_paths_agree_and_match_the_expected_check_on_ten_inputs`・`unsupported_spirv_input_is_rejected_with_the_same_value_on_both_paths`・`bind_group_creation_checks_nothing_and_the_rejection_comes_from_dispatch`）で、どれも `#[ignore = "touches the Metal device; run only in a dedicated device session"]` 付き |
| (3) | Linux の CI（ジョブ `make deny (cargo-deny)` の `make measure-verify`） | コマンド 3・4（ジョブ `146843080537`） | `tests/metal_dispatch.rs` は `running 0 tests`・`0 passed; 0 failed; 0 ignored`。`tests/stub_device.rs` は `2 passed; 0 failed; 0 ignored` |
| (4) | macOS の CI（ジョブ `make verify + build-profiles (macos-latest)` の `make measure-verify`） | コマンド 3・4（ジョブ `146843380143`） | `tests/metal_dispatch.rs` は `running 3 tests` で 3 本とも `ignored, touches the Metal device; run only in a dedicated device session`、`0 passed; 0 failed; 3 ignored`。`tests/stub_device.rs` は `2 passed; 0 failed; 0 ignored` |
| (5) | 測定の workspace の検査 | ジョブ `146843080537` の `make upper-layer-check` の `record:` の行 | `measure_pkgs=7`・`measure_contract_pkgs=3`・`measure_forbidden=0` |
| (6) | 手元の品質ゲート | `make check`・`make verify`・`make measure-verify`・`make deny` | 終了コードはすべて 0 |

CI の観測は `--ignored` を付けない実行で、device の要る 3 本は ignored として数えられた。`--ignored` 付きで device に触る実行はしていないので、その結果はこの節に書かない。

### 4/4 のコマンド

```text
1: grep -nE '^\s*#\[(test|ignore)' measure/crates/upper-dispatch/tests/stub_device.rs
2: grep -nE '^#!\[cfg|^\s*#\[(test|ignore)' measure/crates/upper-dispatch/tests/metal_dispatch.rs
3: gh run view 47880266884 --json conclusion,headSha
4: gh api --allow-escape-sequences repos/<owner>/<repo>/actions/jobs/<ジョブ ID>/logs（`Running tests/(metal_dispatch|stub_device).rs` の後の `test result:` の行を引く）
```

完了の条件の正は private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-2403）。

## CUDA の CudaC のカーネルの組み立て（TASK-2425 の 1/5）

private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-2425）。

### 所在

- `measure/crates/upper-dispatch/src/cuda.rs`（`pub mod cuda`）。公開する名前は `CUDA_ENTRY_POINT`・`BUFFER_PARAM_BYTES`・`CudaParam`・`CudaKernelError`・`CudaKernel`。
- feature `cuda` は契約の crate の `backend-cuda` を有効にする。この module は feature に依らず、core の型だけを使う純粋な部分で、device に触らない。

### 組み立ての規則

1. `layout_slots` を安定に昇順に並べ、1 slot につき仮引数 1 つ（重複した slot もその数だけ）。名前は位置 `p<i>`。
2. slot が `constants` にあれば `Constant`（大きさは先頭の定数のバイト長）。それ以外は `Buffer`（8 バイトのポインタ。`buffers` に無い slot も含む）。
3. 長さ 0 の定数は `Err(CudaKernelError::EmptyConstant { slot })`。
4. ソースは、`Constant` ごとに `struct upper_dispatch_arg<i> { unsigned char bytes[<n>]; };` の行、続いて `extern "C" __global__ void upper_dispatch(...) {}` の行（本体は空）。`pipeline_input()` は `PipelineInput::CudaC`。

### 入力ごとの仮引数

| 入力 | 仮引数 |
| ---- | ------ |
| `pass_base`・`pass_aligned_offset`・`c3_stride_dims`・`c4_capacity`・`c4_offset_past_end`・`c5_alignment`・`c7_undeclared_slot`・`c8_zero_length`・`dispatch_dims_over_limit`（9 件） | `Buffer{0}` |
| `pass_constant_len` | `Constant{3, 12}` |
| `c6_constant_len` | `Constant{3, 8}` |
| `c1_layout_count` | `Buffer{0}`・`Buffer{1}` |
| `zero_dispatch_dims` | `Buffer{0}`・`Buffer{1}`・`Buffer{2}`・`Constant{3, 4}` |

### device に触らない試験

`tests/cuda_kernel.rs`（`#[test]` 6 本・`#[ignore` 0）。

| 試験 | 内容 |
| ---- | ---- |
| `params_follow_the_layout_slots_for_every_input` | 13 件の仮引数が上の表のとおり |
| `params_fit_the_declaration_on_inputs_that_pass_c1_and_c3` | C1・C3 を通る 11 件で、仮引数の数・slot の並び・大きさが宣言に合う |
| `constant_params_take_the_constant_bytes` | 定数の仮引数の大きさが定数のバイト長、バッファは 8 |
| `sources_match_the_fixed_text` | 3 入力のソースが決まった字句に一致 |
| `pipeline_input_is_cuda_c_with_the_source_and_entry` | `CudaC` の source と入口名 |
| `unsorted_layout_and_empty_constant` | 並びが逆の配置の整列と、長さ 0 の定数の拒否 |

### 確かめ方

```sh
cargo test --manifest-path measure/Cargo.toml -p measure-upper-dispatch --test cuda_kernel
make measure-verify
make upper-layer-check
```

`make upper-layer-check` の `record:` の行の今の値（base 442e8b9a）: `measure_pkgs=7`・`measure_contract_pkgs=3`・`measure_forbidden=0`。

## CUDA の device の要る試験（TASK-2425 の 2/5）

### 所在

| 項目 | 内容 |
| ---- | ---- |
| 置き場 | `measure/crates/upper-dispatch/tests/cuda_dispatch.rs` |
| 有効になる条件 | 先頭が `#![cfg(feature = "cuda")]`。feature `cuda` が無いビルドでは 0 件 |
| 試験 | `both_paths_agree_and_match_the_expected_check_on_pass_and_c4_to_c8_inputs`・`both_paths_reject_c1_and_c3_inputs_at_creation_with_the_same_value`・`both_paths_agree_and_reject_zero_and_over_limit_dispatch_dims`・`unsupported_msl_input_is_rejected_with_the_same_value_on_both_paths`・`bind_group_creation_checks_nothing_and_the_rejection_comes_from_dispatch`（`#[test]` 5 本。どれも `#[ignore = "requires a CUDA device"]` 付き） |
| device | `CudaDeviceProvider::request`（`Profile::ComputeOnly`・`DeviceOwnership::ProductIndependent`）を試験ごとに取り直す |
| カーネル | 入力ごとに `CudaKernel::new` を組み、`pipeline_input()` の `CudaC` を両方の経路に渡す（仮引数は 1/5 の節の表） |

### 流す入力

`DISPATCH_INPUTS` のうち `expected` が `Pass`・`C4`〜`C8` の 9 件。名前の並びを断言する。

| 入力の名前 | `expected` | 仮引数 |
| ---------- | ---------- | ------ |
| `pass_base` | `Pass` | `Buffer{0}` |
| `pass_aligned_offset` | `Pass` | `Buffer{0}` |
| `pass_constant_len` | `Pass` | `Constant{3, 12}` |
| `c4_capacity` | `C4` | `Buffer{0}` |
| `c4_offset_past_end` | `C4` | `Buffer{0}` |
| `c5_alignment` | `C5` | `Buffer{0}` |
| `c6_constant_len` | `C6` | `Constant{3, 8}` |
| `c7_undeclared_slot` | `C7` | `Buffer{0}` |
| `c8_zero_length` | `C8` | `Buffer{0}` |

### 照らす値

入力ごとに次の順で断言する。失敗の文に入力の名前が出る。

1. 2 つの経路とも `create` が `Ok(())`。
2. `run_direct` と `run_via_upper` の `Outcome` が等しい。
3. `Pass` は `dispatch` が `Some(Ok(()))`。C4〜C8 は `Some(Err(ContractError::InvalidArgument(m)))` で、`m` が `ExpectedCheck::prefix()` の接頭辞で始まる。

最後に (`Pass` の件数, C 系の件数) が (3, 6) であることを断言する。投入（`submit`）はしない。

### 作成の時点の拒否

`expected` が `C1`・`C3` の 2 件。名前の並びを断言する。

| 入力の名前 | `expected` | 仮引数 |
| ---------- | ---------- | ------ |
| `c1_layout_count` | `C1` | `Buffer{0}`・`Buffer{1}` |
| `c3_stride_dims` | `C3` | `Buffer{0}` |

入力ごとに次の順で断言する。

1. 宣言の照らしの無い `create_pipeline` が `Ok`（カーネルは配置に合う）。
2. `run_direct` と `run_via_upper` の `Outcome` が等しい。
3. `dispatch` が `None`（作成が失敗した入力は dispatch を呼ばない）。
4. `create` が `Err(ContractError::InvalidArgument(m))` で、`m` が接頭辞 `C1:`／`C3:` で始まる。

最後に (C1 の件数, C3 の件数) が (1, 1) であることを断言する。

### dispatch_dims の拒否

`expected` が `ZeroDispatchDims`・`DispatchDimsOverLimit` の 2 件。名前の並びを断言する。

| 入力の名前 | `expected` | 仮引数 |
| ---------- | ---------- | ------ |
| `zero_dispatch_dims` | `ZeroDispatchDims` | `Buffer{0..2}`・`Constant{3, 4}` |
| `dispatch_dims_over_limit` | `DispatchDimsOverLimit` | `Buffer{0}` |

超過の入力は `limits().max_dispatch_dims` から `dispatch_dims` で作る。作れなければ上限の値を出して失敗にし、作れた値の軸 0 が上限を超えることも断言する。入力ごとに次の順で断言する。

1. 2 つの経路とも `create` が `Ok(())`。
2. `Outcome` が等しい。
3. `dispatch` が `Some(Err(ContractError::InvalidArgument(m)))` で、`m` に `dispatch_dims` を含む。

最後に (zero の件数, 超過の件数) が (1, 1) であることを断言する。

### 対応しない入力の作成

試験 `unsupported_msl_input_is_rejected_with_the_same_value_on_both_paths`。宣言の照らしを通る入力 `pass_base` に、CUDA の背後実装が受け付けない `PipelineInput::Msl`（入口 `one_f32`）を渡す。

- 2 つの `Outcome` が等しく、dispatch は `None`。
- 作成の結果は `ContractError::ArtifactRejected` で、`kind` が `unsupported-input`、`reason` が `Msl` を含む。
- 下-1 の `create_pipeline_checked` を直接呼んだ `Err` と、`ComputePipeline::create_checked` の `Err` が等しい。

投入はしない。

### 束縛の組の作成と dispatch

試験 `bind_group_creation_checks_nothing_and_the_rejection_comes_from_dispatch`。入力 `c7_undeclared_slot`（宣言に無い slot のバッファ）と `c4_offset_past_end`（バッファの大きさを超える offset）を流す。仮引数はどちらも `Buffer{0}`。

- 上の層のパイプラインの作成は `Ok`。
- `BindGroup::new` は値をそのまま返す（失敗の経路が無い）。
- 拒否は `dispatch_workgroups` で初めて返り、`InvalidArgument` で文言が `C7:`／`C4:` で始まる。
- 同じ入力の `run_direct` の dispatch の結果と等しい。

記録先は投入せずに落とし、確保したバッファは `free` する。

### 確かめ方

```sh
cargo test --manifest-path measure/Cargo.toml -p measure-upper-dispatch --features cuda --test cuda_dispatch
cargo test --manifest-path measure/Cargo.toml -p measure-upper-dispatch --features cuda --test cuda_dispatch -- --ignored --list
cargo clippy --manifest-path measure/Cargo.toml -p measure-upper-dispatch --features cuda --all-targets --locked -- -D warnings
make measure-verify
make upper-layer-check
```

1 つ目は `0 passed; 0 failed; 5 ignored`、feature 無しでは `running 0 tests`。2 つ目は 5 本の名前を出す。

`make upper-layer-check` の `record:` の行の今の値（base a55b6176）: `measure_pkgs=7`・`measure_contract_pkgs=3`・`measure_forbidden=0`。

完了の条件の正は private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-2425）。

## 完了の条件の確かめ（TASK-2425 の 5/5）

origin/main のコミット `09c6288c`（4/5 の試験を足したコミット `1ef2ac9f` を含む）の push の `ci.yml` の run `47904862219`（success）のジョブのログと、同じコミットのソースから観測した。

| # | 確かめる項目 | 方法 | 結果 |
| - | ---- | ---- | ---- |
| (1) | device に触らない試験の宣言 | コマンド 2 | `tests/cuda_kernel.rs` に `#[test]` が 6 本。`#[ignore` は 0 |
| (2) | device の要る試験の宣言 | コマンド 1 | `tests/cuda_dispatch.rs` の先頭は `#![cfg(feature = "cuda")]`。`#[test]` が 5 本（`both_paths_agree_and_match_the_expected_check_on_pass_and_c4_to_c8_inputs`・`both_paths_reject_c1_and_c3_inputs_at_creation_with_the_same_value`・`both_paths_agree_and_reject_zero_and_over_limit_dispatch_dims`・`unsupported_msl_input_is_rejected_with_the_same_value_on_both_paths`・`bind_group_creation_checks_nothing_and_the_rejection_comes_from_dispatch`）で、どれも `#[ignore = "requires a CUDA device"]` 付き |
| (3) | Linux の CI（ジョブ `make deny (cargo-deny)` の `make measure-verify`） | コマンド 3・4（ジョブ `146927071595`） | `tests/cuda_dispatch.rs` は `0 passed; 0 failed; 5 ignored`。`tests/cuda_kernel.rs` は `6 passed; 0 failed; 0 ignored` |
| (4) | macOS の CI（ジョブ `make verify + build-profiles (macos-latest)` の `make measure-verify`） | コマンド 3・4（ジョブ `146927499781`） | `tests/cuda_dispatch.rs` は `0 passed; 0 failed; 5 ignored`。`tests/cuda_kernel.rs` は `6 passed; 0 failed; 0 ignored` |
| (5) | 測定の workspace の検査 | ジョブ `146927071595` の `make upper-layer-check` の `record:` の行 | `measure_pkgs=7`・`measure_contract_pkgs=3`・`measure_forbidden=0` |
| (6) | 手元の品質ゲート | `make check`・`make verify`・`make measure-verify`・`make deny` | 終了コードはすべて 0 |

CI の観測は `--ignored` を付けない実行で、device の要る 5 本は ignored として数えられた。`--ignored` 付きで device に触る実行はしていないので、その結果はこの節に書かない。

### 5/5 のコマンド

```text
1: grep -nE '^#!\[cfg|^\s*#\[(test|ignore)|^fn ' measure/crates/upper-dispatch/tests/cuda_dispatch.rs
2: grep -nE '^\s*#\[(test|ignore)' measure/crates/upper-dispatch/tests/cuda_kernel.rs
3: gh run view 47904862219 --json conclusion,headSha
4: gh api --allow-escape-sequences repos/<owner>/<repo>/actions/jobs/<ジョブ ID>/logs（`Running tests/cuda_(dispatch|kernel).rs` の後の `test result:` の行を引く）
```

完了の条件の正は private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-2425）。

## 段の表

| 段 | 足したもの | コミット |
| -- | ---------- | -------- |
| TASK-2403 の 1/4 | 試験の crate `measure-upper-dispatch` と、2 つの経路を流す `run_direct`・`run_via_upper` | `09ce49c8` |
| TASK-2403 の 2/4 | 上の層と下-1 の直接の比べを Metal の device で比べる試験（`tests/metal_dispatch.rs`） | `92cdc56c` |
| TASK-2403 の 3/4 | 対応しない入力の拒否と束縛の組の検査なしを Metal の device で確かめる試験 | `a7be25d5` |
| TASK-2403 の 4/4 | 完了の条件の確かめ | `442e8b9a` |
| TASK-2425 の 1/5 | CUDA 向け `CudaC` のカーネルの組み立て（`src/cuda.rs`）と feature `cuda`、device に触らない試験（`tests/cuda_kernel.rs`） | `17b3ba49` |
| TASK-2425 の 2/5 | 同じ比べを CUDA の device で比べる試験（`tests/cuda_dispatch.rs`） | `a55b6176` |
| TASK-2425 の 3/5 | 作成の時点の拒否と dispatch_dims の拒否を CUDA の device で比べる試験 | `f47470d4` |
| TASK-2425 の 4/5 | 対応しない入力の拒否と束縛の組の検査なしを CUDA の device で確かめる試験 | `1ef2ac9f` |
| TASK-2425 の 5/5 | 完了の条件の確かめ | `dcb853fe` |
