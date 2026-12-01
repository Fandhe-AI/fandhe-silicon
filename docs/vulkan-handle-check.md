# Vulkan の背後実装のハンドルの検証と free の無視（TASK-330）の所在と本リポの現状

TASK-330 の作業のうち、Vulkan の背後実装の `upload`・`download_blocking`・`free` に、表に無い識別子・偽造・解放の後・世代違い・別の device のバッファのハンドルを渡す試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-330。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| ハンドルの照らしと `free` | `crates/contract/src/backend_vulkan.rs` の `VulkanDevice::entry_mut`・`free` と、関数 `remove_issued` | `git grep -n "fn entry_mut\|fn free\|fn remove_issued" -- crates/contract/src/backend_vulkan.rs` |
| 照らす順と返す値 | device の識別子が違えば `DeviceMismatch`、世代が違えば `InvalidArgument`、表に識別子が無ければ `InvalidArgument`。`free` は device の識別子が違えば戻り、識別子と世代が合わなければ戻る | 上の関数の本体と、下の試験 |
| 試験の置き場 | `crates/contract/tests/backend_vulkan_handle_check.rs`。`required-features` は `backend-vulkan`・`native-blocking-wait`（`crates/contract/Cargo.toml` の `[[test]]`） | `git grep -n "backend_vulkan_handle_check" -- crates/contract/Cargo.toml` |
| 範囲と用途の検査 | [vulkan-upload-download.md](./vulkan-upload-download.md)（TASK-329） | 同頁の「確かめ方」 |

## device の要る試験（1/2）

公開の口（`Device::memory`）だけを呼ぶ統合の試験。ハンドルは `BufferHandle::__backend_new` で作る。どの試験も本体を別のスレッドで流し、30 秒で打ち切る。

| 試験 | 確かめること |
| ---- | ------------ |
| `unknown_or_forged_handles_are_rejected_by_upload_and_download_blocking` | 長さ 16 のバッファに `0x5A` を書き、自 device の識別子のままの 4 通りの偽造のハンドルは `upload`・`download_blocking` とも `InvalidArgument`。device の識別子の全ビットを反転したハンドルは 2 つの口とも `DeviceMismatch`。最後の読み戻しは `0x5A` の 16 バイト |
| `two_devices_do_not_accept_each_others_buffers` | 2 つの device の最初のバッファは識別子が同じで device の識別子が違う。`0xA1`・`0xB2` を書き、互いのハンドルを渡した `upload`・`download_blocking` はどれも `DeviceMismatch`。最後の読み戻しは `0xA1`・`0xB2` の 16 バイトずつ |
| `freeing_unknown_or_forged_handles_is_ignored_and_keeps_own_buffers` | 2 つのバッファに `0x11`・`0x22` を書き、偽造のハンドル 5 通りを `free` に渡した後も読み戻しは `0x11`・`0x22` のまま。続けて `0x33`・`0x44` を書いて読み戻せる |
| `freeing_another_devices_handle_keeps_the_buffer_with_the_same_id` | 2 つの device の最初のバッファ（識別子が同じ）に `0xA1`・`0xB2` を書き、一方のハンドルの写しをもう一方の `free` に渡した後も、2 つの読み戻しは変わらない |

偽造のハンドルの作り方:

| 偽造 | 作り方 |
| ---- | ------ |
| 識別子 0 | 自 device のハンドルの識別子を 0 にする |
| 識別子 `u64::MAX` | 自 device のハンドルの識別子を `u64::MAX` にする |
| 解放の後の写し | 別に確保したバッファを `free` する前に写したハンドル |
| 世代 +1 | 自 device のハンドルの世代を 1 つ進める |
| device の識別子の反転 | 自 device のハンドルの device の識別子の全ビットを反転する |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan,native-blocking-wait --test backend_vulkan_handle_check
```

4 件が `ignored` と数えられる形で通る。device の要る試験を流すときは、同じコマンドの末尾に `-- --ignored` を付ける。

## 完了の条件の確かめ（2/2）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-330。ポインタのみ）。時点のコミットは `c4b25b68`（1/2 のマージの commit）。

| # | 確かめ | コマンド | 結果 |
| - | ------ | -------- | ---- |
| (1) | device の要る試験の宣言 | `cargo test -p fandhe-silicon-contract --features backend-vulkan,native-blocking-wait --test backend_vulkan_handle_check` | `0 passed; 0 failed; 4 ignored`、終了コード 0 |
| (2) | 試験の名前 | `git grep -n "fn <名前>" -- crates/contract/tests/backend_vulkan_handle_check.rs`（4 本を 1 つずつ） | 4 本とも 1 行ずつ出る |
| (3) | 本体に差が無いこと | `git diff --stat c7eb1e17 c4b25b68 -- crates/contract/src` | 出力が空 |
| (4) | 個数テスト | `cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count` | `1 passed`、終了コード 0 |
| (5) | 依存の検査 | `make deps-check` と `grep -c '^\[\[approval\]\]' deps-approved.toml` | 終了コード 0、6 |
| (6) | CI | `gh run view 46280542147 --json conclusion,headSha,jobs` | 下の出力 (6) |

出力 (1):

```text
$ cargo test -p fandhe-silicon-contract --features backend-vulkan,native-blocking-wait --test backend_vulkan_handle_check
running 4 tests
test result: ok. 0 passed; 0 failed; 4 ignored; 0 measured; 0 filtered out; finished in 0.00s
終了コード 0
```

出力 (2):

```text
$ git grep -n "fn unknown_or_forged_handles_are_rejected_by_upload_and_download_blocking" -- crates/contract/tests/backend_vulkan_handle_check.rs
crates/contract/tests/backend_vulkan_handle_check.rs:132:fn unknown_or_forged_handles_are_rejected_by_upload_and_download_blocking() {
$ git grep -n "fn two_devices_do_not_accept_each_others_buffers" -- crates/contract/tests/backend_vulkan_handle_check.rs
crates/contract/tests/backend_vulkan_handle_check.rs:173:fn two_devices_do_not_accept_each_others_buffers() {
$ git grep -n "fn freeing_unknown_or_forged_handles_is_ignored_and_keeps_own_buffers" -- crates/contract/tests/backend_vulkan_handle_check.rs
crates/contract/tests/backend_vulkan_handle_check.rs:205:fn freeing_unknown_or_forged_handles_is_ignored_and_keeps_own_buffers() {
$ git grep -n "fn freeing_another_devices_handle_keeps_the_buffer_with_the_same_id" -- crates/contract/tests/backend_vulkan_handle_check.rs
crates/contract/tests/backend_vulkan_handle_check.rs:233:fn freeing_another_devices_handle_keeps_the_buffer_with_the_same_id() {
```

出力 (3):

```text
$ git diff --stat c7eb1e17 c4b25b68 -- crates/contract/src
```

出力 (4):

```text
$ cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.03s
終了コード 0
```

出力 (5):

```text
$ make deps-check
[deps-check.sh] ok: all dependency requirements are pinned to =x.y.z and match deps-approved.toml
終了コード 0
$ grep -c '^\[\[approval\]\]' deps-approved.toml
6
```

出力 (6):

```text
$ gh run view 46280542147 --json conclusion,headSha,jobs --jq '"\(.conclusion) \(.headSha)", (.jobs[]|select(.name=="make verify (fmt + clippy + test)" or .name=="make verify + build-profiles (macos-latest)" or .name=="make deny (cargo-deny)")|"\(.name) \(.conclusion)")'
success c4b25b68489bb71fc32251fc64516397d12a58ee
make verify (fmt + clippy + test) success
make verify + build-profiles (macos-latest) success
make deny (cargo-deny) success
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/2 | ハンドルの検証と free の無視の device の要る試験を ignore 付きで足す | #4391 |
| 2/2 | 完了の条件の確かめ | #4392 |

## 今の値の補い（base fc164b7）

上の節の値のうち、TASK-618 の 1/3 で変わったもの。上の節の表の行は作成時の記録のまま書き換えず、現行の値はこの節だけに書く。所在の詳細は [vulkan-copy-clear](vulkan-copy-clear.md)。

| 節と値 | 今の値 | 確かめ方 |
| ------ | ------ | -------- |
| 「所在」の「照らす順と返す値」の行の `free` | 識別子と世代が合ったバッファは、コピー・クリアで最後に使った投入が終わっていなければ、表から外して解放を保留する（ゼロ化と再利用の一覧への回しは、その投入が終わった後） | `grep -n 'fn free' crates/contract/src/backend_vulkan.rs` |
