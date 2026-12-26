# CUDA の device 全体の完了の確かめと待ち（TASK-1892）

投入ごとの待ちは [cuda-wait-blocking](cuda-wait-blocking.md)。private spec 側の記録に従う（ポインタのみ）。

## 所在と値

`impl Device for CudaDevice`（`crates/contract/src/backend_cuda.rs`）が `poll_device` と、feature `native-blocking-wait` のビルドで `wait_device` を上書きする。集め方と待つ順は共通の `fold_device_poll`・`wait_each`（`crates/core/src/execution/device_wide.rs`）。

対象は、呼んだ時点で投入済みの表に残る番号、待ちの失敗の印の付いた番号、解決の書き込みが残る番号（`Submissions::unfinished_sequences`）。写すのは回収より先で、写した後の投入は入らない。待つ間は錠を持たない。

| 状態 | `poll_device` | `wait_device` |
| ---- | ------------- | ------------- |
| ロスト済み | `Lost` | 呼んだ時点の世代の `DeviceLost`（待たない） |
| 対象が無い | `Complete` | `Ok` |
| 未完了がある | `Pending` | 完了まで待つ。期限を過ぎれば `Timeout`（`Duration::ZERO` でも 1 回は確かめる） |
| 待ちの失敗の印の付いた投入がある | 未完了が無ければ `Lost`。印の残る間は同じ | 残りを待った後に、番号の最も小さい失敗の値 |
| この呼び出しの回収で失敗が分かった投入がある | 未完了が無ければ `Lost` | `wait_blocking` と同じ失敗の値 |
| 失敗が先に回収されている | 値に出ない | 値に出ない |

- 対象が無いときも、登録済みの完了の callback を 1 回駆動する
- 積んだ読み戻しの転送は、`wait_blocking` と同じく期限が `None` のときだけ完了を待って配る

## 試験

`crates/contract/src/backend_cuda.rs` の `unfinished_sequences_lists_the_table_the_marks_and_the_due_writes_in_order` と、`#[ignore]` の `device_wide_device_tests` の 10 本。

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda --lib unfinished_sequences
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,fault-injection --lib device_wide_device_tests -- --ignored
```
