# Vulkan の背後実装の試験用の門

TASK-332 の作業のうち、Vulkan の背後実装の試験用の門 `arm_gate`・`open_gate` の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-332。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装 | `crates/contract/src/backend_vulkan.rs` の 1 ファイル | `crates/contract/src/backend_vulkan.rs` |
| 口 | `VulkanDevice` の `FaultHooks` の `arm_gate`・`open_gate` | `grep -n 'fn arm_gate\|fn open_gate' crates/contract/src/backend_vulkan.rs` |
| cfg | feature `backend-vulkan` と `fault-injection`、かつ `not(target_arch = "wasm32")` | `crates/contract/src/lib.rs` |
| 非公開の型と関数 | `GateValues`・`GateInner`・`signal_gate`・`spawn_gate_expiry`・`gate_available`・`GATE_EXPIRY` | `grep -n 'struct GateValues\|struct GateInner\|fn signal_gate\|fn spawn_gate_expiry\|fn gate_available\|const GATE_EXPIRY' crates/contract/src/backend_vulkan.rs` |
| 試験 | 同じファイルの `gate_value_tests` module。device に触らない | `cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection --lib backend_vulkan::gate_value_tests` |

## 門の仕込みと開け（1/3）

### 門を使える device

- feature `fault-injection` のビルドだけで、device の作成のときに実効の版が 1.2 以上かつ variant が 0 なら `get_physical_device_features2`（`pNext` に `VkPhysicalDeviceTimelineSemaphoreFeatures`）で機能を取得する
- 機能がある device だけ、`create_device` の `pNext` に同じ型で `timeline_semaphore` を有効にして作る。拡張は有効にしない
- 上の条件を満たす device が門を使える。満たさない device は `arm_gate` が `Unsupported` を返す

### arm_gate と open_gate

| 呼び出し | 条件 | 返す値と状態 |
| -------- | ---- | ------------ |
| `arm_gate` | 門を使えない device | `Unsupported { op: "arm_gate", backend: Vulkan }` |
| `arm_gate` | 門を使える device で最初の呼び出し | 初めの値 0 の timeline semaphore を 1 つ作って `Ok`。門を仕込む |
| `arm_gate` | semaphore の作成に失敗 | `BackendFailure { op: "arm_gate" }`。状態は変わらない |
| `arm_gate` | 2 回目以降 | semaphore を作り直さず、門を仕込んで `Ok` |
| `open_gate` | 仕込みがあり、積んだ値が開けた値より大きい | 仕込みを外し、積んだ最大の値まで CPU から signal して `Ok` |
| `open_gate` | 開けていない値が無い、または門を使えない device | `Ok`。何度呼んでもよい |
| `open_gate` | signal の失敗 | `BackendFailure { op: "open_gate" }` |

### 投入で門を待つ条件と値の進み方

- 投入は `submit` と `submit_many` のどちらも `submit_empty` を通る。投入の表の錠、次に門の錠の順に取る
- 仕込みが無い投入は、これまでの形のまま投入する
- 仕込みがあり、semaphore があれば、見張りのスレッドを起こしてから、`SubmitInfo` に門の semaphore を 1 つ（段は `ALL_COMMANDS`、`pNext` の `VkTimelineSemaphoreSubmitInfo` が待ちの値を持つ）つないで投入する

| 場合 | 門の値の状態 | 返す値 |
| ---- | ------------ | ------ |
| 投入が成功 | 仕込みを外し、積んだ最大の値を投入の値にする | 印 |
| `queue_submit` が失敗 | 仕込みを残し、積んだ最大の値を投入の値にする（値は使い回さない） | 投入の失敗の値 |
| 見張りのスレッドを起こせない | 値は進めず、仕込みも残す | `BackendFailure { op: "submit" または "submit_many" }`（文字列の頭は `gate expiry thread could not start: `） |
| 値が尽きた、または semaphore が無い | 値は進めない | `BackendFailure`（文字列は `gate is not available`） |
| 投入の前に拒む呼び出し（空でない `wait`・別 device の記録先・空の列など） | 門に触らず、仕込みは残る | これまでの拒む値 |

- `submit_many` の列は 1 つの門を待つ
- 作った fence と command buffer は、見張りを起こせないとき・値が尽きたときにその場で解放する

### 見張りのスレッド

- 名前は `vulkan-gate-expiry`。`GATE_EXPIRY`（500 ms）だけ眠り、門の錠だけを取る
- 値の門が閉じたままなら、その値まで CPU から signal する。失敗したときは 20 ms 空けて最大 3 回まで試す
- 3 回とも失敗したときは最後の失敗を門の錠の中の `expiry_failure` に残す。残っている間は、後続の `arm_gate`・`open_gate`・投入が `BackendFailure` を返す

### Drop

- 最初に門の錠を取り、開けていない値があれば signal して、device と semaphore を錠から外す
- signal に失敗したときは、投入の表を手放し、command pool・device・instance も破棄せずに手放す。`vkDeviceWaitIdle` は呼ばない
- 今の待ちと解放の後、手放していなければ、取り出した semaphore を 1 回だけ破棄する

### 試験

| 試験 | 確かめること |
| ---- | ------------ |
| `gate_values_without_an_arm_wait_for_nothing` | 仕込まなければ `next_wait` は `Ok(None)` |
| `gate_values_arm_twice_make_one_gate_and_issue_clears_the_arm` | 2 回の `arm` は `Ok(Some(1))`。`issue(1)` で `Ok(None)`、次の `arm` で `Ok(Some(2))` |
| `gate_values_skip_keeps_the_arm_and_consumes_the_value` | `skip(1)` の後の `next_wait` は `Ok(Some(2))` |
| `gate_values_open_all_without_issued_gates_is_none_and_clears_the_arm` | 積んだ門が無ければ `open_all` は `None`。仕込みは外れる |
| `gate_values_open_all_returns_the_highest_issued_value_once` | 2 つ積んで仕込んだ後の `open_all` は `Some(2)`。仕込みが外れ、`opened(2)` の後は `None` |
| `gate_values_expire_opens_only_a_closed_gate` | `expire` は閉じたままの値だけ `Some`。開けた値は `None` |
| `gate_values_opened_never_lowers` | `opened` は開けた値を下げない |
| `gate_values_next_wait_fails_when_the_values_run_out` | 積んだ値が `u64::MAX` のとき `next_wait` は `Err(())` |
| `gate_available_requires_variant_zero_version_1_2_and_the_feature` | 1.2・1.3 で機能ありは `true`。1.2 で機能なし・1.1・variant が 0 でない版は `false` |
| `gate_expiry_is_500_ms` | `GATE_EXPIRY` は 500 ms |

## 確かめ方

```text
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection --lib backend_vulkan
cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count
```

- 1 行目は `failed` が 0。device の要る試験は `ignored` と数えられる
- 2 行目は 1 passed。個数テストの `block` は 39

## device の要る試験（2/3）

module `gate_device_tests` は feature `fault-injection` を付けたときだけコンパイルされる。どれも device が要る試験として無視の印を付けてあり、`ComputeOnly`・`ProductIndependent` の device を開く。口は `fandhe_silicon_core::fault::inject(device.fault_hooks(), HookFault::ArmGate)`・`HookFault::OpenGate` から呼ぶ。完了は `poll` を上限 30 秒で回して確かめ、投入する記録先は空のまま。

| 試験 | 照らす値 |
| ---- | -------- |
| `an_armed_gate_holds_a_submission_pending_until_open_gate` | 仕込んでから `submit` した印の `poll` は、`GATE_EXPIRY / 4` の間ずっと `Pending`。`open_gate` の後、`GATE_EXPIRY / 2` 未満で `Complete` に届く。続けてもう 1 回の `open_gate` も `Ok(())` |
| `a_gate_opened_before_the_submission_lets_it_complete` | 仕込んで `open_gate` してから `submit` した印は、`submit` の前から測って `GATE_EXPIRY / 2` 未満で `Complete` に届く |
| `an_unopened_gate_completes_no_sooner_than_the_gate_expiry` | 仕込んでから `submit` し、開けずに待つと、`submit` の前から測った `Complete` に届くまでの時間は `GATE_EXPIRY` 以上 |
| `a_rejected_submission_leaves_the_gate_armed_for_the_next_one` | 仕込んだ後の空でない `wait` の `submit` は `Unsupported { backend: Vulkan, .. }`。次の `submit` の印の `poll` は `GATE_EXPIRY / 4` の間ずっと `Pending`。`open_gate` の後、`submit` の前から測って `GATE_EXPIRY / 2` 未満で `Complete` に届く |
| `dropping_the_device_opens_the_gate_without_waiting_for_the_expiry` | 仕込んで `submit` し、印が `Pending` のまま device を `drop` すると、`GATE_EXPIRY / 2` より短い時間で返る |

### 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection --lib backend_vulkan::gate_device_tests -- --ignored --test-threads=1
```

device の無い環境で `--ignored` を付けずに流すと、`0 passed; 0 failed; 5 ignored` と数えられる。
