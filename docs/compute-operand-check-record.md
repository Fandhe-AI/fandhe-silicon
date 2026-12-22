# 引数の宣言の C1〜C8 の外の crate からの試験と入力の対応（TASK-771）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。TASK-771。

## 入力と試験の対応（4/6）

### 所在

| 項目 | 値 |
| ---- | -- |
| 試験のファイル | `crates/core/tests/execution_declared_check.rs`（C1・C3）・`crates/core/tests/execution_dispatch_check.rs`（C4〜C8） |
| 公開のパス | `fandhe_silicon_core::execution::validate_declared_operands`・`fandhe_silicon_core::execution::validate_dispatch_operands` |
| feature | 条件なし |

### 期待の欄の見方

- 「先頭 `Cn` で拒否」は、戻り値が `ContractError::InvalidArgument` で、文言の先頭が検査名 `Cn` であること。文言の本文は表に書かない
- 「受理」は、戻り値が `Ok(())` であること
- 1 つの試験が拒否とその対照（受理）を持つときは 2 行に分ける。ループで値だけを変える試験は、期待が同じ入力を 1 行にまとめて値を並べる

### ほかの試験ファイル

この表が引くのは上の 2 ファイルの試験だけ。2 つの関数を呼ぶほかの試験ファイルは、次の頁に書く。

- `crates/core/tests/execution_operand_check.rs`: `docs/operand-check-composition.md`
- `crates/core/tests/dispatch_inputs_stub.rs`: `docs/dispatch-check-inputs.md`
- `crates/core/tests/memory_slice_binding.rs`: `docs/buffer-slice.md`

### C1（束縛の件数）

| 入力 | ファイル | 試験 | 期待 |
| ---- | -------- | ---- | ---- |
| 宣言 1 件・`slots` 2 件 | `execution_declared_check.rs` | `c1_binding_count_mismatch_is_rejected` | 先頭 `C1` で拒否 |
| 宣言 2 件・`slots` 2 件 | `execution_declared_check.rs` | `c1_binding_count_match_is_accepted` | 受理 |
| 宣言 3 件（slot 0・1・2）・`slots` 2 件 | `execution_declared_check.rs` | `c1_more_declared_than_slots_is_rejected` | 先頭 `C1` で拒否 |
| 同じ宣言の先頭 2 件・`slots` 2 件 | `execution_declared_check.rs` | `c1_more_declared_than_slots_is_rejected` | 受理 |
| 要素 4 の配列の束縛 1 つ・宣言 4 件（slot 0〜3）と 0 件 | `execution_declared_check.rs` | `c1_array_declaration_counts_as_one` | 先頭 `C1` で拒否 |
| 要素 4 の配列の束縛 1 つ・宣言 1 件 | `execution_declared_check.rs` | `c1_array_declaration_counts_as_one` | 受理 |
| 要素 4 の配列の束縛と配列でない束縛・宣言 5 件（slot 0〜4） | `execution_declared_check.rs` | `c1_array_and_single_declarations_are_counted_per_binding` | 先頭 `C1` で拒否 |
| 要素 4 の配列の束縛と配列でない束縛・宣言 2 件 | `execution_declared_check.rs` | `c1_array_and_single_declarations_are_counted_per_binding` | 受理 |
| 配列でない束縛と要素の数 `1`・`4`・`u32::MAX` の配列の束縛（各 1 つ）・宣言 2 件 | `execution_declared_check.rs` | `c1_result_does_not_depend_on_the_element_count` | 先頭 `C1` で拒否 |
| 配列でない束縛と要素の数 `1`・`4`・`u32::MAX` の配列の束縛（各 1 つ）・宣言 1 件 | `execution_declared_check.rs` | `c1_result_does_not_depend_on_the_element_count` | 受理 |

### C3（shape と stride の次元数）

| 入力 | ファイル | 試験 | 期待 |
| ---- | -------- | ---- | ---- |
| `shape` `[4, 4]`・`stride` `[1]` | `execution_declared_check.rs` | `c3_shape_stride_dimension_mismatch_is_rejected` | 先頭 `C3` で拒否 |
| `shape` `[4, 4]`・`stride` `[4, 1]` | `execution_declared_check.rs` | `c3_shape_stride_dimension_mismatch_is_rejected` | 受理 |
| `shape` `[4]`・`stride` `[1, 1]` | `execution_declared_check.rs` | `c3_stride_with_more_dimensions_than_shape_is_rejected` | 先頭 `C3` で拒否 |
| `shape` `[4, 4]`・`stride` `[1, 1]` | `execution_declared_check.rs` | `c3_stride_with_more_dimensions_than_shape_is_rejected` | 受理 |
| 要素 4 の配列の束縛 1 つ・`shape` `[4, 4]`・`stride` `[1]` と `[16, 4, 1]` | `execution_declared_check.rs` | `c3_array_declaration_adds_no_dimension` | 先頭 `C3` で拒否 |
| 要素 4 の配列の束縛 1 つ・`shape` `[4, 4]`・`stride` `[4, 1]` | `execution_declared_check.rs` | `c3_array_declaration_adds_no_dimension` | 受理 |

### C8（必要バイト数と上限）

| 入力 | ファイル | 試験 | 期待 |
| ---- | -------- | ---- | ---- |
| `shape` `[0]`・上限 `u64::MAX` | `execution_dispatch_check.rs` | `c8_zero_length_shape_is_rejected` | 先頭 `C8` で拒否 |
| GEMM の A `[M, 4]`・B `[4, 3]`・C `[M, 3]` で M=0 | `execution_dispatch_check.rs` | `c8_gemm_zero_dimension_is_rejected` | 先頭 `C8` で拒否 |
| 同じ宣言で M=1 | `execution_dispatch_check.rs` | `c8_gemm_zero_dimension_is_rejected` | 受理 |
| `shape` `[u64::MAX / 2, 4]` | `execution_dispatch_check.rs` | `c8_u64_overflow_in_byte_calculation_is_rejected` | 先頭 `C8` で拒否 |
| F32 `[1000]`・上限 3,999 | `execution_dispatch_check.rs` | `c8_exceeds_max_buffer_bytes_is_rejected_without_allocating` | 先頭 `C8` で拒否 |
| F32 `[u64::MAX / 8]`・上限が必要バイト数より 1 小さい | `execution_dispatch_check.rs` | `c8_exceeds_max_buffer_bytes_is_rejected_without_allocating` | 先頭 `C8` で拒否 |
| F32 `[1000]`・上限 4,000 | `execution_dispatch_check.rs` | `c8_within_max_buffer_bytes_is_accepted` | 受理 |
| F32 `[u64::MAX / 8]`・上限が必要バイト数ちょうど | `execution_dispatch_check.rs` | `c8_within_max_buffer_bytes_is_accepted` | 受理 |

### C7（slot の宣言と重複）

| 入力 | ファイル | 試験 | 期待 |
| ---- | -------- | ---- | ---- |
| 束縛 slot 5（宣言は slot 0 だけ） | `execution_dispatch_check.rs` | `c7_undeclared_slot_in_bindings_is_rejected` | 先頭 `C7` で拒否 |
| 束縛 slot 0 | `execution_dispatch_check.rs` | `c7_undeclared_slot_in_bindings_is_rejected` | 受理 |
| 束縛 slot 0 が 2 件 | `execution_dispatch_check.rs` | `c7_duplicate_slot_in_bindings_is_rejected` | 先頭 `C7` で拒否 |
| 束縛 slot 0 が 1 件 | `execution_dispatch_check.rs` | `c7_duplicate_slot_in_bindings_is_rejected` | 受理 |
| 定数 slot 0 が 2 件（束縛なし） | `execution_dispatch_check.rs` | `c7_duplicate_slot_in_consts_is_rejected` | 先頭 `C7` で拒否 |
| 定数 slot 0 が 1 件 | `execution_dispatch_check.rs` | `c7_duplicate_slot_in_consts_is_rejected` | 受理 |
| 定数 slot 5（束縛なし、または束縛 slot 0） | `execution_dispatch_check.rs` | `c7_undeclared_slot_in_consts_is_rejected` | 先頭 `C7` で拒否 |
| 束縛 slot 0・定数 slot 1、または束縛なし・定数 slot 0 | `execution_dispatch_check.rs` | `c7_undeclared_slot_in_consts_is_rejected` | 受理 |
| 束縛と定数が同じ slot（0 と 0、1 と 1、束縛 0・1 と定数 1） | `execution_dispatch_check.rs` | `c7_const_slot_overlapping_binding_slot_is_rejected` | 先頭 `C7` で拒否 |
| 束縛 slot 0・定数 slot 1 | `execution_dispatch_check.rs` | `c7_const_slot_overlapping_binding_slot_is_rejected` | 受理 |
| 定数の側の 4 通り（宣言なし 2 通り、束縛との重なり 2 通り） | `execution_dispatch_check.rs` | `c7_const_rejection_messages_name_constant_slot` | 先頭 `C7` で拒否（文言の全体を照らす） |
| 束縛の側の 2 通り（宣言なし、重複） | `execution_dispatch_check.rs` | `c7_const_rejection_messages_name_constant_slot` | 先頭 `C7` で拒否（`constant` の語を含まない） |
| 配列の宣言（`binding` 2・要素 4）に束縛 slot 0・1・3・5 | `execution_dispatch_check.rs` | `c7_array_element_index_is_not_a_slot` | 先頭 `C7` で拒否 |
| 配列の宣言（`binding` 2・要素 4）に束縛 slot 2 | `execution_dispatch_check.rs` | `c7_array_element_index_is_not_a_slot` | 受理 |
| 同じ配列の宣言に束縛 slot 2 が 2 件（`offset` 0 と 0、0 と 4） | `execution_dispatch_check.rs` | `c7_array_binding_passed_twice_is_rejected` | 先頭 `C7` で拒否 |
| 同じ配列の宣言に束縛 slot 2 が 1 件 | `execution_dispatch_check.rs` | `c7_array_binding_passed_twice_is_rejected` | 受理 |
| 同じ配列の宣言に定数 slot 2 が 2 件（束縛なし） | `execution_dispatch_check.rs` | `c7_array_slot_in_consts_passed_twice_is_rejected` | 先頭 `C7` で拒否 |
| 同じ配列の宣言に定数 slot 2 が 1 件 | `execution_dispatch_check.rs` | `c7_array_slot_in_consts_passed_twice_is_rejected` | 受理 |
| 配列でない宣言と要素の数 `1`・`4`・`u32::MAX` の配列に、束縛 slot 0・1・3・5、または slot 2 が 2 件 | `execution_dispatch_check.rs` | `c7_result_does_not_depend_on_the_element_count` | 先頭 `C7` で拒否 |
| 配列でない宣言と要素の数 `1`・`4`・`u32::MAX` の配列に、束縛 slot 2 が 1 件 | `execution_dispatch_check.rs` | `c7_result_does_not_depend_on_the_element_count` | 受理 |

### C4（バッファの残容量）

| 入力 | ファイル | 試験 | 期待 |
| ---- | -------- | ---- | ---- |
| F32 `[100]`・容量 16 | `execution_dispatch_check.rs` | `c4_buffer_capacity_exceeded_is_rejected` | 先頭 `C4` で拒否 |
| F32 `[4]`・容量 16 | `execution_dispatch_check.rs` | `c4_buffer_capacity_sufficient_is_accepted` | 受理 |
| 容量 `None`・F32 `[100]`・offset 0・4・16・1,000・2,000 | `execution_dispatch_check.rs` | `c4_unknown_capacity_is_not_checked` | 受理 |
| 同じ入力で容量 16 | `execution_dispatch_check.rs` | `c4_unknown_capacity_is_not_checked` | 先頭 `C4` で拒否 |
| 容量の分からない束縛と、容量 16 の束縛 F32 `[4]` | `execution_dispatch_check.rs` | `c4_unknown_capacity_binding_is_skipped_per_binding` | 受理 |
| 容量の分からない束縛と、容量 16 の束縛 F32 `[5]` | `execution_dispatch_check.rs` | `c4_unknown_capacity_binding_is_skipped_per_binding` | 先頭 `C4` で拒否 |
| 容量 16・残りちょうど（offset 0 は F32 4 要素、offset 4 は 3 要素） | `execution_dispatch_check.rs` | `c4_offset_reduces_remaining_capacity` | 受理 |
| 容量 16・残りより 1 要素多い（offset 0 は 5 要素、offset 4 は 4 要素） | `execution_dispatch_check.rs` | `c4_offset_reduces_remaining_capacity` | 先頭 `C4` で拒否 |
| 容量 16・offset 16・1,000・2,000・F32 1 要素 | `execution_dispatch_check.rs` | `c4_offset_reduces_remaining_capacity` | 先頭 `C4` で拒否 |
| 容量 16・offset 16・Bool `[]` | `execution_dispatch_check.rs` | `c4_offset_reduces_remaining_capacity` | 先頭 `C4` で拒否 |
| 容量 4,096・offset 1,000 は 774 要素、offset 2,000 は 524 要素 | `execution_dispatch_check.rs` | `c4_large_offset_subtracts_from_known_capacity` | 受理 |
| 同じ容量・offset で 1 要素多い | `execution_dispatch_check.rs` | `c4_large_offset_subtracts_from_known_capacity` | 先頭 `C4` で拒否 |

### C5（offset の alignment）

| 入力 | ファイル | 試験 | 期待 |
| ---- | -------- | ---- | ---- |
| alignment 16・offset 4 | `execution_dispatch_check.rs` | `c5_alignment_violation_is_rejected` | 先頭 `C5` で拒否 |
| alignment 16・offset 16 | `execution_dispatch_check.rs` | `c5_alignment_satisfied_is_accepted` | 受理 |
| alignment 0・offset 4・16・1,000・2,000 | `execution_dispatch_check.rs` | `c5_zero_alignment_with_nonzero_offset_is_accepted` | 受理 |
| alignment 16・offset 4・1,000 | `execution_dispatch_check.rs` | `c5_zero_alignment_with_nonzero_offset_is_accepted` | 先頭 `C5` で拒否 |
| alignment 0・F32 `[4]`・offset 4・容量 16 | `execution_dispatch_check.rs` | `c5_zero_alignment_still_applies_other_checks` | 先頭 `C4` で拒否 |
| 同じ入力で容量 20 | `execution_dispatch_check.rs` | `c5_zero_alignment_still_applies_other_checks` | 受理 |
| 上の宣言と、U32 `[3]` の宣言に 8 バイトの定数 | `execution_dispatch_check.rs` | `c5_zero_alignment_still_applies_other_checks` | 先頭 `C6` で拒否 |
| 同じ宣言に 12 バイトの定数 | `execution_dispatch_check.rs` | `c5_zero_alignment_still_applies_other_checks` | 受理 |
| alignment 4・offset 0・4・16・1,000・2,000 | `execution_dispatch_check.rs` | `c5_nonzero_alignment_other_than_16_checks_multiples` | 受理 |
| alignment 8・offset 0・16・1,000・2,000 | `execution_dispatch_check.rs` | `c5_nonzero_alignment_other_than_16_checks_multiples` | 受理 |
| alignment 8・offset 4 | `execution_dispatch_check.rs` | `c5_nonzero_alignment_other_than_16_checks_multiples` | 先頭 `C5` で拒否 |
| alignment 64・offset 0 | `execution_dispatch_check.rs` | `c5_nonzero_alignment_other_than_16_checks_multiples` | 受理 |
| alignment 64・offset 4・16・1,000・2,000 | `execution_dispatch_check.rs` | `c5_nonzero_alignment_other_than_16_checks_multiples` | 先頭 `C5` で拒否 |

### C6（定数の長さ）

宣言は U32 `[3]`（必要 12 バイト）。

| 入力 | ファイル | 試験 | 期待 |
| ---- | -------- | ---- | ---- |
| 8 バイトの定数 | `execution_dispatch_check.rs` | `c6_constant_size_mismatch_is_rejected` | 先頭 `C6` で拒否 |
| 12 バイトの定数 | `execution_dispatch_check.rs` | `c6_constant_size_match_is_accepted` | 受理 |
| 16 バイトの定数 | `execution_dispatch_check.rs` | `c6_constant_longer_than_the_declared_bytes_is_rejected` | 先頭 `C6` で拒否 |
| 12 バイトの定数 | `execution_dispatch_check.rs` | `c6_constant_longer_than_the_declared_bytes_is_rejected` | 受理 |

### 型と文言の試験

| 入力 | ファイル | 試験 | 期待 |
| ---- | -------- | ---- | ---- |
| 空の入力（署名を `Result<(), ContractError>` として固定） | `execution_declared_check.rs` | `declared_check_return_type_is_pinned` | 受理 |
| 空の入力（署名を `Result<(), ContractError>` として固定） | `execution_dispatch_check.rs` | `contract_error_return_type_is_pinned` | 受理 |
| C8 の 3 通りと C7・C4・C5・C6 の入力 | `execution_dispatch_check.rs` | `contract_error_every_check_returns_invalid_argument` | それぞれの検査名で `InvalidArgument` |
| `shape` `[0]` | `execution_dispatch_check.rs` | `contract_error_display_is_contract_type_display` | 表示の先頭が `invalid argument: C8:` |

### 確かめ方

```bash
cargo test -p fandhe-silicon-core --test execution_declared_check
cargo test -p fandhe-silicon-core --test execution_dispatch_check
make verify
```

## 完了の条件の確かめ（6/6）（TASK-771。以下は当時の base の記録）

6/6（#5618）で記録した。本リポで観測できる事実だけを書く。下の base で実行した値を書く。

### 試験の名前ごとの結果

| # | ファイル | 試験 | 結果 |
| - | -------- | ---- | ---- |
| 1 | `execution_declared_check.rs` | `c1_binding_count_match_is_accepted` | ok |
| 2 | `execution_declared_check.rs` | `c1_binding_count_mismatch_is_rejected` | ok |
| 3 | `execution_declared_check.rs` | `c1_more_declared_than_slots_is_rejected` | ok |
| 4 | `execution_declared_check.rs` | `c3_shape_stride_dimension_mismatch_is_rejected` | ok |
| 5 | `execution_declared_check.rs` | `c3_stride_with_more_dimensions_than_shape_is_rejected` | ok |
| 6 | `execution_declared_check.rs` | `declared_check_return_type_is_pinned` | ok |
| 7 | `execution_dispatch_check.rs` | `c4_buffer_capacity_exceeded_is_rejected` | ok |
| 8 | `execution_dispatch_check.rs` | `c4_buffer_capacity_sufficient_is_accepted` | ok |
| 9 | `execution_dispatch_check.rs` | `c4_large_offset_subtracts_from_known_capacity` | ok |
| 10 | `execution_dispatch_check.rs` | `c4_offset_reduces_remaining_capacity` | ok |
| 11 | `execution_dispatch_check.rs` | `c4_unknown_capacity_binding_is_skipped_per_binding` | ok |
| 12 | `execution_dispatch_check.rs` | `c4_unknown_capacity_is_not_checked` | ok |
| 13 | `execution_dispatch_check.rs` | `c5_alignment_satisfied_is_accepted` | ok |
| 14 | `execution_dispatch_check.rs` | `c5_alignment_violation_is_rejected` | ok |
| 15 | `execution_dispatch_check.rs` | `c5_nonzero_alignment_other_than_16_checks_multiples` | ok |
| 16 | `execution_dispatch_check.rs` | `c5_zero_alignment_still_applies_other_checks` | ok |
| 17 | `execution_dispatch_check.rs` | `c5_zero_alignment_with_nonzero_offset_is_accepted` | ok |
| 18 | `execution_dispatch_check.rs` | `c6_constant_longer_than_the_declared_bytes_is_rejected` | ok |
| 19 | `execution_dispatch_check.rs` | `c6_constant_size_match_is_accepted` | ok |
| 20 | `execution_dispatch_check.rs` | `c6_constant_size_mismatch_is_rejected` | ok |
| 21 | `execution_dispatch_check.rs` | `c7_const_rejection_messages_name_constant_slot` | ok |
| 22 | `execution_dispatch_check.rs` | `c7_const_slot_overlapping_binding_slot_is_rejected` | ok |
| 23 | `execution_dispatch_check.rs` | `c7_duplicate_slot_in_bindings_is_rejected` | ok |
| 24 | `execution_dispatch_check.rs` | `c7_duplicate_slot_in_consts_is_rejected` | ok |
| 25 | `execution_dispatch_check.rs` | `c7_undeclared_slot_in_bindings_is_rejected` | ok |
| 26 | `execution_dispatch_check.rs` | `c7_undeclared_slot_in_consts_is_rejected` | ok |
| 27 | `execution_dispatch_check.rs` | `c8_exceeds_max_buffer_bytes_is_rejected_without_allocating` | ok |
| 28 | `execution_dispatch_check.rs` | `c8_gemm_zero_dimension_is_rejected` | ok |
| 29 | `execution_dispatch_check.rs` | `c8_u64_overflow_in_byte_calculation_is_rejected` | ok |
| 30 | `execution_dispatch_check.rs` | `c8_within_max_buffer_bytes_is_accepted` | ok |
| 31 | `execution_dispatch_check.rs` | `c8_zero_length_shape_is_rejected` | ok |
| 32 | `execution_dispatch_check.rs` | `contract_error_display_is_contract_type_display` | ok |
| 33 | `execution_dispatch_check.rs` | `contract_error_every_check_returns_invalid_argument` | ok |
| 34 | `execution_dispatch_check.rs` | `contract_error_return_type_is_pinned` | ok |

### 件数・差・CI

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 試験の名前の集合が 4/6 の表と一致する | 2 つの試験のファイルに `cargo test -p fandhe-silicon-core --test <ファイル> -- --list` を流した `: test` の行 | declared 側 6 件・dispatch 側 28 件。上の表の名前の集合と、頁の「入力と試験の対応（4/6）」の「試験」の欄の名前の集合が一致する |
| 2 | 2 つの試験のファイルの結果 | `cargo test -p fandhe-silicon-core --test execution_declared_check`・`--test execution_dispatch_check` | `test result: ok. 6 passed; 0 failed; 0 ignored` と `test result: ok. 28 passed; 0 failed; 0 ignored`。終了コードはどちらも 0 |
| 3 | `cargo test -p fandhe-silicon-core`（feature 指定なし）の件数 | 出力の `test result:` の行を全部集めて passed・failed・ignored を足す | 90 行の合計が 916 passed・0 failed・0 ignored。終了コードは 0 |
| 4 | 依存の差 0 | TASK-771 の 4 つの commit（`9cad0242`・`44790b0d`・`08398468`・`78d257d6`）に `git show --stat <commit> -- Cargo.toml Cargo.lock deps-approved.toml crates/core/Cargo.toml` | 4 つとも出力は空。4 つの commit の `crates/core` の差は試験 2 ファイルの追加行だけ |
| 5 | unsafe の差 0 | 同じ 4 つの commit に `git show -U0 <commit> -- crates` の `+`・`-` の行（ファイル名の行を除く）で `unsafe` を数える | 4 つの合計が 0 |
| 6 | main の push の CI | `gh run view 47780734999 --json conclusion,headSha,event,headBranch`・`git merge-base --is-ancestor 78d257d6 ad268dcc` | run `47780734999` は event `push`・branch `main`・head `ad268dcc`・conclusion `success`。`78d257d6` は `ad268dcc` の祖先 |

確かめた base は `c205da94`。完了の条件の正は private spec 側の記録に従う（ポインタのみ）。TASK-771。
