# Vulkan の背後実装の模擬のロスト

TASK-2933 の作業のうち、Vulkan の背後実装の世代の読み方の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-2933。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装 | `crates/contract/src/backend_vulkan.rs` の 1 ファイル | ファイルを開く |
| cfg | feature `backend-vulkan` かつ `not(target_arch = "wasm32")` | `crates/contract/src/lib.rs` |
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
