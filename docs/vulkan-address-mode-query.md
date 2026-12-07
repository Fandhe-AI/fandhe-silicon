# Vulkan の背後実装のアドレスモードの 2 機能の問合せの値（TASK-1196）の所在と本リポの現状

TASK-1196 の作業のうち、Vulkan の背後実装の `query`・`query_ex` がアドレスモードの 2 機能に返す値の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1196。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 表の行 | `crates/contract/src/backend_vulkan.rs` の `VULKAN_FEATURE_TABLE` の末尾の 2 行（`FEATURE_ADDRESS_MODE_CLAMP_TO_ZERO`・`FEATURE_ADDRESS_MODE_CLAMP_TO_BORDER` の順）。規則は `VulkanRule::CoreEnumerant`、`source` は `Vulkan: VkSamplerAddressMode CLAMP_TO_BORDER (core)` | `grep -n 'VulkanRule::CoreEnumerant' crates/contract/src/backend_vulkan.rs` |
| 規則の当て方 | 同じファイルの `evaluate`（`vulkan_capability_of` から呼ばれる） | 同左 |
| device に触らない試験 | `backend_vulkan.rs` の `tests` module の `address_mode_` で始まる 3 本と、既存の 3 本の直し（うち 2 本は doc コメントだけ。行の一覧の定数 `ROWS` も 5 つに直した） | 下の「確かめ方」 |
| device の要る試験 | `crates/contract/tests/backend_vulkan_capability.rs` の 1 本 | 下の「device の要る試験（1/2）」 |
| サンプラーの作成との整合の試験 | `crates/contract/tests/backend_vulkan_sampler.rs` の `address_mode_creation_agrees_with_the_device_query` | 下の「サンプラーの作成との整合の試験（2/2）」 |

## 2 機能の行（1/2）

`vulkan_capability_of` は、捕捉した値があるとき、次の 2 つの鍵に版と subgroup の性質を読まずに答える。

| 鍵 | level | 理由 | 根拠 |
| -- | ----- | ---- | ---- |
| `FEATURE_ADDRESS_MODE_CLAMP_TO_ZERO` | `S2` | なし | `RuntimeApi` |
| `FEATURE_ADDRESS_MODE_CLAMP_TO_BORDER` | `S2` | なし | `RuntimeApi` |

捕捉が無いときは、ほかの行と同じく `S0`・理由なし・根拠なし。表に行の無かった頃は、2 つの鍵は `UNLISTED_FEATURE_QUERY` を返していた。
能力の表の行は 3 から 5 になった。表示先の鍵の表（`VULKAN_SURFACE_TABLE`）は変わらない。

## device に触らない試験

| 試験 | 照らす値 |
| ---- | -------- |
| `address_mode_keys_are_s2_with_runtime_api_for_every_capture` | 捕捉のある全値 × 2 つの鍵で、`vulkan_capability_of` が上の表の値 |
| `address_mode_keys_are_s0_without_a_capture` | 捕捉が無いとき、2 つの鍵が `S0`・理由なし・根拠なし |
| `address_mode_keys_have_rows_only_in_the_feature_table` | 表の長さが 5 で、添字 3・4 が上の順の 2 つの鍵。規則が `CoreEnumerant`。表示先の表には行が無い |
| `missing_capture_gives_s0_on_the_rows`・`keys_without_a_row_are_unlisted` | 行の一覧が 5 つの鍵 |
| `no_key_returns_s3_or_above` | 2 つの鍵に限り `S2` も許し、`S3` 以上はどの鍵でも許さない |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::tests::address_mode
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib backend_vulkan::tests
```

1 本目は `3 passed; 0 failed`。2 本目は能力の表の既存の試験（`table_passes_the_common_checks` を含む）を流し、`0 failed`。

## device の要る試験（1/2）

`address_mode_keys_are_s2_with_runtime_api_on_a_device` に `#[ignore = "requires a Vulkan device"]` が付く。`VulkanDeviceProvider::request`（`ComputeOnly`・`ProductIndependent`）で開いた device で、2 つの鍵の `query_ex` が `S2`・理由なし・根拠 `RuntimeApi`、`query` が `S2` であることを照らし、`query: feature=<鍵> level=<段階> reason=<理由> evidence=<根拠>` の 1 行を鍵ごとに標準出力に出す。

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_capability
```

`0 passed; 0 failed; 3 ignored` になる。

## サンプラーの作成との整合の試験（2/2）

`address_mode_creation_agrees_with_the_device_query` に `#[ignore = "requires a Vulkan device"]` が付く。`ComputeOnly` の device で、次の 2 つの指定を作り、結果を `query` の値と照らす。

| 指定 | 当てる鍵 |
| ---- | -------- |
| `ClampToBorder`（境界色は既定） | `FEATURE_ADDRESS_MODE_CLAMP_TO_BORDER` |
| `ClampToBorder` と境界色 `Zero` | `FEATURE_ADDRESS_MODE_CLAMP_TO_ZERO` |

問合せの値が `S1` 以上なら作成は `Ok`。満たさなければ、同じ鍵・`required` が `S1`・`actual` が問合せの値の `CapabilityInsufficient` だけを通す。捕捉のある device では 2 つの鍵とも `S2` なので、2 つとも `Ok` になる。

`rejected_descriptors_return_their_errors_without_skipping_an_identifier` の `CapabilityInsufficient` の組は、異方性（`DOWNLEVEL_ANISOTROPIC_FILTERING`）と比較関数（`DOWNLEVEL_COMPARISON_SAMPLERS`）の 2 つになった。

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection --test backend_vulkan_sampler
```

`0 passed; 0 failed; 6 ignored` になる。

## 完了の条件の確かめ（2/2）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1196。ポインタのみ）。

device に触らない試験と通るときの出力。

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib backend_vulkan::tests::address_mode
cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_unsafe_count
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_capability
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection --test backend_vulkan_sampler
```

順に `3 passed`、`1 passed`、`0 passed; 0 failed; 3 ignored`、`0 passed; 0 failed; 6 ignored`。

device の要る試験と通るときの出力。

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,graphics --test backend_vulkan_sampler -- --ignored
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,graphics --test backend_vulkan_sampler -- --ignored --exact address_mode_creation_agrees_with_the_device_query
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_capability -- --ignored --exact address_mode_keys_are_s2_with_runtime_api_on_a_device
```

順に `6 passed; 0 failed`、`1 passed`、`1 passed`。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/2 | 能力の表に 2 つの鍵の行を足し、device の要る試験を足す | #6499 |
| 2/2 | サンプラーの作成との整合の試験 | #6500 |
