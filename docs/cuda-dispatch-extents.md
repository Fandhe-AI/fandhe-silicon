# CUDA の背後実装の dispatch の `offset` と定数の合計の照らし（TASK-454）の所在と本リポの現状

TASK-454 の作業のうち、CUDA の背後実装の `CommandQueue::dispatch_ex`（簡易版の `dispatch` を含む）が記録の時点に、束縛の `offset` と定数の長さの合計を照らす形と、その試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-454。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 上限の値の関数 | `crates/contract/src/backend_cuda.rs` の `max_immediate_size`。device が保持する compute capability と driver の版から作る。device に触らない | `git grep -n -F "fn max_immediate_size(" -- crates/contract/src/backend_cuda.rs` |
| 照らしの関数 | 同じファイルの `check_dispatch_extents`。device に触らない | `git grep -n -F "fn check_dispatch_extents(" -- crates/contract/src/backend_cuda.rs` |
| 呼び出し | `dispatch_ex` の中の、`check_dispatch_dims` の直後・`check_dispatch_record` の前の 1 か所。束縛の確保の長さは `buffer_len: entry.allocation_len` で渡す | `git grep -n -F -e "check_dispatch_extents(" -e "buffer_len: entry.allocation_len" -- crates/contract/src/backend_cuda.rs` |
| 試験 | 同じファイルの `dispatch_extent_tests` module。device に触らない | 下の「確かめ方」 |

## `offset` と定数の合計の照らし（1/3）

`dispatch_ex` の照らす順は、記録先、パイプライン、束縛の各バッファ、`dispatch_dims`、`offset` と定数の合計（`check_dispatch_extents`）、slot・空の定数・共有メモリ（`check_dispatch_record`）、能力の要求の当て直し。拒否は記録先を変えない。

上限の値（1 回の `dispatch_ex` に渡す定数の `bytes` の長さの合計）:

| compute capability と driver の版 | 上限（バイト） |
| --------------------------------- | -------------- |
| compute capability が 7.0 以上、かつ driver の版が 12010 以上 | 32764 |
| 上の組以外 | 4096 |

`check_dispatch_extents` は `InvalidArgument` を `dispatch_ex: ` を前置して返す。長さちょうどの `offset` と、上限ちょうどの合計は通る。長さの合計は `checked_add` で数える。

| 入力 | 返す値 | 試験 |
| ---- | ------ | ---- |
| `offset` が確保の長さ以下 | 通る | `an_offset_up_to_the_buffer_length_passes_and_one_more_is_rejected_with_its_slot` |
| `offset` が確保の長さを超える最初の束縛 | `binding slot <slot> offset exceeds the buffer length` | 同上 |
| 合計が上限以下 | 通る | `constants_pass_up_to_the_limit_in_total_and_one_more_byte_is_rejected` |
| 合計が上限を超える | `constants total <合計> bytes exceeds the limit of <上限> bytes` | 同上 |
| 合計が `u64` を超える | `constants total overflows` | 同上 |
| `offset` と合計が両方超える | `offset` の文 | `the_offset_is_checked_before_the_constant_total` |
| 上限の値 | 上の表のとおり | `the_constant_limit_follows_the_capability_and_the_driver` |

device に触る既存の試験 `dispatch_ex_adds_the_offset_to_the_pointer` は、長さ 4096 のバッファに `offset` 16 と 4096 を渡す。

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::dispatch_extent_tests
```

4 件が通る。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | dispatch の offset と定数の合計の上限の照らしを実装する | #4837 |
