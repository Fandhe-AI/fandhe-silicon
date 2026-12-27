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
- 解決を含む投入でも、`poll_device`・`wait_device` は解決先を確かめた状態にしない。`wait_device` が `Ok` を返した後も、その投入の印で `poll`・`poll_ex` の `Complete` か `wait_blocking` の `Ok` を受けるまで、解決先は拒まれる。回収の済んだ投入でも、後から呼べば確かめた状態になる（試験は `tests/backend_cuda_query_set.rs` の `device_wide_calls_leave_the_destination_unconfirmed`。`#[ignore]`）
- 積んだ読み戻しの転送は、`wait_blocking` と同じく期限が `None` のときだけ完了を待って配る

## 試験

`crates/contract/src/backend_cuda.rs` の `unfinished_sequences_lists_the_table_the_marks_and_the_due_writes_in_order` と、`#[ignore]` の `device_wide_device_tests` の 10 本。

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda --lib unfinished_sequences
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,fault-injection --lib device_wide_device_tests -- --ignored
```

## device 全体の完了の確かめと待ちの確かめ（TASK-1892 の 2/2）

1/2 が足したものを引いた出力を置く。時点のコミットは `30b4b2c1173879c168275b652a340a32cfedbee3` で、1/2 の squash（`8ae3d646`）を祖先に持つ。

### 宣言の所在

```sh
git grep -n -E 'fn (poll_device|wait_device|unfinished_sequences|unfinished_tokens)\(' 30b4b2c1 -- crates/contract/src/backend_cuda.rs
```

```text
30b4b2c1:crates/contract/src/backend_cuda.rs:3235:    fn unfinished_sequences(&self) -> Vec<u64> {
30b4b2c1:crates/contract/src/backend_cuda.rs:5625:    fn unfinished_tokens(&self) -> Vec<SubmitToken> {
30b4b2c1:crates/contract/src/backend_cuda.rs:7877:    fn poll_device(&self) -> CompletionStateEx {
30b4b2c1:crates/contract/src/backend_cuda.rs:7904:    fn wait_device(&self, timeout: Option<std::time::Duration>) -> Result<(), ContractError> {
```

### 試験の結果

Linux で流した。`test result` の行は `finished` の後の時間を省く。

```sh
cargo test -p fandhe-silicon-contract --no-default-features --features backend-cuda,native-blocking-wait,fault-injection --lib unfinished_sequences
```

```text
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 836 filtered out; finished
```

```sh
cargo test -p fandhe-silicon-contract --no-default-features --features backend-cuda,native-blocking-wait,fault-injection --lib device_wide_device_tests
```

```text
test result: ok. 0 passed; 0 failed; 10 ignored; 0 measured; 827 filtered out; finished
```

### 1/2 の差の範囲

```sh
git diff --name-only 8ae3d646^ 8ae3d646
```

```text
README.md
crates/contract/src/backend_cuda.rs
docs/cuda-buffer-destroy.md
docs/cuda-device-wide-wait.md
docs/cuda-download-async-completion.md
docs/cuda-download-async.md
docs/repo-structure/docs-cuda-vulkan.md
```

### CI の run

main への push の run `51980968790`。head（`cb4ed49f`）は 1/2 の squash を祖先に持つ（`git merge-base --is-ancestor 8ae3d646 cb4ed49f` が終了コード 0）。

```sh
gh run view 51980968790 --json conclusion,headSha
```

```text
{"conclusion":"success","headSha":"cb4ed49fbb012eecfb074709486299d4c3c4ba06"}
```

### 流していない試験

`#[ignore]` の 10 本（`device_wide_device_tests`）は、この節では流していない。
