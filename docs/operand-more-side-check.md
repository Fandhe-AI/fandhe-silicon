# 引数の宣言の C1・C3・C6 の多い側の入力と試験の対応（TASK-475）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。TASK-475。

## 入力と試験の対応（1/2）

### 所在

| 項目 | 値 |
| ---- | -- |
| 試験のファイル | `crates/core/tests/execution_declared_check.rs`（C1・C3）・`crates/core/tests/execution_dispatch_check.rs`（C6） |
| 公開のパス | `fandhe_silicon_core::execution::validate_declared_operands`・`fandhe_silicon_core::execution::validate_dispatch_operands` |
| feature | 条件なし |

### 期待の欄の見方

- 「先頭 `Cn` で拒否」は、戻り値が `ContractError::InvalidArgument` で、文言の先頭が検査名 `Cn` であること。文言の本文は表に書かない
- 「受理」は、戻り値が `Ok(())` であること
- 1 つの試験が拒否とその対照（受理）を持つときは 2 行に分ける

### C1（束縛の件数）

| 入力 | ファイル | 試験 | 期待 |
| ---- | -------- | ---- | ---- |
| 宣言 2 件（slot 0・1。どちらも `shape` `[4]`・`stride` `[1]`）・`slots` 1 件（slot 0） | `execution_declared_check.rs` | `c1_two_declared_for_one_slot_is_rejected` | 先頭 `C1` で拒否 |
| 宣言を先頭 1 件（slot 0）だけにして `slots` 1 件 | `execution_declared_check.rs` | `c1_two_declared_for_one_slot_is_rejected` | 受理 |

### C3（shape と stride の次元数）

| 入力 | ファイル | 試験 | 期待 |
| ---- | -------- | ---- | ---- |
| `shape` `[2, 3]`・`stride` `[3, 1, 1]`・`slots` 1 件 | `execution_declared_check.rs` | `c3_three_stride_dimensions_for_two_shape_dimensions_is_rejected` | 先頭 `C3` で拒否 |
| `shape` `[2, 3]`・`stride` `[3, 1]` | `execution_declared_check.rs` | `c3_three_stride_dimensions_for_two_shape_dimensions_is_rejected` | 受理 |

### C6（定数のバイト長）

宣言は `U32`・`shape` `[1]`（必要 4 バイト）。

| 入力 | ファイル | 試験 | 期待 |
| ---- | -------- | ---- | ---- |
| 8 バイトの定数（slot 0） | `execution_dispatch_check.rs` | `c6_eight_byte_constant_for_one_u32_is_rejected` | 先頭 `C6` で拒否 |
| 4 バイトの定数（slot 0） | `execution_dispatch_check.rs` | `c6_eight_byte_constant_for_one_u32_is_rejected` | 受理 |

### 確かめ方

```sh
cargo test -p fandhe-silicon-core --test execution_declared_check
cargo test -p fandhe-silicon-core --test execution_dispatch_check
make verify
```

## 完了の条件の確かめ（2/2）

本リポで観測できる事実だけを書く。下の base で実行した値を書く。

### 試験の名前ごとの結果

| # | ファイル | 試験 | 結果 |
| - | -------- | ---- | ---- |
| 1 | `execution_declared_check.rs` | `c1_two_declared_for_one_slot_is_rejected` | ok |
| 2 | `execution_declared_check.rs` | `c3_three_stride_dimensions_for_two_shape_dimensions_is_rejected` | ok |
| 3 | `execution_dispatch_check.rs` | `c6_eight_byte_constant_for_one_u32_is_rejected` | ok |

### 件数・差・CI

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 試験の名前が 1/2 の表の「試験」の欄と一致する | 2 つの試験のファイルに `cargo test -p fandhe-silicon-core --test <ファイル> -- --list` を流した `: test` の行 | 3 つの名前が `: test` の行にある。`: test` の行は declared 側 8 件・dispatch 側 29 件 |
| 2 | 2 つの試験のファイルの結果 | `cargo test -p fandhe-silicon-core --test execution_declared_check`・`--test execution_dispatch_check` | `test result: ok. 8 passed; 0 failed; 0 ignored` と `test result: ok. 29 passed; 0 failed; 0 ignored`。終了コードはどちらも 0 |
| 3 | `cargo test -p fandhe-silicon-core`（feature 指定なし）の件数 | 出力の `test result:` の行を全部集めて passed・failed・ignored を足す | 90 行の合計が 919 passed・0 failed・0 ignored。終了コードは 0 |
| 4 | 依存の差 0 | 試験を足した commit `e35f6c9d` に `git show --stat e35f6c9d -- Cargo.toml Cargo.lock deps-approved.toml crates/core/Cargo.toml` | 出力は空 |
| 5 | unsafe の差 0 | `git show -U0 e35f6c9d -- crates` の `+`・`-` の行（ファイル名の行を除く）で `unsafe` を数える | 0 |
| 6 | main の push の CI | `gh run view 47977151879 --json conclusion,headSha,event,headBranch`・`git merge-base --is-ancestor e35f6c9d d5b4faf0` | run `47977151879` は event `push`・branch `main`・head `d5b4faf0`・conclusion `success`。`e35f6c9d` は `d5b4faf0` の祖先 |

確かめた base は `d5b4faf0`。完了の条件の正は private spec 側の記録に従う（ポインタのみ）。TASK-475。
