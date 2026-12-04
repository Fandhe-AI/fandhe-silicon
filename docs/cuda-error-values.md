# CUDA の背後実装の能力の取得の失敗と確認済みの非対応の区別（TASK-560）の所在と本リポの現状

TASK-560 の作業のうち、CUDA の実機の device で、能力の取得の失敗（`S0`）と確認済みの非対応（`Unsupported`）が戻り値だけで区別できることと、
列挙・取得・読み出しの 2 段の手順が取得の失敗を `S0` にすることを照らす試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-560。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 試験 | `crates/contract/tests/backend_cuda_error_values.rs` | `git grep -n "fn " -- crates/contract/tests/backend_cuda_error_values.rs` |
| 差し込み | core の `fault::decorator::FaultScript::CapabilityQueryFails`（`FaultInjecting` の `query`・`query_ex`） | [contract-fault-injection](contract-fault-injection.md) |
| 2 段の手順 | core の `capability_rule::query_after_acquire`（`test-support` の裏） | [capability-query-rules](capability-query-rules.md) |
| 能力の表 | `crates/contract/src/backend_cuda.rs` の `CUDA_FEATURE_TABLE` | [cuda-capability-query](cuda-capability-query.md) |

## device の要る試験（3/4）

公開の口（`Device::query`・`Device::query_ex`・`Device::diagnostics`）だけを呼ぶ統合の試験。どの試験も本体を別のスレッドで流し、30 秒で打ち切る。
`Unsupported` を返す側には、能力の表で compute capability によらず `Unsupported`・`NoApi`・根拠なしを返す外部メモリの行（`FEATURE_VULKAN_EXTERNAL_MEMORY_FD`）を使う。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `a_failed_query_is_s0_and_stays_distinct_from_unsupported_over_the_cuda_device` | device に `CapabilityQueryFails` と何も差し込まない筋書きを被せ、`query`・`query_ex` を呼ぶ。`diagnostics` を呼ぶ | 差し込み無し・何も差し込まない筋書きでは `Unsupported`（`query_ex` は `NoApi`・根拠なし）。取得の失敗の差し込みでは、同じ機能も `FEATURE_SHADER_F16` も `S0`（`query_ex` は理由・根拠なし）で、`Unsupported` の値と等しくない。被せた後も内側の device の答えは変わらない。`adapter_name` は ` (cuda compute_capability=` の前が空でなく、後ろが `)` で終わる |
| `the_two_step_rule_reads_the_device_or_reports_s0_over_the_cuda_device` | `query_after_acquire` に、取得できた実機の device と、`CudaDriverMissingProvider` の取得の失敗と、列挙の失敗を通す | 取得できた場合は device の `query` の値そのもの（外部メモリの行は `Unsupported`）。取得の失敗と列挙の失敗は `S0`。列挙が失敗したときは取得の呼び出しが 0 回 |

| 項目 | 値 |
| ---- | -- |
| ファイル | `crates/contract/tests/backend_cuda_error_values.rs` |
| `required-features` | `backend-cuda`・`fault-injection`・`test-support`（`crates/contract/Cargo.toml` の `[[test]]`） |
| `#[ignore]` | `requires a CUDA device` |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,test-support --test backend_cuda_error_values
```

device の無い環境では 2 件が `ignored` と数えられる。device のある環境では `-- --ignored` を付けて流す。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 3/4 | 取得の失敗と確認済みの非対応の区別・2 段の手順の device の要る試験を ignore 付きで足す | #4212 |
