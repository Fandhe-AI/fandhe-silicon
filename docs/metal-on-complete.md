# Metal の背後実装の完了の通知と検証の報告の受け口（TASK-595）の所在と本リポの現状

TASK-595 の作業のうち、所在と本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-595。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装 | `crates/contract/src/backend_metal.rs` の `impl ValidationIntake for MetalDevice` | 同ファイル |
| 欄 | 同ファイルの `MetalDevice` の `validation` | 同ファイル |
| 型の試験 | 同ファイルの `validation_intake_tests` | 下の「確かめ方」 |
| device の試験 | 同ファイルの `device_tests` の `the_validation_callback_is_not_called_by_normal_operations` | 下の「確かめ方」 |

## 検証の報告の受け口の登録（1/3）

| 操作 | 置き場 | 動き |
| ---- | ------ | ---- |
| `set_validation_callback` | `MetalDevice` の `ValidationIntake` の実装 | 登録を受け付ける |
| 登録の保持 | 欄 `validation`（`ValidationReporter`） | 登録済みなら置き換えて保持する |
| 報告 | なし | この背後実装からは呼ばれない |
| `Box<dyn Device>` からの登録 | `Device` の口には無い | 具体型 `MetalDevice` からだけ届く |

| 試験 | 照らす値 |
| ---- | -------- |
| `the_metal_device_takes_a_validation_callback`（device に触らない） | `MetalDevice` が `ValidationIntake` を実装していること（型で照らす） |
| `the_validation_callback_is_not_called_by_normal_operations`（device の要る） | 登録した関数のあとに確保・書き込み・投入・`poll`・`on_complete`・解放を呼んでも、関数は呼ばれず、`delivered_count` と `undelivered_count` は 0。登録し直しても同じ |

device の要る試験の `#[ignore]` は `touches the Metal device; run only in a dedicated device session`。

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal --lib validation_intake_tests
cargo test -p fandhe-silicon-contract --features backend-metal --lib the_validation_callback_is_not_called_by_normal_operations -- --ignored
```

## ロストの後の on_complete の device の要る試験（2/3）

公開の `Device`（`Box<dyn Device>`）と差し込みの口だけで、模擬のロストの前後の `on_complete` の通知を照らす。

| 項目 | 事実 |
| ---- | ---- |
| ファイル | `crates/contract/tests/backend_metal_device_lost.rs` |
| 有効になる条件 | `#![cfg(target_os = "macos")]`。`[[test]]` の `required-features` は `backend-metal`・`native-blocking-wait`・`fault-injection` |
| `#[ignore]` | `touches the Metal device; run only in a dedicated device session` |
| 件数 | 既存の 2 本と足した 3 本で 5 本 |

| 試験 | 照らす値 |
| ---- | -------- |
| `on_complete_after_the_loss_calls_lost_once_at_once` | ロストの後に、完了済みの印と門で止まった印のそれぞれへ登録した callback が、`on_complete` から戻った時点でどちらも `[Lost]`。その後の `poll` はどちらも `Lost`。門を開けて `poll` し直しても、どちらの列も `[Lost]` のまま |
| `a_callback_that_got_complete_before_the_loss_is_not_called_again` | 登録の時点で列は `[Complete]`。ロストの後も `[Complete]` のまま。`poll` は `Lost`。ロストの後の `submit` は `DeviceLost`。その後も列は `[Complete]` のまま |
| `a_gated_pending_callback_gets_lost_once_through_the_public_device` | 門を差し込んでからロストの戻りまでが 400 ms 未満（超えると失敗）。門を開けた後の `poll` は `Lost`。その後の列はちょうど `[Lost]` |

3 本目は `metal-lost-on-complete: armed_to_loss_ms=<n>` の 1 行を標準出力に出す。

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait,fault-injection --test backend_metal_device_lost -- --ignored --nocapture
cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait,fault-injection --test backend_metal_device_lost
```

1 つ目のコマンドは `--nocapture` で `metal-lost-on-complete:` の行が出る。2 つ目の `--ignored` を付けない流しでは、5 件が `ignored` と数えられる。
