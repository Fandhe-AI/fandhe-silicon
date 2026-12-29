# 故障の差し込みの部品（TASK-271）の使い分けの手順と背後実装ごとの口

[contract-fault-injection.md](contract-fault-injection.md) の節を、1 ファイルの大きさの上限のために主題で分けて移した。節の本文は原文のまま。本文の「上の」や「3/8〜6/8 の節」で指す節がこの頁に無いときは、contract-fault-injection.md の節を指す。「本書」は分ける前の 1 つの頁を指す。

## 使い分けの手順（8/8）

試験を書く人が、どの部品をどう使うかの手順。型・メソッド・種類の名前は仮。コードと公開テストが示す事実だけを置く。差し込むのは模擬であって、実際の故障ではない。

### 有効にする

- 試験の crate の dev-dependency で feature `fault-injection` を有効にする（`core` に直接、または `contract` の `fault-injection` 経由）。`default` と本番の組には入らない
- 依存先の feature と、試験 crate 自身の feature は別物。dev-dependency で依存先の `fault-injection` を有効にしても、試験 crate に同名の feature は定義されない。`required-features` は試験を所有する package の feature だけを参照する
    - 依存先の feature を常時有効にする dev-dependency なら、`required-features` は要らない
    - 条件付きにする（`cargo test --features fault-injection` で切り替える）なら、試験 crate 側にも `fault-injection = ["<依存先>/fault-injection"]` の転送用 feature を定義し、統合テストの `[[test]]` に `required-features = ["fault-injection"]` を付ける
    - `crates/core/Cargo.toml` の既存の `fault_*` の宣言は、`core` 自身が持つ feature を参照する形
- 確かめ: `crates/contract/tests/fault_injection_forwarding.rs`・`fault_injection_parts.rs`

### 2 系統の使い分け

| したいこと | 使う部品 | 例の試験 |
| ---------- | -------- | -------- |
| 内側を呼ばずに合成の失敗を返させる（`Timeout`・`Unknown`・`CapabilityInsufficient`・`S0`・`AllocationFailed`・実行時エラー） | (A) `decorator::FaultInjecting` と `FaultScript` | `fault_decorator_*.rs`・`fault_parts_matrix.rs` |
| 内側の投入の回数を数える | (A) `submit_with` と `submit_call_count()` | `fault_decorator_submit_count.rs` |
| 上限を差し替える | (A) `with_limits_override` と `limits_with` | `fault_decorator_limits.rs` |
| 背後実装なしで模擬のロスト・コールバックの計数・門の状態を扱う | (A) `stub::FaultStub` | `fault_stub_lost.rs` |
| 背後実装なしで加速構造の作成と非対応の返しを模擬する | (A) `ray_tracing::StubRayTracing` | `ray_tracing_stub.rs` |
| 背後実装自身をロストさせる・門で止める・実行時エラーにする | (B) `FaultHooks` の口を `inject(Option<&dyn FaultHooks>, HookFault)` で呼ぶ | `fault_hooks_inject.rs`・`fault_parts_composition.rs` |

### (A) デコレータの使い方

1. 偽の内側を用意する（包む値は型引数 `D`。`Device` を実装した型に限らない）
2. `FaultInjecting::new(inner, script)` で包む。筋書きは `PassThrough`・`CompletionUnknown`・`CapabilityInsufficient { feature, required }`・`CapabilityQueryFails`・`AllocationFails`・`SimulatedBudget { budget_bytes }`・`RuntimeError { backend, detail }`・`CapabilityOverride { feature, query }`
3. 対象の `*_with(クロージャ)` を呼び、戻り値と内側を呼んだ回数を見る。クロージャは内側 `&D` を受け取る
    - `submit_with`・`wait_blocking_with`・`poll_ex_with`・`poll_with`・`create_pipeline_with`・`limits_with`: `|inner| ...`
    - `allocate_with(requested_bytes, ..)`: `|inner, requested_bytes| ...`（`&D` と要求の大きさを受け取る）
    - `allocate_placed_with(desc, ..)`: 報告を読む `|inner| ...` と、確保の `|inner, desc| ...`
4. `D: Capabilities` なら `Capabilities`、`D: FaultHooks` なら `FaultHooks` を実装する（口は内側へそのまま渡す）。`Send + Sync` は保たれる

筋書きごとの働き（内側を呼ばない差し込みだけ。ほかは内側の値をそのまま返す。詳細は 3/8〜6/8 の節）:

| 筋書き | 働き |
| ------ | ---- |
| `CompletionUnknown` | `wait_blocking_with` は `Err(Timeout)`、`poll_ex_with` は `Unknown` |
| `CapabilityInsufficient` | 対象の機能だけ `query` が `Unsupported`、`create_pipeline_with` が `Err(CapabilityInsufficient)` |
| `CapabilityQueryFails` | `query` が全機能で `S0` |
| `AllocationFails` | `allocate_with`・`allocate_placed_with` が `Err(AllocationFailed { requested_bytes })` |
| `SimulatedBudget` | 予算を指定した `allocate_placed_with` で、使用量と要求の大きさの和が偽の予算を超えれば `Err(AllocationFailed)` |
| `RuntimeError` | `wait_blocking_with` が `Err(BackendFailure)`、`poll_ex_with` が `RuntimeError`、`poll_with` が `Lost` |

試験: `crates/core/tests/fault_parts_matrix.rs`（筋書きと差し込みの全組）と段ごとの `fault_decorator_*.rs`。

### (A) スタブの使い方

`FaultStub::new()` → `set_lost_callback` → `inject(Some(&stub), HookFault::DeviceLost(..))` → `is_lost`・`lost_reason`・`lost_callback_count`・`gate_armed` で見る。2 回目のロストは無視され、コールバックは 1 回だけ呼ばれる。試験: `crates/core/tests/fault_stub_lost.rs`。

### (B) 口の使い方

- 口を返す側の戻り値（`Option<&dyn FaultHooks>`）を `inject` に渡す。`None` なら `UnsupportedExtensionDefault { op: "fault_hooks" }`、口を実装していなければ既定の実装がメソッド名の `op` で `UnsupportedExtensionDefault` を返す（黙って成功しない）。試験: `fault_hooks_inject.rs`・`fault_parts_composition.rs`
- 背後実装ごとの実装の持ち主は、TASK-2932〜TASK-2934（`simulate_device_lost`）、TASK-319・TASK-332・TASK-345（門）、TASK-280（実行時エラーの完了）、TASK-157（上限の型）のポインタに従う

### 2 系統を合わせる

デコレータは内側の `FaultHooks` をそのまま通すため、デコレータで包んだスタブにも `inject` が届く。筋書きと口は互いに干渉しない。試験: `fault_parts_composition.rs` の `inject_reaches_stub_through_decorator_accessor`・`script_and_hooks_work_independently`、`crates/contract/tests/fault_injection_parts.rs` の `decorator_over_stub_routes_simulated_loss_to_stub`。

`CompletionUnknown` の筋書きでの `poll_with` の値と、スタブの `simulate_runtime_error` は、試験で値を固めていない。

### 確かめ方

`cargo test -p fandhe-silicon-core --features fault-injection`・`cargo test -p fandhe-silicon-contract --no-default-features --features fault-injection`

### 完了の条件の確かめ

確かめた base は `origin/main` の `f1b0054`、`docs/spec` の gitlink は `f603cba4`。完了の条件の正は private spec 側の記録に従う（ポインタのみ）。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | (A) が背後実装の種類に依らず働く | `fault_parts_composition.rs` | `core` の試験 236 passed / 0 failed / 0 ignored |
| 2 | (A) の差し込みが指定した失敗を返す | `fault_parts_matrix.rs`・`fault_decorator_*.rs`・`fault_stub_lost.rs` | 同上 |
| 3 | `FaultHooks` の口の型がコンパイルでき、(B) を呼ぶ部品が組み上がる | `fault_hooks_types.rs`・`fault_hooks_inject.rs`、`crates/contract/tests/fault_injection_parts.rs`・`fault_injection_forwarding.rs`、`crates/contract/src/cfg_gate_doctest.rs` | `contract` の試験 57 passed / 0 failed / 0 ignored |
| 4 | 制約 | `cargo tree -p fandhe-silicon-core -e normal --depth 1` が自身のみ、`grep -c '^\[\[' deps-approved.toml` が 0 | 外部依存 0・承認 0 件 |

(B) 経由で実際の背後実装の無効化・門の働きを確かめる項目は、上の持ち主のタスクの持ち分で、本タスクの試験の範囲外。

## 依存の承認の件数の現状

上の確かめの表と本書の記録の、依存の承認の件数（0 件）は記録時点の値で、書き換えない。今の値は次のとおり。

- `core` の外部依存は 0 のまま（`cargo tree -p fandhe-silicon-core -e normal --depth 1` が自身だけを出す）
- `grep -c '^used_by = .*fandhe-silicon-core' deps-approved.toml` は 0 が返る（`core` を `used_by` に持つ記録は無い）
- `grep -c '^\[\[approval\]\]' deps-approved.toml` は 4 が返る。4 件は `crates/contract` を `used_by` に持つ macOS 向けの記録（`objc2` 系）

## Metal の `fault_hooks`（TASK-2932）

`backend-metal` と `fault-injection` の両方を付けた macOS のビルドにだけある。対応するタスクのポインタ: TASK-271。

- Metal の device は `Device::fault_hooks()` を上書きし、自身を `Some` で返す。`FaultHooks` は `simulate_device_lost` だけを上書きし、`arm_gate`・`open_gate`・`simulate_runtime_error`・`simulate_validation_report` は既定の本体（`UnsupportedExtensionDefault`）のまま
- `simulate_device_lost(reason)`: 1 回目は、指定の理由を記録し、`Device::generation()` の値をプロセスの世代の源から取り直し、登録済みのコールバックを錠の外で 1 回、指定の理由で呼ぶ。理由は `Unrecoverable` を含めてそのまま渡す。2 回目以降は何もせず `Ok`（世代もコールバックの数も変わらない）。世代の源が尽きていれば、状態を変えずに `BackendFailure` を返す。`Drop` ではコールバックを呼ばない
- device の型は `DeviceLostNotify` を実装し、コールバックの登録は上書きになる。ロストの後の登録は保持するだけで呼ばない。`Box<dyn Device>` からは登録に届かないので、登録は crate の内側の試験から行う
- 世代は device ごとに書き換えられる値で、投入の印・バッファのハンドルの払い出しと照合も、いまの値を読む。ロストの後の操作の拒否はこの段では持たない
- `on_complete` の登録は、登録したときの印の世代を持つ。1 回目のロストの後に、世代が今と違う登録を表から外し、device のロストのコールバックの後に、錠を放してから `Lost` で 1 回ずつ呼ぶ（その印の `poll` が返す値と同じ）。駆動（`submit`・`submit_many`・`poll`・`poll_ex`・`allocate`。`wait_blocking` は `poll` 経由）と device の Drop も、世代が今より小さい登録には Metal の完了状態に関わらず `Complete` を渡さず `Lost` を渡す（世代が読んだ値より大きい登録には触れず、次の駆動に残す。device の Drop の最後の掃き出しは、大きい世代も通常の判定にする）。`on_complete` の登録は、表の錠の中で読んだ今の世代より小さい世代なら、積まずにその場で `Lost` を渡す。確かめは `precheck_tests` の `take_stale_*`・`a_stale_registration_*`・`sweeping_then_driving_*`（どの OS でも流れる）と、`#[ignore]` の `device_tests::lost::a_pending_completion_callback_gets_lost_once_after_the_loss`
- 駆動（`drive_callbacks`）は利用者のコールバックを同期で呼ぶので、その中からロストに再入すると世代が動き得る。`allocate`・`submit`・`submit_many` は、駆動の前に読んだ世代を駆動に渡し、照合と払い出しには駆動の後に読み直した世代を使う（`driven_generation`。`precheck_tests::the_generation_is_read_again_after_the_drive`）。`poll`・`poll_ex` は先に照合してから駆動し、値を返すだけで払い出さない
- `free` は device の今の世代ではなく、表の項目を払い出したときの世代と、ハンドルの識別子・世代を突き合わせる（`remove_issued`）。ロストの後でも、ロスト前のハンドルで 1 回だけ表から外れ、解放の経路（ゼロ化・再利用の一覧・上限）は変わらない。外れた後の `free`、世代が違うハンドル、表に無い識別子、別の device のハンドルは何も起きない。`upload`・`download_*` など `free` 以外は、ロスト前のハンドルを拒んだまま。確かめは `precheck_tests::remove_issued_matches_the_issue_generation_not_the_current_one` と、`#[ignore]` の `device_tests::lost::a_handle_from_before_the_loss_can_still_be_freed_once`
- 完了コールバックは、取り出した各項目が登録の世代を持ったまま、呼ぶ直前に今の世代を読み直す（`run_callbacks`）。登録の世代がそれより小さければ、先に決めた状態に関わらず `Lost` を渡す。先のコールバックからロストに再入しても、表の外に出た後ろの登録は古い判定の `Complete` を受け取らない。世代が等しいか大きければ決めた状態のまま。確かめは `precheck_tests::a_reentrant_loss_in_the_first_callback_turns_the_second_into_lost`
- 状態の部品（理由・コールバック・世代の取り直し）は device に触らない純粋な型で、どの OS でも流れる単体の試験（`crates/contract/src/backend_metal.rs` の `lost_state_tests`。1 回だけ呼ぶこと・2 回目の無視・錠の外で呼ぶこと・ロストの後の登録・理由 4 値・世代の取り直し・尽きたときの不変・毒化した錠）で確かめる
- device に触る試験は `#[ignore]`（Metal の実機の回でだけ流す）。`backend_metal.rs` の `device_tests::lost` と `crates/contract/tests/backend_metal_fault.rs` の `fault_hooks_are_present_and_the_loss_moves_the_generation_once`
- 確かめ方: `cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection --lib`（Linux でも流れる範囲）

## CUDA の `fault_hooks`（TASK-2934）

`backend-cuda` と `fault-injection` の両方を付けたビルドにある。所在と動きは [cuda-simulated-device-lost](cuda-simulated-device-lost.md)。

## Vulkan の `fault_hooks`（TASK-2933）

`backend-vulkan` と `fault-injection` の両方を付けたビルドにある。所在と動きは [vulkan-simulated-device-lost](vulkan-simulated-device-lost.md)。

## provider の request の呼び出しの数（`request_call_count`）

feature `fault-injection` の下で、3 つの背後実装の module（`backend_metal`・`backend_vulkan`・`backend_cuda`）に `pub fn request_call_count() -> u64` がある。Metal のものは macOS かつ `backend-metal` のときだけにある。所在と試験の詳細は [metal-request-no-fallback](metal-request-no-fallback.md) の 3/5（TASK-277 のポインタ）。

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 数える呼び出し | その module の `DeviceProvider::request` の全部（本物の provider と差し込みの provider。要求の検査で拒んだ呼び出しも数える） | 各 module の `note_request_call()` の呼び出しと `request_call_count` |
| 数の持ち方 | 背後実装ごとにプロセスに 1 つ。読む関数だけで、戻す口は無い | 各 module の `REQUEST_CALLS` |
| 試験 | 3 つの数が互いに独立に増えることを照らす 1 本 | `crates/contract/tests/backend_request_call_count.rs` |

確かめ方: `cargo test -p fandhe-silicon-contract --features backend-vulkan,backend-cuda,fault-injection --test backend_request_call_count`
