# CUDA で同じカーネルを N 回記録して 1 回で投入する試験（TASK-639）の所在と本リポの現状

同じ記録先に同じカーネルの `dispatch_ex` を N 回記録して 1 回で `submit` する試験の、CUDA C のカーネル・入力・CPU の参照・判定・期待する記録の列の所在を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-639。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 流しの本体 | `crates/contract/src/dispatch_flow.rs` の `run_repeated`（単体試験のビルドの中だけ。背後実装に依らない） | `git grep -n "fn run_repeated" -- crates/contract/src/dispatch_flow.rs` |
| 純粋な部品と単体試験 | `crates/contract/src/cuda_multi_dispatch_device_tests.rs` | `git grep -n "fn " -- crates/contract/src/cuda_multi_dispatch_device_tests.rs` |
| mod の条件 | `lib.rs` の `#[cfg(all(test, feature = "backend-cuda", feature = "native-blocking-wait", feature = "test-support", not(target_arch = "wasm32")))]` | `git grep -n -B8 "mod cuda_multi_dispatch_device_tests" -- crates/contract/src/lib.rs` |
| 関連 | [cuda-dispatch-record](cuda-dispatch-record.md)・[cuda-command-submit](cuda-command-submit.md)・[cuda-wait-blocking](cuda-wait-blocking.md)・[metal-multi-dispatch-submit](metal-multi-dispatch-submit.md) | 同左 |

## CUDA C のカーネルと CPU の参照（1/4）

- カーネル: `extern "C" __global__` の入口 1 つ（`add_one_f32`）。引数は slot 0 のバッファと slot 1 の要素数。添字が要素数未満のときだけ `x[i] += 1.0f`。ヘッダは読まない
- 入力: 要素数 64、`x[i] = i`。起動は block 1 つ・スレッド 64
- 参照: `count` 回の後の `x[i] = i + count`。`count` が 0 は `EmptyScale`、`2^24 - 64` を超える値は `SizeOverflow`
- 判定: `stage_verdict`（`compare_f32`・`T1`）で比べ、参照が作れなければ `Mismatch`
- 期待する記録の列: `count` 件の `ExpectedDispatch`（束縛 1・定数は slot 1 に要素数）。確保は 1 件で、使い回す数は `count - 1`
- 結果の行: `dispatch-count n=<N> outcome=<match|mismatch|failed:<種類>>`。`scan` は回数を順に流し、不一致、または N = 1・8 の失敗は `Mismatch`、それ以外の失敗の行を出したら以降は流さず `Match`、全部一致なら `Match`

### 単体試験

| 試験 | 断言 |
| ---- | ---- |
| `reference_adds_the_count_to_every_element` | N = 1・8 で各要素が `i + N` |
| `count_check_rejects_zero_and_oversized` | 0 と上限超えを断り、上限で最大要素が厳密 |
| `verdict_matches_only_the_reference` | 参照だけが `Match` |
| `expected_dispatches_pass_one_binding_and_one_constant_each` | 件数と中身、0 は `EmptyScale` |
| `one_buffer_is_shared_by_every_dispatch` | 使い回す数は `count - 1` |
| `launch_is_one_block_over_the_elements` | 配置・スレッド・グループ |
| `cuda_source_defines_one_entry_without_headers` | `__global__` が 1 つ・入口の宣言・`#include` なし |
| `counts_are_in_order_and_accepted` ほか | 回数の並び、結果の行の形、失敗の種類の分類、`scan` の判定、`observe_output` |

### 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib cuda_multi_dispatch_device_tests
cargo clippy -p fandhe-silicon-contract --all-targets --features backend-cuda,native-blocking-wait,test-support -- -D warnings
```
