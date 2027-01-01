# Vulkan の背後実装の模擬のロスト

TASK-2933 の作業のうち、Vulkan の背後実装の世代の読み方の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-2933。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装 | `crates/contract/src/backend_vulkan.rs` の 1 ファイル | ファイルを開く |
| cfg | feature `backend-vulkan` かつ `not(target_arch = "wasm32")`。Apple の target では `backend-vulkan-portability` も要る（[vulkan-apple-build](vulkan-apple-build.md)） | `crates/contract/src/lib.rs` |
| 非公開の関数 | `VulkanDevice::current_generation` | `git grep -n "fn current_generation" -- crates/contract/src/backend_vulkan.rs` |

## 世代の読み方（1/4）

世代は `AtomicU64` の欄で、`current_generation` が `Acquire` で読む。欄を直接読むのはこの関数だけで、各操作は 1 回だけ読んだ値で照らし、払い出す。

| 操作 | 読む時点 | 読んだ値を使う所 |
| ---- | -------- | ---------------- |
| `allocate` | バッファの表の錠を取った後 | バッファの表の項目の払い出しの世代と、`BufferHandle` の世代 |
| `upload`・`download_*`（`entry_mut`） | ハンドルの世代を照らす時点 | ハンドルの世代との照らし |
| `submit` | 投入済みの表の錠を取った直後 | `submit_empty` の失敗の値の世代（`DeviceLost { generation }`）と `SubmitToken` の世代 |
| `submit_many` | 投入済みの表の錠を取った直後 | `after` の持ち主の照らし、`submit_empty` の失敗の値の世代、`SubmitToken` の世代 |
| `poll` | 印の持ち主を照らす時点 | 印の持ち主の照らし |
| `Device::generation`・`Debug` | その呼び出しの時点 | 返す値・表示する値 |
| `free` | 読まない | バッファの表の項目の払い出しの世代とハンドルの世代の照らし |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan
```

## 模擬のロスト（2/4）

`backend-vulkan` と `fault-injection` の両方を付けたビルドで、`Device::fault_hooks()` が `Some` を返し、`simulate_device_lost` と `DeviceLostNotify::set_lost_callback` が使える。

### 所在

| 項目 | 事実 |
| ---- | ---- |
| 状態の型 | `LostState`（記録した理由と通知先を `Mutex` の中に持つ。device に触らない） |
| 源が尽きたことを表す型 | `GenerationExhausted` |
| `fault_hooks` | `impl Device for VulkanDevice` の中で `Some(self)` を返す |
| `FaultHooks` の実装 | `impl FaultHooks for VulkanDevice` |
| `DeviceLostNotify` の実装 | `impl DeviceLostNotify for VulkanDevice` |
| 試験の module | `lost_state_tests`（Vulkan の API を呼ばず、`#[ignore]` を付けない） |

### `simulate_device_lost` の動き

| 呼び出し | 結果 |
| -------- | ---- |
| 1 回目 | 理由を記録し、世代を源から取り直して書き、登録してある通知先を錠を放してから 1 回呼ぶ。`Ok(())` |
| 2 回目以降 | 何も変えない。`Ok(())` |
| 世代の源が尽きているとき | 理由・世代・通知先を変えない。`BackendFailure`（op は `simulate_device_lost`） |

### 通知先の登録の動き

- 後の登録が前の登録を置き換える
- ロストの後の登録は保持するだけで、呼ばない
- 通知先は錠を放してから呼ぶので、通知先の中から同じ状態の理由を読んでも詰まらない

### 単体試験

| 試験 | 照らす値 |
| ---- | -------- |
| `the_first_loss_takes_the_generation_and_calls_once` | 世代 1・源 5 の 1 回目は `Ok(true)`、世代 5・源 6・理由 `Unknown`・受けた列 `[Unknown]`。続く 2 回目は `Ok(false)` で、世代 5・源 6・理由 `Unknown`・列 `[Unknown]` のまま |
| `an_exhausted_source_leaves_the_state_unchanged` | 源が `u64::MAX` のとき `Err(GenerationExhausted)`、世代 1・源 `u64::MAX`・理由 `None`・呼ばれた回数 0 |
| `a_later_registration_replaces_the_earlier_one` | A・B の順に登録して `Destroyed` で失う。A は空、B は `[Destroyed]` |
| `a_callback_registered_after_the_loss_is_not_called` | 通知先なしの 1 回目は `Ok(true)`。後から登録した C は、2 回目の `Ok(false)` の後も空 |
| `the_callback_runs_after_the_lock_is_released` | 通知先の中で読んだ理由の列が `[Some(ValidationError("simulated"))]` |

### 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection --lib backend_vulkan
```

## device の要る試験（3/4）

module `lost_device_tests` は feature `fault-injection` を付けたときだけコンパイルされる。どれも device が要る試験として無視の印を付けてあり、`ComputeOnly`・`ProductIndependent` の device を開く。口は `fandhe_silicon_core::fault::inject(device.fault_hooks(), HookFault::DeviceLost(..))` から呼ぶ。

| 試験 | 照らす値 |
| ---- | -------- |
| `a_simulated_loss_advances_the_generation_and_notifies_once_per_reason` | 理由 `Destroyed`・`Unknown`・`ValidationError("simulated")` ごとに新しい device を開き、通知先を登録する。1 回目は `Ok(())` で、`generation()` が前より大きく、受けた列がその理由 1 つだけ。別の理由の 2 回目も `Ok(())` で、`generation()` は 1 回目の後の値のまま、受けた列も変わらない |
| `free_after_a_simulated_loss_releases_a_buffer_allocated_before_it_once` | ロストの前に確保したバッファの表の件数は 1。ロストの後の `free` で 0。同じ値で作り直したハンドルの `free` の後も 0 |
| `poll_reports_lost_for_a_token_submitted_before_a_simulated_loss` | 投入した印を `poll` で `Complete` まで待つ（上限 30 秒）。ロストの後の同じ印の `poll` は `Lost` |

### 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection --lib backend_vulkan::lost_device_tests -- --ignored
```

device の無い環境で `--ignored` を付けずに流すと、`0 passed; 0 failed; 3 ignored` と数えられる。

## 完了の条件の確かめ（4/4）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-2933。ポインタのみ）。

時点のコミット: `822c359c`

`docs/spec` の gitlink: `63d91e189356fd75dee8b20811f8ba563bee4ce1`

| # | 確かめ | コマンド | 結果 |
| - | ------ | -------- | ---- |
| 1 | 試験の宣言の数 | `grep -c` で `crates/contract/src/backend_vulkan.rs` の行頭の `#[test]`・`#[ignore` を数える | 72・13 |
| 2 | 試験の名前 | `git grep -n -E 'fn (<8 本の名前>)\(' -- crates/contract/src/backend_vulkan.rs` | `lost_state_tests` 5 本・`lost_device_tests` 3 本の 8 行 |
| 3 | `impl FaultHooks for VulkanDevice`・`impl DeviceLostNotify for VulkanDevice`・`fn fault_hooks` の所在 | `git grep -n -E 'impl FaultHooks for VulkanDevice\|impl DeviceLostNotify for VulkanDevice\|fn fault_hooks' -- crates/contract/src/backend_vulkan.rs` | 1581・1598・1574 行目 |
| 4 | 単体試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection --lib backend_vulkan` | 58 passed; 0 failed; 7 ignored、終了コード 0 |
| 5 | `lost_device_tests` の宣言 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection --lib backend_vulkan::lost_device_tests` | 0 passed; 0 failed; 3 ignored、終了コード 0 |
| 6 | 個数テスト | `cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count` | 1 passed、終了コード 0 |
| 7 | 依存と crates の差 | `git diff --stat bd590ff2^ 822c359c -- Cargo.lock deps-approved.toml crates/core \| wc -l` | 0 |
| 8 | CI | `gh run view 46353526396 --json conclusion,headSha,jobs` | conclusion は `success`、headSha は `822c359cf32e5ade1e189ded9ea6f7a8c3e6c649`。`make verify (fmt + clippy + test)`・`make verify + build-profiles (macos-latest)`・`make deny (cargo-deny)` は `success` |

### 出力

```text
$ grep -c '^[[:space:]]*#\[test\]' crates/contract/src/backend_vulkan.rs
72
$ grep -c '^[[:space:]]*#\[ignore' crates/contract/src/backend_vulkan.rs
13
```

```text
$ git grep -n -E 'fn (the_first_loss_takes_the_generation_and_calls_once|an_exhausted_source_leaves_the_state_unchanged|a_later_registration_replaces_the_earlier_one|a_callback_registered_after_the_loss_is_not_called|the_callback_runs_after_the_lock_is_released|a_simulated_loss_advances_the_generation_and_notifies_once_per_reason|free_after_a_simulated_loss_releases_a_buffer_allocated_before_it_once|poll_reports_lost_for_a_token_submitted_before_a_simulated_loss)\(' -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:3784:    fn the_first_loss_takes_the_generation_and_calls_once() {
crates/contract/src/backend_vulkan.rs:3809:    fn an_exhausted_source_leaves_the_state_unchanged() {
crates/contract/src/backend_vulkan.rs:3826:    fn a_later_registration_replaces_the_earlier_one() {
crates/contract/src/backend_vulkan.rs:3843:    fn a_callback_registered_after_the_loss_is_not_called() {
crates/contract/src/backend_vulkan.rs:3861:    fn the_callback_runs_after_the_lock_is_released() {
crates/contract/src/backend_vulkan.rs:3942:    fn a_simulated_loss_advances_the_generation_and_notifies_once_per_reason() {
crates/contract/src/backend_vulkan.rs:3975:    fn free_after_a_simulated_loss_releases_a_buffer_allocated_before_it_once() {
crates/contract/src/backend_vulkan.rs:4002:    fn poll_reports_lost_for_a_token_submitted_before_a_simulated_loss() {
```

```text
$ git grep -n -E 'impl FaultHooks for VulkanDevice|impl DeviceLostNotify for VulkanDevice|fn fault_hooks' -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:1574:    fn fault_hooks(&self) -> Option<&dyn FaultHooks> {
crates/contract/src/backend_vulkan.rs:1581:impl FaultHooks for VulkanDevice {
crates/contract/src/backend_vulkan.rs:1598:impl DeviceLostNotify for VulkanDevice {
```

```text
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection --lib backend_vulkan
running 65 tests
test result: ok. 58 passed; 0 failed; 7 ignored; 0 measured; 13 filtered out
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection --lib backend_vulkan::lost_device_tests
running 3 tests
test result: ok. 0 passed; 0 failed; 3 ignored; 0 measured; 75 filtered out
$ cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

```text
$ git diff --stat bd590ff2^ 822c359c -- Cargo.lock deps-approved.toml crates/core | wc -l
0
```

## 今の値の補い（base 3ae802a）

記録時点の表と既存の節は書き換えない。

- 「世代の読み方（1/4）」の表の `allocate`・`upload`・`download_*`・`submit`・`submit_many`・`poll` は、ロストの照らしを通る（`poll` は `is_lost`、ほかは `check_not_lost`）。`check_not_lost` は `current_generation` を読み、その値はロスト済みのときに返す `DeviceLost` にだけ使う。所在と試験は [vulkan-device-lost](vulkan-device-lost.md)
- 「device の要る試験（3/4）」の `free` はロストの照らしを持たない。ロストの前の印の `poll` は `Lost` を返す
- 確かめ方: `grep -n 'check_not_lost()' crates/contract/src/backend_vulkan.rs`（9 行）、`grep -n 'fn check_not_lost' crates/contract/src/backend_vulkan.rs`（1 行）

## 今の値の補い（base 8da468ea）

記録時点の表と既存の節は書き換えない。

- 「模擬のロスト（2/4）」の状態の型 `LostState` と `GenerationExhausted` は、feature `fault-injection` の無いビルドにもあり、実際のロストの検出（[vulkan-device-loss-detection](vulkan-device-loss-detection.md)）と共有する。`simulate_device_lost` の振る舞いは変わらない。`fault_hooks` と `DeviceLostNotify` は `fault-injection` の下のまま
- 「今の値の補い（base 3ae802a）」の節の `poll` は、`is_lost` でなく `check_not_lost` を通る。同じ節の確かめ方の `grep -n 'check_not_lost()' crates/contract/src/backend_vulkan.rs` の行数は 11
