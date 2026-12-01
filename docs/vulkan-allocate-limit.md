# Vulkan の背後実装の確保の上限と模擬の OOM の後の継続の試験（TASK-328）の所在と本リポの現状

TASK-328 の作業のうち、Vulkan の背後実装の確保の上限の device の要る試験と、模擬の OOM の後の継続の device の要る試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-328。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装のファイル | `crates/contract/src/backend_vulkan.rs` | 同左 |
| 確保の上限の検査 | `allocate` が共通の `validate_allocation_size` を呼ぶ。上限の捕捉と確保の部品は [vulkan-buffer-pool](vulkan-buffer-pool.md) | `git grep -n -F "validate_allocation_size(byte_len, self.limits.max_buffer_bytes)?;" -- crates/contract/src/backend_vulkan.rs` |
| 確保の回数 | `VulkanDevice` の欄 `native_allocation_calls` と、試験専用の口 `test_native_allocation_calls`（どちらも `#[cfg(test)]`。製品のビルドには無い）。試験が照らすのは、上限で拒んだ `allocate` では増えず、新しいバッファを作った `allocate` で 1 増えること | `git grep -n "native_allocation_calls" -- crates/contract/src/backend_vulkan.rs` |
| 試験 | 同じファイルの `allocate_limit_device_tests` | 下の「確かめ方」 |

## 上限の確保の device の要る試験（1/3）

device に触る試験で、どれも `#[ignore = "requires a Vulkan device"]` を付ける。device は `open_device` で作った具体型で、`max_buffer_bytes` を 1 MiB（1,048,576 バイト）に下げる。捕捉した上限が 1 MiB より小さい device では、上限を書き換えずに失敗する。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `one_byte_over_the_limit_is_rejected_without_the_native_call` | 上限 + 1 バイトの `allocate` | `CommandQueue::max_buffer_bytes` は 1,048,576。`allocate` は共通の `validate_allocation_size` の拒否の値（`InvalidArgument`）。確保の回数は 0。バッファの表・再利用の一覧・解放の保留は 0 件 |
| `a_rejected_allocation_leaves_the_next_one_at_the_limit_working` | 上限 + 1 バイトの `allocate` を 2 回と、上限ちょうどの `allocate` を 1 回 | 上限 + 1 バイトの 2 回は上の `InvalidArgument` で、確保の回数は 0。上限ちょうどの確保は `Ok` で、`size()` は 1,048,576、確保の回数は 1、バッファの表は 1 件・再利用の一覧と解放の保留は 0 件 |

| 項目 | 値 |
| ---- | -- |
| module | `allocate_limit_device_tests`（`crates/contract/src/backend_vulkan.rs`） |
| `cfg` | `#[cfg(test)]` |

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::allocate_limit_device_tests
```

2 件が `ignored` と数えられる。
