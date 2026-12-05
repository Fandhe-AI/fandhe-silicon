# Metal の背後実装の投入状態と資源の寿命（TASK-321）の所在と本リポの現状

TASK-321 の作業のうち、Metal の背後実装で、門で止めた投入に使ったバッファの解放の保留が待ちの `Timeout` と `poll_ex` の後も続くことと、dispatch を記録した記録先を投入せずに捨てたときの投入の回数と開いている記録先の数を照らす試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-321。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装のファイル | `crates/contract/src/backend_metal.rs` | 同左 |
| 門と解放の保留 | [metal-fault-gate](metal-fault-gate.md) | 同左 |
| `wait_blocking` | [metal-wait-blocking](metal-wait-blocking.md) | 同左 |
| 解放の保留の数 | [metal-release-backlog](metal-release-backlog.md) | 同左 |
| 同じ形の CUDA の試験 | [cuda-submission-state](cuda-submission-state.md) | 同左 |

製品のコードの変更は無い。足したのは試験だけで、unsafe・依存・公開 API の追加は無い。

## 投入状態と資源の寿命の device の要る試験

どの試験も Metal の device に触るので `#[ignore = "touches the Metal device; run only in a dedicated device session"]` を付け、通常の確認では走らず `ignored` になる。dispatch を含む投入は `DISPATCH_EXECUTION_ENABLED`（`cfg!(test)`）が真のときだけ受けるので、試験は lib の中の `imp::submission_state_device_tests` に置く。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `a_timeout_keeps_the_freed_source_of_a_gated_copy_held` | 門を仕込んでコピーを投入し、元を `free` してから、期限 100 ms の `wait_blocking`・`poll_ex`・`open_gate` を呼び、門を開けた後は期限 5 秒で `poll` を回す | `free` の後の `pending_release_count` は `Some(1)`。`wait_blocking` は 100 ms 以上待って `Err(Timeout)` で、その後も `Some(1)`。`poll_ex` は `Pending` で、その後も `Some(1)`。ここまでが門を仕込む前の時刻から `GATE_EXPIRY` の半分より前。門を開けた後の `poll` は `Pending` か `Complete` で、保留が `Some(0)` になるまで回すと `Complete` を返し、コピーの先は元の内容 |
| `dropping_an_encoder_with_a_recorded_dispatch_submits_and_runs_nothing` | 4 語に定数を書く dispatch を記録した記録先を投入せずに捨て、空の投入を待ち、同じ dispatch を記録した別の記録先を投入して待つ | 開いている記録先の数は作成の前 0、記録の後 1、捨てた後 0。記録の後と捨てた後の空の投入の後は出力が 0 のまま。捨てた後の投入の回数は前と同じで、`pending_release_count` は `Some(0)`。別の記録先の投入の後は出力が定数になり、投入の回数は前より 2 多い |

| 項目 | 値 |
| ---- | -- |
| 置き場 | `crates/contract/src/backend_metal.rs` の `imp::submission_state_device_tests` |
| cfg・feature | 1 本目は `test`・`native-blocking-wait`・`fault-injection`。2 本目は `test`・`native-blocking-wait` |

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait,fault-injection --lib backend_metal::imp::submission_state_device_tests -- --ignored
```

device のある macOS で 2 件を流す。macOS で `-- --ignored` を付けないと 2 件が `ignored` になる。`imp` は macOS のビルドだけなので、macOS 以外のビルドでは 0 件。
