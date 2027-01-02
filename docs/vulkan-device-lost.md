# Vulkan の背後実装の模擬のロストの後の操作の拒否と作り直し（TASK-187）の所在と本リポの現状

TASK-187 の作業のうち、Vulkan の背後実装の模擬のロストの後の操作の拒否の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-187。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装のファイル | `crates/contract/src/backend_vulkan.rs` | 同左 |
| `lost_result` | `lost` と `generation` を受け、device に触らずに `Ok(())` か `DeviceLost { generation }` を返す | `git grep -n -F "fn lost_result(" -- crates/contract/src/backend_vulkan.rs` |
| `check_not_lost` | `VulkanDevice` のメソッド。`is_lost` の値と呼んだ時点の `generation()` を `lost_result` に渡す | `git grep -n -F "fn check_not_lost(" -- crates/contract/src/backend_vulkan.rs` |
| `is_lost` | `VulkanDevice` のメソッド。feature `fault-injection` のビルドでは模擬のロストの状態を読み、ほかのビルドでは常に偽 | `git grep -n -F "fn is_lost(" -- crates/contract/src/backend_vulkan.rs` |
| 照らしを呼ぶ所 | `allocate`・`upload`・`download_blocking`・`download_async`・`copy_buffer_to_buffer`・`clear_buffer`・`submit`・`submit_many`・`dispatch_ex` で `check_not_lost` を呼ぶ。`poll` は `is_lost` を読み、真なら `Lost` を返す | `git grep -n -e "check_not_lost()" -e "if self.is_lost()" -- crates/contract/src/backend_vulkan.rs` |
| ほかの頁の照らす順 | [vulkan-buffer-pool](vulkan-buffer-pool.md)・[vulkan-upload-download](vulkan-upload-download.md)・[vulkan-copy-clear](vulkan-copy-clear.md)・[vulkan-command-submit](vulkan-command-submit.md) の照らす順と回収は、ロストしていないときの動き。ロスト済みなら `DeviceLost` を返す（`poll` は `Lost`） | 上の行のコマンド |
| 模擬のロストの口 | [vulkan-simulated-device-lost](vulkan-simulated-device-lost.md) | 同左 |

## ロストの後の操作の拒否（1/3）

device に触らない試験（`crates/contract/src/backend_vulkan.rs` の `lost_check_tests`）は次のとおり。

| 試験 | 内容 |
| ---- | ---- |
| `lost_result_passes_when_not_lost` | `lost` が偽なら、世代 1・7・`u64::MAX` で `Ok(())` |
| `lost_result_carries_the_given_generation_when_lost` | `lost` が真なら、世代 1・7・`u64::MAX` で、その世代を載せた `DeviceLost` |

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::lost_check_tests
```

2 件が通る。

## device の要る試験（2/3）

どれも `#[ignore = "requires a Vulkan device"]` を付ける。

| 試験 | 置き場 | 内容 |
| ---- | ------ | ---- |
| `operations_after_a_simulated_loss_return_device_lost_and_change_no_table` | `crates/contract/src/backend_vulkan.rs` の `lost_invalidation_device_tests` | ロストの後の `allocate`・`upload`・`download_blocking`（feature `native-blocking-wait` のビルド）・`download_async`・`copy_buffer_to_buffer`・`clear_buffer`・`dispatch_ex`・`submit`・`submit_many` が、呼んだ時点の `generation()` を載せた `DeviceLost` を返し、バッファの表・払い出した通し番号・開いている記録先の数が変わらない |
| `poll_reports_lost_for_a_token_of_the_current_generation_after_a_simulated_loss` | 同上 | ロストの後の `poll`・`poll_ex` が、ロストの前の印と、今の世代を載せた印の両方に `Lost` を返す |
| `public_operations_after_a_simulated_loss_return_device_lost` | `crates/contract/tests/backend_vulkan_device_lost.rs` | `Device` の口から、ロストの後の確保・転送・コピー・クリア・`dispatch`・`submit`・`submit_many`・`wait_blocking` が `DeviceLost` を返し、`poll`・`poll_ex` が `Lost` を返す |
| `a_device_requested_again_after_a_simulated_loss_round_trips_a_copy` | 同上 | ロストの後に request し直した device の世代は前の device の世代より大きく、確保・upload・コピーの投入・読み戻しが通る。前の device は `DeviceLost` を返したままでいる |

確かめ方:

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,native-blocking-wait --lib backend_vulkan::lost_invalidation_device_tests
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,native-blocking-wait --test backend_vulkan_device_lost
```

どちらも 2 件が `ignored` と数えられる。

## 完了の条件の確かめ（3/3）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-187。ポインタのみ）。

時点のコミット: `761bf72e`。`docs/spec` の gitlink は `65e105d83a3d045f75ef0249555130d4ac13f27d`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | `lost_check_tests`・`lost_invalidation_device_tests` と `crates/contract/tests/backend_vulkan_device_lost.rs` の行頭の `#[test]`・`#[ignore` を `grep -c` で数える | 下の出力 (1) |
| (2) | 口の所在 | `git grep -n -F` で `fn lost_result(`・`fn check_not_lost(`・`if self.is_lost() {` を引き、`check_not_lost()` の行を数える | 下の出力 (2) |
| (3) | 試験の実行（device に触らない試験と、device の要る試験の `ignored` の数） | `--lib backend_vulkan::lost_check_tests`・`--lib backend_vulkan::lost_invalidation_device_tests`・`--test backend_vulkan_device_lost`・`--test backend_vulkan_unsafe_count` を流す | 下の出力 (3) |
| (4) | 依存 0 と `[[test]]` の 1 節 | `3ae802a0` から HEAD までの `Cargo.lock`・`deps-approved.toml`・`Cargo.toml` の差分、`crates/contract/Cargo.toml` の差分の行、`make deps-check` | 下の出力 (4) |
| (5) | unsafe の数 | `3ae802a0` と HEAD の `backend_vulkan.rs` の `unsafe` の行数と `backend_vulkan_unsafe_count.rs` の `block` | 下の出力 (5) |
| (6) | CI | 時点のコミットの main の push の run のジョブの conclusion と headSha、`verify` のログの 4 本の `ignored` の行 | 下の出力 (6) |

(4)・(5) の `3ae802a0` は、1/3 の 1 つ前のコミット。

出力 (1):

```text
$ git show HEAD:crates/contract/src/backend_vulkan.rs | awk '/^mod lost_check_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[test\]'
2
$ git show HEAD:crates/contract/src/backend_vulkan.rs | awk '/^mod lost_check_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[ignore'
0
$ git show HEAD:crates/contract/src/backend_vulkan.rs | awk '/^mod lost_invalidation_device_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[test\]'
2
$ git show HEAD:crates/contract/src/backend_vulkan.rs | awk '/^mod lost_invalidation_device_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[ignore'
2
$ grep -c '^[[:space:]]*#\[test\]' crates/contract/tests/backend_vulkan_device_lost.rs
2
$ grep -c '^[[:space:]]*#\[ignore' crates/contract/tests/backend_vulkan_device_lost.rs
2
```

出力 (2):

```text
$ git grep -n -F "fn lost_result(" -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:201:fn lost_result(lost: bool, generation: u64) -> Result<(), ContractError> {
$ git grep -n -F "fn check_not_lost(" -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:2973:    fn check_not_lost(&self) -> Result<(), ContractError> {
$ git grep -n -F "if self.is_lost() {" -- crates/contract/src/backend_vulkan.rs
crates/contract/src/backend_vulkan.rs:3496:        if self.is_lost() {
$ grep -c 'check_not_lost()' crates/contract/src/backend_vulkan.rs
9
```

出力 (3):

```text
$ cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::lost_check_tests
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 102 filtered out; finished
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,native-blocking-wait --lib backend_vulkan::lost_invalidation_device_tests
test result: ok. 0 passed; 0 failed; 2 ignored; 0 measured; 136 filtered out; finished
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,native-blocking-wait --test backend_vulkan_device_lost
test result: ok. 0 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished
$ cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished
```

出力 (4):

```text
$ git diff --stat 3ae802a0..HEAD -- Cargo.lock deps-approved.toml Cargo.toml
$ git diff -U0 3ae802a0..HEAD -- crates/contract/Cargo.toml | grep '^[-+]' | grep -v -e '^+++ ' -e '^--- '
+[[test]]
+name = "backend_vulkan_device_lost"
+required-features = ["backend-vulkan", "fault-injection", "native-blocking-wait"]
+
$ make deps-check
終了コード 0
```

出力 (5):

```text
$ git show 3ae802a0:crates/contract/src/backend_vulkan.rs | grep -c unsafe
45
$ git show HEAD:crates/contract/src/backend_vulkan.rs | grep -c unsafe
45
$ git show HEAD:crates/contract/tests/backend_vulkan_unsafe_count.rs | grep 'block:'
            block: 44,
```

出力 (6):

```text
$ gh run view 46650881529 --json conclusion,headSha,jobs --jq '"\(.conclusion) \(.headSha)", (.jobs[]|select(.name=="make verify (fmt + clippy + test)" or .name=="make verify + build-profiles (macos-latest)" or .name=="make deny (cargo-deny)")|"\(.name) \(.conclusion)")'
success 761bf72e53505ae25de5ff07fe2f660efb40ebbc
make deny (cargo-deny) success
make verify (fmt + clippy + test) success
make verify + build-profiles (macos-latest) success
$ gh run view 46650881529 --job 142654757333 --log | grep -oE '(lost_invalidation_device_tests::[a-z_]+|public_operations_after_a_simulated_loss_return_device_lost|a_device_requested_again_after_a_simulated_loss_round_trips_a_copy) \.\.\. ignored, requires a Vulkan device' | sort | uniq -c
      2 a_device_requested_again_after_a_simulated_loss_round_trips_a_copy ... ignored, requires a Vulkan device
      2 lost_invalidation_device_tests::operations_after_a_simulated_loss_return_device_lost_and_change_no_table ... ignored, requires a Vulkan device
      2 lost_invalidation_device_tests::poll_reports_lost_for_a_token_of_the_current_generation_after_a_simulated_loss ... ignored, requires a Vulkan device
      2 public_operations_after_a_simulated_loss_return_device_lost ... ignored, requires a Vulkan device
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | 模擬のロストの後の操作を DeviceLost で拒む | #13454 |
| 2/3 | ロストの後の拒否と作り直しの device の要る試験を ignore 付きで足す | #13455 |
| 3/3 | 完了の条件の確かめ | #13456 |

## 今の値の補い（base 8da468ea）

記録時点の表と既存の節は書き換えない。

- 「所在」の表の `check_not_lost` と `is_lost` の行は、今のコードと違う。`VulkanDevice` の `is_lost` のメソッドは無い。`check_not_lost` は、投入済みの表の錠が空いていれば未回収の投入の fence の状態を取得してロストの印を立て（`observe_pending`）、印があればロストへ移してから、ロストの状態（`LostState`）と呼んだ時点の世代を `lost_result` に渡す。ロストの状態は feature `fault-injection` の無いビルドにもあり、実際のロストの検出（[vulkan-device-loss-detection](vulkan-device-loss-detection.md)）の後にも真になる
- 同じ表の「照らしを呼ぶ所」の行の `poll` は、`is_lost` でなく `check_not_lost` を呼び、`Err` なら `Lost` を返す。`wait_blocking` も最初に `check_not_lost` を呼ぶ
- 確かめ方: `grep -c 'check_not_lost()' crates/contract/src/backend_vulkan.rs`（11）、`grep -c 'fn is_lost(' crates/contract/src/backend_vulkan.rs`（1。`LostState` のメソッド）

## 今の値の補い（base 420345fa）

上の節の値のうち、TASK-393 の 1/3 で変わったもの。上の節の表の行と前の「今の値の補い」の節は作成時の記録のまま書き換えず、現行の値はこの節だけに書く。所在の詳細は [vulkan-offscreen-target](vulkan-offscreen-target.md)。

| 節と値 | 今の値 | 確かめ方 |
| ------ | ------ | -------- |
| 「所在」の「照らしを呼ぶ所」の行 | feature `graphics` のビルドでは、描画先の作成の 2 つ（`create_offscreen_target`・`create_offscreen_target_with_depth`）も、`check_not_lost` を呼んでから入力を照らす | `grep -n 'check_not_lost()' crates/contract/src/backend_vulkan/graphics.rs` |
| 同じ行に無い破棄の操作 | feature `graphics` のビルドの `destroy_offscreen_target` は、`free` と同じく `check_not_lost` を呼ばない。払い出しの世代と識別子が表と合えば、ロストの前に作った描画先を外して解放する | `grep -n 'fn destroy_offscreen_target\|fn take_target' crates/contract/src/backend_vulkan/graphics.rs` |

## 既存の試験との照合（TASK-335 の 1/4）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-335。ポインタのみ）。本節は既存の試験の名前と置き場だけを引く。前の節は書き換えない。この段で足す試験は 0 本。

- 模擬のロストの後の公開の操作が `DeviceLost` を返す試験: `public_operations_after_a_simulated_loss_return_device_lost`（`crates/contract/tests/backend_vulkan_device_lost.rs`）・`lost_invalidation_device_tests::operations_after_a_simulated_loss_return_device_lost_and_change_no_table`（`crates/contract/src/backend_vulkan.rs`）
- 世代が進み理由ごとに 1 回通知される試験: `lost_device_tests::a_simulated_loss_advances_the_generation_and_notifies_once_per_reason`（`crates/contract/src/backend_vulkan.rs`）
- ロストの後に device を取り直して往復が通る試験: `a_device_requested_again_after_a_simulated_loss_round_trips_a_copy`（`crates/contract/tests/backend_vulkan_device_lost.rs`）

確かめ方（どれも device の要る試験で `#[ignore]` 付き。`--ignored` を付けないと `ignored` と数える）:

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,native-blocking-wait --test backend_vulkan_device_lost
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,native-blocking-wait --lib backend_vulkan::lost_device_tests
```

1 本目は 2 件、2 本目は 3 件が `ignored` と数えられる。

## ロストの後の free の遅延解放の試験（TASK-335 の 2/4）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-335。ポインタのみ）。前の節は書き換えない。試験は `crates/contract/tests/backend_vulkan_lost_release.rs` に置く（feature `backend-vulkan`・`fault-injection`・`native-blocking-wait` の下。Apple の target では `backend-vulkan-portability` も要る。[vulkan-apple-build](vulkan-apple-build.md)）。

| 試験 | 内容 |
| ---- | ---- |
| `a_buffer_freed_after_a_simulated_loss_is_held_until_the_gated_copy_completes` | 門で止めたコピーを投入して模擬のロストにした後、コピーに使っていないバッファの `free` は数を増やさず、コピーの元と先の `free` で数が 1、2 になる。ロストの後の `poll` は `Lost` を返し、数は 2 のまま。門を開けてロストの後の `wait_blocking` を繰り返すと、毎回 `DeviceLost` を返しつつ数が 0 になる |
| `a_free_after_a_simulated_loss_of_an_idle_buffer_does_not_panic` | 投入に使っていないバッファを模擬のロストの後に `free` しても panic せず、数は 0 のまま |

どちらも device の要る試験で `#[ignore]` 付き。確かめ方（`--ignored` を付けないと 2 件が `ignored` と数えられる）:

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,native-blocking-wait --test backend_vulkan_lost_release
```

## 今の値の補い（base 07f7f2f9）

上の節の値のうち、TASK-331 の 2/8 で変わったもの。前の節は書き換えない。

- 「所在」の「照らしを呼ぶ所」の行の `download_async` の `check_not_lost` は、`crates/contract/src/backend_vulkan/readback.rs` の `read_back` が呼ぶ（所在は [vulkan-download-async](vulkan-download-async.md)）
- 確かめ方: `git grep -n -F "self.check_not_lost()" -- crates/contract/src/backend_vulkan/readback.rs`
