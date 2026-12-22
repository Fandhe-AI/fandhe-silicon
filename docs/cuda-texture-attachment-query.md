# CUDA の背後実装の描画先のテクスチャの 3 つの鍵の値（TASK-1979）の所在と本リポの現状

TASK-1979 の作業のうち、CUDA の背後実装の `Capabilities::query`・`query_ex` が描画先のテクスチャの 3 つの鍵に返す値の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。

## 所在

3 つの鍵は、core の `texture` の `TEXTURE_RENDER_ATTACHMENT`・`TEXTURE_TRANSIENT_ATTACHMENT`・`TEXTURE_MULTISAMPLE`。

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装のファイル | `crates/contract/src/backend_cuda.rs` | `git grep -n 'TEXTURE_RENDER_ATTACHMENT' crates/contract/src/backend_cuda.rs` |
| 返す値 | 同じファイルの `PROVIDED_BY_VULKAN_QUERY` | `git grep -n 'PROVIDED_BY_VULKAN_QUERY' crates/contract/src/backend_cuda.rs` |
| 分岐 | 同じファイルの `cuda_capability_of`。表を引く前に 3 つの鍵を等値で比べて返す | `git grep -n -A24 '^fn cuda_capability_of' crates/contract/src/backend_cuda.rs` |
| 試験の module | 同じファイルの `texture_attachment_query_tests`（device に触らない）と `texture_attachment_query_device_tests`（device の要る） | `git grep -n 'mod texture_attachment_query' crates/contract/src/backend_cuda.rs` |
| 作成の試験 | `crates/contract/src/backend_cuda/texture.rs` の `shapes_outside_the_range_are_unsupported_without_a_call` | `git grep -n 'fn shapes_outside_the_range' crates/contract/src/backend_cuda/texture.rs` |

## 3 つの鍵の値と試験（1/2）

`cuda_capability_of`（`CudaDevice` の `query`・`query_ex` が呼ぶ）は、3 つの鍵に、device を作る時点で捕捉した値と probe の結果を読まずに答える。

| 鍵 | level | 理由 | 根拠 |
| -- | ----- | ---- | ---- |
| `TEXTURE_RENDER_ATTACHMENT` | `Unsupported` | `ProvidedBySameGpu { backend: Vulkan }` | なし |
| `TEXTURE_TRANSIENT_ATTACHMENT` | `Unsupported` | `ProvidedBySameGpu { backend: Vulkan }` | なし |
| `TEXTURE_MULTISAMPLE` | `Unsupported` | `ProvidedBySameGpu { backend: Vulkan }` | なし |

| 試験 | 照らす値 |
| ---- | -------- |
| `texture_attachment_query_tests::the_three_keys_are_provided_by_vulkan_for_every_snapshot` | 3 つの鍵 × compute capability 1.0・5.3・7.4・7.5・9.0・99.9 × 属性（不明・偽・真）の 54 通りで、`cuda_capability_of` が上の表の値 |
| `texture_attachment_query_tests::the_three_answers_are_told_apart_from_the_other_unsupported_reasons` | 理由が `NoApi`・`NotSupported`・`UnknownFeature` のどれとも異なり、値全体が `UNLISTED_FEATURE_QUERY` と異なる |
| `texture_attachment_query_tests::the_three_answers_ignore_the_probe_result` | probe の結果が、なし・全部通る・全部通らない、のどれでも `cuda_capability_with_probe` が上の表の値 |
| `texture_attachment_query_tests::ids_next_to_the_three_keys_stay_unlisted` | `cap:texture_render_attachment`・`cap:TEXTURE_RENDER_ATTACHMENT `（後ろに空白 1 つ）・`feature:TEXTURE_RENDER_ATTACHMENT` と、残り 2 つの鍵の同じ並びの計 9 個の ID が、`UNLISTED_FEATURE_QUERY` と等しい |
| `texture_attachment_query_device_tests::the_three_keys_and_the_texture_creation_over_the_device` | 開いた device で 3 つの鍵が非提供で、描画先の作成は拒まれ、そのあとも描画先でないテクスチャは作れる。具体には、`query_ex` を上の表の値と比べ、`query` を `Unsupported` と比べて、`println!` で `level`・`reason`・`evidence` を書く。`graphics` の feature では `graphics()` の `is_none()` を見る。続けて `RENDER_ATTACHMENT` の記述子の `create_texture` の `Err` を確かめ、`TEXTURE_BINDING \| COPY_DST` の記述子で `create_texture` と `destroy_texture` を呼ぶ |
| `texture::tests::shapes_outside_the_range_are_unsupported_without_a_call` | 記述子の列（用途が `RENDER_ATTACHMENT`、`STORAGE_ATOMIC \| STORAGE_BINDING`、`TRANSIENT_ATTACHMENT \| RENDER_ATTACHMENT` のもの、`sample_count = 4` のものなど）の各々で `create` が `ContractError::Unsupported`（`op` は `create_texture`、`backend` は `Cuda`）を返し、`calls.created` と `table.map` が空のまま |

| module | `cfg` | device |
| ------ | ----- | ------ |
| `texture_attachment_query_tests` | `#[cfg(test)]` | 触らない |
| `texture_attachment_query_device_tests` | `#[cfg(test)]`。1 本が `#[ignore = "requires a CUDA device"]` | 要る |
| `texture::tests` の上の 1 本 | `#[cfg(test)]` | 触らない |

## 確かめ方

CUDA の device に触らない。

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::texture_attachment_query_tests
cargo test -p fandhe-silicon-contract --features backend-cuda,graphics --lib backend_cuda::texture_attachment_query_device_tests
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::texture::tests::shapes_outside_the_range_are_unsupported_without_a_call
cargo test -p fandhe-silicon-contract --features backend-cuda --test backend_cuda_unsafe_count
```

1 本目は `4 passed; 0 failed; 0 ignored`。2 本目は `0 passed; 0 failed; 1 ignored`。3 本目と 4 本目は `1 passed; 0 failed; 0 ignored`。

CUDA の device のある環境では、device の要る試験を次で流す。

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,graphics --lib backend_cuda::texture_attachment_query_device_tests -- --ignored --nocapture
```

## 確かめ（2/2）

対象は 1/2（PR #22845、squash `91cd06fa`）。CUDA の device の要る試験は流していない。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | `91cd06fa` の `backend_cuda.rs` の 2 つの module の `#[test]`・`#[ignore` の属性の行を数える | 出力 (1) |
| (2) | device に触らない試験 | 「確かめ方」の 4 本 | 出力 (2) |
| (3) | 依存 | 1/2 の squash の親との差と `make deps-check` の終了コード | 出力 (3) |
| (4) | unsafe | 1/2 の squash の親との差の `unsafe` を含む行を数える | 出力 (4) |
| (5) | CI | `91cd06fa` を祖先に持つ main の push の run | 出力 (5) |

出力 (1):

```text
$ for m in texture_attachment_query_tests texture_attachment_query_device_tests; do for p in '#\[test\]' '#\[ignore'; do echo "$m $p $(git show 91cd06fa:crates/contract/src/backend_cuda.rs | awk "/^mod $m \\{\$/{f=1} f{print} f&&/^}\$/{exit}" | grep -c "^[[:space:]]*$p")"; done; done
texture_attachment_query_tests #\[test\] 4
texture_attachment_query_tests #\[ignore 0
texture_attachment_query_device_tests #\[test\] 1
texture_attachment_query_device_tests #\[ignore 1
```

出力 (2)（`running`・`test result:`・試験ごとの行を抜き、各実行の中を `sort` で並べる）:

```text
running 4 tests
test backend_cuda::texture_attachment_query_tests::ids_next_to_the_three_keys_stay_unlisted ... ok
test backend_cuda::texture_attachment_query_tests::the_three_answers_are_told_apart_from_the_other_unsupported_reasons ... ok
test backend_cuda::texture_attachment_query_tests::the_three_answers_ignore_the_probe_result ... ok
test backend_cuda::texture_attachment_query_tests::the_three_keys_are_provided_by_vulkan_for_every_snapshot ... ok
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 494 filtered out; finished in 0.00s
running 1 test
test backend_cuda::texture_attachment_query_device_tests::the_three_keys_and_the_texture_creation_over_the_device ... ignored, requires a CUDA device
test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 497 filtered out; finished in 0.00s
running 1 test
test backend_cuda::texture::tests::shapes_outside_the_range_are_unsupported_without_a_call ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 497 filtered out; finished in 0.00s
running 1 test
test backend_cuda_unsafe_count_matches_expected ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.34s
```

出力 (3):

```text
$ git diff --stat 91cd06fa^ 91cd06fa -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml
$ make deps-check > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (4):

```text
$ git diff -U0 91cd06fa^ 91cd06fa -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe
0
```

出力 (5):

`91cd06fa` の push の run は `cancelled` のため、`91cd06fa` を祖先に持つ後の push の run（51049396258、`d5eee79a`）を使う。各試験の行はジョブのログに複数回出る（先頭の数は回数）。

```text
$ git merge-base --is-ancestor 91cd06fa d5eee79a; echo "exit=$?"
exit=0
$ gh run view 51049396258 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
d5eee79a5f8f0124b5cb1b991f2727ce8403bbf4
make deny (cargo-deny): success
make verify (fmt + clippy + test): success
make verify + build-profiles (macos-latest): success
$ gh run view --job 157619322519 --log | grep -oE '(texture_attachment_query_(device_)?tests::[a-z_0-9]+|texture::tests::shapes_outside_the_range_are_unsupported_without_a_call) \.\.\. (ok|ignored, requires a CUDA device)' | sort | uniq -c
      6 texture::tests::shapes_outside_the_range_are_unsupported_without_a_call ... ok
      6 texture_attachment_query_device_tests::the_three_keys_and_the_texture_creation_over_the_device ... ignored, requires a CUDA device
      6 texture_attachment_query_tests::ids_next_to_the_three_keys_stay_unlisted ... ok
      6 texture_attachment_query_tests::the_three_answers_are_told_apart_from_the_other_unsupported_reasons ... ok
      6 texture_attachment_query_tests::the_three_answers_ignore_the_probe_result ... ok
      6 texture_attachment_query_tests::the_three_keys_are_provided_by_vulkan_for_every_snapshot ... ok
```

## 段

| 段 | 題 | Issue |
| -- | -- | ----- |
| 1/2 | 描画先のテクスチャの 3 つの鍵に同じ GPU の Vulkan が受け持つ値を返す | #18447 |
| 2/2 | 3 つの鍵の値の頁と確かめ | #18448 |
