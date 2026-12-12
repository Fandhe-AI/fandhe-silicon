# CUDA の dispatch の束縛の用途の検査（TASK-1812）の所在と本リポの現状

TASK-1812 の作業のうち、CUDA の背後実装の `CommandQueue::dispatch_ex`（`dispatch` と `dispatch_checked` から届く経路を含む）が、束縛のバッファの用途を記録の時点に照らす形と、device に触らない試験の所在を置く。
private spec 側の記録に従う（ポインタのみ）。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1812。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 口 | `crates/contract/src/backend_cuda.rs` の `dispatch_ex` | `git grep -n -F "fn dispatch_ex(" -- crates/contract/src/backend_cuda.rs` |
| 用途の照らし | 同じファイルの `check_binding_usage` | `git grep -n -F "fn check_binding_usage(" -- crates/contract/src/backend_cuda.rs` |
| 役割 | `UsageRole::StorageBinding` を渡す | `git grep -n -F "UsageRole::StorageBinding" -- crates/contract/src/backend_cuda.rs` |
| 共通の判定 | core の `validate_usage_for_role` | `git grep -n -F "pub use usage_check::" -- crates/core/src/memory.rs` |

## 束縛の用途の照らし（1/4）

- 契約の束縛はすべて storage の束縛として扱う。確保のときに表へ記録した用途に `STORAGE` が無いバッファの束縛は、記録の時点で `InvalidArgument` で拒む。
- 判定は表の記録の値で行い、呼び手が渡すハンドルの `usage()` は使わない。
- 文言に操作の名前 `dispatch_ex` と足りない用途の名前 `STORAGE` を含む。
- 拒否のときは `Err` を返すだけで、記録先・表・device を変えない。

`dispatch_ex` の照らす順:

| 段 | 照らす内容 | 返す値 |
| -- | ---------- | ------ |
| 1 | ロスト（`check_not_lost`） | ロストの失敗 |
| 2 | 記録先が開いている | `InvalidArgument` |
| 3 | パイプライン | `DeviceMismatch`・`InvalidArgument` |
| 4 | 全部の束縛のバッファの表での照らし（別の device・世代違い・表に無い・大きさ） | `DeviceMismatch`・`InvalidArgument` |
| 5 | 束縛の用途（並びの順。`STORAGE`） | `InvalidArgument` |
| 6 | `dispatch_dims`（`check_dispatch_dims`） | `InvalidArgument` |
| 7 | `offset` と定数の合計（`check_dispatch_extents`） | `InvalidArgument` |
| 8 | slot・空の定数・共有メモリ（`check_dispatch_record`） | `InvalidArgument` |
| 9 | 能力の要求 | `CapabilityInsufficient` |

## device に触らない試験

`crates/contract/src/backend_cuda.rs` の `tests` module。どの OS でも流れる。

| 試験 | 入力 | 期待 |
| ---- | ---- | ---- |
| `binding_usage_without_storage_is_rejected_with_the_operation_and_usage_names` | 空、`UPLOAD \| DOWNLOAD \| UNIFORM`、`STORAGE` 以外の 12 値の各 1 値 | `InvalidArgument`。文言が `dispatch_ex: ` で始まり `STORAGE` を含む |
| `binding_usage_with_storage_passes` | `STORAGE` を含む 4 通り | 通る |
| `binding_usage_passes_exactly_for_subsets_containing_storage` | 13 値の全部分集合（8192 通り） | 通るのは `STORAGE` を含むときだけ |

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::tests::binding_usage_
```

3 件が通る。

## 用途の申告と申告のない操作の拒否の device の要る試験（2/4）

`crates/contract/tests/backend_cuda_usage_binding.rs`。公開の `Device` の口だけを呼ぶ。どれも `#[ignore = "requires a CUDA device"]` を付ける。

| 試験 | 入力 | 期待 |
| ---- | ---- | ---- |
| `a_dispatch_binding_without_storage_is_rejected_and_records_nothing` | `UPLOAD \| DOWNLOAD` のバッファを束縛した dispatch、続けて `STORAGE` を含むバッファを束縛した dispatch | 前者は `InvalidArgument`（`dispatch_ex`・`STORAGE` を含む）で、その記録先の `submit` は `Ok`、バッファの内容は変わらない。後者は `Ok` で、製品のビルドの `submit` は `Unsupported { op: "submit" }` |
| `a_storage_binding_is_accepted_with_any_other_usages_declared` | `STORAGE`、`STORAGE \| UNIFORM`、`STORAGE \| UPLOAD \| DOWNLOAD \| UNIFORM` | どれも `Ok` |
| `binding_handle_checks_come_before_the_usage_check` | slot 0 に用途の足りないバッファ、slot 1 に別の device のバッファ | `DeviceMismatch` |
| `copy_and_clear_without_the_needed_usage_are_rejected_and_keep_the_contents` | `DOWNLOAD` の無いコピーの元、`UPLOAD` の無いコピーの先とクリアの対象。対照に必要な用途を持つ組 | 前者は `InvalidArgument` で内容は変わらない。対照は `Ok` で、コピーとクリアが効く |
| `a_copy_length_that_is_not_a_multiple_of_four_is_rejected` | 長さ 6、元の offset 2、先の offset 2。続けて長さ 8・offset 4 | 前の 3 つは `InvalidArgument`。後の 1 つは `Ok` で、同じ記録先で投入できる |
| `declared_uniform_and_storage_usages_are_accepted_and_the_query_returns_them` | `UNIFORM`、`STORAGE`、`UNIFORM \| STORAGE` | `allocate` が `Ok`。`BufferHandle::usage()` が渡した値を返す |

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait --test backend_cuda_usage_binding
```

device が無い環境では 6 件が `ignored` と数えられる。

## `UNIFORM` を申告したバッファをカーネルの引数で渡す device の要る試験（3/4）

`crates/contract/src/cuda_uniform_arg_device_tests.rs`。`lib.rs` で cfg つきの `mod` として宣言し、契約の crate の単体試験のビルドの中にだけ入る。このビルドでは記録を含む投入が走る。どれも `#[ignore = "requires a CUDA device"]` を付ける。

| 試験 | 入力 | 期待 |
| ---- | ---- | ---- |
| `a_uniform_declared_buffer_passed_as_a_kernel_argument_matches_the_cpu_reference` | `STORAGE \| UNIFORM \| UPLOAD \| DOWNLOAD` の入力（slot 0）と `STORAGE \| UPLOAD \| DOWNLOAD` の出力（slot 1）、`out[i] = in[i] + 1` の CUDA C、要素数 64 | 出力が CPU の参照とビットで一致し、入力は変わらない |
| `a_storage_binding_without_storage_is_rejected_before_any_kernel_runs` | `UNIFORM \| UPLOAD \| DOWNLOAD` の入力を slot 0 に束縛した dispatch | `dispatch` が `InvalidArgument`、記録先の `submit` は `Ok`、出力はゼロのままで入力も変わらない |

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib cuda_uniform_arg_device_tests
```

device が無い環境では 2 件が `ignored` と数えられる。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/4 | dispatch の束縛に storage の用途の検査を呼ぶ | #16782 |
| 2/4 | 用途の申告と申告のない操作の拒否の device の要る試験 | #16783 |
| 3/4 | `UNIFORM` を申告したバッファをカーネルの引数で渡す device の要る試験 | #16786 |
