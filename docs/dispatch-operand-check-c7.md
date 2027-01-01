# 引数の宣言の C7 の記録と契約のエラー型への置き換え

TASK-2952・TASK-424・TASK-2951・TASK-476 の節を置く。所在・現状の振る舞い・対応するテスト・確かめ方は [dispatch-operand-check.md](dispatch-operand-check.md)。private spec の本文は写さない。

## C7 の実装（1/2）（TASK-2952）

TASK-2952（ポインタ: `docs/spec/05-tasks.md`）の 1/2 で、`dispatch_check.rs` に C7 を足した。公開面は増やしていない。

| 関数 | 流す入力 | 結果 |
| ---- | -------- | ---- |
| `dispatch_check_c7_rejects_undeclared_slots` | 宣言に無い `slot` の束縛（宣言済みなら C4・C5 に当たる値）、同じく定数 | どちらも `C7` |
| `dispatch_check_c7_rejects_undeclared_binding_slot` | 宣言 slot 0 に対し束縛 slot 0 と 5 | 0 は通り、5 は `C7` |
| `dispatch_check_c7_rejects_duplicate_binding_slot` | 束縛 slot 0 を 2 回 | `C7` |
| `dispatch_check_c7_rejects_duplicate_const_slot` | 定数 slot 0 を 1 回と 2 回 | 1 回は通り、2 回は `C7` |
| `dispatch_check_c7_rejects_const_overlapping_binding` | 束縛 slot 0 と定数 slot 0 | `C7` |
| `dispatch_check_c7_checks_bindings_before_consts` | 束縛の重複と定数の未宣言 | 文言は束縛側 |
| `dispatch_check_checks_in_order_c8_c7_c4_c5_c6` | 各段に同時に当たる入力 | C8、C7、C4、C5 の順に先に当たる |

| 段 | Issue |
| -- | ----- |
| 1/2 実装 | #7329 |
| 2/2 統合テストと完了の条件の確かめ | #7330 |

統合テストと完了の条件の確かめは下の 2/2 の節に記録した。

確かめた base は `1b70c78`。

## 完了の条件の確かめ（2/2）（TASK-2952。以下は当時の base の記録）

2/2（#7330）で記録した。本リポで観測できる事実だけを書く（ポインタ: `docs/spec/05-tasks.md` の TASK-2952）。GPU の実機なしで、末尾の base で実行した値。件数は実測。完了の条件の正は private spec 側の記録に従う（ポインタのみ）。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| F1 | 単体テスト | `cargo test -p fandhe-silicon-core --lib dispatch_check` | 20 passed / 0 failed / 0 ignored |
| F2 | 統合テスト | `cargo test -p fandhe-silicon-core --test execution_dispatch_check` | 20 passed / 0 failed / 0 ignored |
| F3 | 統合テストの関数の数 | `grep -c -E '^fn c7_' crates/core/tests/execution_dispatch_check.rs` | 3 |
| F4 | 2/2 で実装を変えていない | 1/2 の merge commit `f11c2c2` から `crates/core/src` の差分 | 空 |
| F5 | feature の条件がない | feature なしの `cargo test -p fandhe-silicon-core`、`make public-api-check` | 全 passed、終了コード 0 |
| F6 | base の CI | `gh run list`（base の push の run、ID 39451518781） | 記録時点は in_progress。直前の commit `c68234f` の run（ID 39451182182）は success |
| D | 品質ゲート | `make check`・`make verify`・`make deny`・`make deps-check` | すべて終了コード 0 |

検査と試験の対応（関数名）:

| 検査 | 試験 |
| ---- | ---- |
| C7 の bindings の未宣言 | `c7_undeclared_slot_in_bindings_is_rejected` |
| C7 の bindings の重複 | `c7_duplicate_slot_in_bindings_is_rejected` |
| C7 の consts の重複 | `c7_duplicate_slot_in_consts_is_rejected` |

試験が照合するのは `Ok(())` と、`InvalidArgument` の variant・文言の先頭 `C7` まで。

範囲の外: 定数の未宣言・定数と束縛の重なり（TASK-424）、配列を持つ宣言の数え方（TASK-422・TASK-1146）、`declared` 内の `slot` の重複の扱い（TASK-426）、背後実装の入口を通した確かめ（TASK-494・TASK-495）は本書の範囲の外。

### 再実行の契機

- `dispatch_check.rs`・`execution_dispatch_check.rs`・`execution.rs` の `OperandSpec`、`OperandBinding`／`OperandConstant` の形を変えたとき
- `docs/spec` の gitlink を進めたとき

確かめた base は `f11c2c23e7b1ed66ffdd9c407ecec54c514c354b`、`docs/spec` の gitlink は `f603cba40283866ca89338a66a85a9bde085a0d9`。

## 定数の C7 の試験（1/2）（TASK-424）

TASK-424（ポインタ: `docs/spec/05-tasks.md`）の 1/2（#4751）で、`crates/core/tests/execution_dispatch_check.rs` に定数の C7 の統合テストを足した。実装（`dispatch_check.rs`）は変えていない。宣言は slot 0・1（F32、shape `[1]`、alignment 4）で、容量は不明（C4 を判定しない）、offset は 0、定数は 4 バイトなので、拒否の原因は `slot` だけになる。

| 関数 | 流す入力 | 結果 |
| ---- | -------- | ---- |
| `c7_undeclared_slot_in_consts_is_rejected` | 定数 slot 5（束縛は空）、束縛 slot 0 と定数 slot 5 | どちらも `C7` |
| 同上（対照） | 束縛 slot 0 と定数 slot 1、定数 slot 0 だけ | どちらも `Ok(())` |
| `c7_const_slot_overlapping_binding_slot_is_rejected` | 束縛 slot 0 と定数 slot 0、束縛 slot 1 と定数 slot 1、束縛 slot 0・1 と定数 slot 1 | すべて `C7` |
| 同上（対照） | 束縛 slot 0 と定数 slot 1 | `Ok(())` |

観測した文言の全体（コードの `format!` のとおり）は `C7: slot 5: constant slot is not declared` と `C7: slot 0: constant slot is passed more than once`。試験が照合するのは `Ok(())` と、`InvalidArgument` の variant・文言の先頭 `C7` まで。

実測: `cargo test -p fandhe-silicon-core --test execution_dispatch_check` は 22 passed / 0 failed。`c7_` で始まる関数は 3 から 5 になった。

| 段 | Issue |
| -- | ----- |
| 1/2 | #4751 |
| 2/2 | #4752 |

確かめた base は `c0fb390`。

## 完了の条件の確かめ（2/2）（TASK-424。以下は当時の base の記録）

2/2（#4752）で記録した。本リポで観測できる事実だけを書く（ポインタ: `docs/spec/05-tasks.md` の TASK-424）。GPU の実機なしで、末尾の base で実行した値。件数は実測。完了の条件の正は private spec 側の記録に従う（ポインタのみ）。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| G1 | 単体テスト | `cargo test -p fandhe-silicon-core --lib dispatch_check` | 20 passed / 0 failed / 0 ignored |
| G2 | 統合テスト | `cargo test -p fandhe-silicon-core --test execution_dispatch_check` | 22 passed / 0 failed / 0 ignored |
| G3 | 統合テストの関数の数 | `grep -c -E '^fn c7_' crates/core/tests/execution_dispatch_check.rs` | 5 |
| G4 | TASK-424 で実装を変えていない | 1/2 の PR 自身の差分（`b77e213` と親の間）の `crates/core/src` | 空 |
| G5 | feature の条件がない | feature なしの `cargo test -p fandhe-silicon-core`、`make public-api-check` | 全 passed、終了コード 0 |
| G6 | base の CI | `gh run list`（base の push の run、ID 39462928113） | 記録時点は in_progress。直前の commit `0f5507d` の run（ID 39461789062）は success |
| D | 品質ゲート | `make check`・`make verify`・`make deny`・`make deps-check` | すべて終了コード 0 |

検査と試験の対応（関数名）:

| 検査 | 試験 |
| ---- | ---- |
| C7 の consts の未宣言 | `c7_undeclared_slot_in_consts_is_rejected` |
| C7 の consts と bindings の重なり | `c7_const_slot_overlapping_binding_slot_is_rejected` |

試験が照合するのは `Ok(())` と、`InvalidArgument` の variant・文言の先頭 `C7` まで。観測した文言の全体は上の「定数の C7 の試験（1/2）」の節にある。

範囲の外: 文言の全体の照合（TASK-473）、配列を持つ宣言の数え方（TASK-422・TASK-1146）、`declared` 内の `slot` の重複の扱い（TASK-426）、背後実装の入口を通した確かめ（TASK-494・TASK-495）は本書の範囲の外。

### 再実行の契機

- `dispatch_check.rs`・`execution_dispatch_check.rs`・`execution.rs` の `OperandSpec`、`OperandBinding`／`OperandConstant` の形を変えたとき
- `docs/spec` の gitlink を進めたとき

確かめた base は `b77e2133f7eebb58c25d45f6271a782c4cd5543a`、`docs/spec` の gitlink は `f603cba40283866ca89338a66a85a9bde085a0d9`。

## 契約のエラー型への置き換え（1/2）（TASK-2951）

- 変えたもの: `validate_dispatch_operands` の戻り値を `Result<(), ContractError>` にした。暫定の型 `OperandCheckError` と `execution` からの再公開を外した。既存の試験は型の照合だけを `ContractError` に直した（単体 20・統合 22 のまま）
- 変えていないもの: 理由の文（英語）、先頭の検査名（`C4:`〜`C8:`）、判定の順
- 段: 1/2（#7323）が戻り値の置き換え。2/2（#7324）が戻り値の型を固定する公開テストと確かめ

## 完了の条件の確かめ（2/2）（TASK-2951。以下は当時の base の記録）

2/2（#7324）で記録した。本リポで観測できる事実だけを書く（ポインタ: `docs/spec/05-tasks.md` の TASK-2951）。GPU の実機なしで、末尾の base で実行した値。件数は実測。完了の条件の正は private spec 側の記録に従う（ポインタのみ）。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| H1 | 単体テスト | `cargo test -p fandhe-silicon-core --lib dispatch_check` | 20 passed / 0 failed / 0 ignored |
| H2 | 統合テスト | `cargo test -p fandhe-silicon-core --test execution_dispatch_check` | 25 passed / 0 failed / 0 ignored |
| H3 | 追加した関数の数 | `grep -c -E '^fn contract_error_' crates/core/tests/execution_dispatch_check.rs` | 3 |
| H4 | 暫定の型が残っていない | `git grep -n OperandCheckError -- crates` | 0 件 |
| H5 | 2/2 で実装を変えていない | 2/2 の差分の `crates/core/src` | 空 |
| H6 | feature の条件がない | feature なしの `cargo test -p fandhe-silicon-core`、`make public-api-check` | 全 passed、終了コード 0 |
| H7 | base の CI | `gh run list`（base の push の run、ID 39478558256） | 記録時点は in_progress。直前の commit `ec8779d` の run（ID 39478173287）も in_progress。その前の commit `7cc933c` の run（ID 39473457530）は success |
| D | 品質ゲート | `make check`・`make verify`・`make deny`・`make deps-check` | すべて終了コード 0 |

試験の関数名と確かめる振る舞い:

- `contract_error_return_type_is_pinned`。戻り値の型を `Result<(), ContractError>` に署名ごと固定する
- `contract_error_every_check_returns_invalid_argument`。C4〜C8 の拒否がどれも `ContractError::InvalidArgument` で、文言の先頭が `C4:`〜`C8:` であることを確かめる
- `contract_error_display_is_contract_type_display`。契約の型自身の `Display` の先頭が `invalid argument: ` であることを確かめる
- 受け付ける入力は従来どおり `Ok(())` を返す（`c4_`〜`c8_` で始まる既存の統合テスト）

試験が照合するのは `Ok(())` と、`ContractError::InvalidArgument` の variant・文言の先頭 `C4:`〜`C8:`（と `Display` の先頭 `invalid argument: `）まで。

範囲の外: 文言の全体の照合（TASK-473）、背後実装の入口・Metal の実機を通した確かめ（TASK-494・TASK-495）、配列を持つ宣言の数え方（TASK-422・TASK-1146）は本書の範囲の外。

### 再実行の契機

- `dispatch_check.rs`・`execution_dispatch_check.rs`・`error.rs` の `ContractError`（`InvalidArgument`・`Display`）を変えたとき
- `docs/spec` の gitlink を進めたとき

確かめた base は `e0f6276655c0fb10cee88b9ad9113f5a6d609a7d`、`docs/spec` の gitlink は `f603cba40283866ca89338a66a85a9bde085a0d9`。

## C7 の定数の文言と alignment の値の試験（TASK-476）

TASK-476 の作業。実装（`crates/core/src`）は変えず、統合テストを 2 件足した。照合の結果と完了の条件の正は private spec 側の記録に従う（ポインタのみ）。

| 試験 | 入力 | 結果 |
| ---- | ---- | ---- |
| `c7_const_rejection_messages_name_constant_slot` | 定数 slot 5（未宣言。束縛なし／束縛 slot 0） | `InvalidArgument("C7: slot 5: constant slot is not declared")` |
| 同上 | 束縛 slot 0 と定数 slot 0、束縛 slot 1 と定数 slot 1 | `InvalidArgument("C7: slot N: constant slot is passed more than once")` |
| 同上（対照） | 束縛 slot 5（未宣言）、束縛 slot 0 の 2 回 | 先頭 `C7:` で `constant` を含まない |
| `c5_nonzero_alignment_other_than_16_checks_multiples` | alignment 4・8・64 × offset 0・4・16・1,000・2,000 | 4 は全部通る。8 は offset 4 だけ `C5`。64 は offset 0 だけ通る |

- 文言は文字列の全体を `assert_eq!` で照合する。C5 は先頭の `C5` を照合し、期待はリテラルの表（剰余の式を使わない）
- alignment 0・16 は TASK-423・TASK-425 の試験が持つ
- 束縛の側の文言の全体は TASK-473 の範囲で、ここでは照合しない
- 確かめ方: `cargo test -p fandhe-silicon-core --test execution_dispatch_check`（27 passed）、`cargo test -p fandhe-silicon-core --lib dispatch_check`（20 passed）
- 確かめた base: `2b742a2`。`git diff origin/main -- crates/core/src` は空

関連: dispatch の検査の入力の組は [dispatch-check-inputs.md](dispatch-check-inputs.md)（TASK-2944）。
