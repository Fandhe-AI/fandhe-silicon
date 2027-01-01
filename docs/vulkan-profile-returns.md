# Vulkan の背後実装の `CpuOnly` の要求と鍵の一覧の外の機能 ID の返し（TASK-168）の所在と本リポの現状

TASK-168 の作業のうち、Vulkan の背後実装の `CpuOnly` の要求の拒否と、鍵の一覧の外の機能 ID の返しの試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-168。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装 | `crates/contract/src/backend_vulkan.rs` の `check_request` と `vulkan_capability_of` | `crates/contract/src/backend_vulkan.rs` |
| 試験 | `crates/contract/tests/backend_vulkan_profiles.rs`（device に触らない 1 本と、末尾の `#[ignore]` 付きの device の要る 2 本）と、`backend_vulkan.rs` の `mod tests` の `ids_outside_the_key_list_are_unlisted` | 下の「確かめ方」 |
| cfg | feature `backend-vulkan` かつ `not(target_arch = "wasm32")`。Apple の target では `backend-vulkan-portability` も要る（[vulkan-apple-build](vulkan-apple-build.md)） | `crates/contract/src/lib.rs` |
| 関連 | device の取得は [vulkan-device-request.md](./vulkan-device-request.md)（TASK-159）、組み合わせの検査は [vulkan-request-no-fallback.md](./vulkan-request-no-fallback.md)（TASK-284）、能力の問合せは [vulkan-capability-query.md](./vulkan-capability-query.md)（TASK-174） | 各文書 |

## `CpuOnly` の拒否と一覧の外の機能 ID（1/3）

`request` は、`CpuOnly` を所有形態によらず `InvalidCombination` で返す。

| プロファイル | 所有形態 | 返す値 | 試験 |
| ------------ | -------- | ------ | ---- |
| `CpuOnly` | `ProductIndependent`・`Shared`・`Imported` | `InvalidCombination` | `cpu_only_is_an_invalid_combination_for_every_ownership` |

- `--features backend-vulkan` と `--features backend-vulkan,graphics` のどちらのビルドでも同じ値

鍵の一覧（`FEATURE_QUERY_KEYS`）に無い 5 つの ID（`feature:subgroup`・`feature:SUBGROUP `〔末尾に空白〕・`feature:SUBGRUOP`・`feature:not-a-feature`・空の文字列）を、捕捉のどの値でも `vulkan_capability_of` に当てると、core の `UNLISTED_FEATURE_QUERY`（`Unsupported`・`Some(UnknownFeature)`・`None`）と等しい値を返す。

### 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_profiles
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics --test backend_vulkan_profiles
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib ids_outside_the_key_list_are_unlisted
```

## device の要る試験（2/3）

`backend_vulkan_profiles.rs` の末尾の 2 本は device を作る。どちらも `#[ignore = "requires a Vulkan device"]` 付きで、`--ignored` を付けたときだけ走る。

| 試験 | 確かめること |
| ---- | ------------ |
| `cpu_only_is_rejected_where_compute_only_opens_a_device` | `ComputeOnly`・`ProductIndependent` の `request` が device を返して `backend()` が `Vulkan`。同じ環境で `CpuOnly` の 3 つの所有形態がどれも `InvalidCombination` |
| `unlisted_ids_are_unknown_features_on_a_vulkan_device` | 下の 5 つの ID が `FEATURE_QUERY_KEYS` に無く、device の `query_ex` が `UNLISTED_FEATURE_QUERY` と等しく、`query` が `Unsupported`。1 つの ID につき 1 行 `query: feature=… level=… reason=… evidence=…` を標準出力に出す |

この試験で当てる 5 つの ID は `feature:shader_f16`・`feature:SHADER_F16 `〔末尾に空白〕・`feature:SUBGRUOP`・`feature:not-a-feature`・空の文字列。

### 確かめ方（device の要る試験）

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_profiles
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics --test backend_vulkan_profiles
```

device に触らない 1 本が通り、device の要る 2 本が `ignored` で数えられる（観測: どちらも `1 passed; 0 failed; 2 ignored`）。device の要る 2 本を流すときは `-- --ignored` を付ける。

## 完了の条件の確かめ（3/3）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-168。ポインタのみ）。

時点のコミット: `931025d1`（`docs/spec` の gitlink は `c668517fef0b495bb417db26c37e8dff1aaa0556`）

| # | 確かめ | コマンド | 結果 |
| - | ------ | -------- | ---- |
| 1 | 拒否の試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_profiles` | `running 3 tests`、`1 passed; 0 failed; 2 ignored` |
| 2 | `graphics` を付けたビルド | `cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics --test backend_vulkan_profiles` | (1) と同じ |
| 3 | 一覧の外の ID | `cargo test -p fandhe-silicon-contract --features backend-vulkan --lib ids_outside_the_key_list_are_unlisted` | `1 passed; 0 failed; 0 ignored` |
| 4 | 既存の request の試験 | `cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_request` | `5 passed; 0 failed; 0 ignored` |
| 5 | device の要る試験の宣言 | (1) の `ignored` の件数、`grep -c '^#\[ignore' crates/contract/tests/backend_vulkan_profiles.rs` | どちらも 2。`--ignored` は付けていない |
| 6 | 組のビルド | `make build-profiles` | 終了コード 0 |
| 7 | 公開 API | `make public-api-sdk-check`、`make public-api-check` | `sdk_type_refs_total=0` を含む `record:` の行と `ok:` の行が出る。`make public-api-check` は終了コード 0 |
| 8 | unsafe・依存 | `cargo test -p fandhe-silicon-contract --test backend_vulkan_unsafe_count`、`make deps-check`、1/3 の squash `45ab6046` と 2/3 の squash `47a4ace2` それぞれの `Cargo.lock`・`deps-approved.toml`・`crates/contract/tests/backend_vulkan_unsafe_count.rs` の差 | `1 passed; 0 failed`。`[deps-check.sh] ok: ...` の行が出る。差はどちらも空。`crates/contract/Cargo.toml` の差は `45ab6046` が `[[test]]` の `backend_vulkan_profiles` の 1 節だけ、`47a4ace2` は空 |
| 9 | CI | `gh run view 48893432845 --json status,conclusion,headSha,jobs` | conclusion は `success`。headSha は `fbd4212b2e278884e69863095a32aaf33dd0b792` で、2/3 の squash `47a4ace2` を祖先に持つ（`git merge-base --is-ancestor`）。`make verify (fmt + clippy + test)`・`make verify + build-profiles (macos-latest)`・`make deny (cargo-deny)` の conclusion は `success` |

(1) の出力（該当の行）。

```text
running 3 tests
test result: ok. 1 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

(2) の出力（該当の行）。

```text
running 3 tests
test result: ok. 1 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

(3) の出力（該当の行）。

```text
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 281 filtered out; finished in 0.00s
```

(4) の出力（該当の行）。

```text
running 5 tests
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

(7) の出力（該当の行）。

```text
record: commit=931025d16fe58e305f34a8acdb3d6bfc3ff06f68 documents=10 public_items_total=16009 sdk_type_refs_total=0 sdk_other_refs_total=0 common_declared_deps=0 common_chip_deps=0
ok: 10 public API document(s) checked, common crate dependencies checked, no chip SDK references
```

(8) の出力（該当の行）。

```text
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.08s
[deps-check.sh] ok: all dependency requirements are pinned to =x.y.z and match deps-approved.toml
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | `CpuOnly` の所有形態ごとの拒否の試験と頁を足す | #13641 |
| 2/3 | device の要る試験を ignore 付きで足す | #13643 |
| 3/3 | 完了の条件の確かめ | #13644 |
