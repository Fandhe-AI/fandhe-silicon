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
