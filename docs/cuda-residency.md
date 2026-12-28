# CUDA の背後実装の常駐の操作（TASK-1826）の所在と本リポの現状

CUDA の背後実装が、常駐の操作と、集合を付ける投入に返す値と、常駐の鍵の問合せに返す値の所在を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1826。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 型 | `crates/core/src/memory/residency.rs` の `ResidencySetHandle`・`ResidencyPriority` | 同ファイル |
| 操作 | `crates/core/src/memory/ops.rs` の `MemoryOps` の 7 つと、`crates/core/src/execution/submit.rs` の `submit_with_residency_sets`（[memory-residency](memory-residency.md)） | 同ファイル |
| CUDA の返し | `crates/contract/src/backend_cuda.rs` の `impl MemoryOps for CudaDevice`・`impl CommandQueue for CudaDevice` と `refuse_residency` | 同ファイル |
| CUDA の問合せ | 同ファイルの `cuda_capability_of`（機能の 4 つの鍵）と `residency_limit_of`・`listed_limit_of`（上限の 2 つの鍵） | 同ファイル |

## 操作の返す値

| 操作 | ロストの前 | ロストの後 |
| ---- | ---------- | ---------- |
| `create_residency_set`・`residency_set_add`・`residency_set_remove`・`residency_set_commit`・`set_residency_priority`・`set_residency_limit` | `Unsupported { op, backend }`（`op` は呼んだ操作の名前） | `DeviceLost`（呼んだ時点の世代） |
| `release_residency_set` | 何もしない | 何もしない |
| `submit_with_residency_sets`（集合の列が空でない） | 何も投入せずに `Unsupported { op, backend }` | `DeviceLost` |
| `submit_with_residency_sets`（集合の列が空） | `submit_many` と同じ | `submit_many` と同じ |

- 引数は読まない。渡したハンドルがこの device のものかも照らさない
- `set_residency_limit` は、上限なしの `None` にも同じ値を返す

## 問合せの返す値

`xlimit:max_residency_sets_per_queue` と `xlimit:max_residency_sets_per_command_buffer` は、`query_value` が
`Unsupported`・`NoApi`・根拠なし・値なしを返す。取得の失敗（`S0`）とも、行の無い鍵（`UnknownFeature`）とも違う。
`query`・`query_ex` も同じ段階と理由を返す。

`cap:RESIDENCY_SET`・`cap:RESIDENCY_LIMIT`・`cap:RESIDENCY_PRIORITY`・`cap:PAGEABLE_DEVICE_MEMORY` は、`query_ex` が
`Unsupported`・`NoApi`・根拠なしを返す。device の属性にも probe の結果にも依らない。
この答えに当てると、`pageable_device_memory` を `true` にした `DeviceDescriptor` の `check_requirements` は `CapabilityInsufficient` になる。

[CUDA Driver API の Memory Management](https://docs.nvidia.com/cuda/cuda-driver-api/group__CUDA__MEM.html)・
[Unified Addressing](https://docs.nvidia.com/cuda/cuda-driver-api/group__CUDA__UNIFIED.html)・
[Stream Ordered Memory Allocator](https://docs.nvidia.com/cuda/cuda-driver-api/group__CUDA__MALLOC__ASYNC.html) の頁に、
資源の集合を常駐させる関数・資源ごとの常駐の優先度を設定する関数・常駐させる合計の上限を設定する関数は無い。

## 試験

| 試験 | 場所 | device |
| ---- | ---- | ------ |
| `refuse_residency_names_the_operation`・`refuse_residency_returns_the_loss_first`・`the_set_counts_are_unsupported_because_there_is_no_api`・`the_four_keys_are_unsupported_because_there_is_no_api`・`a_descriptor_that_requests_pageable_memory_is_insufficient` | `backend_cuda::residency_tests` | 要らない |
| `every_residency_operation_is_unsupported`・`the_set_counts_are_unsupported_through_every_query`・`the_four_keys_are_unsupported_through_both_queries`・`every_residency_operation_is_lost_after_a_loss` | `crates/contract/tests/backend_cuda_residency.rs` | 要る（`#[ignore]`） |
| 値の検査と、提供しない `StubDevice` の返し | `crates/core/tests/memory_residency.rs` | 要らない |

## 確かめ方

```bash
cargo test -p fandhe-silicon-core --all-features --test memory_residency
cargo test -p fandhe-silicon-contract --all-features --lib residency_tests
# CUDA の device が要る
cargo test -p fandhe-silicon-contract --all-features --test backend_cuda_residency -- --ignored
```

## 確かめ（2/2）

base は `e943c601`。device の要る試験は、宣言の数だけを数える。

| 段 | PR | squash |
| -- | -- | ------ |
| 追加 1/2 | #23151 | `eaa334f0` |
| 追加 2/2 | #23200 | `e45a2b0d` |
| 1/2 | #23208 | `62e3c77c` |

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | base の `backend_cuda.rs` の `mod residency_tests` と `crates/contract/tests/backend_cuda_residency.rs` の `#[test]`・`#[ignore` の属性の行を数える | 出力 (1)。5・0 行と 4・4 行 |
| (2) | device に触らない試験 | 出力 (2) のコマンド（Linux で実行） | 出力 (2)。失敗は 0 |
| (3) | 依存と CI の設定 | 3 つの squash の親との差と `make deps-check` の終了コード | 出力 (3)。差は `62e3c77c` の `crates/contract/Cargo.toml` の `[[test]]` の 1 項目と空行の 4 行で、依存と feature の記述は同じ |
| (4) | unsafe | 3 つの squash の親との `crates` の差の、`unsafe` か `allow(` を含む行を数える | 出力 (4)。どれも 0 行 |
| (5) | CI | `62e3c77c` の main の push の run | 出力 (5)。success |

出力 (1):

```text
$ for p in '#\[test\]' '#\[ignore'; do echo "residency_tests $p $(git show e943c601:crates/contract/src/backend_cuda.rs | awk '/^mod residency_tests \{$/{f=1} f{print} f&&/^}$/{exit}' | grep -c "^[[:space:]]*$p")"; done
residency_tests #\[test\] 5
residency_tests #\[ignore 0
$ for p in '#\[test\]' '#\[ignore'; do echo "backend_cuda_residency $p $(git show e943c601:crates/contract/tests/backend_cuda_residency.rs | grep -c "^[[:space:]]*$p")"; done
backend_cuda_residency #\[test\] 4
backend_cuda_residency #\[ignore 4
```

出力 (2)（`running` と `test result:` の行。`finished in` から後は省く）:

```text
$ cargo test -p fandhe-silicon-core --all-features --test memory_residency
running 6 tests
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-core --all-features --test residency_capability_keys
running 2 tests
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-contract --features backend-cuda --lib residency_tests
running 5 tests
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 743 filtered out
$ cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --test backend_cuda_residency
running 4 tests
test result: ok. 0 passed; 0 failed; 4 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-contract --features backend-cuda --test backend_cuda_unsafe_count
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

出力 (3):

```text
$ for c in eaa334f0 e45a2b0d 62e3c77c; do echo "== $c"; git diff --stat $c^ $c -- Cargo.lock deps-approved.toml deny.toml Cargo.toml '*/Cargo.toml' .github | cut -c2-; done
== eaa334f0
== e45a2b0d
== 62e3c77c
crates/contract/Cargo.toml | 4 ++++
1 file changed, 4 insertions(+)
$ git diff -U0 62e3c77c^ 62e3c77c -- crates/contract/Cargo.toml
diff --git a/crates/contract/Cargo.toml b/crates/contract/Cargo.toml
index 6e03b5b4..268a4e83 100644
--- a/crates/contract/Cargo.toml
+++ b/crates/contract/Cargo.toml
@@ -124,0 +125,4 @@ required-features = ["backend-cuda", "fault-injection", "test-support"]
+[[test]]
+name = "backend_cuda_residency"
+required-features = ["backend-cuda"]
+
$ make deps-check > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (4):

```text
$ for c in eaa334f0 e45a2b0d 62e3c77c; do echo "$c $(git diff -U0 $c^ $c -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -cE 'unsafe|allow\(')"; done
eaa334f0 0
e45a2b0d 0
62e3c77c 0
```

出力 (5)（先の 2 つの squash が `62e3c77c` の祖先であることの終了コードと、run の結果。試験の行の先頭の数は回数で、ignore の理由の文は省く）:

```text
$ for c in eaa334f0 e45a2b0d; do git merge-base --is-ancestor $c 62e3c77c; echo "exit=$?"; done
exit=0
exit=0
$ gh run view 51963612668 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
62e3c77c5be287d029d4a069b6458e7652abdb85
make deny (cargo-deny): success
make verify (fmt + clippy + test): success
make verify + build-profiles (macos-latest): success
$ gh run view --job 160662801115 --log | grep -oE '(residency_tests::(refuse_residency_names_the_operation|refuse_residency_returns_the_loss_first|the_set_counts_are_unsupported_because_there_is_no_api|the_four_keys_are_unsupported_because_there_is_no_api|a_descriptor_that_requests_pageable_memory_is_insufficient)|(every_residency_operation_is_unsupported|the_set_counts_are_unsupported_through_every_query|the_four_keys_are_unsupported_through_both_queries|every_residency_operation_is_lost_after_a_loss)) \.\.\. (ok|ignored)' | sort | uniq -c
      2 every_residency_operation_is_lost_after_a_loss ... ignored
      6 every_residency_operation_is_unsupported ... ignored
      6 residency_tests::a_descriptor_that_requests_pageable_memory_is_insufficient ... ok
      6 residency_tests::refuse_residency_names_the_operation ... ok
      6 residency_tests::refuse_residency_returns_the_loss_first ... ok
      6 residency_tests::the_four_keys_are_unsupported_because_there_is_no_api ... ok
      6 residency_tests::the_set_counts_are_unsupported_because_there_is_no_api ... ok
      6 the_four_keys_are_unsupported_through_both_queries ... ignored
      6 the_set_counts_are_unsupported_through_every_query ... ignored
```
