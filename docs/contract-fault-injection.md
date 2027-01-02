# 故障の差し込みの部品（TASK-271）の所在と本リポの現状

TASK-271 の作業を進めるにあたり、記録の所在と本リポの現状の事実を置く。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

使い分けの手順（8/8）・背後実装ごとの `fault_hooks`・provider の request の呼び出しの数・依存の承認の件数の現状は [contract-fault-injection-usage.md](contract-fault-injection-usage.md) に、今の値の補いは [contract-fault-injection-supplements.md](contract-fault-injection-supplements.md) に分けた。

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

## 完了不明の投入を再試行しないことの試験（TASK-274）

対応するタスクのポインタ: TASK-274。コードと公開テストが示す事実だけを置く。

- 完了不明の表し方: 筋書き `FaultScript::CompletionUnknown`。`submit_with` は内側を呼んで数え、`poll_ex_with` は `CompletionStateEx::Unknown`、`wait_blocking_with` は `Err(Timeout)` を返す。確かめは `submit_call_count()` が 1 のまま（0 回でも 2 回以上でもない）であること
- `FaultInjecting` は `CommandQueue` を実装しない。試験側の queue が `submit` から `submit_with` を呼び、`submit_ex` は既定の本体のまま上書きしない

| 入力 | 流す場所 | 試験 |
| ---- | -------- | ---- |
| 宣言なしの `submit` | Metal の実機に被せた差し込み | `crates/contract/tests/backend_metal_fault.rs` の `plain_submit_over_unknown_completion_is_not_retried`（`#[ignore]`。実機の回でだけ流す） |
| 宣言なしの `submit` | CUDA の実機に被せた差し込み（TASK-356） | `crates/contract/tests/backend_cuda_completion_failures.rs` の `a_plain_submit_over_unknown_completion_is_not_retried_over_the_cuda_device`（`#[ignore]`。実機でだけ流す） |
| 宣言なしの `submit` | スタブ（Metal の代わりではない） | `crates/core/tests/fault_no_auto_retry.rs` の `plain_submit_is_not_retried_after_completion_is_unknown` |
| `submit_ex` に `NotIdempotent` | スタブ | 同 `submit_ex_not_idempotent_is_not_retried_after_completion_is_unknown` |
| `submit_ex` に `IdempotentSafe`（宣言があっても 1 回） | スタブ | 同 `submit_ex_idempotent_safe_is_not_retried_after_completion_is_unknown` |
| 3 つの入力で回数と印が同じ | スタブ | 同 `submit_count_and_token_are_the_same_for_all_three_inputs` |

- `submit_ex` の既定の本体が `submit` を 1 回呼ぶことは `submit_default_impls.rs`（TASK-589）が持つ。Vulkan は別の TASK
- 確かめ方: `cargo test -p fandhe-silicon-core --features fault-injection --test fault_no_auto_retry`。Metal 側は `cargo clippy --target aarch64-apple-darwin -p fandhe-silicon-contract --all-targets --features backend-metal,fault-injection -- -D warnings` でコンパイルを確かめる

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
