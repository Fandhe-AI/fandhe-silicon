# CUDA の背後実装の明示の破棄と模擬のロストの通知の理由（TASK-293）の所在と本リポの現状

TASK-293 の作業のうち、CUDA の背後実装の明示の破棄と理由を指定した模擬のロストで通知に届く理由の試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-293。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装のファイル | `crates/contract/src/backend_cuda.rs` | 同左 |
| ロストの後の操作の拒否 | [cuda-device-lost](cuda-device-lost.md) | 同左 |
| 模擬のロストの理由と世代 | [cuda-simulated-device-lost](cuda-simulated-device-lost.md) | 同左 |
| 明示の破棄と `Drop` | [cuda-device-drop](cuda-device-drop.md) | 同左 |
| ハンドルの検証 | [cuda-handle-check](cuda-handle-check.md) | 同左 |
| ロストの後のパイプラインの生成と検証の報告の受け口 | [cuda-lost-pipeline](cuda-lost-pipeline.md) | 同左 |

## 通知の理由の device の要る試験（1/2）

どの試験も CUDA の device に触るので `#[ignore]` を付け、通常の確認では走らず `ignored` になる。どの試験も本体を別のスレッドで流し、30 秒以内に終わらなければ失敗とする。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `destroy_notifies_destroyed_once_after_the_gated_completion_callback` | 具体型の device の `set_lost_callback`・`set_validation_callback`・`arm_gate`・`submit`・`poll`・`on_complete` と、`Box<dyn Device>` の `destroy` | 門で止めた投入の `poll` が `Pending` で、`on_complete` の登録の時点では何も受けていない。`destroy` の後に受けた列は、完了の callback の `Lost`、ロストの通知の `Destroyed` の 2 件をこの順で持ち、検証の報告の受け口の値は無い |
| `a_simulated_validation_error_loss_reaches_only_the_lost_callback` | 具体型の device の `set_lost_callback`・`set_validation_callback`・`fault_hooks` | 理由に `ValidationError("injected")` を指定した模擬のロストで世代が進み、続けて理由に `Unknown` を指定した模擬のロストでは世代が変わらない。受けた列はロストの通知の `ValidationError("injected")` の 1 件だけで、届けた報告の数と届けなかった報告の数は 0 |

| 置き場 | cfg・feature |
| ------ | ------------ |
| `crates/contract/src/backend_cuda.rs` の `lost_reason_device_tests` | `test`・`fault-injection` |

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --lib backend_cuda::lost_reason_device_tests
```

2 件が `ignored` になる。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/2 | 明示の破棄と理由を指定した模擬のロストの通知の device の要る試験を足す | #4166 |
