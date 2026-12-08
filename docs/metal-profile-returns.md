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

## 完了の条件の確かめ（3/3）

時点のコミットは `dcccc3e2`（作業木の HEAD。`make public-api-sdk-check` の `record:` の commit もこの値）。1/3 の squash は `9ea98f9a`、2/3 の squash は `f774f6cd` で、前者は後者の祖先。CI の run は `48050744296`（headSha `6dd3161ff28fb30183f734d81f7d4dfa7d93ef1a`。`f774f6cd` を祖先に持つ main の push）。device の要る 2 本には `--ignored` を付けていない。

| # | 確かめ | コマンド | 結果 |
| - | ------ | -------- | ---- |
| 1 | device に触れない試験（`backend-metal`）と `graphics` の有無の 2 組 | CI の job `make verify + build-profiles (macos-latest)` のログ（`Running tests/backend_metal_profiles.rs` の行以降） | `1 passed; 0 failed; 2 ignored`。`cpu_only_is_an_invalid_combination_for_every_ownership ... ok` はログ全体で 14 回 |
| 2 | lib の試験 | `cargo test -p fandhe-silicon-contract --features backend-metal --lib ids_outside_the_key_list_are_unlisted`（手元の Linux） | `1 passed; 0 failed` |
| 3 | 既存の `backend_metal_request` | 同じ job のログ | `7 passed; 0 failed; 0 ignored` |
| 4 | device の要る 2 本が `ignored` と数えられる | 同じ job のログ（2 本の名前を数えた）と `grep -c '^#\[ignore' crates/contract/tests/backend_metal_profiles.rs` | 2 本とも `ignored, touches the Metal device; run only in a dedicated device session` が各 8 回。`grep -c` は 2 |
| 5 | プロファイルごとのビルド | `make build-profiles`（手元） | 終了コード 0 |
| 6 | 公開 API の検査 | `make public-api-sdk-check`・`make public-api-check`（手元） | `ok:` の行が出て終了コード 0 |
| 7 | unsafe の個数の試験 | `cargo test -p fandhe-silicon-contract --features backend-metal --test backend_metal_unsafe_count`（手元） | `1 passed; 0 failed`。1/3・2/3 の squash の差に当該試験のファイルと `common_unsafe_count_samples.rs` の行は無い |
| 8 | 依存の差 | `git diff --stat <squash>^ <squash> -- Cargo.lock deps-approved.toml crates/core`（2 つの squash のそれぞれ）と `make deps-check` | どちらも差なし。`ok:` の行が出る |
| 9 | manifest の差 | `git diff <squash>^ <squash> -- crates/contract/Cargo.toml` | 1/3 は `[[test]]` の 1 節（`backend_metal_profiles`・`required-features = ["backend-metal"]`）だけ。2/3 は差なし |
| 10 | CI の job | `gh run view 48050744296` | `make verify (fmt + clippy + test)`・`make deny (cargo-deny)`・`make verify + build-profiles (macos-latest)` のどれも `success` |

出力（該当の行）。

```text
# 1・4（macOS の job のログ）
running 3 tests
test cpu_only_is_rejected_where_compute_only_opens_a_device ... ignored, touches the Metal device; run only in a dedicated device session
test unlisted_ids_are_unknown_features_on_a_metal_device ... ignored, touches the Metal device; run only in a dedicated device session
test cpu_only_is_an_invalid_combination_for_every_ownership ... ok
test result: ok. 1 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out

# 2（手元）
test backend_metal::capability_tests::ids_outside_the_key_list_are_unlisted ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 335 filtered out

# 3（macOS の job のログ）
running 7 tests
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out

# 6（手元）
record: commit=dcccc3e2d3c8f7fbac3c6645a0fddc9cc85c144a documents=10 public_items_total=15259 sdk_type_refs_total=0 sdk_other_refs_total=0 common_declared_deps=0 common_chip_deps=0
ok: 10 public API document(s) checked, common crate dependencies checked, no chip SDK references

# 7（手元）
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out

# 9（1/3 の squash）
+[[test]]
+name = "backend_metal_profiles"
+required-features = ["backend-metal"]
```

`backend_metal_profiles` と `backend_metal_request` の統合試験は `target_os = "macos"` 限りなので、手元の Linux では 0 件になる。上の表の件数はその job のログの値で、手元の結果としては載せていない。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | `CpuOnly` の拒否と一覧の外の機能 ID の device に触れない試験を足す | #13637 |
| 2/3 | device の要る試験を ignore 付きで足す | #13638 |
| 3/3 | 完了の条件の確かめ | #13640 |
