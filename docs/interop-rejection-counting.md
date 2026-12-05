# 同一 GPU の拒否の後の共有の操作の計数（TASK-753）の所在と本リポの現状

TASK-753 の作業の所在と、本リポの現状の事実を置く。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-753。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 |
| ---- | ---- |
| ファイル | `crates/core/tests/interop_rejection_no_calls.rs` |
| `[[test]]` | `crates/core/Cargo.toml` の `interop_rejection_no_calls`。`required-features = ["ext-interop"]` |
| スタブ | このファイルの中だけにあり、公開 API ではない。`ExternalInterop` の 8 操作を数える |
| device | 触れない。`#[ignore]` なし。どの OS でも流れる |
| 製品のコード | 変えていない。外部依存・unsafe の追加なし |

## 試験（1/3）

| 試験 | 入力 | 照らす値 |
| ---- | ---- | -------- |
| `a_mismatch_rejection_calls_none_of_the_eight_operations` | export 元と取り込み先で `device_uuid` の 1 バイトが違う組を 4 つの入口へ | 4 つとも `DeviceIdentityMismatch { reason: Mismatch }`、8 操作の計数が全部 0 |
| `an_undeterminable_target_rejection_calls_none_of_the_eight_operations` | 取り込み先が `None`（export 元は `Some`） | 4 つとも `Undeterminable`、全部 0 |
| `an_undeterminable_source_rejection_calls_none_of_the_eight_operations` | export 元が `None`（取り込み先は `Some`） | 4 つとも `Undeterminable`、全部 0 |
| `a_match_calls_only_the_import_of_its_own_entry` | 同じ識別子の組を、入口ごとに新しいスタブで 1 つずつ | 自分の取り込みだけが 1 回、ほかの 7 操作は 0 回 |

## 試験（2/3）

スタブは `MemoryOps` の全メソッドも数える（`memory_total()` が呼び出しの合計を返す）。

| 試験 | 入力 | 照らす値 |
| ---- | ---- | -------- |
| `a_rejection_does_not_switch_to_the_copy_path` | 試験（1/3）の拒否の 3 通りを、通りごとに新しいスタブで 4 つの入口へ | 4 つとも拒否の `Err`、8 操作の計数が全部 0、`MemoryOps` の呼び出しの合計が 0 |
| `a_match_does_not_use_the_copy_path` | 同じ識別子の組を 1 つのスタブで 4 つの入口へ | 呼ばれるのは入口ごとの取り込み 1 回だけ、`MemoryOps` の呼び出しの合計が 0 |

## 確かめ方

```bash
cargo test -p fandhe-silicon-core --features ext-interop --test interop_rejection_no_calls
cargo clippy -p fandhe-silicon-core --all-targets --features ext-interop -- -D warnings
```
