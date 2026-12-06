# Metal の背後実装の能力の取得の失敗と確認済みの非対応の区別・診断・能力不足の照らす順（TASK-556）の所在と本リポの現状

TASK-556 の作業のうち、Metal の device で、能力の取得の失敗（`S0`）と確認済みの非対応（`Unsupported`）が戻り値だけで区別できること、
列挙・取得・読み出しの 2 段の手順、理由と根拠の共通の規則、能力不足が Metal のコンパイルより先に返ること、診断の戻りの形を照らす試験の所在と、
本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-556。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 試験 | `crates/contract/tests/backend_metal_error_values.rs` | `git grep -n "fn " -- crates/contract/tests/backend_metal_error_values.rs` |
| 差し込み | core の `fault::decorator::FaultScript::CapabilityQueryFails`（`FaultInjecting` の `query`・`query_ex`） | [contract-fault-injection](contract-fault-injection.md) |
| 2 段の手順 | core の `capability_rule::query_after_acquire`（`test-support` の裏） | [capability-query-rules](capability-query-rules.md) |
| 能力の表 | `crates/contract/src/backend_metal.rs` の能力の表 | [metal-capability-query](metal-capability-query.md)・[metal-vulkan-only-feature-query](metal-vulkan-only-feature-query.md) |
| 能力の要求の照らし | `compute()` の `create_pipeline_with_requirements` | [metal-capability-insufficient](metal-capability-insufficient.md) |
| 診断 | `Device::diagnostics` | [metal-device-request](metal-device-request.md) |

## device の要る試験（1/2）

公開の口（`Device::query`・`Device::query_ex`・`Device::diagnostics`・`compute()`）だけを呼ぶ統合の試験。どの試験も本体を別のスレッドで流し、30 秒で打ち切る。
`Unsupported` を返す側には、Vulkan 専用の 4 機能（外部メモリの 3 機能と表示の時刻）を使う。この 4 行は `Unsupported`・`NoApi`・根拠なしを返す。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `a_failed_query_is_s0_and_stays_distinct_from_unsupported_over_the_metal_device` | device に `CapabilityQueryFails` と何も差し込まない筋書きを被せ、`query`・`query_ex` を呼ぶ | 差し込み無し・何も差し込まない筋書きでは `Unsupported`（`query_ex` は `NoApi`・根拠なし）。取得の失敗の差し込みでは、同じ機能も `FEATURE_SHADER_F16` も `S0`（`query_ex` は理由・根拠なし）で、`Unsupported` の値と等しくない。被せた後も内側の device の答えは変わらない |
| `the_two_step_rule_reads_the_device_or_reports_s0_over_the_metal_device` | `query_after_acquire` に、取得できた device と、`MetalDefaultDeviceNoneProvider` の取得の失敗と、列挙の失敗を通す | 取得できた場合は device の `query` の値そのもの。取得の失敗と列挙の失敗は `S0`。列挙が失敗したときは取得の呼び出しが 0 回 |
| `unsupported_reasons_and_evidence_follow_the_common_rules_over_the_metal_device` | `FEATURE_QUERY_KEYS` の全部に `check_query_ex` を当てる。Vulkan 専用の 4 機能に `query`・`query_ex` を呼ぶ | 全部の鍵が共通の規則を通り、`query` と `query_ex` の段階が等しく、`S0` でない。理由は `Unsupported` のときだけ付き、根拠が要る段階では根拠が付く。4 機能は `Unsupported`・`NoApi`・根拠なし。鍵ごとの値は 1 行ずつ標準出力へ出す |
| `a_real_shortage_is_returned_before_the_metal_api_is_reached` | コンパイルに失敗する MSL と不足の宣言を `create_pipeline_with_requirements` へ渡す | 不足の宣言では `CapabilityInsufficient`（機能・要る段階 `S1`・実際の `Unsupported`）が返る。空の宣言の同じ MSL は `ArtifactRejected`。正しい MSL は空の宣言で `Ok`、不足の宣言で同じ不足、続く空の宣言で `Ok` |
| `diagnostics_report_the_adapter_and_backend_names_over_the_metal_device` | `diagnostics` を 2 欄の分解で受ける | 背後実装の名前は `metal`、アダプタの名前は空でない。2 回目の呼び出しと別の device の呼び出しが等しい。アダプタの名前の文字列は固定しない。値は標準出力へ 1 行出す |

| 項目 | 値 |
| ---- | -- |
| ファイル | `crates/contract/tests/backend_metal_error_values.rs` |
| `required-features` | `backend-metal`・`fault-injection`・`test-support`（`crates/contract/Cargo.toml` の `[[test]]`） |
| cfg | `#![cfg(target_os = "macos")]` |
| `#[ignore]` | `touches the Metal device; run only in a dedicated device session` |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection,test-support --test backend_metal_error_values
```

macOS 以外では 0 件になる。device の無い環境では 5 件が `ignored` と数えられる。device のある環境では `-- --ignored` を付けて流す。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/2 | 能力の取得の失敗と非対応の区別・診断・能力不足の照らす順の device の要る試験を ignore 付きで足す | #4190 |
| 2/2 | 完了の条件の確かめ | #4191 |

## 完了の条件の確かめ（2/2）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-556。ポインタのみ）。

時点のコミットは `866cf8747d1cc3ec0f10bbd9702d9740aa7f161e`（1/2 のマージ。親は `5e57fc3f8f5cb39b1d714a112d0673a28eb20bcf`）。
この commit の main の push の CI（run `47692716167`）は全体が `success` で、macOS のジョブ（`make verify + build-profiles (macos-latest)`、job `146218853565`）の `make verify` の段が (3) の出力を持つ。
試験の名前と件数は `git grep` で `866cf874` から、差は `git diff` で引いた。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 5 本の試験の名前 | `git grep -n "fn <名前>" 866cf874 -- crates/contract/tests/backend_metal_error_values.rs` を 1 本ずつ | 5 本とも 1 行ずつ当たる |
| 2 | `#[ignore]` の件数 | `git grep -c "^#\[ignore" 866cf874 -- crates/contract/tests/backend_metal_error_values.rs` | 5。無印の `#\[ignore` で数えると 6 になる（5 行目のモジュールの説明の 1 行が当たる） |
| 3 | device の無い環境の実行 | 上の run の macOS のジョブの `Running tests/backend_metal_error_values.rs` | `running 5 tests`・5 本とも `ignored`・`5 ignored` |
| 4 | unsafe の個数の試験の期待 | `git diff --stat 5e57fc3f 866cf874 -- crates/contract/tests/backend_metal_unsafe_count.rs` | 出力なし。`crates` の差分の `unsafe` を含む `+`・`-` の行は 0 |
| 5 | 依存の記録 | `git diff --stat 5e57fc3f 866cf874 -- Cargo.lock deps-approved.toml` | 出力なし |
| 6 | main の push の CI | `gh run view 47692716167 --json conclusion,headSha,jobs` | `conclusion` は `success`、`headSha` は `866cf8747d1cc3ec0f10bbd9702d9740aa7f161e`。`PR title (Conventional Commits)` の `skipped` 以外のジョブは `success` |

device の要る試験は `--ignored` を付けていない。

(1) の出力。

```text
866cf874:crates/contract/tests/backend_metal_error_values.rs:181:fn a_failed_query_is_s0_and_stays_distinct_from_unsupported_over_the_metal_device() {
866cf874:crates/contract/tests/backend_metal_error_values.rs:223:fn the_two_step_rule_reads_the_device_or_reports_s0_over_the_metal_device() {
866cf874:crates/contract/tests/backend_metal_error_values.rs:271:fn unsupported_reasons_and_evidence_follow_the_common_rules_over_the_metal_device() {
866cf874:crates/contract/tests/backend_metal_error_values.rs:310:fn a_real_shortage_is_returned_before_the_metal_api_is_reached() {
866cf874:crates/contract/tests/backend_metal_error_values.rs:345:fn diagnostics_report_the_adapter_and_backend_names_over_the_metal_device() {
```

(2) の出力（`git grep -n "^#\[ignore" …`）。

```text
866cf874:crates/contract/tests/backend_metal_error_values.rs:180:#[ignore = "touches the Metal device; run only in a dedicated device session"]
866cf874:crates/contract/tests/backend_metal_error_values.rs:222:#[ignore = "touches the Metal device; run only in a dedicated device session"]
866cf874:crates/contract/tests/backend_metal_error_values.rs:270:#[ignore = "touches the Metal device; run only in a dedicated device session"]
866cf874:crates/contract/tests/backend_metal_error_values.rs:309:#[ignore = "touches the Metal device; run only in a dedicated device session"]
866cf874:crates/contract/tests/backend_metal_error_values.rs:344:#[ignore = "touches the Metal device; run only in a dedicated device session"]
```

(3) の出力（CI のログの時刻とジョブ名の前置きは省いた）。

```text
running 5 tests
test a_failed_query_is_s0_and_stays_distinct_from_unsupported_over_the_metal_device ... ignored, touches the Metal device; run only in a dedicated device session
test a_real_shortage_is_returned_before_the_metal_api_is_reached ... ignored, touches the Metal device; run only in a dedicated device session
test diagnostics_report_the_adapter_and_backend_names_over_the_metal_device ... ignored, touches the Metal device; run only in a dedicated device session
test the_two_step_rule_reads_the_device_or_reports_s0_over_the_metal_device ... ignored, touches the Metal device; run only in a dedicated device session
test unsupported_reasons_and_evidence_follow_the_common_rules_over_the_metal_device ... ignored, touches the Metal device; run only in a dedicated device session

test result: ok. 0 passed; 0 failed; 5 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

(4)・(5) の `git diff --stat` の出力はどちらも空。
