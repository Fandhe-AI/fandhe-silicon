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

## キー

`cuda_cache_key` は `CudaCWithOptions` の `specialization_hash` を次の文字列の `sha256_u64` にする。

- 先頭は `entry=<入口名>`。定義ごとに、渡した順で `;define=<名前>:<値のタグ>` を続ける。
- 定義が空なら `entry=<入口名>` のままで、`CudaC`・`Ptx` と同じ値になる。
- 値のタグは次のとおり。

| 値の型 | タグ |
| ------ | ---- |
| `U32` | `U32(<10 進>)` |
| `Bool` | `Bool(true)`・`Bool(false)` |
| `I32` | `I32(<10 進。負は先頭に ->)` |
| `F32` | `F32(0x<to_bits の小文字 16 進 8 桁>)`（`0.0` と `-0.0` は別のタグ） |

- 定義は `options_hash`（`-D` の列）にも入るので、定義を変えると両方の欄が変わり、ほかの欄は変わらない。
- 置き場所が 1 件でもあると `None`。不正な定義（`nvrtc_options` が失敗する入力）も `None`。
- 材料の組み立ては `nvrtc_options.rs` の `specialization_tag`（知らない値の型は `None`）。

試験は `backend_cuda.rs` の `tests`（`cuda_c_with_options_without_defines_keeps_the_key`・`defines_enter_the_specialization_hash_in_the_given_order`・`define_value_tags_follow_the_type`・`changing_a_define_changes_both_hashes`・`include_paths_with_defines_return_no_key`・`invalid_define_returns_no_key`）。

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda --lib define
```

段は 3/6（#16460）。

## 値の反映を確かめる device の要る試験（4/6）

`crates/contract/src/cuda_cudac_defines_device_tests.rs`。カーネルはスレッド 0 だけが 5 つのマクロの値を出力の 6 語に書き、期待は定義の値から Rust の側で組む。定義の組 A は `FLAG` を渡し、組 B は渡さない。

| 試験 | 種類 | 期待 |
| ---- | ---- | ---- |
| `the_source_declares_one_entry_and_no_include` | CI で流れる | ソースが入口名を 1 回含み、`#include` を含まず、5 つのマクロ名を含む |
| `expected_words_follow_the_defines` | CI で流れる | A・B の期待の 6 語が、手で置いた数と一致する |
| `defines_reach_the_kernel_values` | device の要る（`ignore`） | A・B それぞれで `CudaCWithOptions` から作ったパイプラインを 1 回投入し、読んだ 6 語が期待とビットで一致する |
| `invalid_define_is_rejected_before_compiling` | device の要る（`ignore`） | 名前が空の定義で `create_pipeline` が `InvalidArgument` を返す |

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib cuda_cudac_defines_device_tests
```

device の無い環境では device の要る 2 本は `ignored` と数えられる。

段は 4/6（#16461）。

## PTX とキーの反映を確かめる device の要る試験（5/6）

`crates/contract/src/backend_cuda/cudac_defines_device_tests.rs` に置く。4/6 のソースと定義の組 A・B を使い、3 本とも device の要る（`ignore`）。

| 試験 | 期待 |
| ---- | ---- |
| `different_defines_give_different_ptx` | A と B で PTX のテキストが異なり、A を 2 回作ったテキストは等しい |
| `different_defines_give_different_keys_on_the_device` | A と B のキーは `options_hash` と `specialization_hash` が異なり、`source_hash`・`compiler_id`・`compiler_version`・`target`・`driver_version` は等しい。A を 2 回取ったキーは全体で等しい |
| `defines_with_include_paths_return_no_key_on_the_device` | 定義に include の置き場所が加わるとキーは返らない |

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib backend_cuda::cudac_defines_device_tests
```

フィルタに `backend_cuda::` を付ける（付けないと 4/6 の `cuda_cudac_defines_device_tests` にも当たる）。device の無い環境では 3 本は `ignored` と数えられる。

段は 5/6（#16462）。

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
| 3/6 | #16460 |
| 4/6 | #16461 |
| 5/6 | #16462 |

## 完了の条件の確かめ（6/6）

TASK-1679 の 2/6〜5/6 が足した型・関数・試験を、base `c00ca215bb13aa8df6c8712dd219ce6dbb00c71b` で 1 つずつ引いた件数を置く。

### 型・関数・試験の所在（件数）

件数は `git grep -wn <名前> <base> -- crates | wc -l`。試験は名前ごとに 1 件ずつ。

| 名前 | 件数 |
| ---- | ---- |
| `CudaDefine` | 42 |
| `with_defines` | 20 |
| `define_refs` | 3 |
| `specialization_tag` | 10 |

| 段 | 試験（各 1 件） |
| -- | ---------------- |
| 2/6 | `defines_follow_the_seed_in_the_given_order`・`empty_defines_keep_the_list`・`value_lexemes_follow_the_type`・`f32_lexemes_round_trip`・`invalid_define_names_are_invalid_argument`・`repeated_define_name_is_invalid_argument`・`non_finite_f32_is_invalid_argument`・`defines_are_checked_after_include_paths_and_before_capability`・`classify_copies_the_defines`・`invalid_define_is_rejected_without_calling_the_compiler`・`module_input_passes_the_defines_to_the_compiler`・`cuda_c_options_carry_defines` |
| 3/6 | `cuda_c_with_options_without_defines_keeps_the_key`・`defines_enter_the_specialization_hash_in_the_given_order`・`define_value_tags_follow_the_type`・`changing_a_define_changes_both_hashes`・`include_paths_with_defines_return_no_key`・`invalid_define_returns_no_key` |
| 4/6 | `the_source_declares_one_entry_and_no_include`・`expected_words_follow_the_defines`・`defines_reach_the_kernel_values`・`invalid_define_is_rejected_before_compiling` |
| 5/6 | `different_defines_give_different_ptx`・`different_defines_give_different_keys_on_the_device`・`defines_with_include_paths_return_no_key_on_the_device` |

### `#[ignore]` の数

行頭の属性の行だけを数える。コマンドは `git show <base>:<ファイル> | grep -cE '^[[:space:]]*#\[ignore'`。

| ファイル | 数 |
| -------- | -- |
| `crates/contract/src/cuda_cudac_defines_device_tests.rs` | 2 |
| `crates/contract/src/backend_cuda/cudac_defines_device_tests.rs` | 3 |
| `crates/contract/src/backend_cuda/nvrtc_options.rs` | 0 |
| `crates/core/src/execution.rs` | 0 |
| `crates/core/src/pipeline_build.rs` | 0 |
| `crates/core/tests/execution_pipeline_input.rs` | 0 |

### 依存と unsafe の差

各段の squash そのものの差で測る。依存の差は `git show --format= <sha> -- Cargo.lock deps-approved.toml Cargo.toml '*Cargo.toml' | wc -l`、unsafe の差は `git show --format= -U0 <sha> -- crates` の変更行（`---`・`+++` を除く）のうち `unsafe` を含む行の数、`#[ignore]` の増減は `git show --format= -U0 <sha>` の変更行のうち行頭の `#[ignore` の属性の行の数。

| 段 | squash | PR | 依存の差（行） | unsafe の差（行） | `#[ignore]` の増 / 減（行） |
| -- | ------ | -- | -------------- | ----------------- | --------------------------- |
| 2/6 | `4cb502ee` | #22671 | 0 | 0 | 0 / 0 |
| 3/6 | `1c27011c` | #22674 | 0 | 0 | 0 / 0 |
| 4/6 | `b2cf0758` | #22676 | 0 | 0 | 2 / 0 |
| 5/6 | `49f16e3c` | #22678 | 0 | 0 | 3 / 0 |

### CI の run

5/6 のマージ（`49f16e3cda2d71518ee4375525c516c4c4fd7df0`）を head に持つ main の push の run は `50667173807`（conclusion は success）。
