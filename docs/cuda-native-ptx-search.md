# CUDA の N・G の 8 入口の PTX の検索の対応表と期待の判定

CUDA の N・G のカーネル 8 入口（[cuda-native-kernels.md](cuda-native-kernels.md)）の PTX を入口ごとに検索し、件数を期待に照らす純粋な部品と試験（TASK-956 のポインタ）。
検索は core の `ptx_search::search`（[ptx-instruction-search.md](ptx-instruction-search.md)）を 1 回呼ぶだけで、device には触れない。

## 所在

| 内容 | 場所 |
| ---- | ---- |
| 対応表・判定・結果の行・試験 | `crates/contract/src/cuda_native_ptx_search_tests.rs` |
| 有効になる条件 | `crates/contract/src/lib.rs` の cfg（`test`・feature `backend-cuda`・`native-blocking-wait`・`test-support`・wasm32 以外） |

## 対応表

`NATIVE_PTX_ENTRIES` は 8 行で、並びは `.cu` のソースの順（N の 4 本、続けて G の 4 本）。

| 入口名 | 経路 | 操作 | 当てるパターン |
| ------ | ---- | ---- | -------------- |
| `fandhe_native_f16_fma_n` | N | f16 の積和 | `f16` |
| `fandhe_native_subgroup_sum_u32_n` | N | u32 の総和 | `subgroup` |
| `fandhe_native_subgroup_sum_f32_n` | N | f32 の総和 | `subgroup` |
| `fandhe_native_atomic_add_f32_n` | N | f32 の atomic の加算 | `f32-atomic-add` |
| `fandhe_native_f16_fma_g` | G | f16 の積和 | `f16` |
| `fandhe_native_subgroup_sum_u32_g` | G | u32 の総和 | `subgroup` |
| `fandhe_native_subgroup_sum_f32_g` | G | f32 の総和 | `subgroup` |
| `fandhe_native_atomic_add_f32_g` | G | f32 の atomic の加算 | `f32-atomic-add` |

## 判定

期待は、N が当てるパターンで 1 件以上、G が 0 件。判定 `EntryOutcome` は次のとおり。

| 値 | 意味 |
| -- | ---- |
| `Ok` | 期待どおり |
| `Missing` | 本文のある同名の `.entry` が無い（同名の `.func` だけのときも含む） |
| `Duplicate` | 同名の `.entry` が 2 つ以上ある。`search` が同名の本文つき関数を `Err(DuplicateFunctionName)` で拒むため、現状は `SearchFailed` になり、この値は返らない防御の分岐 |
| `NativeNotFound` | N の件数が 0 |
| `EmulatedFound` | G の件数が 1 以上 |
| `SearchFailed` | `search` が `Err` を返した。8 入口すべてに同じ値が付き、件数 0 の `Ok` とは区別する |

件数は `f16`・`subgroup`・`f32-atomic-add`・`matrix-mma` の順で持つ。判定に使うのは当てるパターンの件数だけで、ほかのパターンの件数は行に出すだけ。

## 結果の行

`result_lines` は 1 + 8 行を返す。1 行目は `ptx sha256=<64 桁の小文字の 16 進>`。入口の行は半角空白区切りで次の欄を持つ。

```text
entry=<入口名> route=<N|G> pattern=<id> count=<件数> verdict=<ok|ng> f16=<件数> subgroup=<件数> f32-atomic-add=<件数> matrix-mma=<件数>
```

入口が見つからないとき、または検索が失敗したときは件数の欄が `-` で、`verdict=ng`。

## 試験と入力の対応

| 試験 | 入力 |
| ---- | ---- |
| `base_input_passes_all_eight_entries` | 手で書いた 8 入口の PTX。N は 1 件以上、G は 0 件 |
| `emulated_entry_with_f16_instruction_is_flagged` | G の f16 の本文に `cvt.rn.f16.f32` を足す。その入口だけ `EmulatedFound` |
| `native_entry_without_instruction_is_flagged` | N の u32 の総和から `shfl` を除く。その入口だけ `NativeNotFound` |
| `missing_entry_has_no_counts` | 入口を 1 つ除く。`Missing` で件数なし |
| `duplicate_entry_names_fail_every_entry` | 同名の入口を足す。全入口が `SearchFailed`（`DuplicateFunctionName`） |
| `unbalanced_braces_fail_every_entry` | 閉じない括弧を足す。全入口が `SearchFailed`（`UnbalancedBraces`） |
| `other_patterns_do_not_mix_into_own_count` | 別のパターンの命令が当てる件数に混ざらない |
| `result_lines_have_fixed_shape`・`result_line_hash_matches_known_value` | 行数・欄の並び・区切り・`-`・sha256 の既知の値 |
| `entry_table_shape` | 入口名の重複なし・経路ごとに 4 操作・パターンの id・末尾の `_n` `_g` |

## 確かめ方

```text
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib cuda_native_ptx_search_tests
```
