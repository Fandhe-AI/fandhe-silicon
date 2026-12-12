# CUDA の背後実装の表示先の鍵の非対応の返し（TASK-203）の所在と本リポの現状

TASK-203 の作業のうち、CUDA の背後実装の `Capabilities::query`・`query_ex` が表示先の鍵 `FEATURE_SURFACE` に返す値の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-203。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装のファイル | `crates/contract/src/backend_cuda.rs` | `git grep -n 'FEATURE_SURFACE' crates/contract/src/backend_cuda.rs` |
| 返す値 | 同じファイルの `PROVIDED_BY_VULKAN_QUERY` | `git grep -n 'PROVIDED_BY_VULKAN_QUERY' crates/contract/src/backend_cuda.rs` |
| 分岐 | 同じファイルの `cuda_capability_of`。表を引く前に `FEATURE_SURFACE` を等値で比べて返す | `git grep -n 'fn cuda_capability_of' crates/contract/src/backend_cuda.rs` |
| 試験の module | 同じファイルの `surface_query_tests`（device に触らない）と `surface_query_device_tests`（device の要る） | `git grep -n 'mod surface_query' crates/contract/src/backend_cuda.rs` |

## 表示先の鍵の値と試験（1/2）

`cuda_capability_of`（`CudaDevice` の `query`・`query_ex` が呼ぶ）は、`FEATURE_SURFACE` に、device を作る時点で捕捉した値と probe の結果を読まずに答える。

| 鍵 | level | 理由 | 根拠 |
| -- | ----- | ---- | ---- |
| `FEATURE_SURFACE` | `Unsupported` | `ProvidedBySameGpu { backend: Vulkan }` | なし |

試験は、期待を `CapabilityQuery` のリテラルで書き、値全体を比べる。

| 試験 | 照らす値 |
| ---- | -------- |
| `surface_query_tests::surface_is_unsupported_and_provided_by_a_vulkan_device_on_the_same_gpu_for_every_snapshot` | compute capability 1.0・5.3・7.4・7.5・9.0・99.9 × 属性（不明・偽・真）の 18 通りで、`cuda_capability_of` が上の表の値 |
| `surface_query_tests::the_surface_answer_is_told_apart_from_the_other_unsupported_reasons` | 理由が `NoApi`・`NotSupported`・`UnknownFeature` のどれとも異なり、値全体が `UNLISTED_FEATURE_QUERY` と異なる |
| `surface_query_tests::the_surface_answer_ignores_the_probe_result` | probe の結果が、なし・全部通る・全部通らない、のどれでも `cuda_capability_with_probe` が上の表の値 |
| `surface_query_tests::keys_next_to_the_surface_key_stay_unlisted` | `feature:surface`・`feature:SURFACE `・`feature:SURFACES` が `UNLISTED_FEATURE_QUERY` と等しい |
| `surface_query_device_tests::surface_is_provided_by_a_vulkan_device_on_the_same_gpu_over_the_device` | 開いた device の `query_ex` が上の表の値で、`query` が `Unsupported`。`surface: level=<段階> reason=<理由> evidence=<根拠>` の 1 行を標準出力に出す |
| `surface_query_device_tests::the_surface_answer_differs_from_an_unlisted_key_over_the_device` | 開いた device で、`FEATURE_SURFACE` の理由が `feature:any` の理由と異なり、後者が `UnknownFeature` |

| module | `cfg` | device |
| ------ | ----- | ------ |
| `surface_query_tests` | `#[cfg(test)]` | 触らない |
| `surface_query_device_tests` | `#[cfg(test)]`。2 本とも `#[ignore = "requires a CUDA device"]` | 要る |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::surface_query_tests
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::surface_query_device_tests
cargo test -p fandhe-silicon-contract --features backend-cuda --test backend_cuda_unsafe_count
```

1 本目は `4 passed; 0 failed; 0 ignored`。2 本目は `0 passed; 0 failed; 2 ignored`。3 本目は `1 passed`。
device の無い環境では、device の要る試験は 2 件が `ignored` と数えられる。

## 完了の条件の確かめ（2/2）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-203。ポインタのみ）。

時点のコミット: `928031c3`。`docs/spec` の gitlink は `c668517fef0b495bb417db26c37e8dff1aaa0556`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | `928031c3` の `backend_cuda.rs` の `surface_query_tests` と `surface_query_device_tests` に `grep -c` を当てる | 出力 (1) |
| (2) | 試験の名前 | `git grep -n` で 6 個の関数名を 1 つずつ引く | 出力 (2) |
| (3) | 値と分岐の所在 | `git grep -n` で `PROVIDED_BY_VULKAN_QUERY`・`FEATURE_SURFACE` を引く | 出力 (3) |
| (4) | device に触らない試験 | `cargo test -p fandhe-silicon-contract` の 3 つの実行 | 出力 (4) |
| (5) | 依存 | 1/2 の squash の親との差と `make deps-check` の終了コード | 出力 (5) |
| (6) | unsafe | 1/2 の squash の親との差の `grep -c unsafe`、`928031c3` の `backend_cuda.rs` の `grep -c unsafe` と個数の試験 | 出力 (6) |
| (7) | CI | 1/2 のマージの後の main の push の run | 出力 (7) |

`b3ea0fce^` は 1/2 の squash `b3ea0fce` の親。(4) の 3 つの `cargo test` と (5) の `make deps-check` と (6) の個数の試験の `cargo test` は作業木で流した。作業木の `crates/contract/src/backend_cuda.rs` は `928031c3` と同じ内容。(4) は出力の行を `sort` で並べる。(7) は、`b3ea0fce` の push の run が後続の push に取り消されたため、`b3ea0fce` を祖先に持つ後の push の run を使う。

出力 (1):

```text
$ git show 928031c3:crates/contract/src/backend_cuda.rs | awk '/^mod surface_query_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[test\]'
4
$ git show 928031c3:crates/contract/src/backend_cuda.rs | awk '/^mod surface_query_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[ignore'
0
$ git show 928031c3:crates/contract/src/backend_cuda.rs | awk '/^mod surface_query_device_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[test\]'
2
$ git show 928031c3:crates/contract/src/backend_cuda.rs | awk '/^mod surface_query_device_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c '^[[:space:]]*#\[ignore'
2
```

出力 (2):

```text
$ git grep -n "fn surface_is_unsupported_and_provided_by_a_vulkan_device_on_the_same_gpu_for_every_snapshot(" 928031c3 -- crates
928031c3:crates/contract/src/backend_cuda.rs:23290:    fn surface_is_unsupported_and_provided_by_a_vulkan_device_on_the_same_gpu_for_every_snapshot() {
$ git grep -n "fn the_surface_answer_is_told_apart_from_the_other_unsupported_reasons(" 928031c3 -- crates
928031c3:crates/contract/src/backend_cuda.rs:23309:    fn the_surface_answer_is_told_apart_from_the_other_unsupported_reasons() {
$ git grep -n "fn the_surface_answer_ignores_the_probe_result(" 928031c3 -- crates
928031c3:crates/contract/src/backend_cuda.rs:23333:    fn the_surface_answer_ignores_the_probe_result() {
$ git grep -n "fn keys_next_to_the_surface_key_stay_unlisted(" 928031c3 -- crates
928031c3:crates/contract/src/backend_cuda.rs:23351:    fn keys_next_to_the_surface_key_stay_unlisted() {
$ git grep -n "fn surface_is_provided_by_a_vulkan_device_on_the_same_gpu_over_the_device(" 928031c3 -- crates
928031c3:crates/contract/src/backend_cuda.rs:23385:    fn surface_is_provided_by_a_vulkan_device_on_the_same_gpu_over_the_device() {
$ git grep -n "fn the_surface_answer_differs_from_an_unlisted_key_over_the_device(" 928031c3 -- crates
928031c3:crates/contract/src/backend_cuda.rs:23409:    fn the_surface_answer_differs_from_an_unlisted_key_over_the_device() {
```

出力 (3):

```text
$ git grep -n "PROVIDED_BY_VULKAN_QUERY\|FEATURE_SURFACE" 928031c3 -- crates/contract/src/backend_cuda.rs
928031c3:crates/contract/src/backend_cuda.rs:43://! 表示先の鍵 `FEATURE_SURFACE` は、捕捉した値を読まずに `Unsupported`・同じ GPU の Vulkan の背後実装が受け持つことを表す値
928031c3:crates/contract/src/backend_cuda.rs:878:    /// `Unsupported`・`ProvidedBySameGpu`（`Vulkan`）・根拠なし（`PROVIDED_BY_VULKAN_QUERY`）。捕捉した値を読まない。
928031c3:crates/contract/src/backend_cuda.rs:906:const PROVIDED_BY_VULKAN_QUERY: CapabilityQuery = CapabilityQuery {
928031c3:crates/contract/src/backend_cuda.rs:1063:/// `PROVIDED_BY_VULKAN_QUERY` を、捕捉した値を読まずに返す。
928031c3:crates/contract/src/backend_cuda.rs:1070:        return PROVIDED_BY_VULKAN_QUERY;
928031c3:crates/contract/src/backend_cuda.rs:1077:        CudaRule::ProvidedByVulkan => PROVIDED_BY_VULKAN_QUERY,
928031c3:crates/contract/src/backend_cuda.rs:1096:/// 表示先の鍵は鍵の一覧の外にあり、表を引かず捕捉の値によらず `PROVIDED_BY_VULKAN_QUERY` を返す（TASK-203）。
928031c3:crates/contract/src/backend_cuda.rs:1104:    if feature == fandhe_silicon_core::feature_key::FEATURE_SURFACE {
928031c3:crates/contract/src/backend_cuda.rs:1105:        return PROVIDED_BY_VULKAN_QUERY;
928031c3:crates/contract/src/backend_cuda.rs:22256:    use fandhe_silicon_core::feature_key::FEATURE_SURFACE;
928031c3:crates/contract/src/backend_cuda.rs:22449:                caps.query_ex(FEATURE_SURFACE).level,
928031c3:crates/contract/src/backend_cuda.rs:22454:                caps.query(FEATURE_SURFACE),
928031c3:crates/contract/src/backend_cuda.rs:22479:                check_query_ex(&caps, FEATURE_SURFACE),
928031c3:crates/contract/src/backend_cuda.rs:22480:                Ok(caps.query_ex(FEATURE_SURFACE)),
928031c3:crates/contract/src/backend_cuda.rs:23277:    use fandhe_silicon_core::feature_key::FEATURE_SURFACE;
928031c3:crates/contract/src/backend_cuda.rs:23298:                    cuda_capability_of(&snapshot, FEATURE_SURFACE),
928031c3:crates/contract/src/backend_cuda.rs:23314:        let answer = cuda_capability_of(&snapshot, FEATURE_SURFACE);
928031c3:crates/contract/src/backend_cuda.rs:23342:                cuda_capability_with_probe(&snapshot, probe, FEATURE_SURFACE),
928031c3:crates/contract/src/backend_cuda.rs:23370:    use fandhe_silicon_core::feature_key::FEATURE_SURFACE;
928031c3:crates/contract/src/backend_cuda.rs:23387:        let q = d.query_ex(FEATURE_SURFACE);
928031c3:crates/contract/src/backend_cuda.rs:23398:        assert_eq!(d.query(FEATURE_SURFACE), CapabilityLevel::Unsupported);
928031c3:crates/contract/src/backend_cuda.rs:23411:        let surface = d.query_ex(FEATURE_SURFACE);
```

出力 (4):

```text
$ cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::surface_query_tests 2>&1 | grep -E '^(running|test result:)|\.\.\. ok$' | sort
running 4 tests
test backend_cuda::surface_query_tests::keys_next_to_the_surface_key_stay_unlisted ... ok
test backend_cuda::surface_query_tests::surface_is_unsupported_and_provided_by_a_vulkan_device_on_the_same_gpu_for_every_snapshot ... ok
test backend_cuda::surface_query_tests::the_surface_answer_ignores_the_probe_result ... ok
test backend_cuda::surface_query_tests::the_surface_answer_is_told_apart_from_the_other_unsupported_reasons ... ok
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 415 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::surface_query_device_tests 2>&1 | grep -E '^(running|test result:)|\.\.\. ignored, requires a CUDA device$' | sort
running 2 tests
test backend_cuda::surface_query_device_tests::surface_is_provided_by_a_vulkan_device_on_the_same_gpu_over_the_device ... ignored, requires a CUDA device
test backend_cuda::surface_query_device_tests::the_surface_answer_differs_from_an_unlisted_key_over_the_device ... ignored, requires a CUDA device
test result: ok. 0 passed; 0 failed; 2 ignored; 0 measured; 417 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda,test-support --lib backend_cuda::tests 2>&1 | grep -E '^(running|test result:)'
running 78 tests
test result: ok. 78 passed; 0 failed; 0 ignored; 0 measured; 466 filtered out; finished in 0.00s
```

出力 (5):

```text
$ git diff --stat b3ea0fce^ b3ea0fce -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml
$ make deps-check > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (6):

```text
$ git diff -U0 b3ea0fce^ b3ea0fce -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe
0
$ git show 928031c3:crates/contract/src/backend_cuda.rs | grep -c unsafe
10
$ cargo test -p fandhe-silicon-contract --features backend-cuda --test backend_cuda_unsafe_count 2>&1 | grep -E '^(running|test result:)'
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.09s
```

出力 (7):

```text
$ gh run list --branch main --event push --commit b3ea0fce9db11521b79e593a17034c09abdca3dc --workflow ci.yml --json databaseId,conclusion --jq '.[]|"\(.databaseId) \(.conclusion)"'
48902589870 cancelled
$ git merge-base --is-ancestor b3ea0fce 82faa430; echo "exit=$?"
exit=0
$ gh run view 48902851205 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
82faa4302e050bb7955558f339304ba13f0aac5c
make verify (fmt + clippy + test): success
make deny (cargo-deny): success
make verify + build-profiles (macos-latest): success
$ gh run view --job 150401774169 --log | grep -oE 'surface_query_(device_)?tests::[a-z_0-9]+ \.\.\. (ok|ignored, requires a CUDA device)' | sort | uniq -c
      6 surface_query_device_tests::surface_is_provided_by_a_vulkan_device_on_the_same_gpu_over_the_device ... ignored, requires a CUDA device
      6 surface_query_device_tests::the_surface_answer_differs_from_an_unlisted_key_over_the_device ... ignored, requires a CUDA device
      6 surface_query_tests::keys_next_to_the_surface_key_stay_unlisted ... ok
      6 surface_query_tests::surface_is_unsupported_and_provided_by_a_vulkan_device_on_the_same_gpu_for_every_snapshot ... ok
      6 surface_query_tests::the_surface_answer_ignores_the_probe_result ... ok
      6 surface_query_tests::the_surface_answer_is_told_apart_from_the_other_unsupported_reasons ... ok
```

## 段

| 段 | 題 | Issue |
| -- | -- | ----- |
| 1/2 | 表示先の鍵の非対応の返しと試験・頁を足す | #13709 |
| 2/2 | 完了の条件の確かめ | #13710 |
