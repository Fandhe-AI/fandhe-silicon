# Vulkan の背後実装の投入

TASK-598 の作業のうち、Vulkan の背後実装の `CommandQueue` の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-598。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装 | `crates/contract/src/backend_vulkan.rs` の 1 ファイル | `crates/contract/src/backend_vulkan.rs` |
| 口 | `VulkanDevice` の `CommandQueue` の `create_encoder`・`submit` | `grep -n 'fn submit\|fn create_encoder' crates/contract/src/backend_vulkan.rs` |
| cfg | feature `backend-vulkan` かつ `not(target_arch = "wasm32")`。Apple の target では `backend-vulkan-portability` も要る（[vulkan-apple-build](vulkan-apple-build.md)） | `crates/contract/src/lib.rs` |
| 非公開の型と関数 | `Submissions`・`Submitted`・`QueueState`・`OpenEncoders`・`GroupState`・`submit_failure`・`reject_wait`・`release_submitted` | `grep -n 'struct Submissions\|struct OpenEncoders\|fn submit_failure\|fn reject_wait' crates/contract/src/backend_vulkan.rs` |
| 試験 | 同じファイルの `tests` module。device に触らない | `cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::tests` |

## 記録先の集合と submit（1/5）

### create_encoder

- 記録先の識別子を払い出し、device の開いている集合に入れる。下位の API は呼ばない
- 投入せずに破棄した記録先は、集合から外れる
- 識別子が尽きたときは id 0 の記録先を返し、集合には入れない

### submit

検査の順と返す値:

| 順 | 条件 | 返す値 |
| -- | ---- | ------ |
| 1 | 投入済みの表の回収 | 返す値なし |
| 2 | 空でない `wait` | `Unsupported { op: "submit(wait)", backend: Vulkan }` |
| 3 | この device で開いていない記録先（別 device の記録先・投入済みの記録先・id 0） | `InvalidArgument` |
| 4 | 通し番号が尽きた | `BackendFailure { op: "submit" }` |
| 5 | 下位の API の失敗 | 下の表 |
| - | 上のどれにも当たらない | 印 |

- 投入するのは何も記録しない command buffer 1 つで、fence 付きの `vkQueueSubmit` 1 回。待ちのセマフォは無い
- 拒んだ・失敗した呼び出しは通し番号を消費せず、投入済みの表を変えない。失敗の途中で作った fence と command buffer はその場で解放する
- 通し番号は device ごとに 1 から払い出す。印の世代は device の世代
- `submit` は完了を待たずに返す

下位の API の失敗の値:

| 結果コード | 返す値 |
| ---------- | ------ |
| `VK_ERROR_DEVICE_LOST` | `DeviceLost { generation }`（device の世代） |
| ほか | `BackendFailure { op: <失敗した呼び出しの名前>, backend: Vulkan, detail: <結果コードの Debug> }` |

### poll と on_complete

- `poll` は常に `Lost` を返す。`submit` が返した印も同じ扱い
- `on_complete` は callback を `CompletionState::Lost` で 1 回、その場で呼ぶ。登録して後で呼ぶことはしない

### Drop

- 投入済みの表が空でなければ、`vkDeviceWaitIdle` で queue の仕事を待つ。待ちの失敗が `DEVICE_LOST` 以外で続くときは、fence と command buffer を解放せず、command pool・device・instance も破棄せずに手放す
- feature `hot-reload` のビルドでは、投入済みの表が空でも待つことがある（[pipeline-replace](pipeline-replace.md)）
- 待ちが通ったとき（または `DEVICE_LOST` のとき）、表の fence を破棄し、command buffer を解放してから、バッファの解放へ進む

### 試験

| 試験 | 確かめること |
| ---- | ------------ |
| `submissions_issue_numbers_from_one_and_a_failed_make_consumes_none` | 最初の番号は 1。失敗した払い出しは番号を消費しない |
| `submissions_issue_fails_without_calling_make_when_numbers_run_out` | 番号が尽きると記録を呼ばずに `BackendFailure` |
| `reclaim_stops_at_a_pending_head_even_when_later_entries_are_completed` | 未完了の先頭で回収が止まり、後ろが完了でも外さない |
| `reclaim_releases_completed_and_failed_heads_in_order` | 完了・失敗の先頭は番号の順に外れて解放へ渡る |
| `claim_removes_every_open_id_and_rejects_the_rest_without_changing_the_set` | 開いていない・0・重複は `InvalidArgument` で集合を変えない。全部開いていれば全部外れる |
| `close_removes_an_id_and_ignores_an_unknown_one_and_zero_is_never_opened` | 破棄で集合から外れ、無い id は何もしない。0 は集合に入らない |
| `submit_failure_maps_device_lost_with_the_generation_and_others_to_backend_failure` | `VK_ERROR_DEVICE_LOST` は `DeviceLost { generation }`、ほかは `BackendFailure` |
| `reject_wait_passes_an_empty_list_and_rejects_the_rest_as_unsupported` | 空の `wait` は通り、空でなければ `Unsupported` |

## 確かめ方

- `cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::tests`
- `cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count`

## 投入の完了の問い合わせ（2/5）

前の節の「`poll` は常に `Lost`」は、この節の表に替わる。

### poll

- `poll` は待たない
- 最初に印の持ち主を照らし、通らなければ `Lost`。次に投入済みの表を回収してから答える
- `check_token_owner` は別 device の印なら `DeviceMismatch`、世代違いの印なら印の世代の `DeviceLost` を返す
- `poll_ex` は上書きせず、共通の crate の既定の本体が `poll` の 3 値を写す
- `on_complete` の本体は前の節のまま

| 印の状態 | `poll` の値 |
| -------- | ----------- |
| 自分の印で未完了 | `Pending` |
| 自分の印で完了 | `Complete` |
| 回収済み | `Complete` |
| fence の状態の取得が `VK_ERROR_DEVICE_LOST` で失敗した投入 | `Lost` |
| ほかの状態の取得の失敗 | `Pending` |
| 別 device・世代違いの印 | `Lost` |
| 払い出していない番号（0 を含む） | `Lost` |

### 試験

| 試験 | 確かめること |
| ---- | ------------ |
| `reclaim_moves_failed_heads_aside_and_advances_the_watermark` | 回収で `watermark` が進み、失敗の番号は `failed` へ移る。未完了の先頭より後ろは表に残る |
| `states_cover_pending_complete_failed_reclaimed_and_unissued` | 未完了・完了・失敗・回収済み・0・払い出していない番号の答え |
| `the_owner_check_accepts_the_own_token_and_rejects_foreign_and_stale_ones` | 自分の印は通り、別 device は `DeviceMismatch`、世代違いは印の世代の `DeviceLost` |

### 確かめ方

- `cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::tests`

## 複数の記録先の一括投入（3/5）

`submit_many(commands, after, wait)` の動きと、device に触らない試験。

### 照らす順と返す値

| 順 | 条件 | 返す値 |
| -- | ---- | ------ |
| 1 | 投入済みの表の回収 | 返す値なし |
| 2 | `after` の印が別 device / 世代違い | `DeviceMismatch` / 印の世代の `DeviceLost` |
| 3 | 空の列 | `InvalidArgument` |
| 4 | 空でない `wait` | `Unsupported { op: "submit_many(wait)" }` |
| 5 | この device で開いていない記録先を含む | `InvalidArgument` |
| 6 | 通し番号が尽きた | `BackendFailure { op: "submit" }` |
| 7 | 下位の API の失敗 | 「記録先の集合と submit（1/5）」の失敗の値の表と同じ |
| - | どれにも当たらない | 印 1 つ |

### 投入の形

- 記録先ごとに何も記録しない command buffer を、渡した順の配列で 1 回の fence 付きの `vkQueueSubmit` に積む
- 返す印は 1 つで、通し番号は 1 つだけ進む
- 順 2 から 7 で拒んだ・失敗した呼び出しは、何も投入せず番号を消費しない
- 順 5 は列の全部が開いていなければ、どの記録先も集合から外さない
- `after` は持ち主の照合だけで、追加の待ちは入れない

### 試験

| 試験 | 確かめること |
| ---- | ------------ |
| `submit_many_prechecks_after_then_an_empty_list_then_wait` | `after` の別 device・世代違いが空の列より先、空の列が `wait` より先。自分の印は通る |
| `claim_of_a_list_takes_every_encoder_or_none` | 列の中に開いていない識別子・0 があれば何も外さず、全部が開いていれば全部を外す |

### 確かめ方

- `cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::tests`

## 投入の device の要る試験（4/5）

device に触る試験を足す。どれも ignore 属性を付け、`--ignored` を付けたときだけ走る。lib の 2 本は非公開の欄（払い出した番号・投入済みの表・開いている集合）を読む。

### 試験

| 試験 | 確かめること |
| ---- | ------------ |
| `dropping_an_encoder_closes_it_and_submits_nothing`（lib） | 作ると開いている件数が 1、捨てると 0 に戻り、払い出した番号は 0 のまま |
| `rejected_submissions_do_not_change_the_submitted_count`（lib） | 別 device の記録先・空でない `wait`・空の列・別 device の印・別 device の記録先を混ぜた列の拒否のたびに、払い出した番号と表の件数が 0 のまま。最後に開いている件数が 0 |
| `submit_returns_a_token_of_the_device_generation_without_waiting` | 印の世代が device の世代で、直後の `poll` が `Pending` か `Complete`、待てば `Complete` |
| `creating_and_dropping_encoders_submits_nothing` | 記録先を作って捨てても番号を払い出さず、次の印が 1 つ先 |
| `submit_ex_with_an_empty_wait_returns_a_token_that_completes` | 空の `wait` の `submit_ex` が世代の合う印を返し、`Complete` に届く |
| `foreign_encoders_and_a_nonempty_wait_are_rejected_without_consuming_a_sequence` | 別 device の記録先は `InvalidArgument`、空でない `wait` は `Unsupported`。拒否の後の印は 1 つ先 |
| `submit_many_returns_one_token_for_the_whole_list` | 3 つの記録先の列が印を 1 つ返し、番号が 1 つ進む。`after` に自分の印を渡した列も通る |
| `submit_many_rejects_bad_lists_without_consuming_a_sequence` | 空の列・別 device の印・別 device の記録先を混ぜた列の拒否の後、番号が 1 つ先 |
| `poll_of_a_foreign_or_unissued_token_is_lost` | 別 device の印・払い出していない番号・番号 0 の `poll` が `Lost` |

### 確かめ方

- `cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_submit -- --ignored --nocapture`（`vulkan-submit-first-sequence:` の行が出る）
- `cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::submit_device_tests -- --ignored`
- device の無い環境では、それぞれ `7 ignored`・`2 ignored` と数えられる

## 完了の条件の確かめ（5/5）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-598。ポインタのみ）。

時点のコミット: `8fd798d`

`docs/spec` の gitlink: `9f2da6443c54f3237ab18a379dedbc4167918de0`

| # | 確かめ | コマンド | 結果 |
| - | ------ | -------- | ---- |
| 1 | 試験の宣言の数 | `grep -c` で `crates/contract/src/backend_vulkan.rs` の行頭の `#[test]`・`#[ignore`、`crates/contract/tests/backend_vulkan_submit.rs` の `^#[test]`・`^#[ignore = "requires a Vulkan device"]` を数える | 60・10・7・7 |
| 2 | 試験の名前 | `git grep -n -E 'fn (<9 本の名前>)\(' -- crates/contract/src/backend_vulkan.rs crates/contract/tests/backend_vulkan_submit.rs` | lib 2 本・統合 7 本の 9 行 |
| 3 | `submit`・`submit_many`・`poll` の所在 | `git grep -n -E 'fn (submit\|submit_many)\(\|fn poll\(&self' -- crates/contract/src/backend_vulkan.rs` | 1919・1945・1974 行目 |
| 4 | 単体試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::tests` | 49 passed; 0 failed; 2 ignored、終了コード 0 |
| 5 | 統合試験の宣言 | `cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_submit` | 0 passed; 0 failed; 7 ignored、終了コード 0 |
| 6 | lib の device の要る試験の宣言 | `cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::submit_device_tests` | 0 passed; 0 failed; 2 ignored、終了コード 0 |
| 7 | 個数テスト | `cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count` | 1 passed、終了コード 0 |
| 8 | 依存と crates の差 | `git diff --stat 9f0e9582^ 8fd798d5 -- Cargo.lock deps-approved.toml crates/core \| wc -l` | 0 |
| 9 | CI | `gh run view 46252562771 --json conclusion,headSha,jobs` | conclusion は `success`、headSha は `8fd798d5b0eda7d43eb0552afd49d4713af1d649`。`make verify (fmt + clippy + test)`・`make verify + build-profiles (macos-latest)`・`make deny (cargo-deny)` は `success` |

### 出力

```text
$ grep -c '^[[:space:]]*#\[test\]' crates/contract/src/backend_vulkan.rs
60
$ grep -c '^[[:space:]]*#\[ignore' crates/contract/src/backend_vulkan.rs
10
$ grep -c '^#\[test\]' crates/contract/tests/backend_vulkan_submit.rs
7
$ grep -c '^#\[ignore = "requires a Vulkan device"\]' crates/contract/tests/backend_vulkan_submit.rs
7
```

```text
$ git grep -n -E 'fn (dropping_an_encoder_closes_it_and_submits_nothing|rejected_submissions_do_not_change_the_submitted_count|submit_returns_a_token_of_the_device_generation_without_waiting|creating_and_dropping_encoders_submits_nothing|submit_ex_with_an_empty_wait_returns_a_token_that_completes|foreign_encoders_and_a_nonempty_wait_are_rejected_without_consuming_a_sequence|submit_many_returns_one_token_for_the_whole_list|submit_many_rejects_bad_lists_without_consuming_a_sequence|poll_of_a_foreign_or_unissued_token_is_lost)\(' -- crates/contract/src/backend_vulkan.rs crates/contract/tests/backend_vulkan_submit.rs
crates/contract/src/backend_vulkan.rs:3418:    fn dropping_an_encoder_closes_it_and_submits_nothing() {
crates/contract/src/backend_vulkan.rs:3432:    fn rejected_submissions_do_not_change_the_submitted_count() {
crates/contract/tests/backend_vulkan_submit.rs:55:fn submit_returns_a_token_of_the_device_generation_without_waiting() {
crates/contract/tests/backend_vulkan_submit.rs:74:fn creating_and_dropping_encoders_submits_nothing() {
crates/contract/tests/backend_vulkan_submit.rs:90:fn submit_ex_with_an_empty_wait_returns_a_token_that_completes() {
crates/contract/tests/backend_vulkan_submit.rs:104:fn foreign_encoders_and_a_nonempty_wait_are_rejected_without_consuming_a_sequence() {
crates/contract/tests/backend_vulkan_submit.rs:133:fn submit_many_returns_one_token_for_the_whole_list() {
crates/contract/tests/backend_vulkan_submit.rs:160:fn submit_many_rejects_bad_lists_without_consuming_a_sequence() {
crates/contract/tests/backend_vulkan_submit.rs:188:fn poll_of_a_foreign_or_unissued_token_is_lost() {
```

```text
$ git grep -n -E 'fn (submit|submit_many)\(|fn poll\(&self' -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:1919:    fn submit(
crates/contract/src/backend_vulkan.rs:1945:    fn submit_many(
crates/contract/src/backend_vulkan.rs:1974:    fn poll(&self, token: SubmitToken) -> CompletionState {
```

```text
$ cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::tests
running 51 tests
test result: ok. 49 passed; 0 failed; 2 ignored; 0 measured; 15 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_submit
running 7 tests
test result: ok. 0 passed; 0 failed; 7 ignored; 0 measured; 0 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::submit_device_tests
running 2 tests
test result: ok. 0 passed; 0 failed; 2 ignored; 0 measured; 64 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s
```

```text
$ git diff --stat 9f0e9582^ 8fd798d5 -- Cargo.lock deps-approved.toml crates/core | wc -l
0
$ gh run view 46252562771 --json conclusion,headSha,jobs
conclusion: success
headSha: 8fd798d5b0eda7d43eb0552afd49d4713af1d649
make verify (fmt + clippy + test): success
make verify + build-profiles (macos-latest): success
make deny (cargo-deny): success
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/5 | 記録先の集合と submit | #8543 |
| 2/5 | 投入の完了の問い合わせ | #8544 |
| 3/5 | 複数の記録先の一括投入 | #8545 |
| 4/5 | 投入の device の要る試験 | #8546 |
| 5/5 | 完了の条件の確かめ | #8547 |

## 今の値の補い（base 3fa3b4d）

上の節の値のうち、TASK-332 の 1/3 で変わったもの。上の節の表の行は作成時の記録のまま書き換えず、現行の値はこの節だけに書く。所在の詳細は [vulkan-fault-gate](vulkan-fault-gate.md)。

| 節と値 | 今の値 | 確かめ方 |
| ------ | ------ | -------- |
| 「記録先の集合と submit（1/5）」の `submit` の節の「待ちのセマフォは無い」の行 | feature `fault-injection` のビルドで門を仕込んだときは、門の timeline semaphore を 1 つ待つ。仕込まないときは待ちのセマフォは無いまま | `grep -n 'fn submit_empty\|fn spawn_gate_expiry' crates/contract/src/backend_vulkan.rs` |
| 「Drop」の節 | feature `fault-injection` のビルドでは、最初に門を全部開ける。開けられなければ待たずに手放す。今の待ちと解放の後、手放していなければ門の semaphore を破棄する | `grep -n 'impl Drop for VulkanDevice' crates/contract/src/backend_vulkan.rs` |

## 今の値の補い（base 370c0e4）

上の節の値のうち、TASK-600 の 1/3 で変わったもの。上の節の表の行と前の「今の値の補い」の節は作成時の記録のまま書き換えず、現行の値はこの節だけに書く。所在の詳細は [vulkan-wait-blocking](vulkan-wait-blocking.md)。

| 節と値 | 今の値 | 確かめ方 |
| ------ | ------ | -------- |
| 「投入の完了の問い合わせ（2/5）」の `poll` の表 | 行が 1 つ足される: `wait_blocking` の待ちが失敗した番号は `Lost` | `grep -n 'fn state_of' crates/contract/src/backend_vulkan.rs` |
| 同じ節と「記録先の集合と submit（1/5）」の投入済みの表の回収 | `wait_blocking` の待ちの失敗の印を付けた番号の fence と command buffer だけを投入済みの表から `held` に移し、回収がその投入自身の fence の完了を確かめるまで（確かめられなければ `Drop` まで）手放さない。device のロストを知る間は、完了した投入も `Drop` まで持つ。回収は印の付いた番号で止まらず、後ろの番号へ進む | `grep -n 'fn mark_wait_failure\|fn reclaim' crates/contract/src/backend_vulkan.rs` |
| 「Drop」の節 | 最初に `held` に残る資源を投入済みの表に戻し、表の資源と同じく queue の仕事を待ってから解放する（待てなければ漏らす） | `grep -n 'fn restore_held' crates/contract/src/backend_vulkan.rs` |

## 今の値の補い（base fc164b7）

上の節の値のうち、TASK-618 の 1/3 で変わったもの。上の節の表の行と前の「今の値の補い」の節は作成時の記録のまま書き換えず、現行の値はこの節だけに書く。所在の詳細は [vulkan-copy-clear](vulkan-copy-clear.md)。

| 節と値 | 今の値 | 確かめ方 |
| ------ | ------ | -------- |
| 「記録先の集合と submit（1/5）」の `submit` の節の「何も記録しない command buffer 1 つ」の行と、「複数の記録先の一括投入（3/5）」の「記録先ごとに何も記録しない command buffer」の行 | 記録先ごとの command buffer に、その記録先に積んだコピー・クリアの記録をバリアとともに記録する。記録の無い記録先の command buffer は空のまま | `grep -n 'fn submit_recorded\|fn command_plan' crates/contract/src/backend_vulkan.rs` |
| 同じ 2 つの節の検査の順の表 | 錠はバッファの表、次に投入済みの表の順に取る。順 1 の回収は解放の保留の回収も含む。開いていない記録先の後に、記録の列のバッファの照らし直し（解放済みは `InvalidArgument("a copied or cleared buffer was freed before submit")`、範囲は `InvalidArgument("recorded transfer range exceeds the buffer")`）が入り、どれも番号を消費しない | `grep -n 'fn issue_recorded\|fn plan_transfers' crates/contract/src/backend_vulkan.rs` |
| 「投入の完了の問い合わせ（2/5）」の `poll` | 投入済みの表の回収の前に、解放の保留を回収する（保留が無ければ投入済みの表の錠を取らない） | `grep -n 'fn release_finished' crates/contract/src/backend_vulkan.rs` |

## 今の値の補い（base 8da468ea）

上の節の値のうち、TASK-193 の 1/3 で変わったもの。上の節の表の行と前の「今の値の補い」の節は作成時の記録のまま書き換えず、現行の値はこの節だけに書く。所在の詳細は [vulkan-device-loss-detection](vulkan-device-loss-detection.md)。

| 節と値 | 今の値 | 確かめ方 |
| ------ | ------ | -------- |
| 「記録先の集合と submit（1/5）」の下位の API の失敗の値の表の `VK_ERROR_DEVICE_LOST` の行 | `vkQueueSubmit` が `VK_ERROR_DEVICE_LOST` を返すと、device はロストへ移り（理由 `Unknown` の通知 1 回）、`submit`・`submit_many` は移した後の世代の `DeviceLost` を返す。番号を消費しない。ほかの結果コードの行は変わらず、device はロストへ移らない | `grep -n 'fn issue_locked\|fn note_loss' crates/contract/src/backend_vulkan.rs` |
| 「投入の完了の問い合わせ（2/5）」の `poll` | 最初にロストの照らし（`check_not_lost`）を通し、`Err` なら `Lost` を返す | `grep -n 'fn poll' -A6 crates/contract/src/backend_vulkan.rs` |

## 今の値の補い（base 5ac58233）

上の節の値のうち、TASK-601 の 1/3 で変わったもの。上の節の表の行と前の「今の値の補い」の節は作成時の記録のまま書き換えず、現行の値はこの節だけに書く。所在の詳細は [vulkan-on-complete](vulkan-on-complete.md)。

| 節と値 | 今の値 | 確かめ方 |
| ------ | ------ | -------- |
| 「記録先の集合と submit（1/5）」の「poll と on_complete」の `on_complete` の行と、「投入の完了の問い合わせ（2/5）」の `on_complete` の行 | 終端なら呼び出しの中で 1 回呼ぶ。終わっていなければ登録して戻り、後の `submit`・`submit_many`・`poll`・`allocate`・`wait_blocking`・`on_complete`・device の破棄の中で終端と分かった時に呼ぶ。別の device の印・世代違いの印・払い出していない番号・ロストした device は、登録せずにその場で `Lost` | `grep -n 'fn on_complete' crates/contract/src/backend_vulkan.rs` |

## 今の値の補い（base eae6f9e4b）

上の節の値のうち、`vkQueueSubmit` の失敗の後の扱いで変わったもの。上の節の表の行と前の「今の値の補い」の節は作成時の記録のまま書き換えず、現行の値はこの節だけに書く。返す値・世代・通知は変わらない。

| `vkQueueSubmit` の結果コード | 投入の資源 | 番号と、記録が触った資源 |
| ---------------------------- | ---------- | ------------------------ |
| `VK_ERROR_OUT_OF_HOST_MEMORY`・`VK_ERROR_OUT_OF_DEVICE_MEMORY` | fence と command buffer をその場で解放する | 番号を消費せず、使用中にもしない |
| ほかの失敗（`VK_ERROR_DEVICE_LOST`・`VK_ERROR_UNKNOWN` など） | 解放せず、`held` に移す。その投入自身の fence の完了を確かめるまで持ち、device のロストを知る間と、確かめられない間は `Drop` まで持つ | 番号を 1 つ使い切る。触ったバッファ・中間のバッファ・描画先・問合せの組・記述子セットに番号を付け、資源を持つ間は使用中にする |

- ほかの失敗の番号には、待ちの失敗と同じ印を付ける（[vulkan-wait-blocking](vulkan-wait-blocking.md)）。返した値が印の値になり、device がロストしていなくても、印の残る間の `wait_device` はその値、`poll_device` は `Lost`
- `vkQueueSubmit` より前の段の失敗は、これまでどおりその場で解放し、番号を消費しない
- `Drop` は `held` の資源を表に戻し、queue の仕事を待ってから解放する。待てなければ、触った資源も含めて破棄せずに手放す
- 実際には積まれていなかったときは、fence が完了しないので、記述子セットとバッファなどは device の破棄まで戻らない。記述子セットの数には上限（compute はパイプラインごとに 4、描画もパイプラインごとに 32）があるので、ほかの失敗が重なると、同じパイプラインの記録や投入が `CapacityExceeded` を返し続けることがある。device を作り直すと戻る
- 持ち続ける command buffer と fence の数には上限が無い。ほかの失敗を返した投入の数だけ増え、fence の完了を確かめるか device を破棄すると減る
- ほかの失敗を返した描画の投入の後は、色の描画先の前の中身は残らず、次の写しが 0 で埋め直す（[vulkan-target-copy](vulkan-target-copy.md)）

| 試験 | 内容 |
| ---- | ---- |
| `backend_vulkan::refused_submit_tests`（4 件） | 影響なしと言えるのはメモリ不足の 2 つだけ。その 2 つは 1 回だけ手放して番号を残さず、ほかは手放さずに番号を使い切り、番号を付けたバッファは fence の完了を確かめるまで使用中で、番号は `Complete` にならない。ロストを知る間は `Drop` が表に戻すまで持つ |
| `crates/contract/tests/backend_vulkan_refused_submit_source.rs`（2 件） | `vkQueueSubmit` の後に資源を手放す所が、結果を見る `after_queue_submit` の 1 か所だけであること。`issue_recorded` と `issue_render` が、資源の全部に番号を付けた後に `confirm_queued` を通すこと |

確かめ方: `grep -n 'fn after_queue_submit\|fn submit_had_no_effect\|fn confirm_queued' crates/contract/src/backend_vulkan.rs`
