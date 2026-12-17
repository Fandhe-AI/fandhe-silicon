# 故障の差し込みの部品（TASK-271）の所在と本リポの現状

TASK-271 の作業を進めるにあたり、記録の所在と本リポの現状の事実を置く。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-271。ポインタのみ）。内容・理由・経緯は本書に置かない。
持ち込みの区分は TASK-6 の決定の記録に従う（ポインタのみ）。
`docs/spec` は submodule（`update = none`）で、指している版は `git ls-tree origin/main docs/spec` で確かめる。

前提のタスクと、それに当たる本リポの物は次のとおり。

| 前提（ポインタ） | 本リポの物 | 文書 |
| ---------------- | ---------- | ---- |
| TASK-23 | `crates/core/src/test_frame*`（`test-support` の裏） | [test-frame](test-frame.md) |
| TASK-269 | `crates/core/src/error.rs`・`capability.rs` と `crates/core/tests/error_*.rs`・`completion_state_closed.rs` | [contract-error-types](contract-error-types.md) |

## 本リポの現状

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| `fault-injection` の宣言 | `crates/core/Cargo.toml` に `fault-injection = []`、`crates/contract/Cargo.toml` に `fault-injection = ["fandhe-silicon-core/fault-injection"]`。どちらも `default` と本番の組に入らず、`test-support` とは含意しあわない | `sed -n '/\[features\]/,/^$/p' crates/contract/Cargo.toml crates/core/Cargo.toml` |
| `fault-injection` を囲む既存の検査 | `crates/contract/tests/feature_default_scope.rs` の `TEST_ONLY`（`default` と本番の組に入らない）、`scripts/upper-layer-check.sh` の `FORBIDDEN_FEATURES`（測定の workspace から有効にさせない）、公開 API の検査の本番の組から除く扱い（[public-api-contract-check](public-api-contract-check.md)）、[contract-feature-check](contract-feature-check.md) | `git grep -n fault-injection -- crates scripts docs ':!docs/spec'` |
| feature の裏の中身 | `fault-injection` の `cfg` で隠したコードは `crates/core/src/lib.rs` の `fault` モジュール 1 件（その下の `stub`・`decorator` は同モジュールの子で、別の `cfg` は持たない） | `git grep -n 'feature = "fault-injection"' -- crates wasm` |
| 共通の型 | TASK-269 のエラー・完了状態・理由の型と、TASK-136 の能力問合せの型は `crates/core` に条件なしで公開済み | [contract-error-types](contract-error-types.md)・[contract-device-types](contract-device-types.md) |
| 公開のトレイト | `crates/`・`wasm/` にある `pub trait` は、`core` の `Capabilities`、`test-support` の裏の `rerun` の `Check`、`fault-injection` の裏の `fault` の `FaultHooks` 、`memory` の `MemoryOps`、`validation` の `ValidationIntake`、`device` の `Device`・`DeviceProvider` の 7 件 | `git grep -n -E 'pub trait ' -- crates wasm` |
| `core` の形 | 外部依存 0。`#![forbid(unsafe_code)]`。wasm32 でもビルドされる。`test-support` の裏のモジュールは `parity`・`test_frame`・`rerun`、`fault-injection` の裏のモジュールは `fault` | `crates/core/src/lib.rs`、`scripts/build-profiles.sh`、`scripts/wasm-verify.sh` |
| `contract` の形 | `#![deny(unsafe_code)]`。`unsafe` は `backend_*` だけに置く | `crates/contract/src/lib.rs`、[unsafe-policy](unsafe-policy.md) |
| workspace | member は `crates/` 配下の 5 つ。`make deny` が `crates/` の外を指す path を拒む | ルート `Cargo.toml`、[workspace-boundary](workspace-boundary.md) |
| 依存の承認 | `deps-approved.toml` に `fandhe-silicon-core` を `used_by` に持つ記録は無い（記録は `crates/contract` の macOS 向けの 4 件だけ） | `grep -c '^used_by = .*fandhe-silicon-core' deps-approved.toml`（0 が返る） |
| 走る場所 | `core`・`contract` の試験は `make verify`（`--all-features`）で走る。GPU の実機は要らない | `scripts/verify.sh` |
| 本書の対象の言及 | TASK-271 の言及は本書、`CLAUDE.md`、`README.md`、`crates/core/src/fault.rs`、`crates/core/src/fault/`、その試験、`crates/contract/` の転送の試験・部品の試験・doctest、`scripts/build-profiles.sh` | `git grep -n TASK-271 -- . ':!docs/spec' ':!.agents'` |

## 段の表

| 段 | イシュー | 内容 |
| -- | -------- | ---- |
| 1/8 | #4050 | 現状と前提の確認（本書） |
| 2/8 | #4051 | 形の設計（「現状の形（2/8）」の節） |
| 3/8 | #4052 | 模擬のロストと完了不明の差し込み（「現状の形（3/8）」の節） |
| 4/8 | #4053 | 能力不足と能力の取得の失敗の差し込み（「現状の形（4/8）」の節） |
| 5/8 | #4054 | 投入の回数の計数と模擬の OOM の差し込み（「現状の形（5/8）」の節） |
| 6/8 | #4055 | 模擬の実行時エラーと上限の差し替えの口（「現状の形（6/8）」の節） |
| 7/8 | #4056 | テスト（「試験（7/8）」の節） |
| 8/8 | #4057 | 手順書の作成（「使い分けの手順（8/8）」の節） |

## 現状の形（2/8）

型・メソッド・種類の名前は仮。コードと公開テストが示す事実だけを置く。

- feature: `core` の `fault-injection` と、`contract` の `fault-injection`（`core` の同名 feature へ転送）。`core` では `fault` モジュールが feature の裏にある。外部依存は足していない
- 口 `fault::FaultHooks`: 背後実装が実装するトレイト。メソッドは `simulate_device_lost(DeviceLostReason)`・`arm_gate`・`open_gate`・`simulate_runtime_error(String)`・`simulate_validation_report(String)` の 5 つで、戻り値は `Result<(), ContractError>`。`dyn` で使え、すべて既定の実装を持つ。既定の実装は黙って成功せず、`UnsupportedExtensionDefault` を自分のメソッド名の `op` で返す
- 種類 `fault::HookFault`（`non_exhaustive`）: `DeviceLost`・`ArmGate`・`OpenGate`・`RuntimeError`・`ValidationReport`
- 差し込みの部品 `fault::inject(Option<&dyn FaultHooks>, HookFault)`: 種類に対応する口を 1 回だけ呼び、戻り値をそのまま返す。`None` のときは何も呼ばず `UnsupportedExtensionDefault { op: "fault_hooks" }` を返す
- `Device::fault_hooks()`: `Device` の既定の実装を持つメソッドで、`fault-injection` のビルドにだけある。既定は `None` で、上書きした背後実装が `&dyn FaultHooks` を返す。`None` を `inject` に渡すと `UnsupportedExtensionDefault { op: "fault_hooks" }` が返る。`Device` の既存の実装は変更なしでコンパイルできる。試験は `crates/core/tests/device_fault_hooks.rs`（既定が `None`・`inject` の `None` の経路・`FaultStub` を返す上書きでロストが届くこと）と、`crates/contract/src/cfg_gate_doctest.rs` の `DeviceFaultHooksGate`（feature なしでメソッドが解決できない compile_fail の対）。対応するタスクのポインタ: TASK-271
- 試験: `crates/core/tests/fault_hooks_types.rs`・`fault_hooks_inject.rs`、`crates/contract/tests/fault_injection_forwarding.rs`、`crates/contract/src/cfg_gate_doctest.rs` の対（無効の構成では `core` の `fault` が解決できず compile_fail、有効の構成では通る）
- 組: `scripts/build-profiles.sh` の `NATIVE_SETS` に `fault-injection` 単独の組がある
- 確かめ方: `cargo test -p fandhe-silicon-core --features fault-injection`、`cargo test -p fandhe-silicon-contract --features fault-injection`、`make build-profiles`

## 現状の形（3/8）

型・メソッド・種類の名前は仮。コードと公開テストが示す事実だけを置く。

- `fault::stub::FaultStub`: 背後実装を持たない試験用のスタブ。`FaultHooks` を実装し、`Send + Sync`。`simulate_device_lost` は 1 回目だけ理由を記録し、登録済みのコールバックを lock の外で 1 回呼ぶ。2 回目以降は `Ok` を返すだけで、理由も回数も変えない。コールバックが未登録のとき `lost_callback_count` は 0 のまま。`arm_gate`・`open_gate` は門の状態の記録だけで、何度呼んでも `Ok`。`simulate_runtime_error` は既定の実装のまま。`ValidationIntake` も実装し、`simulate_validation_report` は `ValidationFailed` を、呼んだスレッドの `Validation` の範囲、登録済みの検証の口、捕捉されなかったエラーの口（未登録なら保持）の順で、最初に受けるところへ届ける（device はロストしない）。範囲が受けたときは登録した関数を呼ばず、`validation_delivered_count` も増えない（`crates/core/src/fault/stub.rs` の `mod tests` の `open_validation_scope_captures_before_both_callbacks`・`mismatched_scopes_fall_through_to_validation_callback`）。検証の口が受けた数は `validation_delivered_count` で読める
- `fault::decorator::FaultInjecting<D>` と `FaultScript`（`non_exhaustive`。`PassThrough`・`CompletionUnknown`）: 包む型は型引数 `D` で、`Device` の実装に限らない。内側の呼び出しはクロージャで受ける。`wait_blocking_with` は `CompletionUnknown` で内側を呼ばず `Err(ContractError::Timeout)`、`poll_ex_with` は内側を呼ばず `CompletionStateEx::Unknown` を返す。`PassThrough` は内側の値をそのまま返す。`FaultHooks` の 4 つの口は内側へそのまま渡す
- 試験: `crates/core/tests/fault_stub_lost.rs`・`fault_decorator_completion_unknown.rs`
- 確かめ方: `cargo test -p fandhe-silicon-core --features fault-injection`

## 現状の形（4/8）

型・メソッド・種類の名前は仮。コードと公開テストが示す事実だけを置く。

- `FaultScript` に `CapabilityInsufficient { feature, required }` と `CapabilityQueryFails` を足した
- `FaultInjecting<D: Capabilities>` は `Capabilities` を実装する。`CapabilityQueryFails` では `query` が全機能で `S0`、`query_ex` が `S0`（理由・根拠なし）で、内側を呼ばず、`Unsupported` は返さない。`CapabilityInsufficient` では対象の機能だけ `query` が `Unsupported`、`query_ex` が `Unsupported` と `NotSupported` で、内側を呼ばない。対象外の機能と他の筋書きは内側の `query`・`query_ex` へそのまま渡す
- `query_sync_combination` は、`CapabilityQueryFails` では内側を呼ばず `query_ex` と同じ `S0`（理由・根拠なし）を返し、他の筋書きでは内側の答えをそのまま返す（`query_fails_replaces_sync_combination_with_s0`・`other_scripts_forward_sync_combination_to_inner`）
- `create_pipeline_with`: `CapabilityInsufficient` で内側を呼ばず `Err(CapabilityInsufficient { feature, required, actual: Unsupported })` を返す。それ以外は内側の値をそのまま返す。`wait_blocking_with`・`poll_ex_with` は新しい 2 つの筋書きでは内側の値をそのまま返す
- 試験: `crates/core/tests/fault_decorator_capability.rs`
- 確かめ方: `cargo test -p fandhe-silicon-core --features fault-injection`

`FaultInjecting<D>` は `texture_format_features` を上書きせず、既定の実装を受ける。`PassThrough` は包まない値と等しく、`CapabilityQueryFails` は全形式で形式の単位と要素が `S0`、`CapabilityInsufficient` は対象の鍵の形式だけ `Unsupported`・`NotSupported`（`decorator_keeps_format_query_consistent`）。

## 現状の形（5/8）

型・メソッド・種類の名前は仮。コードと公開テストが示す事実だけを置く。

- `FaultInjecting::submit_with`: 内側を呼ぶときに計数をちょうど 1 増やし、内側の値（`Ok`・`Err` とも）をそのまま返す。どの筋書きでも内側へ渡して数える。`submit_call_count()` が回数を返す（初期値 0。`Send + Sync` を保つ）
- `FaultScript::AllocationFails`: `allocate_with(requested_bytes, ..)` が内側を呼ばず `Err(AllocationFailed { requested_bytes })` を返す。要求の大きさは引数の値をそのまま載せる。他の筋書きは内側へ同じ大きさで渡し、値をそのまま返す。実際の確保は行わない
- `wait_blocking_with`・`poll_ex_with`・`create_pipeline_with`・`query`・`query_ex` は新しい筋書きでも内側の値をそのまま返す
- 試験: `crates/core/tests/fault_decorator_submit_count.rs`・`fault_decorator_oom.rs`
- 確かめ方: `cargo test -p fandhe-silicon-core --features fault-injection`

## 現状の形（6/8）

型・メソッド・種類の名前は仮。コードと公開テストが示す事実だけを置く。

- `FaultScript::RuntimeError { backend, detail }`: 投入（`submit_with`）は内側へ通して数える。`wait_blocking_with` は内側を呼ばず `Err(BackendFailure { op: "wait_blocking", backend, detail })` を返し、`poll_ex_with` は `CompletionStateEx::RuntimeError`、`poll_with`（閉じた完了状態）は `CompletionState::Lost` を返す。`Timeout`・`Unknown` とは戻り値で区別できる。`backend` は筋書きが持つ。実際の故障は起こさない（TASK-264 (3) のポインタ）
- `poll_with`: `RuntimeError` 以外は（`CompletionUnknown` を含め）内側の値をそのまま返す
- `create_pipeline_with`・`allocate_with`・`query`・`query_ex`・`FaultHooks` の口は `RuntimeError` でも内側へそのまま渡す
- `FaultInjecting::with_limits_override` / `limits_with`: 上限の型 `L` に依らず、型を消した置き換えを持つ。置き換えが無ければ内側を 1 回呼んでその値を返し、`L` の置き換えがあれば内側を呼ばずその複製を返す。型が `L` でなければ内側を呼ばず `Err(InvalidArgument)` を返す。筋書きとは独立で、`Send + Sync` を保つ。上限の表（TASK-157 のポインタ）: `LimitsTable` の置き換えは `Capabilities::limits()` にも効く（`FaultScript` の 6 種類すべてで確かめた）。別の型の置き換えは `limits()` に効かず内側の表を返し、`limits_with::<LimitsTable>` は `Err(InvalidArgument)` のまま。対応するテストは `fault_decorator_limits.rs`、詳細は [contract-limits-table](contract-limits-table.md)。行ごとの確かめは別の段の持ち分
- 試験: `crates/core/tests/fault_decorator_runtime_error.rs`・`fault_decorator_limits.rs`
- 確かめ方: `cargo test -p fandhe-silicon-core --features fault-injection`

## 試験（7/8）

`src` は変えず、段をまたぐ確かめの試験だけを足した。コードと公開テストが示す事実だけを置く。

- `crates/core/tests/fault_parts_matrix.rs`: デコレータの 6 つの筋書きと全ての差し込み（`submit_with`・`allocate_with`・`wait_blocking_with`・`poll_ex_with`・`poll_with`・`create_pipeline_with`・`query`・`query_ex`・上限の差し替え・`FaultHooks` の 4 つの口）の組で、内側を呼んだ回数（0 回か 1 回）と返す値を、内側の値と合成の値が必ず違う偽の内側で確かめる。内側の `Err` が通す組でそのまま返ること、合成の失敗（`Timeout`・`BackendFailure`・`AllocationFailed`・`CapabilityInsufficient`・`InvalidArgument`）が互いに値で区別できることも見る
- `crates/core/tests/fault_parts_composition.rs`: 内側の型（`!Sync` の偽物・`Send + Sync` の偽物・型を消した内側）と背後実装の種類（`BackendKind` の 4 種）に依らず同じに働くこと、デコレータが `Send + Sync` で `&dyn FaultHooks`・`&dyn Capabilities` に強制変換できること、`inject` が口を返す側（試験の中だけの見立ての trait）・デコレータ越し・スタブ越しに届くこと、筋書きと口の 2 系統が独立に働くことを確かめる
- `crates/core/tests/fault_validation_report.rs`: 検証の報告を模す口 `simulate_validation_report` の試験（TASK-554。所在は [validation-intake](validation-intake.md)）
- `crates/contract/tests/fault_injection_parts.rs`: contract の feature `fault-injection` だけで、デコレータとスタブが組み上がって働くことを確かめる
- `CompletionUnknown` の筋書きでの `poll_with` の値と、スタブの `simulate_runtime_error` は、本段の試験では現状の値を固めない
- 確かめ方: `cargo test -p fandhe-silicon-core --features fault-injection`・`cargo test -p fandhe-silicon-contract --no-default-features --features fault-injection`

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
| 背後実装自身をロストさせる・門で止める・実行時エラーにする | (B) `FaultHooks` の口を `inject(Option<&dyn FaultHooks>, HookFault)` で呼ぶ | `fault_hooks_inject.rs`・`fault_parts_composition.rs` |

### (A) デコレータの使い方

1. 偽の内側を用意する（包む値は型引数 `D`。`Device` を実装した型に限らない）
2. `FaultInjecting::new(inner, script)` で包む。筋書きは `PassThrough`・`CompletionUnknown`・`CapabilityInsufficient { feature, required }`・`CapabilityQueryFails`・`AllocationFails`・`RuntimeError { backend, detail }`
3. 対象の `*_with(クロージャ)` を呼び、戻り値と内側を呼んだ回数を見る。クロージャは内側 `&D` を受け取る
    - `submit_with`・`wait_blocking_with`・`poll_ex_with`・`poll_with`・`create_pipeline_with`・`limits_with`: `|inner| ...`
    - `allocate_with(requested_bytes, ..)`: `|inner, requested_bytes| ...`（`&D` と要求の大きさを受け取る）
4. `D: Capabilities` なら `Capabilities`、`D: FaultHooks` なら `FaultHooks` を実装する（口は内側へそのまま渡す）。`Send + Sync` は保たれる

筋書きごとの働き（内側を呼ばない差し込みだけ。ほかは内側の値をそのまま返す。詳細は 3/8〜6/8 の節）:

| 筋書き | 働き |
| ------ | ---- |
| `CompletionUnknown` | `wait_blocking_with` は `Err(Timeout)`、`poll_ex_with` は `Unknown` |
| `CapabilityInsufficient` | 対象の機能だけ `query` が `Unsupported`、`create_pipeline_with` が `Err(CapabilityInsufficient)` |
| `CapabilityQueryFails` | `query` が全機能で `S0` |
| `AllocationFails` | `allocate_with` が `Err(AllocationFailed { requested_bytes })` |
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

## 本リポでの反映の方針

- 本書には現状の事実だけを置く。具体の形（型・口・名前・置き場）は、受け持つ段の PR のコードと公開テストが示し、その PR で本書に節を足す
- 置き場と形は TASK-271 の決定の記録に従う（ポインタのみ）。`core` に足す場合は、外部依存 0・`forbid(unsafe_code)`・wasm32 でも通る形を保つ。テスト・診断専用の feature の裏に置き、`default` と本番の組に入れない
- `docs/contract/` の項目ファイルは、対応するコードと公開テストを入れる段で作る（[docs/contract/README.md](contract/README.md)）
- 守る規約: [poc-carry-over](../.claude/rules/poc-carry-over.md)・[dependency-policy](../.claude/rules/dependency-policy.md)・[coding-rust](../.claude/rules/coding-rust.md)・[spec-confidentiality](../.claude/rules/spec-confidentiality.md)・[code-comment-style](../.claude/rules/code-comment-style.md)

## 関連

- [contract-error-types](contract-error-types.md)
- [contract-device-types](contract-device-types.md)
- [test-frame](test-frame.md)
- [contract-feature-check](contract-feature-check.md)
- [public-api-contract-check](public-api-contract-check.md)
- [upper-layer-check](upper-layer-check.md)
- [workspace-boundary](workspace-boundary.md)
- [docs/contract/README.md](contract/README.md)

## 上限の差し替えの行ごとの確かめ

コードと公開テストが示す事実だけを置く（TASK-2935 のポインタ）。試験は `crates/core/tests/fault_decorator_limits_rows.rs`（`fault-injection`）。

- 差し替えられる行: `Capabilities::limits()` が返す `LimitsTable` の 3 項目（`max_buffer_bytes`・`max_dispatch_dims`・`max_texture_size`）。置き換えの表を `with_limits_override` で渡すと `limits()` に効く
- `max_buffer_bytes` を小さくした置き換えで、`validate_allocation_size` に上限を 1 だけ超える大きさを渡すと拒否され、内側の上限では同じ大きさが通る。確保は行わず、数だけで作る
- `LimitsTable` の外の行の型: その型で置き換えても `limits()` は内側の表のまま変わらず、`limits_with::<LimitsTable>` は `Err` を返す。その型を指定した `limits_with` では取り出せる
- `LimitsTable` の項目の数は分解の試験で固定している。項目が増えると試験がコンパイルで落ち、行の一覧を照らし直す
- 確かめ方: `cargo test -p fandhe-silicon-core --features fault-injection --test fault_decorator_limits_rows`

## 後から足した口

検証レイヤーの報告を模す口 `simulate_validation_report` と種類 `HookFault::ValidationReport` は TASK-554 が足した。所在は [validation-intake](validation-intake.md)。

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

## 完了不明の投入を再試行しないことの試験（TASK-274）

対応するタスクのポインタ: TASK-274。コードと公開テストが示す事実だけを置く。

- 完了不明の表し方: 筋書き `FaultScript::CompletionUnknown`。`submit_with` は内側を呼んで数え、`poll_ex_with` は `CompletionStateEx::Unknown`、`wait_blocking_with` は `Err(Timeout)` を返す。確かめは `submit_call_count()` が 1 のまま（0 回でも 2 回以上でもない）であること
- `FaultInjecting` は `CommandQueue` を実装しない。試験側の queue が `submit` から `submit_with` を呼び、`submit_ex` は既定の本体のまま上書きしない

| 入力 | 流す場所 | 試験 |
| ---- | -------- | ---- |
| 宣言なしの `submit` | Metal の実機に被せた差し込み | `crates/contract/tests/backend_metal_fault.rs` の `plain_submit_over_unknown_completion_is_not_retried`（`#[ignore]`。実機の回でだけ流す） |
| 宣言なしの `submit` | スタブ（Metal の代わりではない） | `crates/core/tests/fault_no_auto_retry.rs` の `plain_submit_is_not_retried_after_completion_is_unknown` |
| `submit_ex` に `NotIdempotent` | スタブ | 同 `submit_ex_not_idempotent_is_not_retried_after_completion_is_unknown` |
| `submit_ex` に `IdempotentSafe`（宣言があっても 1 回） | スタブ | 同 `submit_ex_idempotent_safe_is_not_retried_after_completion_is_unknown` |
| 3 つの入力で回数と印が同じ | スタブ | 同 `submit_count_and_token_are_the_same_for_all_three_inputs` |

- `submit_ex` の既定の本体が `submit` を 1 回呼ぶことは `submit_default_impls.rs`（TASK-589）が持つ。Vulkan・CUDA は別の TASK
- 確かめ方: `cargo test -p fandhe-silicon-core --features fault-injection --test fault_no_auto_retry`。Metal 側は `cargo clippy --target aarch64-apple-darwin -p fandhe-silicon-contract --all-targets --features backend-metal,fault-injection -- -D warnings` でコンパイルを確かめる

## 依存の承認の件数の現状

上の確かめの表と本書の記録の、依存の承認の件数（0 件）は記録時点の値で、書き換えない。今の値は次のとおり。

- `core` の外部依存は 0 のまま（`cargo tree -p fandhe-silicon-core -e normal --depth 1` が自身だけを出す）
- `grep -c '^used_by = .*fandhe-silicon-core' deps-approved.toml` は 0 が返る（`core` を `used_by` に持つ記録は無い）
- `grep -c '^\[\[approval\]\]' deps-approved.toml` は 4 が返る。4 件は `crates/contract` を `used_by` に持つ macOS 向けの記録（`objc2` 系）

## 能力の問合せの値の差し替え（TASK-921 の 1/6）

所在は `crates/core/src/fault/decorator.rs` の `FaultScript::CapabilityOverride { feature, query }`（feature `fault-injection` の下）。指定した機能の `query`・`query_ex` を、内側を呼ばずに渡した値で返す。コードと公開テストが示す動きだけを置く。

| 入口 | 働き |
| ---- | ---- |
| 対象の機能の `query_ex` | 内側を呼ばず、渡した `query` の値をそのまま返す |
| 対象の機能の `query` | 内側を呼ばず、渡した値の `level` を返す |
| ほかの機能の `query`・`query_ex` | 内側へ渡す |
| `submit_with`・`allocate_with`・`wait_blocking_with`・`poll_ex_with`・`poll_with`・`create_pipeline_with` | 内側へ渡す。`level` が `Unsupported` の差し替えでも `create_pipeline_with` は内側の値を返す |
| `limits()`・`limits_with`・`with_limits_override` | 働きは変わらない |
| `FaultHooks` の口 | 内側へ渡す |

| 試験 | 確かめること |
| ---- | ------------ |
| `crates/core/tests/fault_decorator_capability_override.rs` の `override_returns_the_given_query_for_the_target_key` | 11 通りの値で、対象の機能の `query_ex`・`query` が渡した値になり、内側の呼び出しが 0 回 |
| 同 `override_passes_other_keys_to_inner` | ほかの機能は内側の値で、内側を 1 回ずつ呼ぶ |
| 同 `override_passes_every_interception_to_inner` | 6 つの `*_with` が内側を 1 回ずつ呼び、上限の働きが変わらない |
| `crates/core/tests/fault_parts_matrix.rs` の `CapabilityOverride` の行 | 全ての差し込みとの組の期待 |

- 確かめ方: `cargo test -p fandhe-silicon-core --features fault-injection --test fault_decorator_capability_override`（と `--test fault_parts_matrix`）

## 今の値の補い（base 48025c6）

上の「試験（7/8）」の「デコレータの 6 つの筋書き」と「使い分けの手順（8/8）」の筋書きの表（5 行）は記録時点の数と一覧で、書き換えていない。いまの `FaultScript` は 7 種類（`PassThrough`・`CompletionUnknown`・`CapabilityInsufficient`・`CapabilityQueryFails`・`AllocationFails`・`RuntimeError`・`CapabilityOverride`）で、増えたのは `CapabilityOverride { feature, query }` の 1 つである。

| 項目 | 今の値 | 確かめ方 |
| ---- | ------ | -------- |
| 定義 | `crates/core/src/fault/decorator.rs:58`（enum `FaultScript` は `:34`） | `grep -n 'CapabilityOverride' crates/core/src/fault/decorator.rs` |
| `query` の働き | 対象の機能なら内側を呼ばず `query.level` を返す（`:251`） | 同上 |
| `query_ex` の働き | 対象の機能なら内側を呼ばず `query` の値をそのまま返す（`:270`） | 同上 |
| 筋書きの表の行 | `CapabilityOverride` は「対象の機能の `query`・`query_ex` が渡した値」。ほかの差し込みは内側へ渡す（上の「能力の問合せの値の差し替え」の節の表） | `cargo test -p fandhe-silicon-core --features fault-injection --test fault_decorator_capability_override` |
| 全ての差し込みとの組 | `crates/core/tests/fault_parts_matrix.rs` の `scripts()`（`:101`）に `CapabilityOverride` の行がある（`:115`）。期待は `:261` | `cargo test -p fandhe-silicon-core --features fault-injection --test fault_parts_matrix` |

`fault_decorator_capability_override` は 3 passed、`fault_parts_matrix` は 6 passed（0 failed; 0 ignored）。

## 今の値の補い（base 3e32680）

記録時点の表と既存の節は書き換えない。以下は base `3e32680` で観測した今の値（実行環境は GPU なしの Linux）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 冒頭の表の「依存の承認」の行 | 記録は `crates/contract` の macOS 向けの 4 件だけ → 記録は `crates/contract` の 5 件（macOS 向けの `objc2` 系 4 件と、wasm32 以外向けの `cudarc` 1 件）。`fandhe-silicon-core` を `used_by` に持つ記録は 0 件のまま | `grep -c '^\[\[approval\]\]' deps-approved.toml`（5 が返る）、`grep -c '^used_by = .*fandhe-silicon-core' deps-approved.toml`（0 が返る） |
| 「依存の承認の件数の現状」の節の `grep -c '^\[\[approval\]\]'` の行 | 4 が返る（4 件は `crates/contract` を `used_by` に持つ macOS 向けの `objc2` 系）→ 5 が返る（`objc2` 系 4 件に、wasm32 以外向けの `cudarc` の 1 件が加わった。5 件とも `used_by` は `fandhe-silicon-contract`） | `grep -c '^\[\[approval\]\]' deps-approved.toml`、`grep -c '^name = "objc2' deps-approved.toml`（4 が返る）、`grep -n -A3 '^name = "cudarc"' deps-approved.toml` |

## CUDA の `fault_hooks`（TASK-2934）

`backend-cuda` と `fault-injection` の両方を付けたビルドにある。所在と動きは [cuda-simulated-device-lost](cuda-simulated-device-lost.md)。

## provider の request の呼び出しの数（`request_call_count`）

feature `fault-injection` の下で、3 つの背後実装の module（`backend_metal`・`backend_vulkan`・`backend_cuda`）に `pub fn request_call_count() -> u64` がある。Metal のものは macOS かつ `backend-metal` のときだけにある。所在と試験の詳細は [metal-request-no-fallback](metal-request-no-fallback.md) の 3/5（TASK-277 のポインタ）。

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 数える呼び出し | その module の `DeviceProvider::request` の全部（本物の provider と差し込みの provider。要求の検査で拒んだ呼び出しも数える） | 各 module の `note_request_call()` の呼び出しと `request_call_count` |
| 数の持ち方 | 背後実装ごとにプロセスに 1 つ。読む関数だけで、戻す口は無い | 各 module の `REQUEST_CALLS` |
| 試験 | 3 つの数が互いに独立に増えることを照らす 1 本 | `crates/contract/tests/backend_request_call_count.rs` |

確かめ方: `cargo test -p fandhe-silicon-contract --features backend-vulkan,backend-cuda,fault-injection --test backend_request_call_count`

## 今の値の補い（base 1c25605）

記録時点の表と既存の節は書き換えない。

- 「Metal の `fault_hooks`（TASK-2932）」の節の「ロストの後の操作の拒否はこの段では持たない」は、今のコードと違う。今の Metal の背後実装は、模擬のロストの後に、`allocate`・`upload`・`download_*`・`dispatch_ex`・`dispatch_checked`・コピー・クリア・`submit`・`submit_many`・`wait_blocking` を、ほかの照らしより前に、呼んだ時点の `generation()` を載せた `DeviceLost` で拒み、`poll`・`poll_ex` は `Lost` を返す。`free` はこの照らしを持たない。所在と試験は [metal-device-lost](metal-device-lost.md)
- 同じ節の `free` の項（ロスト前のハンドルで 1 回だけ表から外れる）と、`upload`・`download_*` がロスト前のハンドルを拒む項は、今も変わらない（拒む値は `DeviceLost`）
- 確かめ方: `grep -n 'self.check_not_lost()' crates/contract/src/backend_metal.rs`（15 行）、`grep -n 'fn check_not_lost' crates/contract/src/backend_metal.rs`（1 行）

## 今の値の補い（base 075fb6da）

記録時点の表と既存の節は書き換えない。以下は base `075fb6da` に対するこの変更の後の今の値。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「Metal の `fault_hooks`（TASK-2932）」の節の `FaultHooks` の項 | `simulate_device_lost` だけを上書きし、ほかの 4 操作は既定の本体のまま → `simulate_device_lost`・`arm_gate`・`open_gate` を上書きし、`simulate_runtime_error`・`simulate_validation_report` は既定の本体のまま（所在は [metal-fault-gate](metal-fault-gate.md)） | `grep -n 'fn arm_gate\|fn open_gate\|fn simulate_device_lost' crates/contract/src/backend_metal.rs` |
| 同じ節の device に触る試験の項（`device_tests::lost` と `fault_hooks_are_present_and_the_loss_moves_the_generation_once`） | `arm_gate`・`open_gate` が既定の本体を返すこと → `arm_gate`・`open_gate` が `Ok(())`、`simulate_runtime_error`・`simulate_validation_report` が既定の本体を返すこと | `grep -n 'HookFault::' crates/contract/tests/backend_metal_fault.rs`、`grep -n 'fn the_hooks_are_present_and_only_the_loss_is_overridden' -A12 crates/contract/src/backend_metal.rs` |

## Vulkan の `fault_hooks`（TASK-2933）

`backend-vulkan` と `fault-injection` の両方を付けたビルドにある。所在と動きは [vulkan-simulated-device-lost](vulkan-simulated-device-lost.md)。

## 今の値の補い（base 3ae802a0）

記録時点の表と既存の節は書き換えない。

- 「Metal の `fault_hooks`」で始まる節の状態の部品（理由・コールバック・世代の取り直し）は、feature `fault-injection` の無いビルドにもあり、実際のロストの検出と共有する。`simulate_device_lost` の振る舞いは変わらない。通知先の登録（`DeviceLostNotify`）は `fault-injection` の下のまま。所在は [metal-device-loss-detection](metal-device-loss-detection.md)
- 「今の値の補い（base 1c25605）」の節の確かめ方の `grep -n 'self.check_not_lost()' crates/contract/src/backend_metal.rs` の行数は 20

## 今の値の補い（base 1dcd7241）

記録時点の表と既存の節は書き換えない。以下は base `1dcd7241` に非対応の理由の値 `ProvidedBySameGpu` を足した後の今の値（TASK-1227。[cuda-vulkan-external-memory-query](cuda-vulkan-external-memory-query.md)）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「能力の問合せの値の差し替え（TASK-921 の 1/6）」の `override_returns_the_given_query_for_the_target_key` | 11 通りの値 → 12 通りの値（`Unsupported` の理由に `ProvidedBySameGpu` を足した） | `cargo test -p fandhe-silicon-core --features fault-injection --test fault_decorator_capability_override` |

## 今の値の補い（base fc309f1e）

記録時点の表と既存の節は書き換えない。以下は base `fc309f1e` に対するこの変更の後の今の値（TASK-280。所在は [metal-runtime-error](metal-runtime-error.md)）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「Metal の `fault_hooks`（TASK-2932）」の節の `FaultHooks` の項 | `simulate_device_lost`・`arm_gate`・`open_gate` を上書きし、`simulate_runtime_error`・`simulate_validation_report` は既定の本体のまま → `simulate_device_lost`・`arm_gate`・`open_gate`・`simulate_runtime_error` を上書きし、`simulate_validation_report` は既定の本体のまま | `grep -n 'fn simulate_runtime_error' crates/contract/src/backend_metal.rs` |
| 同じ節の device に触る試験の項（`device_tests::lost` と `fault_hooks_are_present_and_the_loss_moves_the_generation_once`） | `arm_gate`・`open_gate` が `Ok(())`、`simulate_runtime_error`・`simulate_validation_report` が既定の本体を返すこと → `arm_gate`・`open_gate`・`simulate_runtime_error` が `Ok(())`、`simulate_validation_report` が既定の本体を返すこと | `grep -n 'HookFault::' crates/contract/tests/backend_metal_fault.rs`、`grep -n 'fn the_hooks_are_present_and_only_the_validation_report_keeps_the_default' -A12 crates/contract/src/backend_metal.rs` |
