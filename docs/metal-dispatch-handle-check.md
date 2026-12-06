# Metal の背後実装の dispatch に渡すハンドルの拒否の試験（TASK-434）の所在と本リポの現状

TASK-434 の作業のうち、Metal の背後実装の `dispatch_ex` に、別の device のバッファと `free` の後のハンドルを渡す device の要る試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-434。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 口 | `crates/contract/src/backend_metal.rs` の `impl CommandQueue for MetalDevice` の `dispatch_ex` | `git grep -n -F "fn dispatch_ex(" -- crates/contract/src/backend_metal.rs` |
| バッファのハンドルの照らし | 同じファイルの `with_buffer`。device の識別子、表、世代の順に照らし、device の識別子が違えば `DeviceMismatch`、表に無ければ `InvalidArgument` の `buffer handle is not in this device's table` を返す | `git grep -n -F "fn with_buffer<" -- crates/contract/src/backend_metal.rs` |
| 解放 | 同じファイルの `impl MemoryOps for MetalDevice` の `free`。払い出したときの世代と一致するハンドルの項目を表から外す | `git grep -n -F "fn free(" -- crates/contract/src/backend_metal.rs` |
| 試験 | 同じファイルの `imp::dispatch_check_device_tests` module（macOS だけ。`#[cfg(test)]`。追加の feature は要らない。`#[ignore]` 付き） | 下の「確かめ方」 |

## device の要る試験（1/3）

device に触る試験で、`#[ignore = "touches the Metal device; run only in a dedicated device session"]` を付ける。カーネルは試験が MSL で渡し、1 回の dispatch が 4 バイトの数え先に 4 を足す。

| 試験 | 呼ぶ口 | 入力 | 照らす値 |
| ---- | ------ | ---- | -------- |
| `dispatch_handle_buffer_of_another_device_with_the_same_id_is_rejected_and_untouched` | `dispatch_ex` | 2 つの device で最初に 16 バイトのバッファを確保する（内部 id は同じ）。それぞれに異なる既知の内容を書く。通る `dispatch_ex` を 1 件記録した記録先に、別の device のバッファを束縛した `dispatch_ex` を渡す | 内部 id が等しく device の識別子が違う。拒否は `DeviceMismatch` で、記録は 1 件のまま。投入した後の数え先は 4。どちらのバッファの 16 バイトも書き込んだ内容のまま |

同じ口の近い入力を照らす既存の試験（どれも `crates/contract/src/backend_metal.rs`）:

| 試験 | module | 照らす値 |
| ---- | ------ | -------- |
| `dispatch_entries_reject_a_pipeline_of_another_device_with_the_same_id` | `imp::dispatch_check_device_tests` | 別の device の同じ内部 id のパイプラインは 3 つの口で `DeviceMismatch` で、記録先の前の記録は変わらない |
| `record_time_rejections_leave_the_encoder_records_unchanged` | `imp::device_tests::dispatch`（feature `native-blocking-wait`） | 別の device のバッファは `DeviceMismatch` で、記録先の前の記録は変わらない |
| `the_listed_operations_issue_nothing_after_the_loss` | `imp::lost_invalidation_device_tests`（feature `native-blocking-wait`・`fault-injection`） | 模擬のロストの後は、`dispatch` を含む並べた操作が `DeviceLost` を返す |

## device の要る試験（2/3）

1/3 と同じ module・同じ属性・同じカーネル。ロストの後の `DeviceLost` は、上の表の `the_listed_operations_issue_nothing_after_the_loss` が照らす。

| 試験 | 呼ぶ口 | 入力 | 照らす値 |
| ---- | ------ | ---- | -------- |
| `dispatch_handle_freed_handle_is_rejected_with_the_table_message` | `dispatch_ex` | 16 バイトのバッファを確保して `free` の前にハンドルを `BufferHandle::__backend_new` で写し、`free` する。通る `dispatch_ex` を 1 件記録した記録先に写しを束縛した `dispatch_ex` を渡し、続けて有効なバッファの `dispatch_ex` を渡す | 拒否は `InvalidArgument` で文は `buffer handle is not in this device's table`（全文一致）。拒否の前後で記録は 1 件のまま、有効なバッファの `dispatch_ex` の後は 2 件。投入した後の数え先は 8 |

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::imp::dispatch_check_device_tests::dispatch_handle_
cargo clippy -p fandhe-silicon-contract --all-targets --features backend-metal -- -D warnings
cargo test -p fandhe-silicon-contract --features backend-metal --test backend_metal_unsafe_count
```

macOS では `dispatch_handle_` の絞りで 2 本の試験が `ignored` と数えられる。device のある環境では `-- --ignored` を付けて流す。

## 完了の条件の確かめ（3/3）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-434。ポインタのみ）。

時点のコミット: `70b9b261`。1/3 の squash は `3fa55338`、2/3 の squash は `3dc8162b`（`70b9b261` の祖先）。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | `70b9b261` の `backend_metal.rs` の `dispatch_check_device_tests` に `grep -c` を当てる | 出力 (1) |
| (2) | 試験の名前 | `git grep -n` で 5 個の関数名を 1 つずつ引く（行番号は出力のとおりで、名前で引く） | 出力 (2) |
| (3) | 照らしの所在 | `git grep -n -F` で 3 つの字句を引く | 出力 (3) |
| (4) | macOS の型検査 | `--target aarch64-apple-darwin` の clippy の 4 組の終了コード | 出力 (4) |
| (5) | 依存 | 1/3 と 2/3 の squash の、それぞれの親との依存のファイルの差と `make deps-check` の終了コード | 出力 (5) |
| (6) | unsafe | `3fa55338^` と `3dc8162b` の `backend_metal.rs` の `grep -c unsafe` と個数の試験 | 出力 (6) |
| (7) | 変えたファイル | 1/3 と 2/3 の squash の、それぞれの親との差のファイル名 | 出力 (7) |
| (8) | CI | `3dc8162b` を祖先に持つ main の push の run の conclusion と、`verify-macos` のログの `dispatch_handle_` の `ignored` の行 | 出力 (8) |

(4) の `cargo clippy` と (5) の `make deps-check` と (6) の個数の試験の `cargo test` は作業木で流した。2/3 の squash の push の run は後の push で打ち切られたので、(8) は `3dc8162b` を祖先に持つ後の main の run を引く。

出力 (1):

```text
$ git show 70b9b261:crates/contract/src/backend_metal.rs | awk '/^    mod dispatch_check_device_tests \{$/{f=1} f{print} f&&/^    }$/{exit}' | grep -c '^[[:space:]]*#\[test\]'
7
$ git show 70b9b261:crates/contract/src/backend_metal.rs | awk '/^    mod dispatch_check_device_tests \{$/{f=1} f{print} f&&/^    }$/{exit}' | grep -c '^[[:space:]]*#\[ignore'
7
```

出力 (2):

```text
$ git grep -n -e "fn dispatch_handle_buffer_of_another_device_with_the_same_id_is_rejected_and_untouched(" -e "fn dispatch_handle_freed_handle_is_rejected_with_the_table_message(" -e "fn dispatch_entries_reject_a_pipeline_of_another_device_with_the_same_id(" -e "fn record_time_rejections_leave_the_encoder_records_unchanged(" -e "fn the_listed_operations_issue_nothing_after_the_loss(" 70b9b261 -- crates/contract/src/backend_metal.rs
70b9b261:crates/contract/src/backend_metal.rs:13885:            fn record_time_rejections_leave_the_encoder_records_unchanged() {
70b9b261:crates/contract/src/backend_metal.rs:19400:        fn the_listed_operations_issue_nothing_after_the_loss() {
70b9b261:crates/contract/src/backend_metal.rs:19998:        fn dispatch_entries_reject_a_pipeline_of_another_device_with_the_same_id() {
70b9b261:crates/contract/src/backend_metal.rs:20139:        fn dispatch_handle_buffer_of_another_device_with_the_same_id_is_rejected_and_untouched() {
70b9b261:crates/contract/src/backend_metal.rs:20183:        fn dispatch_handle_freed_handle_is_rejected_with_the_table_message() {
```

出力 (3):

```text
$ git grep -n -F -e "fn with_buffer<" -e "fn dispatch_ex(" -e "buffer handle is not in this device's table" 70b9b261 -- crates/contract/src/backend_metal.rs
70b9b261:crates/contract/src/backend_metal.rs:891:            "buffer handle is not in this device's table".into(),
70b9b261:crates/contract/src/backend_metal.rs:6267:            Err(invalid("buffer handle is not in this device's table"))
70b9b261:crates/contract/src/backend_metal.rs:8801:        fn with_buffer<R>(
70b9b261:crates/contract/src/backend_metal.rs:8812:                    "buffer handle is not in this device's table".into(),
70b9b261:crates/contract/src/backend_metal.rs:8839:                    "buffer handle is not in this device's table".into(),
70b9b261:crates/contract/src/backend_metal.rs:8851:                    "buffer handle is not in this device's table".into(),
70b9b261:crates/contract/src/backend_metal.rs:9360:        fn dispatch_ex(
70b9b261:crates/contract/src/backend_metal.rs:20083:                "buffer handle is not in this device's table",
70b9b261:crates/contract/src/backend_metal.rs:20179:        /// `buffer handle is not in this device's table` で、記録先の前の記録を変えない。
70b9b261:crates/contract/src/backend_metal.rs:20202:                "buffer handle is not in this device's table",
```

出力 (4):

```text
$ cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --features backend-metal -- -D warnings > /dev/null 2>&1; echo "exit=$?"
exit=0
$ cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --features backend-metal,native-blocking-wait -- -D warnings > /dev/null 2>&1; echo "exit=$?"
exit=0
$ cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --features backend-metal,test-support -- -D warnings > /dev/null 2>&1; echo "exit=$?"
exit=0
$ cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --features backend-metal,native-blocking-wait,test-support -- -D warnings > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (5):

```text
$ git diff --stat 3fa55338^ 3fa55338 -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml crates/contract/tests/backend_metal_unsafe_count.rs
$ git diff --stat 3dc8162b^ 3dc8162b -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml crates/contract/tests/backend_metal_unsafe_count.rs
$ make deps-check > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (6):

```text
$ git show 3fa55338^:crates/contract/src/backend_metal.rs | grep -c unsafe
25
$ git show 3dc8162b:crates/contract/src/backend_metal.rs | grep -c unsafe
25
$ cargo test -p fandhe-silicon-contract --features backend-metal --test backend_metal_unsafe_count 2>&1 | grep -E '^(running|test result:)'
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.08s
```

出力 (7):

```text
$ git diff --name-only 3fa55338^ 3fa55338
crates/contract/src/backend_metal.rs
docs/metal-dispatch-handle-check.md
$ git diff --name-only 3dc8162b^ 3dc8162b
crates/contract/src/backend_metal.rs
docs/metal-dispatch-handle-check.md
```

出力 (8):

```text
$ git merge-base --is-ancestor 3dc8162b 70b9b261; echo "exit=$?"
exit=0
$ gh run view 47670172462 --json conclusion,headSha --jq '.conclusion, .headSha'
success
70b9b26184b0eb9793ff8c4dfdd67e5f776f19f4
$ gh run view 47670172462 --json jobs --jq '.jobs[] | select(.name=="make verify (fmt + clippy + test)" or .name=="make deny (cargo-deny)" or .name=="make verify + build-profiles (macos-latest)") | [.name, .conclusion] | @tsv'
make deny (cargo-deny)	success
make verify (fmt + clippy + test)	success
make verify + build-profiles (macos-latest)	success
$ gh run view 47670172462 --job 146148111956 --log | grep -oE 'backend_metal::imp::dispatch_check_device_tests::dispatch_handle_[a-z_]+ \.\.\. ignored, touches the Metal device; run only in a dedicated device session' | sort | uniq -c
      8 backend_metal::imp::dispatch_check_device_tests::dispatch_handle_buffer_of_another_device_with_the_same_id_is_rejected_and_untouched ... ignored, touches the Metal device; run only in a dedicated device session
      8 backend_metal::imp::dispatch_check_device_tests::dispatch_handle_freed_handle_is_rejected_with_the_table_message ... ignored, touches the Metal device; run only in a dedicated device session
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | 同じ番号の別 device のバッファを渡す dispatch の拒否と相手のバッファの不変の device の要る試験を ignore 付きで足す | #4779 |
| 2/3 | free したハンドルを渡す dispatch_ex の拒否と文言の device の要る試験を ignore 付きで足す | #4781 |
| 3/3 | 完了の条件の確かめ | #21682 |
