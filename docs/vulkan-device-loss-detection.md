# Vulkan の背後実装の実際のデバイスロストの検出（TASK-193）の所在と本リポの現状

TASK-193 の作業のうち、Vulkan の背後実装の実際のデバイスロストの検出の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-193。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装のファイル | `crates/contract/src/backend_vulkan.rs` | 同左 |
| ロストとして扱う結果コード | `is_device_loss`。`VK_ERROR_DEVICE_LOST` だけが真 | `grep -n 'fn is_device_loss' crates/contract/src/backend_vulkan.rs` |
| 印を立てる所 | `VulkanDevice::note_loss`。`classify`（`vkGetFenceStatus` の結果）、`submit_recorded` の失敗の値（`vkQueueSubmit` の結果）、`observe_wait`（`vkWaitForFences` の結果）から呼ぶ | `grep -n 'fn note_loss\|self.note_loss(' crates/contract/src/backend_vulkan.rs` |
| 未回収の投入の fence の状態の取得 | `VulkanDevice::observe_pending`。投入済みの表の錠が空いていれば（`observe_if_free`）、未回収の投入の fence の状態を全部 `classify` で取得する。錠がほかの呼び出しに取られていれば取得しない。回収しない | `grep -n 'fn observe_pending\|fn observe_if_free' crates/contract/src/backend_vulkan.rs` |
| ロストへの移し | `VulkanDevice::enter_observed_loss`（印があれば `enter_marked_loss` で理由 `Unknown` で移す）と `settle_observed_loss`（移してから、ロスト済みなら `DeviceLost`） | `grep -n 'fn enter_observed_loss\|fn enter_marked_loss\|fn settle_observed_loss' crates/contract/src/backend_vulkan.rs` |
| ロストの状態 | `LostState`・`GenerationExhausted`・`lost_transition`。feature `fault-injection` の無いビルドにもある。通知先の登録（`DeviceLostNotify`）と模擬のロスト（`FaultHooks`）は `fault-injection` の下のまま | `grep -n 'struct LostState\|fn lost_transition' crates/contract/src/backend_vulkan.rs` |

## 検出の判定と移し（1/3）

ロストとして扱うのは結果コード `VK_ERROR_DEVICE_LOST` だけ。ほかの結果コードはロストへ移さず、その呼び出しの値は今までどおり（投入の部品は `BackendFailure`、`vkWaitForFences` の `VK_TIMEOUT` は `Timeout`・ほかは `BackendFailure`、`vkGetFenceStatus` のほかの失敗は未完了）。

錠の中では印（`loss_seen`）だけを立て、移しは錠の外で行う。`check_not_lost` は、`observe_pending` で未回収の投入の fence の状態を取得してから `settle_observed_loss` を呼び、ロストへ移っていれば呼んだ時点の世代の `DeviceLost` を返す（`poll` は `Lost`）。

ロストを見つけたときの値は次のとおり。

| 項目 | 値 |
| ---- | -- |
| 通知の理由 | `DeviceLostReason::Unknown`。その後に操作を重ねて呼んでも、通知は重ねて呼ばれない。通知先の登録は `fault-injection` のビルドにだけある |
| 世代 | ロストへ移したときに進み、その後に操作を重ねて呼んでも変わらない |
| その呼び出しの `poll`・`poll_ex` | `Lost` |
| その呼び出しの `allocate`・`upload`・`download_blocking`・`submit`・`submit_many`・`wait_blocking` | 移した後の世代の `Err(DeviceLost { generation })` |
| その後の操作 | 模擬のロストの後と同じ（[vulkan-device-lost](vulkan-device-lost.md)）。`Result` を返す操作は `DeviceLost`、`poll`・`poll_ex` は `Lost` |
| 移した後の `Device::destroy`・`Drop` | ロストの通知を重ねて呼ばない |

試験のビルドだけ、`VulkanDevice` の差し込みの表（`injected_results`）に置いた結果コードを、`vkGetFenceStatus`（本物の結果が signaled のときだけ）・`vkQueueSubmit`（下位の API を呼ばずに）・`vkWaitForFences` の結果として扱い、同じ印の判定（`note_loss`）に通す。`queue_submit_result` の名前で置いた結果コードは、実際に積んだ後の `vkQueueSubmit` の結果を置き換える（メモリ不足の 2 つは当てない）。製品のビルドには無い。

device に触らない試験（`loss_detection_tests`）は次のとおり。

| 試験 | 内容 |
| ---- | ---- |
| `only_device_lost_is_a_loss_code` | `VK_ERROR_DEVICE_LOST` だけが当たり、`SUCCESS`・`NOT_READY`・`TIMEOUT`・メモリ不足の 2 つ・`ERROR_INITIALIZATION_FAILED`・`ERROR_UNKNOWN` は当たらない |
| `a_fence_status_is_substituted_only_when_signaled` | fence の状態の差し込みは本物の結果が signaled のときだけ当たり、待ちの差し込みは本物の結果によらず当たる |
| `a_raised_mark_moves_the_state_once_with_unknown` | 印が立っていれば、3 回呼んでも、世代の取り直しと `Unknown` の通知は 1 回 |
| `no_mark_leaves_the_state_unchanged` | 印が無ければ、状態・世代・通知は変わらない |
| `a_mark_after_a_simulated_loss_does_not_notify_again` | 模擬のロストの後に印があっても、理由・世代・通知は変わらない |
| `an_exhausted_generation_source_keeps_the_state` | 世代の源が尽きていれば、状態・世代・通知を変えず `BackendFailure` |
| `a_held_lock_is_skipped_and_a_free_or_poisoned_lock_is_observed` | 錠がほかに取られていれば中身を渡さず偽、空いていれば（poison されていても）中身を渡して真 |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib loss_detection_tests
```

## device の要る試験（2/3）

`crates/contract/src/backend_vulkan.rs` の `loss_detection_device_tests`（feature `native-blocking-wait` と `fault-injection` の単体試験のビルド）。どれも Vulkan の device に触るので `#[ignore]` を付け、通常の確認では走らず `ignored` になる。どの試験も、試験のビルドだけの差し込みで下位の呼び出しに結果コードを持たせる。`vkGetFenceStatus` の差し込みは、空の記録先の投入の fence が signaled になってから（回収はせずに）置く。通知先は具体型の device の `set_lost_callback` で登録する。

| 試験 | 入力 | 照らすこと |
| ---- | ---- | ---------- |
| `a_lost_fence_status_notifies_once_and_later_operations_are_lost` | `vkGetFenceStatus` に `VK_ERROR_DEVICE_LOST` | `poll_ex` が `Lost`、世代が進む。その後の `allocate`・`upload`・`download_blocking`・`submit`・`submit_many`・`wait_blocking` が進んだ世代の `DeviceLost`、`poll`・`poll_ex` が `Lost` で、2 回繰り返しても世代は変わらず、通知の列は `Unknown` の 1 件 |
| `each_entry_point_that_observes_a_lost_fence_moves_the_device` | 同上。入口（`poll`・`poll_ex`・`wait_blocking(None)`・`wait_blocking(Some(5 秒))`・`allocate`・`upload`・`download_blocking`・`submit`・`submit_many`）ごとに新しい device | その入口の最初の呼び出しが、`poll`・`poll_ex` は `Lost`、ほかは呼んだ後の世代の `DeviceLost` を返す。世代が進み、通知の列は 1 件 |
| `a_lost_queue_submit_moves_the_device` | `vkQueueSubmit` に `VK_ERROR_DEVICE_LOST`。`submit` と `submit_many` ごとに新しい device | 呼んだ後の世代の `DeviceLost`。世代が進み、番号を払い出さず、通知の列は 1 件 |
| `a_lost_result_of_a_queued_submission_keeps_what_it_uses` | 門で止めたコピーを実際に積んだ後の `vkQueueSubmit` の結果を `VK_ERROR_DEVICE_LOST` に置き換える | 呼んだ後の世代の `DeviceLost`、世代が進み、通知の列は 1 件。番号を 1 つ使い、投入の資源を待避させ、コピーの元と先の `free` は保留のまま残る |
| `an_unknown_result_of_a_queued_submission_keeps_the_buffers_until_it_completes` | 同上で `VK_ERROR_UNKNOWN` に置き換える | `BackendFailure { op: "queue_submit", .. }`。世代は変わらず通知は 0 件。コピーの先の `upload` は門を開けて fence が完了するまで `InvalidArgument`、その後は通る。次の投入の番号は 2。`wait_device` は返した失敗と同じ値 |
| `a_lost_fence_wait_moves_the_device` | 門で止めた投入の `vkWaitForFences` に `VK_ERROR_DEVICE_LOST` | `wait_blocking(Some(5 秒))` が呼んだ後の世代の `DeviceLost`、続く `poll` が `Lost`。世代が進み、通知の列は 1 件 |
| `a_loss_found_inside_either_wait_returns_the_moved_generation` | 待ちの中の回収の `vkGetFenceStatus` か、`vkWaitForFences` に `VK_ERROR_DEVICE_LOST`。`wait_blocking` と `wait_device` ごとに新しい device | 呼んだ後の世代の `DeviceLost`。世代が進み、ロストの通知の列は 1 件。`vkWaitForFences` の場合は、登録した完了の通知先が `Lost` を 1 回受ける |
| `results_that_are_not_a_loss_keep_the_device_usable` | `ERROR_OUT_OF_HOST_MEMORY`・`ERROR_OUT_OF_DEVICE_MEMORY`・`ERROR_UNKNOWN` を `vkQueueSubmit`・`vkGetFenceStatus`・`vkWaitForFences` の順に | `submit` が `BackendFailure { op: "queue_submit", .. }` で番号を払い出さない。`poll` が `Pending` で、差し込みを外した後の `wait_blocking(None)` が通る。門で止めた投入の `wait_blocking` が `BackendFailure { op: "wait_for_fences", .. }`、続く `poll` が `Lost`。世代は変わらず通知は 0 件で、続く確保・`upload`・投入の `wait_blocking(None)` が通る |
| `destroying_or_dropping_after_a_detected_loss_does_not_notify_again` | `vkGetFenceStatus` に `VK_ERROR_DEVICE_LOST` | `poll` が `Lost` を返して通知の列が 1 件になった後、`Device::destroy` と `Drop` のどちらでも、通知の列は 1 件のまま |

- 確かめ方: `cargo test -p fandhe-silicon-contract --features backend-vulkan,native-blocking-wait,fault-injection --lib loss_detection_device_tests`（`ignored` と数えられる）

## 完了の条件の確かめ（3/3）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-193。ポインタのみ）。

時点のコミット: `8c2c05dd`。`docs/spec` の gitlink は `ef7ea9443e48c08d5aa63cd8ea72496d9ecee902`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | `loss_detection_tests`・`loss_detection_device_tests` の module の中の行頭の `#[test]`・`#[ignore` を `grep -c` で数える | 下の出力 (1) |
| (2) | 試験の名前 | `git grep -n` で 13 の試験の関数を 1 つずつ引く | 下の出力 (2) |
| (3) | 検出の所在 | `git grep -n -F` で `fn is_device_loss(`・`fn note_loss(`・`fn observe_pending(`・`fn enter_observed_loss(`・`fn settle_observed_loss(` を 1 つずつ引く | 下の出力 (3) |
| (4) | 試験の実行（device の要る試験の `ignored` の数） | `--lib backend_vulkan::loss_detection_tests`・`--lib backend_vulkan::loss_detection_device_tests`・`--test backend_vulkan_unsafe_count` を流す | 下の出力 (4) |
| (5) | 依存 0 | 1/3・2/3 の squash ごとに、その親との `Cargo.lock`・`deps-approved.toml`・`Cargo.toml`・`crates/contract/Cargo.toml`・`crates/core` の差分、`make deps-check` | 下の出力 (5) |
| (6) | unsafe の数 | 1/3・2/3 の squash ごとに、その親と squash の `backend_vulkan.rs` の `unsafe` の行数、HEAD の `backend_vulkan_unsafe_count.rs` の `block` | 下の出力 (6) |
| (7) | CI | 時点のコミットの main の push の run のジョブの conclusion と headSha、`verify` のログの 7 本の `ok` と 6 本の `ignored` の行 | 下の出力 (7) |

(5)・(6) の 1/3・2/3 の squash は、`git log --grep` で件名から引いたコミット。

出力 (1):

```text
$ git show HEAD:crates/contract/src/backend_vulkan.rs | awk '/^mod loss_detection_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[test\]'
7
$ git show HEAD:crates/contract/src/backend_vulkan.rs | awk '/^mod loss_detection_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[ignore'
0
$ git show HEAD:crates/contract/src/backend_vulkan.rs | awk '/^mod loss_detection_device_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[test\]'
6
$ git show HEAD:crates/contract/src/backend_vulkan.rs | awk '/^mod loss_detection_device_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[ignore'
6
```

出力 (2):

```text
$ git grep -n "fn only_device_lost_is_a_loss_code(" -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:7296:    fn only_device_lost_is_a_loss_code() {
$ git grep -n "fn a_fence_status_is_substituted_only_when_signaled(" -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:7312:    fn a_fence_status_is_substituted_only_when_signaled() {
$ git grep -n "fn a_raised_mark_moves_the_state_once_with_unknown(" -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:7333:    fn a_raised_mark_moves_the_state_once_with_unknown() {
$ git grep -n "fn no_mark_leaves_the_state_unchanged(" -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:7357:    fn no_mark_leaves_the_state_unchanged() {
$ git grep -n "fn a_mark_after_a_simulated_loss_does_not_notify_again(" -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:7375:    fn a_mark_after_a_simulated_loss_does_not_notify_again() {
$ git grep -n "fn an_exhausted_generation_source_keeps_the_state(" -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:7396:    fn an_exhausted_generation_source_keeps_the_state() {
$ git grep -n "fn a_held_lock_is_skipped_and_a_free_or_poisoned_lock_is_observed(" -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:7417:    fn a_held_lock_is_skipped_and_a_free_or_poisoned_lock_is_observed() {
$ git grep -n "fn a_lost_fence_status_notifies_once_and_later_operations_are_lost(" -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:7525:    fn a_lost_fence_status_notifies_once_and_later_operations_are_lost() {
$ git grep -n "fn each_entry_point_that_observes_a_lost_fence_moves_the_device(" -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:7562:    fn each_entry_point_that_observes_a_lost_fence_moves_the_device() {
$ git grep -n "fn a_lost_queue_submit_moves_the_device(" -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:7614:    fn a_lost_queue_submit_moves_the_device() {
$ git grep -n "fn a_lost_fence_wait_moves_the_device(" -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:7638:    fn a_lost_fence_wait_moves_the_device() {
$ git grep -n "fn results_that_are_not_a_loss_keep_the_device_usable(" -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:7656:    fn results_that_are_not_a_loss_keep_the_device_usable() {
$ git grep -n "fn destroying_or_dropping_after_a_detected_loss_does_not_notify_again(" -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:7712:    fn destroying_or_dropping_after_a_detected_loss_does_not_notify_again() {
```

出力 (3):

```text
$ git grep -n -F 'fn is_device_loss(' -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:211:fn is_device_loss(code: vk::Result) -> bool {
$ git grep -n -F 'fn note_loss(' -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:3069:    fn note_loss(&self, code: vk::Result) {
$ git grep -n -F 'fn observe_pending(' -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:3077:    fn observe_pending(&self) {
$ git grep -n -F 'fn enter_observed_loss(' -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:3059:    fn enter_observed_loss(&self) -> Result<(), ContractError> {
$ git grep -n -F 'fn settle_observed_loss(' -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:3053:    fn settle_observed_loss(&self) -> Result<(), ContractError> {
```

出力 (4):

```text
$ cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::loss_detection_tests
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 106 filtered out; finished
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,native-blocking-wait --lib backend_vulkan::loss_detection_device_tests
test result: ok. 0 passed; 0 failed; 6 ignored; 0 measured; 148 filtered out; finished
$ cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished
```

出力 (5):

```text
$ git diff --stat 664d7fca^ 664d7fca -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml crates/core
$ git diff --stat 8c2c05dd^ 8c2c05dd -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml crates/core
$ make deps-check >/dev/null 2>&1; echo $?
0
```

出力 (6):

```text
$ git show 664d7fca^:crates/contract/src/backend_vulkan.rs | grep -c unsafe
45
$ git show 664d7fca:crates/contract/src/backend_vulkan.rs | grep -c unsafe
45
$ git show 8c2c05dd^:crates/contract/src/backend_vulkan.rs | grep -c unsafe
45
$ git show 8c2c05dd:crates/contract/src/backend_vulkan.rs | grep -c unsafe
45
$ git show HEAD:crates/contract/tests/backend_vulkan_unsafe_count.rs | grep 'block:'
            block: 44,
```

出力 (7):

```text
$ gh run view 46788281128 --json conclusion,headSha,jobs --jq '"\(.conclusion) \(.headSha)", (.jobs[]|select(.name=="make verify (fmt + clippy + test)" or .name=="make verify + build-profiles (macos-latest)" or .name=="make deny (cargo-deny)")|"\(.name) \(.conclusion)")'
success 8c2c05dd1563bea11e8c8ce9a94a924cb61856f0
make deny (cargo-deny) success
make verify (fmt + clippy + test) success
make verify + build-profiles (macos-latest) success
$ gh run view 46788281128 --job 143144015833 --log | grep -oE 'backend_vulkan::(loss_detection_tests|loss_detection_device_tests)::[a-z_]+ \.\.\. (ok|ignored, requires a Vulkan device)' | sort | uniq -c
      2 backend_vulkan::loss_detection_device_tests::a_lost_fence_status_notifies_once_and_later_operations_are_lost ... ignored, requires a Vulkan device
      2 backend_vulkan::loss_detection_device_tests::a_lost_fence_wait_moves_the_device ... ignored, requires a Vulkan device
      2 backend_vulkan::loss_detection_device_tests::a_lost_queue_submit_moves_the_device ... ignored, requires a Vulkan device
      2 backend_vulkan::loss_detection_device_tests::destroying_or_dropping_after_a_detected_loss_does_not_notify_again ... ignored, requires a Vulkan device
      2 backend_vulkan::loss_detection_device_tests::each_entry_point_that_observes_a_lost_fence_moves_the_device ... ignored, requires a Vulkan device
      2 backend_vulkan::loss_detection_device_tests::results_that_are_not_a_loss_keep_the_device_usable ... ignored, requires a Vulkan device
      7 backend_vulkan::loss_detection_tests::a_fence_status_is_substituted_only_when_signaled ... ok
      7 backend_vulkan::loss_detection_tests::a_held_lock_is_skipped_and_a_free_or_poisoned_lock_is_observed ... ok
      7 backend_vulkan::loss_detection_tests::a_mark_after_a_simulated_loss_does_not_notify_again ... ok
      7 backend_vulkan::loss_detection_tests::a_raised_mark_moves_the_state_once_with_unknown ... ok
      7 backend_vulkan::loss_detection_tests::an_exhausted_generation_source_keeps_the_state ... ok
      7 backend_vulkan::loss_detection_tests::no_mark_leaves_the_state_unchanged ... ok
      7 backend_vulkan::loss_detection_tests::only_device_lost_is_a_loss_code ... ok
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | 実際のデバイスロストを検出してロストへ移す | #15327 |
| 2/3 | ロストの検出の device の要る試験を ignore 付きで足す | #15328 |
| 3/3 | 完了の条件の確かめ | #15330 |
