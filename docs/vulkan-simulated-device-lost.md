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

## 模擬のロスト（2/4）

`backend-vulkan` と `fault-injection` の両方を付けたビルドで、`Device::fault_hooks()` が `Some` を返し、`simulate_device_lost` と `DeviceLostNotify::set_lost_callback` が使える。

### 所在

| 項目 | 事実 |
| ---- | ---- |
| 状態の型 | `LostState`（記録した理由と通知先を `Mutex` の中に持つ。device に触らない） |
| 源が尽きたことを表す型 | `GenerationExhausted` |
| `fault_hooks` | `impl Device for VulkanDevice` の中で `Some(self)` を返す |
| `FaultHooks` の実装 | `impl FaultHooks for VulkanDevice` |
| `DeviceLostNotify` の実装 | `impl DeviceLostNotify for VulkanDevice` |
| 試験の module | `lost_state_tests`（Vulkan の API を呼ばず、`#[ignore]` を付けない） |

### `simulate_device_lost` の動き

| 呼び出し | 結果 |
| -------- | ---- |
| 1 回目 | 理由を記録し、世代を源から取り直して書き、登録してある通知先を錠を放してから 1 回呼ぶ。`Ok(())` |
| 2 回目以降 | 何も変えない。`Ok(())` |
| 世代の源が尽きているとき | 理由・世代・通知先を変えない。`BackendFailure`（op は `simulate_device_lost`） |

### ロストの後の操作

ロストを受けた後の `allocate`・`submit`・`submit_many` は、先頭の照らし（`check_not_lost`）で取り直した世代の `DeviceLost` を返し、何も確保・投入しない。device の要る試験は `operations_are_rejected_with_device_lost_after_a_simulated_loss`（`#[ignore]` 付き）。

### 通知先の登録の動き

- 後の登録が前の登録を置き換える
- ロストの後の登録は保持するだけで、呼ばない
- 通知先は錠を放してから呼ぶので、通知先の中から同じ状態の理由を読んでも詰まらない

### 単体試験

| 試験 | 照らす値 |
| ---- | -------- |
| `the_first_loss_takes_the_generation_and_calls_once` | 世代 1・源 5 の 1 回目は `Ok(true)`、世代 5・源 6・理由 `Unknown`・受けた列 `[Unknown]`。続く 2 回目は `Ok(false)` で、世代 5・源 6・理由 `Unknown`・列 `[Unknown]` のまま |
| `an_exhausted_source_leaves_the_state_unchanged` | 源が `u64::MAX` のとき `Err(GenerationExhausted)`、世代 1・源 `u64::MAX`・理由 `None`・呼ばれた回数 0 |
| `a_later_registration_replaces_the_earlier_one` | A・B の順に登録して `Destroyed` で失う。A は空、B は `[Destroyed]` |
| `a_callback_registered_after_the_loss_is_not_called` | 通知先なしの 1 回目は `Ok(true)`。後から登録した C は、2 回目の `Ok(false)` の後も空 |
| `the_callback_runs_after_the_lock_is_released` | 通知先の中で読んだ理由の列が `[Some(ValidationError("simulated"))]` |

### 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection --lib backend_vulkan
```
