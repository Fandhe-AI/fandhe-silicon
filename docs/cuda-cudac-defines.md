# CUDA C の入力の定数の定義（TASK-1679）の所在と本リポの現状

`CudaCOptions` の定数の定義の型・列・字句・拒否の値・試験の所在を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 所在

記録の正は private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-1679）。

| 項目 | 所在 |
| ---- | ---- |
| 型 | `crates/core/src/execution.rs` の `CudaDefine`・`CudaCOptions::defines`・`with_defines` |
| 写し | `crates/core/src/pipeline_build.rs` の `OwnedInput`（`define_refs`） |
| 列を作る部品 | `crates/contract/src/backend_cuda/nvrtc_options.rs` |
| 分類と変換 | `crates/contract/src/backend_cuda.rs` の `classify_pipeline_input`・`cuda_c_options`・`module_input`・`diagnostics_for_input` |

## 渡す列

[cuda-cudac-options.md](cuda-cudac-options.md) の列の末尾に、定義ごとに `-D<名前>=<値の字句>` が 1 要素ずつ、渡した順に付く。定義が空なら列は変わらない。

## 値の字句

字句は値の型から作られる。

| 型 | 字句 |
| -- | ---- |
| `Bool` | `1`・`0` |
| `U32` | 10 進に `u`（`16u`） |
| `I32` | 10 進。負は括弧（`(-5)`）。最小値は `(-2147483647-1)` |
| `F32` | 絶対値を 10 進で書き、小数点が無ければ `.0` を補い `f` を付ける（`1.5f`・`2.0f`）。負（`-0.0` を含む）は括弧（`(-1.5f)`） |

## 拒否の値

どれも NVRTC の呼び出し口を呼ばず `InvalidArgument` を返す。理由に載るのは添字だけで、名前・値は載らない。

| 入力 | 理由 |
| ---- | ---- |
| 名前が空 | `define <添字> name is empty` |
| 名前に NUL | `define <添字> name contains a NUL byte` |
| 名前が C の識別子でない | `define <添字> name is not a C identifier` |
| 前の定義と同じ名前 | `define <添字> name repeats an earlier define` |
| `F32` が有限でない | `define <添字> value is not finite` |

- 検査の順は、置き場所、定義（添字の順）、capability。
- 識別子は ASCII の英字か `_` で始まり、ASCII の英数字と `_` だけ。

## 試験

| 試験 | 所在 |
| ---- | ---- |
| 列の順・字句・拒否・検査の順 | `nvrtc_options.rs` の `tests` |
| 分類・呼び出し口が受ける列・拒否 | `backend_cuda.rs` の `cuda_c_options_input_tests` |
| 写して戻した入力 | `pipeline_build.rs` の `copy_of_round_trips_all_variants` |
| 欄と `with_defines` | `crates/core/tests/execution_pipeline_input.rs` の `cuda_c_options_carry_defines` |

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda --lib nvrtc_options
cargo test -p fandhe-silicon-contract --features backend-cuda --lib cuda_c_options_input_tests
cargo test -p fandhe-silicon-core --test execution_pipeline_input
```

## 段

| 段 | Issue |
| -- | ----- |
| 2/6 | #16459 |
