# 決定表の出力を受ける 2 つの利用コードの模擬（TASK-219）の所在と本リポの現状

TASK-219 の作業のうち、共通の crate の決定表 `decide` の戻り値を受ける 2 つの利用コードの模擬（fail-fast と縮退）と、それを照らす試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-219。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 決定表 | `crates/core/src/decision.rs` の `decide` | [decision-table](decision-table.md) |
| 利用コードの模擬 | 本体は `crates/core/tests/common/policy_mocks.rs`。契約の crate の試験は `crates/contract/tests/policy_mocks/mod.rs`（`mod policy_mocks;`。本体を再公開し、`request_or_fail` を足す）を取り込み、下-2 の `crates/exec/tests/route_matrix.rs` は本体を直接取り込む（TASK-934）。どちらのファイルも試験のバイナリにならない | 2 つのファイル |
| device に触らない試験 | `crates/contract/tests/policy_mocks_decision.rs` | 下の「利用コードの模擬と device に触らない試験（1/3）」 |
| 下-2 の経路の照合と合わせた試験 | `crates/exec/tests/route_matrix.rs` | [exec-gpu-route](exec-gpu-route.md) |

## 利用コードの模擬と device に触らない試験（1/3）

2 つの模擬は `decide` の戻り値の `Decision` だけを受ける。決定表に渡す入力は、能力の段階のほかは規模 `Large`・常駐位置 `Unified`・数値型 `F32` に固定する（`decision_for`）。

| 口 | 動き |
| -- | ---- |
| `decision_for(level)` | `DecisionInput::new(level, Large, Unified, F32)` で `decide` を 1 回呼ぶ |
| `route_or_fail(decision)`（fail-fast） | `Route(候補)` なら `Ok(候補)`、それ以外は `Err(FailFastError::NoRoute(decision))` |
| `request_or_fail::<P>(req)`（fail-fast） | `P::request` を 1 回呼び、失敗 `e` は `Err(FailFastError::Request(e))` |
| `Degrading::slot(feature, decision)`（縮退） | `Route(候補)` なら `PrimarySlot::Route(候補)`。それ以外は `DegradeEvent { feature, decision }` を 1 つ残して `PrimarySlot::Unavailable`。経路を上書きする引数は無い |

| 試験 | 入力 | 照らす値 |
| ---- | ---- | -------- |
| `fail_fast_routes_or_fails_for_every_level` | 段階の 8 つの値 | `decision_for` の戻り値が下の表の値。`S5`・`S6` は `Ok(GpuGeneric)`、ほかの 6 つは `Err(NoRoute(<その段階の値>))` |
| `degrading_falls_back_with_a_reason_for_every_level` | 同上 | `S5`・`S6` は `Route(GpuGeneric)`、ほかの 6 つは `Unavailable`。イベントは 6 つで、残った順と値が下の表の候補なしの 6 行と同じ |
| `both_policies_take_the_same_decision_values` | 同上 | 同じ `Decision` を 2 つの模擬に渡すと、候補は同じ値になり、候補なしは両方とも候補なしで、イベントの `decision` は渡した値 |
| `the_decision_source_names_no_product` | `crates/core/src/decision.rs` のソース | `fandhe-ai`・`fandhe_ai`・`fandhe-db`・`fandhe_db`・`vector-db`・`vector_db`・`fandhe-3d`・`fandhe_3d` を含まない（大小文字を区別しない） |
| `fail_fast_returns_a_request_failure_as_is` | `DeviceUnavailable("synthetic")` を返す、試験のファイルの中の provider | `Err(Request(DeviceUnavailable("synthetic")))`。provider の `request` の呼び出しは 1 回 |

段階ごとの `decision_for` の戻り値。

| 段階 | `output` | `reason` |
| ---- | -------- | -------- |
| `S0` | `NoRoute(Unknown)` | `CapabilityS0` |
| `Unsupported` | `NoRoute(Unsupported)` | `CapabilityUnsupported` |
| `S1`〜`S4` | `NoRoute(NotVerified)` | `CapabilityBelowS5` |
| `S5` | `Route(GpuGeneric)` | `CapabilityS5ScaleLarge` |
| `S6` | `Route(GpuGeneric)` | `CapabilityS6ScaleLargeOtherScalar` |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --test policy_mocks_decision
```

5 件が流れる。背後実装の feature は要らない。

## Metal の request の失敗と能力の問合せの結果を利用コードの模擬へ流す試験（2/3）

| 項目 | 値 |
| ---- | -- |
| ファイル | `crates/contract/tests/backend_metal_decision_policies.rs`（`mod policy_mocks;` で上の模擬を取り込む） |
| `required-features` | `backend-metal`・`fault-injection`（`crates/contract/Cargo.toml` の `[[test]]`） |
| cfg | `target_os = "macos"`（macOS 以外では 0 件） |
| `#[ignore]` | 1 本。`touches the Metal device; run only in a dedicated device session` |

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `fail_fast_returns_the_injected_request_failure_as_is` | `MetalDefaultDeviceNoneProvider::request` と `request_or_fail::<MetalDefaultDeviceNoneProvider>`（`Metal`・`ComputeOnly`・`ProductIndependent`）。device に触らない | 直接の `request` は `DeviceUnavailable("MTLCreateSystemDefaultDevice returned None (injected)")`。模擬の戻りは `Err(FailFastError::Request(<同じ値>))` |
| `the_metal_source_names_no_product` | `crates/contract/src/backend_metal.rs` のソース | 1/3 の `the_decision_source_names_no_product` と同じ 8 語を含まない（大小文字を区別しない） |
| `metal_query_results_flow_into_both_policies`（`#[ignore]`） | `request_or_fail::<MetalDeviceProvider>` で作った device の、下の 11 の機能の `query_ex` | 機能ごとに `decision_for(<段階>)` を 2 つの模擬に渡し、`Route(候補)` は `Ok(候補)` と `PrimarySlot::Route(候補)`、それ以外は `Err(NoRoute(<その値>))` と `Unavailable`。イベントは候補なしの機能ごとに 1 つで、問い合わせの順。`query_ex` の値、`backend()`（`Metal`）、`diagnostics()` は流す前後で同じ。`backend_name` は `metal`、`adapter_name` は空でない |

11 の機能: `feature:EXPERIMENTAL_COOPERATIVE_MATRIX`・`feature:SHADER_F16`・`feature:SUBGROUP`・`feature:SUBGROUP_BARRIER`・`feature:SHADER_FLOAT32_ATOMIC`・`feature:TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES`・`feature:MAPPABLE_PRIMARY_BUFFERS`・`feature:VULKAN_EXTERNAL_MEMORY_FD`・`feature:MULTI_DRAW_INDIRECT_COUNT`・`feature:TEXTURE_COMPRESSION_ASTC_HDR`・`feature:EXPERIMENTAL_MESH_SHADER`（問い合わせの順）。

`metal_query_results_flow_into_both_policies` が標準出力に出す行。

| 行 | 数 |
| -- | -- |
| `diagnostics: adapter=<adapter_name> backend=<backend_name>` | 1 |
| `decision: <機能> level=<段階> output=<output> reason=<reason> fail_fast=<route_or_fail の戻り> slot=<slot の戻り>` | 11（問い合わせの順） |

確かめ方（macOS）:

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection --test backend_metal_decision_policies
```

2 件が流れ、1 件が `ignored` と数えられる。Linux での型検査:

```bash
cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --features backend-metal,fault-injection -- -D warnings
```

## 完了の条件の確かめ（3/3）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-219。ポインタのみ）。

時点のコミット: `23298600`。`docs/spec` の gitlink は `ac56f928301ffca0c15d857b56302916a3cce0fb`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | `23298600` の `policy_mocks_decision.rs` と `backend_metal_decision_policies.rs` に `grep -c` を当てる | 出力 (1) |
| (2) | 受け手の試験の名前 | `git grep -n` で 8 つの関数名を 1 つずつ引く | 出力 (2) |
| (3) | 模擬の所在と決定表の所在 | `git grep -n -F` で模擬の 3 つの関数と `decide` の頭を引く | 出力 (3) |
| (4) | device に触らない試験 | `cargo test -p fandhe-silicon-contract` の 2 つの実行 | 出力 (4) |
| (5) | 依存と crates の差 | 1/3 の squash `53be8a12` と 2/3 の squash `23298600` のそれぞれの差 | 出力 (5) |
| (6) | CI | 2/3 のマージの後の main の push の run | 出力 (6) |

`23298600^` は 2/3 の squash `23298600` の親、`53be8a12^` は 1/3 の squash `53be8a12` の親。(4) の `cargo test` は作業木で流した。

出力 (1):

```text
$ git show 23298600:crates/contract/tests/policy_mocks_decision.rs | grep -c '^[[:space:]]*#\[test\]'
5
$ git show 23298600:crates/contract/tests/policy_mocks_decision.rs | grep -c '^[[:space:]]*#\[ignore'
0
$ git show 23298600:crates/contract/tests/backend_metal_decision_policies.rs | grep -c '^[[:space:]]*#\[test\]'
3
$ git show 23298600:crates/contract/tests/backend_metal_decision_policies.rs | grep -c '^[[:space:]]*#\[ignore'
1
```

出力 (2):

```text
$ git grep -n "fn fail_fast_routes_or_fails_for_every_level(" 23298600 -- crates/contract/tests/policy_mocks_decision.rs
23298600:crates/contract/tests/policy_mocks_decision.rs:99:fn fail_fast_routes_or_fails_for_every_level() {
$ git grep -n "fn degrading_falls_back_with_a_reason_for_every_level(" 23298600 -- crates/contract/tests/policy_mocks_decision.rs
23298600:crates/contract/tests/policy_mocks_decision.rs:125:fn degrading_falls_back_with_a_reason_for_every_level() {
$ git grep -n "fn both_policies_take_the_same_decision_values(" 23298600 -- crates/contract/tests/policy_mocks_decision.rs
23298600:crates/contract/tests/policy_mocks_decision.rs:150:fn both_policies_take_the_same_decision_values() {
$ git grep -n "fn the_decision_source_names_no_product(" 23298600 -- crates/contract/tests/policy_mocks_decision.rs
23298600:crates/contract/tests/policy_mocks_decision.rs:179:fn the_decision_source_names_no_product() {
$ git grep -n "fn fail_fast_returns_a_request_failure_as_is(" 23298600 -- crates/contract/tests/policy_mocks_decision.rs
23298600:crates/contract/tests/policy_mocks_decision.rs:211:fn fail_fast_returns_a_request_failure_as_is() {
$ git grep -n "fn fail_fast_returns_the_injected_request_failure_as_is(" 23298600 -- crates/contract/tests/backend_metal_decision_policies.rs
23298600:crates/contract/tests/backend_metal_decision_policies.rs:54:fn fail_fast_returns_the_injected_request_failure_as_is() {
$ git grep -n "fn the_metal_source_names_no_product(" 23298600 -- crates/contract/tests/backend_metal_decision_policies.rs
23298600:crates/contract/tests/backend_metal_decision_policies.rs:75:fn the_metal_source_names_no_product() {
$ git grep -n "fn metal_query_results_flow_into_both_policies(" 23298600 -- crates/contract/tests/backend_metal_decision_policies.rs
23298600:crates/contract/tests/backend_metal_decision_policies.rs:99:fn metal_query_results_flow_into_both_policies() {
```

出力 (3):

```text
$ git grep -n -F 'pub fn route_or_fail(decision: Decision) -> Result<RouteCandidate, FailFastError> {' 23298600 -- crates/contract/tests/policy_mocks/mod.rs
23298600:crates/contract/tests/policy_mocks/mod.rs:44:pub fn route_or_fail(decision: Decision) -> Result<RouteCandidate, FailFastError> {
$ git grep -n -F 'pub fn slot(&mut self, feature: FeatureId, decision: Decision) -> PrimarySlot {' 23298600 -- crates/contract/tests/policy_mocks/mod.rs
23298600:crates/contract/tests/policy_mocks/mod.rs:77:    pub fn slot(&mut self, feature: FeatureId, decision: Decision) -> PrimarySlot {
$ git grep -n -F 'pub fn request_or_fail<P: DeviceProvider>(' 23298600 -- crates/contract/tests/policy_mocks/mod.rs
23298600:crates/contract/tests/policy_mocks/mod.rs:37:pub fn request_or_fail<P: DeviceProvider>(
$ git grep -n -F 'pub fn decide(input: DecisionInput) -> Decision {' 23298600 -- crates/core/src/decision.rs
23298600:crates/core/src/decision.rs:158:pub fn decide(input: DecisionInput) -> Decision {
```

出力 (4):

```text
$ cargo test -p fandhe-silicon-contract --test policy_mocks_decision 2>&1 | grep -E '^(running|test result:)'
running 5 tests
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-metal --test backend_metal_unsafe_count 2>&1 | grep -E '^(running|test result:)'
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.03s
```

出力 (5):

```text
$ git diff --stat 53be8a12^ 53be8a12 -- Cargo.lock deps-approved.toml Cargo.toml crates/core crates/contract/src crates/exec crates/upper crates/contract/tests/backend_metal_unsafe_count.rs
$ git diff --stat 23298600^ 23298600 -- Cargo.lock deps-approved.toml Cargo.toml crates/core crates/contract/src crates/exec crates/upper crates/contract/tests/backend_metal_unsafe_count.rs
$ git diff -U0 23298600^ 23298600 -- crates/contract/Cargo.toml | grep '^[-+]' | grep -v -e '^+++ ' -e '^--- '
+[[test]]
+name = "backend_metal_decision_policies"
+required-features = ["backend-metal", "fault-injection"]
+
$ git diff --name-only 53be8a12^ 53be8a12 -- crates
crates/contract/tests/policy_mocks/mod.rs
crates/contract/tests/policy_mocks_decision.rs
$ git diff --name-only 23298600^ 23298600 -- crates
crates/contract/Cargo.toml
crates/contract/tests/backend_metal_decision_policies.rs
```

出力 (6):

```text
$ gh run list --branch main --event push --commit 23298600fb9a00e094a93b4fdc8f004f6c0fa632 --workflow ci.yml --json databaseId --jq '.[].databaseId'
44936892472
$ gh run view 44936892472 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
23298600fb9a00e094a93b4fdc8f004f6c0fa632
make verify (fmt + clippy + test): success
make deny (cargo-deny): success
make verify + build-profiles (macos-latest): success
$ gh run view 44936892472 --json jobs --jq '.jobs[]|select(.name=="make verify (fmt + clippy + test)")|.databaseId'
136945379436
$ gh run view 44936892472 --json jobs --jq '.jobs[]|select(.name=="make verify + build-profiles (macos-latest)")|.databaseId'
136945379828
$ gh run view 44936892472 --job 136945379436 --log | grep -oE 'test (fail_fast_routes_or_fails_for_every_level|degrading_falls_back_with_a_reason_for_every_level|both_policies_take_the_same_decision_values|the_decision_source_names_no_product|fail_fast_returns_a_request_failure_as_is|fail_fast_returns_the_injected_request_failure_as_is|the_metal_source_names_no_product|metal_query_results_flow_into_both_policies) \.\.\. (ok|ignored, touches the Metal device; run only in a dedicated device session)' | sort | uniq -c | sed 's/^ *//'
23 test both_policies_take_the_same_decision_values ... ok
23 test degrading_falls_back_with_a_reason_for_every_level ... ok
23 test fail_fast_returns_a_request_failure_as_is ... ok
23 test fail_fast_routes_or_fails_for_every_level ... ok
23 test the_decision_source_names_no_product ... ok
$ gh run view 44936892472 --job 136945379828 --log | grep -oE 'test (fail_fast_routes_or_fails_for_every_level|degrading_falls_back_with_a_reason_for_every_level|both_policies_take_the_same_decision_values|the_decision_source_names_no_product|fail_fast_returns_a_request_failure_as_is|fail_fast_returns_the_injected_request_failure_as_is|the_metal_source_names_no_product|metal_query_results_flow_into_both_policies) \.\.\. (ok|ignored, touches the Metal device; run only in a dedicated device session)' | sort | uniq -c | sed 's/^ *//'
23 test both_policies_take_the_same_decision_values ... ok
23 test degrading_falls_back_with_a_reason_for_every_level ... ok
23 test fail_fast_returns_a_request_failure_as_is ... ok
3 test fail_fast_returns_the_injected_request_failure_as_is ... ok
23 test fail_fast_routes_or_fails_for_every_level ... ok
3 test metal_query_results_flow_into_both_policies ... ignored, touches the Metal device; run only in a dedicated device session
23 test the_decision_source_names_no_product ... ok
3 test the_metal_source_names_no_product ... ok
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | 決定表の出力を受ける 2 つの利用コードの模擬と試験を足す | #3896 |
| 2/3 | request の失敗の試験と、能力の問合せの結果を利用コードの模擬へ流す device の要る試験を ignore 付きで足す | #3897 |
| 3/3 | 完了の条件の確かめ | #3898 |
