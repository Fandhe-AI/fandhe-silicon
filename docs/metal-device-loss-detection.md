# Metal の背後実装の実際のデバイスロストの検出（TASK-192）の所在と本リポの現状

TASK-192 の作業のうち、Metal の背後実装の実際のデバイスロストの検出の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-192。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装のファイル | `crates/contract/src/backend_metal.rs` | 同左 |
| ロストとして扱う値 | `imp` の外の定数 `DEVICE_LOSS_CODES`（`[2, 4, 7, 11]`）と、それに当たるかを返す `is_device_loss_code`。値だけで判定する | `grep -n 'const DEVICE_LOSS_CODES\|fn is_device_loss_code' crates/contract/src/backend_metal.rs` |
| コマンドバッファ 1 つの判定 | `imp` の外の `observe_buffer`。`Error` で終わったときだけエラーの値を読み、列の状態（`Failed`・`Done`・`Running`）とロストの印を返す | `grep -n 'fn observe_buffer' crates/contract/src/backend_metal.rs` |
| 印を立てる分類 | `MetalDevice::observe_group`（回収する分類）と `observe_pending`（未回収の列を全部読む。回収しない） | `grep -n 'fn observe_group\|fn observe_pending' crates/contract/src/backend_metal.rs` |
| ロストへの移し | `MetalDevice::enter_observed_loss`（印があれば理由 `Unknown` で移す）と、模擬のロストと共有する本体 `enter_lost` | `grep -n 'fn enter_observed_loss\|fn enter_lost' crates/contract/src/backend_metal.rs` |
| ロストの状態 | `LostState`。feature `fault-injection` の無いビルドにもある。通知先の登録（`DeviceLostNotify`）と模擬のロスト（`FaultHooks`）は `fault-injection` の下のまま | `grep -n 'struct LostState' crates/contract/src/backend_metal.rs` |

## 検出の判定と移し（1/3）

実際のロストとして扱う値は `DEVICE_LOSS_CODES` の 4 つ（2・4・7・11）。Metal の定数との対応は `loss_code_constant_tests` が照らす。

ほかの値と値の無い失敗は、ロストへ移さない。その投入は今までどおり失敗として扱う（`poll` は `Lost`、`poll_ex` は `RuntimeError`、`wait_blocking` は `BackendFailure`）。

`check_not_lost` は、各操作の先頭で、投入した表の未回収の列を全部 `observe_pending` で分類し、ロストの値のコマンドバッファがあれば印を立て、`enter_observed_loss` でロストへ移してから、ロストへ移っていれば呼んだ時点の世代の `DeviceLost` を返す（`poll`・`poll_ex` は `Lost`）。錠の中では印だけを立て、移しは錠の外で行う。

先頭の照らしでロストを見つけたときの値は次のとおり。

| 項目 | 値 |
| ---- | -- |
| 通知の理由 | `DeviceLostReason::Unknown`。その後に操作を重ねて呼んでも、通知は重ねて呼ばれない。通知先の登録は `fault-injection` のビルドにだけある |
| 世代 | ロストへ移したときに進み、その後に操作を重ねて呼んでも変わらない |
| 未完了の完了の callback | 通知の後に `Lost` で呼ばれる |
| その呼び出しの `poll`・`poll_ex` | `Lost` |
| その呼び出しの `wait_blocking` と、`Result` を返すほかの操作 | 移した後の世代の `Err(DeviceLost { generation })` |
| その後の操作 | 模擬のロストの後と同じ（[metal-device-lost](metal-device-lost.md)）。`Result` を返す操作は `DeviceLost`、`poll`・`poll_ex` は `Lost` |
| 移した後の `Device::destroy`・`Drop` | ロストの通知を重ねて呼ばない |

試験のビルドだけ、`MetalDevice` の差し込みの表（`injected_errors`）に置いたコマンドバッファを、`Error` で終わったものとし、差し込んだ値を同じ判定（`observe_buffer`）に通す。製品のビルドには無い。

device に触らない試験は次のとおり。

| 試験 | 置き場 | 内容 |
| ---- | ------ | ---- |
| `only_the_four_listed_codes_are_device_loss` | `loss_detection_tests`（どの OS でも流れる） | -2〜40 と `isize` の端で、当たるのは 2・4・7・11 だけ |
| `a_failed_buffer_with_a_loss_code_raises_the_mark` | 同上 | 4 つの値で `(Failed, true)`、エラーの値は 1 回だけ読む |
| `a_failed_buffer_without_a_loss_code_keeps_the_mark_down` | 同上 | 0・1・3・8・12・-1・`None` で `(Failed, false)` |
| `the_code_is_not_read_unless_the_buffer_failed` | 同上 | 完了は `(Done, false)`、未完了は `(Running, false)` で、エラーの値を読まない |
| `the_loss_codes_are_the_metal_constants` | `imp` の中の `loss_code_constant_tests`（macOS。device に触らない） | 定数の表が `MTLCommandBufferError` の 4 つの定数と同じ並び |
| `the_other_metal_constants_are_not_loss_codes` | 同上 | ほかの 7 つの定数は当たらない |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal --lib loss_detection_tests
cargo test -p fandhe-silicon-contract --features backend-metal --lib loss_code_constant_tests
cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --features backend-metal -- -D warnings
```

`loss_code_constant_tests` は macOS 以外では 0 件になる。

## device の要る試験（2/3）

`crates/contract/src/backend_metal.rs` の `imp` の中の `loss_detection_device_tests`（feature `native-blocking-wait` と `fault-injection` の単体試験のビルド）。どれも Metal の device に触るので `#[ignore]` を付け、通常の確認では走らず `ignored` になる。どの試験も、記録の無い投入（門の試験だけはコピー）を流し、試験のビルドだけの差し込みでその投入のコマンドバッファにエラーの値を持たせる。通知先は具体型の device の `set_lost_callback` で登録する。

| 試験 | 入力 | 照らすこと |
| ---- | ---- | ---------- |
| `each_loss_code_notifies_once_and_later_operations_are_lost` | 4 つの値（2・4・7・11）ごとに新しい device | `poll_ex` が `Lost`、世代が進む。その後の `allocate`・`upload`・`download_blocking`・`submit`・`wait_blocking` が進んだ世代の `DeviceLost`、`poll`・`poll_ex` が `Lost` で、2 回繰り返しても世代は変わらず、通知の列は `lost Unknown` の 1 件 |
| `each_entry_point_that_observes_the_loss_moves_the_device` | 値 2。入口（`poll`・`poll_ex`・`wait_blocking(None)`・`wait_blocking(Some(5 秒))`・`allocate`・`upload`・`submit`）ごとに新しい device | その入口の最初の呼び出しが、`poll`・`poll_ex` は `Lost`、ほかは呼んだ後の世代の `DeviceLost` を返す。世代が進み、通知の列は 1 件 |
| `a_code_that_is_not_a_loss_keeps_the_device_usable` | 0・1・3・8・9・10・12・99 | `poll_ex` が `RuntimeError`、続く `poll` が `Lost`、`wait_blocking(None)` が `BackendFailure`。世代は変わらず通知は 0 件で、続く確保と記録の無い投入の `wait_blocking(None)` が通る |
| `the_notice_comes_before_the_pending_completion_callback` | 門で止めたコピーに `on_complete` を登録し、続く記録の無い投入に値 4 | その投入の `poll` が `Lost`。列は `lost Unknown`、`complete Lost` の順の 2 件。門を開けた後の `poll` も `Lost` で、列は 2 件のまま |
| `destroying_or_dropping_after_a_detected_loss_does_not_notify_again` | 値 11 | 検出の後の `Device::destroy` と `Drop` のどちらでも、通知の列は 1 件のまま |

- 確かめ方: `cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait,fault-injection --lib loss_detection_device_tests`（macOS 以外では 0 件。macOS では `ignored` と数えられる）

## 完了の条件の確かめ（3/3）

時点のコミットは `98008ee8`（`docs/spec` の gitlink は `65e105d83a3d045f75ef0249555130d4ac13f27d`）。device の要る試験は `ignored` と数えられた。

| 項目 | コマンド | 出力 |
| ---- | -------- | ---- |
| (1) 試験の宣言 | 下の「(1) の数え方」の awk | `loss_detection_device_tests test=5 ignore=5; loss_detection_tests test=4; loss_code_constant_tests test=2` |
| (3) device に触らない試験 | `cargo test -p fandhe-silicon-contract --features backend-metal --lib loss_detection_tests` | `test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 208 filtered out; finished` |
| (3) device に触らない試験 | `cargo test -p fandhe-silicon-contract --features backend-metal --test backend_metal_no_recording --test backend_metal_unsafe_count` | `test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished` と `test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished` |
| (4) macOS の型検査 | `cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --features <組> -- -D warnings` | 5 組（`backend-metal`・`backend-metal,native-blocking-wait`・`backend-metal,fault-injection`・`backend-metal,fault-injection,native-blocking-wait`・`backend-metal,test-support,graphics`）とも終了コード 0 |
| (5) 依存と unsafe の個数の試験の期待 | `git diff --stat 5120b8ee 98008ee8 -- Cargo.lock deps-approved.toml crates/contract/tests/backend_metal_unsafe_count.rs`、`make deps-check` | 差は空、`make deps-check` は終了コード 0 |
| (6) CI | `gh run view 46655078874 --json conclusion,headSha,jobs` ほか | conclusion は `success`、headSha は `98008ee8b4546121132a6469750065ce0d0325dc`。3 つのジョブ（`make verify (fmt + clippy + test)`・`make verify + build-profiles (macos-latest)`・`make deny (cargo-deny)`）とも `success`。macOS の job のログの grep は 7 行（device の要る 5 本の `ignored` と定数の 2 本の `ok`） |

- (1) の数え方:

    ```text
    $ awk '/^ *mod loss_[a-z_]*tests \{/{m=$2; d=0} m!=""{d+=gsub(/\{/,"{")-gsub(/\}/,"}"); if($0 ~ /^[[:space:]]*#\[test\]/) t[m]++; if($0 ~ /^[[:space:]]*#\[ignore/) i[m]++; if(d==0) m=""} END{printf "loss_detection_device_tests test=%d ignore=%d; loss_detection_tests test=%d; loss_code_constant_tests test=%d\n", t["loss_detection_device_tests"], i["loss_detection_device_tests"], t["loss_detection_tests"], t["loss_code_constant_tests"]}' crates/contract/src/backend_metal.rs
    loss_detection_device_tests test=5 ignore=5; loss_detection_tests test=4; loss_code_constant_tests test=2
    ```

- (2) 名前の位置:

    ```text
    $ grep -n -e 'fn is_device_loss_code' -e 'fn observe_buffer' -e 'fn observe_group' -e 'fn enter_observed_loss' -e 'mod loss_detection_tests' -e 'mod loss_code_constant_tests' -e 'mod loss_detection_device_tests' crates/contract/src/backend_metal.rs
    1287:fn is_device_loss_code(code: isize) -> bool {
    1297:fn observe_buffer(
    4750:        fn observe_group(&self, group: &[CommandBuffer]) -> GroupState {
    4782:        fn enter_observed_loss(&self) -> Result<(), ContractError> {
    12692:    mod loss_code_constant_tests {
    13010:    mod loss_detection_device_tests {
    17781:mod loss_detection_tests {
    ```

- (6) の CI の詳細:

    ```text
    $ gh run list --branch main --event push --commit 98008ee8b4546121132a6469750065ce0d0325dc --workflow ci.yml --json databaseId --jq '.[].databaseId'
    46655078874
    $ gh run view 46655078874 --json conclusion,headSha --jq '.conclusion + " " + .headSha'
    success 98008ee8b4546121132a6469750065ce0d0325dc
    $ gh run view --job 142669558025 --log | grep -oE '(loss_detection_device_tests|loss_code_constant_tests)::[a-z_]+ \.\.\. (ok|ignored, touches the Metal device; run only in a dedicated device session)' | sort | uniq -c
          8 loss_code_constant_tests::the_loss_codes_are_the_metal_constants ... ok
          8 loss_code_constant_tests::the_other_metal_constants_are_not_loss_codes ... ok
          2 loss_detection_device_tests::a_code_that_is_not_a_loss_keeps_the_device_usable ... ignored, touches the Metal device; run only in a dedicated device session
          2 loss_detection_device_tests::destroying_or_dropping_after_a_detected_loss_does_not_notify_again ... ignored, touches the Metal device; run only in a dedicated device session
          2 loss_detection_device_tests::each_entry_point_that_observes_the_loss_moves_the_device ... ignored, touches the Metal device; run only in a dedicated device session
          2 loss_detection_device_tests::each_loss_code_notifies_once_and_later_operations_are_lost ... ignored, touches the Metal device; run only in a dedicated device session
          2 loss_detection_device_tests::the_notice_comes_before_the_pending_completion_callback ... ignored, touches the Metal device; run only in a dedicated device session
    ```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | 実際のデバイスロストを検出してロストへ移す | #13375 |
| 2/3 | ロストの検出の device の要る試験を ignore 付きで足す | #13376 |
| 3/3 | 完了の条件の確かめ | #13377 |
