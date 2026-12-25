# Metal の定数の上限と合計の検査（TASK-431）の所在と本リポの現状

TASK-431 の作業のうち、Metal の背後実装が dispatch の記録の前に定数の長さの合計を照らす部分の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-431。ポインタのみ）。private spec 側の記録に従う（ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 合計の上限 | 非公開の純粋な関数 `max_constant_total_bytes`。4096 を返し、device・Apple の family の取得の可否に依らない | `grep -n 'fn max_constant_total_bytes' crates/contract/src/backend_metal.rs` |
| 合計の検査 | 非公開の純粋な関数 `check_constant_total`。`checked_add` で数え、`check_dispatch_args` の定数の 1 件ごとの検査の後に呼ぶ | `grep -n 'fn check_constant_total' crates/contract/src/backend_metal.rs` |
| 1 件ごとの上限 | 既存の `MAX_CONSTANT_BYTES`（4096）。合計の検査より先に当たる | `grep -n 'MAX_CONSTANT_BYTES' crates/contract/src/backend_metal.rs` |
| 長さの整列の検査 | `dispatch_ex` が、`check_dispatch_args` の前に共通の `validate_constant_alignment` を呼ぶ | `grep -n 'validate_constant_alignment' crates/contract/src/backend_metal.rs` |
| Linux の試験の module | `constant_total_tests`（どの OS でも流れる） | `grep -n 'mod constant_total_tests' crates/contract/src/backend_metal.rs` |
| device の要る試験 | `imp::constant_device_tests` の `#[ignore]` 付きの 5 本 | `grep -n 'mod constant_device_tests' crates/contract/src/backend_metal.rs` |

## 振る舞い

- 拒否は `ContractError::InvalidArgument` で、記録の前に返す。拒んだ呼び出しは記録先の記録を変えない。
- 合計が上限（含む）を超えると、合計と上限の数を含む `constants total {合計} bytes exceeds the limit of {上限} bytes`（CUDA の背後実装の同じ検査の文と同じ形）。合計が `usize` をあふれると `constants total overflows`。
- 長さが 4 の倍数でない定数が 1 件でもあれば、最初の 1 件の `constant slot N has {長さ} bytes, which is not a multiple of 4`（ほかの引数の値の検査より先）。
- 1 件が空なら `constant slot N is empty`、1 件が上限を超えれば `constant slot N exceeds the maximum length`（どちらも合計より先）。
- 4 バイトのバッファに offset 1000 を渡す束縛は、`dispatch_ex` では `binding slot 0 offset exceeds the buffer length`、`dispatch_checked` では宣言の C4 の文で拒む。

## 試験

device に触らない `constant_total_tests`（5 件）。

```text
cargo test -p fandhe-silicon-contract --features backend-metal --lib constant_total_tests
```

| 試験 | 入力と期待 |
| ---- | ---------- |
| `the_total_limit_is_4096` | 上限は 4096 |
| `total_passes_at_the_limit_and_rejects_one_more` | 合計がちょうど 4096 は通り、1 バイト超えると合計の文で拒む |
| `a_single_constant_over_the_limit_keeps_the_per_constant_message` | 1 件の超過と空は 1 件ごとの文のまま |
| `total_overflow_is_rejected_with_its_own_message` | `usize` のあふれは別の文で拒む |
| `a_binding_offset_past_the_buffer_is_rejected` | offset がバッファの長さを超える束縛を拒む |

device の要る試験（`constant_device_tests`・5 本。どれも `#[ignore = "touches the Metal device; run only in a dedicated device session"]` 付き）。

| 試験 | 期待 |
| ---- | ---- |
| `constants_passed_out_of_slot_order_reach_their_own_slots` | slot の昇順と違う順で渡した 3 つの定数が slot ごとに届く |
| `an_empty_constant_is_rejected_without_recording` | 空の定数は拒まれ、記録されない。直した入力は同じ記録先に記録できる |
| `a_constant_that_is_not_a_multiple_of_four_is_rejected_without_recording` | 長さ 2・5・6 の定数は、最初の 1 件の文で拒まれ、記録されない。`dispatch_checked` は宣言を通る 2 バイトの定数を同じ文で拒む。直した入力は同じ記録先に記録できる |
| `constants_whose_total_exceeds_the_limit_are_rejected_without_recording` | 1 件ずつは上限以下で合計が上限を超える定数は、合計の文で拒まれ、記録されない。直した入力は同じ記録先に記録できる |
| `a_binding_offset_past_the_buffer_is_rejected_by_both_entries` | `dispatch_ex` と `dispatch_checked` が別の文で拒み、記録されない |

device の要る試験は `DISPATCH_EXECUTION_ENABLED` により試験のビルドでだけ投入できるため、専用の device の回で流す。
