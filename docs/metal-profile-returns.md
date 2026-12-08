# Metal の背後実装の `CpuOnly` の要求と鍵の一覧の外の機能 ID の返し（TASK-167）の所在と本リポの現状

TASK-167 の作業のうち、Metal の背後実装の `CpuOnly` の要求の拒否と、鍵の一覧の外の機能 ID の返しの試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（TASK-167。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装 | `crates/contract/src/backend_metal.rs` の `request_with` と `metal_capability_of` | `crates/contract/src/backend_metal.rs` |
| 試験 | `crates/contract/tests/backend_metal_profiles.rs`（device に触らない試験と、`#[ignore]` 付きの device の要る試験 2 本）と、`backend_metal.rs` の `mod capability_tests` の `ids_outside_the_key_list_are_unlisted` | 下の「確かめ方」 |
| cfg | 統合試験は feature `backend-metal` かつ `target_os = "macos"`。lib の試験はどの OS でも流れる | `crates/contract/Cargo.toml` |
| 関連 | device の取得は [metal-device-request.md](./metal-device-request.md)、能力の問合せは [metal-capability-query.md](./metal-capability-query.md) | 各文書 |

## `CpuOnly` の拒否と一覧の外の機能 ID（1/3）

`request` は、`CpuOnly` を所有形態によらず device を作る前に `InvalidCombination` で返す。

| プロファイル | 所有形態 | 返す値 | 試験 |
| ------------ | -------- | ------ | ---- |
| `CpuOnly` | `ProductIndependent`・`Shared`・`Imported` | `InvalidCombination` | `cpu_only_is_an_invalid_combination_for_every_ownership` |

- `--features backend-metal` と `--features backend-metal,graphics` のどちらのビルドでも同じ値

鍵の一覧（`FEATURE_QUERY_KEYS`）に無い 5 つの ID（`feature:shader_f16`・`feature:SHADER_F16 `〔末尾に空白〕・`feature:SUBGRUOP`・`feature:not-a-feature`・空の文字列）を `metal_capability_of` に当てると、捕捉の失敗・Apple の family なし・世代 1・6・9 のどの値でも core の `UNLISTED_FEATURE_QUERY`（`Unsupported`・`Some(UnknownFeature)`・`None`）と等しい値を返す。

### 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal --test backend_metal_profiles
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --test backend_metal_profiles
cargo test -p fandhe-silicon-contract --features backend-metal --lib ids_outside_the_key_list_are_unlisted
```

## device の要る試験（2/3）

試験は `crates/contract/tests/backend_metal_profiles.rs` の末尾にあり、どちらも `#[ignore = "touches the Metal device; run only in a dedicated device session"]` 付き。このファイルは device に触らない 1 本に加えて、この 2 本を持つ。

| 試験 | 確かめること |
| ---- | ------------ |
| `cpu_only_is_rejected_where_compute_only_opens_a_device` | `ComputeOnly`・`ProductIndependent` の `request` が device を返して `backend()` が `Metal`、同じ環境で `CpuOnly` と 3 つの所有形態の 3 組がどれも `InvalidCombination` |
| `unlisted_ids_are_unknown_features_on_a_metal_device` | 上の 5 つの ID が `FEATURE_QUERY_KEYS` に無く、`query_ex` が `UNLISTED_FEATURE_QUERY` と等しく、`query` が `Unsupported`。1 つの ID につき 1 行 `query: feature=… level=… reason=… evidence=…` を標準出力に出す |

確かめ方: `cargo test -p fandhe-silicon-contract --features backend-metal --test backend_metal_profiles`（`--features backend-metal,graphics` も同じ）で device の要る 2 本が `ignored` と数えられる。`grep -c '^#\[ignore' crates/contract/tests/backend_metal_profiles.rs` が 2。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | `CpuOnly` の拒否と一覧の外の機能 ID の device に触れない試験を足す | #13637 |
| 2/3 | device の要る試験を ignore 付きで足す | #13638 |
| 3/3 | 完了の条件の確かめ | #13640 |
