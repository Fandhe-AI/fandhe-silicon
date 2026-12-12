# CUDA の N・G の 8 入口の PTX の検索の対応表と期待の判定

CUDA の N・G のカーネル 8 入口（[cuda-native-kernels.md](cuda-native-kernels.md)）の PTX を入口ごとに検索し、件数を期待に照らす純粋な部品と試験（TASK-956 のポインタ）。
検索は core の `ptx_search::search`（[ptx-instruction-search.md](ptx-instruction-search.md)）を 1 回呼ぶだけで、この部品は device に触れない。NVRTC が出した PTX に当てる device の要る試験は別にある（後の節）。

## 所在

| 内容 | 場所 |
| ---- | ---- |
| 対応表・判定・結果の行・試験 | `crates/contract/src/cuda_native_ptx_search_tests.rs` |
| device に触らない表の照らしと、`#[ignore]` 付きの device の要る試験 | `crates/contract/src/backend_cuda.rs` の `native_ptx_search_device_tests`（`test`・`native-blocking-wait`・`test-support`。`backend-cuda` の裏の module の中） |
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

## NVRTC が出した PTX の検索（3/4）

module `native_ptx_search_device_tests` に試験が 2 つある。

| 試験 | 内容 |
| ---- | ---- |
| `the_entry_table_matches_the_kernel_entry_names` | device に触らない。対応表の各行が `kernel_entry` の値と等しく、2 経路 × 4 操作の 8 つの名前が表の名前と過不足なく一致する |
| `nvrtc_ptx_of_the_eight_entries_meets_the_expected_counts` | `#[ignore = "requires a CUDA device"]` 付き。device を開き、能力の値で `compile_cuda_c` を呼んで `.cu` のソース全体の PTX を作り、`check_ptx` で判定して全行を標準出力へ出し、8 入口がすべて `Ok` であることを確かめる。GPU には何も投入しない |

NVRTC のライブラリが無いとき（`Unsupported`）は成功に数えず、固定の文言で panic する。

流し方（device の要る試験は行を見るため `--nocapture` を付ける）。

```text
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib backend_cuda::native_ptx_search_device_tests
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib -- --ignored --nocapture backend_cuda::native_ptx_search_device_tests
```

出力の読み方。

- 1 行目の `ptx sha256=` は `ptx_text` が返したテキスト（NUL の前まで）の SHA-256。
- 続く 8 行は対応表の順で、`verdict=ng` が 1 つでもあれば試験は失敗する。
- 件数の欄が `-` になるのは、入口が無いか検索が失敗したとき。

## 完了の条件の確かめ（4/4）

### 時点

- 時点のコミットは `521fd83b`（`521fd83be5370dbf8a51e0405ee6f28c5370fdd0`）。3/4 の squash 自身である。
- main の push の CI（`ci.yml`）の run `48960442380` の結論は `success`（headSha は上の 40 桁）。
- 1/4〜3/4 の squash（`77c61199`・`88825abf`・`521fd83b`）のそれぞれの差に、`Cargo.lock`・`deps-approved.toml`・`Cargo.toml`・`crates/contract/Cargo.toml` は無い。

### 依存と unsafe の差

各 squash `<s>` について次を測った。

```bash
git diff --name-only <s>^ <s> -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml
git diff -U0 <s>^ <s> -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe
```

- 1 本目の出力は 3 つとも空。
- 2 本目の数は 3 つとも 0。

### 確かめ方（device に触れない）

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib cuda_native_ptx_search_tests
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib backend_cuda::native_ptx_search_device_tests
cargo test -p fandhe-silicon-contract --features backend-cuda --test backend_cuda_unsafe_count
make verify
```

### 出力の見方

- 各コマンドの結果の行が `test result: ok.` で、`0 failed` であること。
- device の要る試験 `nvrtc_ptx_of_the_eight_entries_meets_the_expected_counts` は `--ignored` を付けない限り流れず、`... ignored, requires a CUDA device` の行で出る。
- CI のログは `gh run view --job <job の ID> --log | grep native_ptx_search` で絞れる。Linux の `make verify` の job では、対応表の試験は `... ok`、device の要る試験は `... ignored, requires a CUDA device` で出る（run `48960442380` のログで確かめた形）。
