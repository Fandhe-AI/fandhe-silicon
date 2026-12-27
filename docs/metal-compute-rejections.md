# Metal の背後実装のロスト・能力不足・取り違えの後の compute の操作の試験の対応（TASK-784）

Metal の背後実装で、ロストの後・能力の段階の不足・別 device のバッファ・偽造のバッファ・束縛の `offset` の超過を拒む試験が、どの入口を通り何を照らすかを、入力ごとに引く表を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-784。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

試験は `crates/contract` の `backend_metal` の feature（`backend-metal`）の下にある。`imp` は `#[cfg(target_os = "macos")]`。

| 置き場 | module | cfg・required-features |
| ------ | ------ | ---------------------- |
| `crates/contract/src/backend_metal.rs` | `imp::lost_pipeline_device_tests` | `cfg(all(test, feature = "fault-injection"))` |
| 同上 | `imp::requirement_dispatch_device_tests` | `cfg(all(test, feature = "fault-injection"))` |
| 同上 | `imp::device_tests::dispatch` | `device_tests` が `cfg(test)` |
| 同上 | `imp::lost_invalidation_device_tests` | `cfg(all(test, feature = "native-blocking-wait", feature = "fault-injection"))` |
| 同上 | `imp::constant_device_tests` | `cfg(test)` |
| 同上 | `imp::dispatch_check_device_tests` | `cfg(test)` |
| 同上（`imp` の外） | `precheck_tests`・`constant_total_tests` | `cfg(test)`。device に触らず、どの OS でも流れる |
| `crates/contract/tests/backend_metal_capability_insufficient.rs` | ファイル先頭に `#![cfg(target_os = "macos")]` | `backend-metal`・`fault-injection` |
| `crates/contract/tests/backend_metal_device.rs` | 同上 | `backend-metal`・`native-blocking-wait` |
| `crates/contract/tests/backend_metal_device_lost.rs` | 同上 | `backend-metal`・`native-blocking-wait`・`fault-injection` |

`dispatch` は `CommandQueue` の既定の本体で `dispatch_ex` へ渡り（`crates/core/src/execution/submit.rs`）、`dispatch_checked` の既定の本体も `dispatch_ex` を呼ぶ。Metal の `dispatch_checked` の上書きは、ロストの検査の後に `dispatch_ex` へ進む。

## 試験と入力の対応

`#[ignore]` の付く試験の理由の字句は、どれも `touches the Metal device; run only in a dedicated device session`。

| 入力 | 入口 | 試験（module は `imp::` の下。ファイルを書かないものは `backend_metal.rs`） | 期待の値 | `#[ignore]` |
| ---- | ---- | ---- | ---- | ---- |
| ロストの後（模擬）の `create_pipeline` | `create_pipeline`・`create_pipeline_checked`・`create_pipeline_with_requirements`・`Device::compute` 越し | `lost_pipeline_device_tests::create_pipeline_after_a_simulated_loss_returns_device_lost_before_the_input_checks` | 入力の種類や重複した slot に関わらず、呼んだ時点の世代の `DeviceLost { generation }`。パイプラインの表は変わらない。2 回繰り返しても同じで世代は進まない | 付く |
| device が持たない機能を要る宣言（生成） | `Device::compute` の `create_pipeline_with_requirements`・`create_pipeline_checked_with_requirements` | `tests/backend_metal_capability_insufficient.rs` の `a_real_shortage_is_reported_through_the_compute_port`・`a_real_shortage_is_reported_through_the_checked_compute_port`・`a_real_shortage_differs_from_the_simulated_one_and_the_loss` | `CapabilityInsufficient { feature, required, actual }`。空の宣言は通る。模擬の不足・初期化の失敗・ロストとは値が違う | 付く |
| device が持たない機能を要るパイプラインでの投入 | `dispatch`・`dispatch_ex`・`dispatch_checked` | `requirement_dispatch_device_tests::dispatch_ex_rechecks_the_pipeline_requirements_before_recording`・`dispatch_and_dispatch_checked_reach_the_same_recheck`・`dispatch_checks_the_record_operands_before_the_pipeline_requirements` | 不足は `CapabilityInsufficient`。記録先の記録は増えず、要求の無いパイプラインは記録される。3 つの口が同じ結果になる。引数の拒否（記録先・次元・slot）は要求の照らしより先に当たる | 付く |
| 別 device のパイプラインまたはバッファを束縛に含める | `dispatch`・`dispatch_checked`（どちらも `dispatch_ex` へ渡る） | `device_tests::dispatch::record_time_rejections_leave_the_encoder_records_unchanged`・`device_tests::dispatch::dispatch_checked_rejects_handles_that_do_not_match_the_table`、`tests/backend_metal_device.rs` の `record_time_rejections_through_the_public_device`・`dispatch_checked_through_the_public_device_rejects_another_devices_buffer` | `DeviceMismatch`。記録先の記録は変わらない。同じ device のハンドルは通る | 付く |
| 同じ内部 id の別 device のバッファ、解放したハンドル（TASK-434） | `dispatch_ex` | `dispatch_check_device_tests::dispatch_handle_buffer_of_another_device_with_the_same_id_is_rejected_and_untouched`・`dispatch_handle_freed_handle_is_rejected_with_the_table_message` | 前者は `DeviceMismatch` で記録は変わらず、どちらのバッファの内容も変わらない。後者は `InvalidArgument` で、表に無いハンドルの文を含む | 付く |
| ロスト前に作ったパイプライン・バッファでの投入 | `dispatch`・`dispatch_checked`（`dispatch_ex` へ渡る）、`submit` ほか | `lost_invalidation_device_tests::the_listed_operations_issue_nothing_after_the_loss`、`tests/backend_metal_device_lost.rs` の `the_listed_operations_are_lost_through_the_public_device` | 一覧の操作が何も起こさずに `DeviceLost { generation }`。2 回繰り返しても同じ | 付く |
| 束縛の `offset` が長さを超える、長さちょうど | `dispatch`・`dispatch_ex`・`dispatch_checked` | `device_tests::dispatch::an_offset_past_the_length_is_rejected_and_the_exact_length_runs`・`constant_device_tests::a_binding_offset_past_the_buffer_is_rejected_by_both_entries`、`tests/backend_metal_device.rs` の `record_time_rejections_through_the_public_device` | 長さを超えると `InvalidArgument`（slot の番号を含む文）で記録は増えない。`dispatch_checked` は `C4:` で始まる文。長さちょうどは記録され動く | 付く |
| 同上（device に触らない） | 検査の関数 | `precheck_tests::binding_offset_accepts_the_length_and_rejects_one_more`・`constant_total_tests::a_binding_offset_past_the_buffer_is_rejected` | 長さちょうどは通り、超えると `InvalidArgument`（`exceeds the buffer length` を含む文）。定数の合計に関わらず `offset` の文で拒む | 付かない |
| 偽造した `BufferHandle`（未知の識別子・世代違い・大きさ違い） | `dispatch_checked`・`dispatch_ex` | `device_tests::dispatch::dispatch_checked_rejects_handles_that_do_not_match_the_table`（大きい・小さい・次の世代・未知の識別子の 4 通り）・`dispatch_check_device_tests::dispatch_entries_reject_dispatch_dims_with_a_zero_before_recording`（`dispatch_ex` の未知の識別子） | `InvalidArgument`（後者は表に無いハンドルの文を含む）。記録先の記録は変わらない | 付く |

## 確かめ方

device に触らない 2 本（`--ignored` は付けない）:

```bash
cargo test -p fandhe-silicon-contract --features backend-metal --lib -- backend_metal::precheck_tests::binding_offset_accepts_the_length_and_rejects_one_more backend_metal::constant_total_tests::a_binding_offset_past_the_buffer_is_rejected
```

device の要る試験の型検査（macOS でなくてよい）:

```bash
cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --features backend-metal,native-blocking-wait,fault-injection,test-support --lib --tests -- -D warnings
```

表の試験の名前の引き方（関数名の後に `(` を付け、試験のファイルは Metal のものに絞る）:

```bash
git grep -n "fn <名前>(" -- crates/contract/src/backend_metal.rs 'crates/contract/tests/backend_metal*.rs'
```

## 完了の条件の確かめ（2/2）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-784。ポインタのみ）。

時点のコミット: `df36514a`。`docs/spec` の gitlink は `a4ea366e695df5511521cca2a0a9667062d22102`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 表の試験の名前 | `git grep -n` で 19 個の関数名を、Metal のファイル 1 つに絞って 1 つずつ引く | 出力 (1) |
| (2) | `#[ignore` の数 | 表の試験の関数の直前の行の `#[ignore` を、ファイルごとに `grep -c` で数える | 出力 (2) |
| (3) | device に触らない試験と型検査 | `cargo test`（2 本を `--exact` で指す）と `--target aarch64-apple-darwin` の `cargo clippy` | 出力 (3) |
| (4) | 依存と unsafe | 1/2 の squash の、親との依存と `crates` のファイルの差、`make deps-check`、`backend_metal.rs` の `grep -c unsafe`、個数の試験 | 出力 (4) |
| (5) | CI | 1/2 の squash を祖先に持つ main の push の run の conclusion | 出力 (5) |

関数名の後に `(` を付けて引く（付けないと `a_binding_offset_past_the_buffer_is_rejected` が `_by_both_entries` にも当たる）。表に 2 回出る `record_time_rejections_through_the_public_device`・`dispatch_checked_rejects_handles_that_do_not_match_the_table` は 1 回ずつ引いた。(1) は 19 個の異なる関数で、device の要る試験が 17 個、device に触らない試験が 2 個。(3) の `cargo test` と `cargo clippy`、(4) の `make deps-check` と個数の試験は作業木で流した。device の要る試験は流していない（`--ignored` は付けていない）。

出力 (1):

```text
$ git grep -n "fn create_pipeline_after_a_simulated_loss_returns_device_lost_before_the_input_checks(" df36514a -- crates/contract/src/backend_metal.rs
crates/contract/src/backend_metal.rs:21450:        fn create_pipeline_after_a_simulated_loss_returns_device_lost_before_the_input_checks() {
$ git grep -n "fn dispatch_ex_rechecks_the_pipeline_requirements_before_recording(" df36514a -- crates/contract/src/backend_metal.rs
crates/contract/src/backend_metal.rs:20667:        fn dispatch_ex_rechecks_the_pipeline_requirements_before_recording() {
$ git grep -n "fn dispatch_and_dispatch_checked_reach_the_same_recheck(" df36514a -- crates/contract/src/backend_metal.rs
crates/contract/src/backend_metal.rs:20693:        fn dispatch_and_dispatch_checked_reach_the_same_recheck() {
$ git grep -n "fn dispatch_checks_the_record_operands_before_the_pipeline_requirements(" df36514a -- crates/contract/src/backend_metal.rs
crates/contract/src/backend_metal.rs:20716:        fn dispatch_checks_the_record_operands_before_the_pipeline_requirements() {
$ git grep -n "fn record_time_rejections_leave_the_encoder_records_unchanged(" df36514a -- crates/contract/src/backend_metal.rs
crates/contract/src/backend_metal.rs:14004:            fn record_time_rejections_leave_the_encoder_records_unchanged() {
$ git grep -n "fn dispatch_checked_rejects_handles_that_do_not_match_the_table(" df36514a -- crates/contract/src/backend_metal.rs
crates/contract/src/backend_metal.rs:14256:            fn dispatch_checked_rejects_handles_that_do_not_match_the_table() {
$ git grep -n "fn dispatch_handle_buffer_of_another_device_with_the_same_id_is_rejected_and_untouched(" df36514a -- crates/contract/src/backend_metal.rs
crates/contract/src/backend_metal.rs:20464:        fn dispatch_handle_buffer_of_another_device_with_the_same_id_is_rejected_and_untouched() {
$ git grep -n "fn dispatch_handle_freed_handle_is_rejected_with_the_table_message(" df36514a -- crates/contract/src/backend_metal.rs
crates/contract/src/backend_metal.rs:20508:        fn dispatch_handle_freed_handle_is_rejected_with_the_table_message() {
$ git grep -n "fn the_listed_operations_issue_nothing_after_the_loss(" df36514a -- crates/contract/src/backend_metal.rs
crates/contract/src/backend_metal.rs:19725:        fn the_listed_operations_issue_nothing_after_the_loss() {
$ git grep -n "fn an_offset_past_the_length_is_rejected_and_the_exact_length_runs(" df36514a -- crates/contract/src/backend_metal.rs
crates/contract/src/backend_metal.rs:13813:            fn an_offset_past_the_length_is_rejected_and_the_exact_length_runs() {
$ git grep -n "fn a_binding_offset_past_the_buffer_is_rejected_by_both_entries(" df36514a -- crates/contract/src/backend_metal.rs
crates/contract/src/backend_metal.rs:21266:        fn a_binding_offset_past_the_buffer_is_rejected_by_both_entries() {
$ git grep -n "fn dispatch_entries_reject_dispatch_dims_with_a_zero_before_recording(" df36514a -- crates/contract/src/backend_metal.rs
crates/contract/src/backend_metal.rs:20388:        fn dispatch_entries_reject_dispatch_dims_with_a_zero_before_recording() {
$ git grep -n "fn binding_offset_accepts_the_length_and_rejects_one_more(" df36514a -- crates/contract/src/backend_metal.rs
crates/contract/src/backend_metal.rs:23696:    fn binding_offset_accepts_the_length_and_rejects_one_more() {
$ git grep -n "fn a_binding_offset_past_the_buffer_is_rejected(" df36514a -- crates/contract/src/backend_metal.rs
crates/contract/src/backend_metal.rs:27378:    fn a_binding_offset_past_the_buffer_is_rejected() {
$ git grep -n "fn a_real_shortage_is_reported_through_the_compute_port(" df36514a -- crates/contract/tests/backend_metal_capability_insufficient.rs
crates/contract/tests/backend_metal_capability_insufficient.rs:316:fn a_real_shortage_is_reported_through_the_compute_port() {
$ git grep -n "fn a_real_shortage_differs_from_the_simulated_one_and_the_loss(" df36514a -- crates/contract/tests/backend_metal_capability_insufficient.rs
crates/contract/tests/backend_metal_capability_insufficient.rs:357:fn a_real_shortage_differs_from_the_simulated_one_and_the_loss() {
$ git grep -n "fn record_time_rejections_through_the_public_device(" df36514a -- crates/contract/tests/backend_metal_device.rs
crates/contract/tests/backend_metal_device.rs:1422:fn record_time_rejections_through_the_public_device() {
$ git grep -n "fn dispatch_checked_through_the_public_device_rejects_another_devices_buffer(" df36514a -- crates/contract/tests/backend_metal_device.rs
crates/contract/tests/backend_metal_device.rs:1677:fn dispatch_checked_through_the_public_device_rejects_another_devices_buffer() {
$ git grep -n "fn the_listed_operations_are_lost_through_the_public_device(" df36514a -- crates/contract/tests/backend_metal_device_lost.rs
crates/contract/tests/backend_metal_device_lost.rs:80:fn the_listed_operations_are_lost_through_the_public_device() {
```

出力 (2):

```text
$ git show df36514a:crates/contract/src/backend_metal.rs | grep -B1 -E 'fn (create_pipeline_after_a_simulated_loss_returns_device_lost_before_the_input_checks|dispatch_ex_rechecks_the_pipeline_requirements_before_recording|dispatch_and_dispatch_checked_reach_the_same_recheck|dispatch_checks_the_record_operands_before_the_pipeline_requirements|record_time_rejections_leave_the_encoder_records_unchanged|dispatch_checked_rejects_handles_that_do_not_match_the_table|dispatch_handle_buffer_of_another_device_with_the_same_id_is_rejected_and_untouched|dispatch_handle_freed_handle_is_rejected_with_the_table_message|the_listed_operations_issue_nothing_after_the_loss|an_offset_past_the_length_is_rejected_and_the_exact_length_runs|a_binding_offset_past_the_buffer_is_rejected_by_both_entries|dispatch_entries_reject_dispatch_dims_with_a_zero_before_recording)\(' | grep -c '#\[ignore'
12
$ git show df36514a:crates/contract/src/backend_metal.rs | grep -B1 -E 'fn (binding_offset_accepts_the_length_and_rejects_one_more|a_binding_offset_past_the_buffer_is_rejected)\(' | grep -c '#\[ignore'
0
$ git show df36514a:crates/contract/tests/backend_metal_capability_insufficient.rs | grep -B1 -E 'fn (a_real_shortage_is_reported_through_the_compute_port|a_real_shortage_differs_from_the_simulated_one_and_the_loss)\(' | grep -c '#\[ignore'
2
$ git show df36514a:crates/contract/tests/backend_metal_device.rs | grep -B1 -E 'fn (record_time_rejections_through_the_public_device|dispatch_checked_through_the_public_device_rejects_another_devices_buffer)\(' | grep -c '#\[ignore'
2
$ git show df36514a:crates/contract/tests/backend_metal_device_lost.rs | grep -B1 -E 'fn (the_listed_operations_are_lost_through_the_public_device)\(' | grep -c '#\[ignore'
1
```

出力 (3):

```text
$ cargo test -p fandhe-silicon-contract --features backend-metal --lib -- --exact backend_metal::precheck_tests::binding_offset_accepts_the_length_and_rejects_one_more backend_metal::constant_total_tests::a_binding_offset_past_the_buffer_is_rejected 2>&1 | grep -E '^(running|test result:)'
running 2 tests
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 299 filtered out; finished in 0.00s
$ cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --features backend-metal,native-blocking-wait,fault-injection,test-support --lib --tests -- -D warnings; echo "exit=$?"
exit=0
```

出力 (4):

```text
$ git diff --stat afa8a7c0^ afa8a7c0 -- Cargo.toml Cargo.lock deps-approved.toml crates
$ make deps-check; echo "exit=$?"
[deps-check.sh] ok: all dependency requirements are pinned to =x.y.z and match deps-approved.toml
exit=0
$ git show afa8a7c0^:crates/contract/src/backend_metal.rs | grep -c unsafe
25
$ git show df36514a:crates/contract/src/backend_metal.rs | grep -c unsafe
25
$ cargo test -p fandhe-silicon-contract --features backend-metal --test backend_metal_unsafe_count 2>&1 | grep -E '^(running|test result:)'
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.08s
```

出力 (5):

```text
$ git merge-base --is-ancestor afa8a7c0 9f61e1aa; echo "exit=$?"
exit=0
$ gh run view 47750374956 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
9f61e1aaa04c23ebf633750750777d7f03a17ee5
make deny (cargo-deny): success
make verify (fmt + clippy + test): success
make verify + build-profiles (macos-latest): success
```
