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

## device の要る試験（2/3）

device に触る試験は `crates/contract/src/backend_cuda.rs` の `dispatch_extent_device_tests` module にあり、どれも `#[ignore = "requires a CUDA device"]` を付けている。どの試験も本体を別のスレッドで流し、30 秒以内に終わらなければ失敗とする。カーネルは試験が CUDA C で渡し、`create_pipeline` が NVRTC で PTX にする。拒んだ呼び出しの後は同じ記録先の記録の件数を照らし、通った記録は投入して結果を読む。

定数の試験の上限 `L` は、試験が device から `max_immediate_size` に compute capability と driver の版を渡して作る（32764 か 4096）。定数を受ける構造体 `Blob` の語数は `L` から作り、ソースは `format!` で組み立てる。

| 試験 | 呼ぶ口と入力 | 照らす値 |
| ---- | ------------ | -------- |
| `slots_select_the_arguments_and_unknown_or_repeated_slots_are_rejected` | `scale`（引数は出力・入力・定数 3 件）。配置の `slots` は `[4, 1, 3, 0, 2]`。束縛と定数を slot の昇順でない順で渡して記録し、続けて同じ記録先に、配置に無い slot 9 の束縛を足した `dispatch_ex` と、slot 0 の束縛を 2 回渡した `dispatch_ex` | 2 つ目は `dispatch_ex: slot 9 is not in the binding layout`、3 つ目は `dispatch_ex: duplicate slot in dispatch: 0` の `InvalidArgument`。記録は 1 件のまま。投入した 1 つ目の出力が host の計算とビットで一致 |
| `an_offset_past_the_buffer_is_rejected_before_recording` | `diff`。64 バイトのバッファに `offset` 65 と `u64::MAX`、続けて同じ記録先に `offset` 64 | 65 と `u64::MAX` は `dispatch_ex: binding slot 2 offset exceeds the buffer length` の `InvalidArgument` で、記録は 0 件のまま。64 は記録され、投入の後の差が 64 |
| `constants_of_exactly_the_limit_launch_and_one_more_byte_is_rejected` | `take_constants`（`L` バイトの構造体を値で受ける）。`L` バイトの定数 1 件と、続けて同じ記録先に `L + 1` バイトの定数 1 件 | `L` は記録・投入・`wait_blocking` が `Ok`。`L + 1` は `dispatch_ex: constants total <L + 1> bytes exceeds the limit of <L> bytes` の `InvalidArgument` で、記録は 1 件のまま。`constant limit=<L>` の 1 行を出力する |
| `constants_filling_the_rest_of_the_limit_next_to_a_pointer_arrive_whole` | `copy_ends`（ポインタの出力と `L - 8` バイトの構造体）。8 バイトの出力と、先頭と末尾の語が互いに違う `L - 8` バイトの定数 1 件 | 書き出した 2 語が、渡した定数の先頭・末尾の語と同じ |

| 項目 | 値 |
| ---- | -- |
| module | `crates/contract/src/backend_cuda.rs` の `dispatch_extent_device_tests` |
| feature | `backend-cuda`・`native-blocking-wait` |
| `#[ignore]` | `requires a CUDA device` |

確かめ:

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait --lib backend_cuda::dispatch_extent_device_tests
```

4 件が `ignored` と数えられる。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | dispatch の offset と定数の合計の上限の照らしを実装する | #4837 |
| 2/3 | slot と offset と定数の device の要る試験を ignore 付きで足す | #4838 |
