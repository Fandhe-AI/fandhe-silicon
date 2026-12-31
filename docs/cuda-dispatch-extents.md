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
| 整列の照らし | 同じファイルの `check_constant_alignment`。共通の `validate_constant_alignment` を呼び、文に `dispatch_ex: ` を前置する。device に触らない | `git grep -n -F "fn check_constant_alignment(" -- crates/contract/src/backend_cuda.rs` |
| 呼び出し | `dispatch_ex` の中の、`check_dispatch_dims`・`check_constant_alignment` の直後、`check_dispatch_record` の前の 1 か所。束縛の確保の長さは `buffer_len: entry.allocation_len` で渡す | `git grep -n -F -e "check_dispatch_extents(" -e "buffer_len: entry.allocation_len" -- crates/contract/src/backend_cuda.rs` |
| 試験 | 同じファイルの `dispatch_extent_tests` module。device に触らない | 下の「確かめ方」 |

## `offset` と定数の合計の照らし（1/3）

`dispatch_ex` の照らす順は、記録先、パイプライン、束縛の各バッファ、束縛の用途（`STORAGE`）、`dispatch_dims`、定数の長さの整列（`check_constant_alignment`）、`offset` と定数の合計（`check_dispatch_extents`）、slot・空の定数・共有メモリ（`check_dispatch_record`）、1 グループのスレッド数の積とパイプラインの最大（`compute_extension::check_threads_per_group`）、1 グループの大きさの 0 と device の上限（`check_threadgroup_size`）、共有メモリの合計とパイプラインの上限（`compute_extension::check_dynamic_memory`）、能力の要求の当て直し。拒否は記録先を変えない。

上限の値（1 回の `dispatch_ex` に渡す定数の `bytes` の長さの合計）:

| compute capability と driver の版 | 上限（バイト） |
| --------------------------------- | -------------- |
| compute capability が 7.0 以上、かつ driver の版が 12010 以上 | 32764 |
| 上の組以外 | 4096 |

`check_dispatch_extents` は `InvalidArgument` を `dispatch_ex: ` を前置して返す。長さちょうどの `offset` と、上限ちょうどの合計は通る。長さの合計は `checked_add` で数える。

| 入力 | 返す値 | 試験 |
| ---- | ------ | ---- |
| 定数の長さが、1 件でも 4 の倍数でない | 最初の 1 件の `constant slot <slot> has <長さ> bytes, which is not a multiple of 4` | `a_constant_whose_length_is_not_a_multiple_of_four_is_rejected_with_its_slot` |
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

5 件が通る。

## device の要る試験（2/3）

device に触る試験は `crates/contract/src/backend_cuda.rs` の `dispatch_extent_device_tests` module にあり、どれも `#[ignore = "requires a CUDA device"]` を付けている。どの試験も本体を別のスレッドで流し、30 秒以内に終わらなければ失敗とする。カーネルは試験が CUDA C で渡し、`create_pipeline` が NVRTC で PTX にする。拒んだ呼び出しの後は同じ記録先の記録の件数を照らし、通った記録は投入して結果を読む。

定数の試験の上限 `L` は、試験が device から `max_immediate_size` に compute capability と driver の版を渡して作る（32764 か 4096）。定数を受ける構造体 `Blob` の語数は `L` から作り、ソースは `format!` で組み立てる。

| 試験 | 呼ぶ口と入力 | 照らす値 |
| ---- | ------------ | -------- |
| `slots_select_the_arguments_and_unknown_or_repeated_slots_are_rejected` | `scale`（引数は出力・入力・定数 3 件）。配置の `slots` は `[4, 1, 3, 0, 2]`。束縛と定数を slot の昇順でない順で渡して記録し、続けて同じ記録先に、配置に無い slot 9 の束縛を足した `dispatch_ex` と、slot 0 の束縛を 2 回渡した `dispatch_ex` | 2 つ目は `dispatch_ex: slot 9 is not in the binding layout`、3 つ目は `dispatch_ex: duplicate slot in dispatch: 0` の `InvalidArgument`。記録は 1 件のまま。投入した 1 つ目の出力が host の計算とビットで一致 |
| `an_offset_past_the_buffer_is_rejected_before_recording` | `diff`。64 バイトのバッファに `offset` 65 と `u64::MAX`、続けて同じ記録先に `offset` 64 | 65 と `u64::MAX` は `dispatch_ex: binding slot 2 offset exceeds the buffer length` の `InvalidArgument` で、記録は 0 件のまま。64 は記録され、投入の後の差が 64 |
| `a_constant_that_fits_a_two_byte_parameter_is_rejected_before_recording` | `add_short`（ポインタの出力と 2 バイト・4 バイトの引数）に 2 バイトの定数を渡し、続けて同じ記録先に 4 バイトの定数だけの `scale` | 1 つ目は `dispatch_ex: constant slot 1 has 2 bytes, which is not a multiple of 4` の `InvalidArgument` で、記録は 0 件のまま。2 つ目は記録・投入が通り、出力が host の計算とビットで一致 |
| `constants_of_exactly_the_limit_launch_and_one_more_byte_is_rejected` | `take_constants`（`L` バイトの構造体を値で受ける）。`L` バイトの定数 1 件と、続けて同じ記録先に `L + 1` バイトと `L + 4` バイトの定数を 1 件ずつ | `L` は記録・投入・`wait_blocking` が `Ok`。`L + 1` は `dispatch_ex: constant slot 0 has <L + 1> bytes, which is not a multiple of 4`、`L + 4` は `dispatch_ex: constants total <L + 4> bytes exceeds the limit of <L> bytes` の `InvalidArgument` で、記録は 1 件のまま。`constant limit=<L>` の 1 行を出力する |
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

5 件が `ignored` と数えられる。

## 完了の条件の確かめ（3/3）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-454。ポインタのみ）。

時点のコミット: `fbda67aa`。`docs/spec` の gitlink は `cde78db49d1c337fa259a155e2732faee18f492b`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | `fbda67aa` の `crates/contract/src/backend_cuda.rs` の `dispatch_extent_tests`・`dispatch_extent_device_tests` に `grep -c` を当てる | 出力 (1) |
| (2) | 試験の名前 | `git grep -n` で 16 本の名前を 1 つずつ引く | 出力 (2) |
| (3) | コードの所在 | `git grep -n -F` で宣言と呼び出しの行を引く | 出力 (3) |
| (4) | device に触らない試験と unsafe の個数テスト | `cargo test -p fandhe-silicon-contract` の 3 つの実行 | 出力 (4) |
| (5) | 依存と unsafe の差 | `d942c989^ fbda67aa` の差、`d942c989`・`6fe98fcf` の差の unsafe の行の数、`make deps-check` | 出力 (5) |
| (6) | CI | 2/3 のマージの後の main の push の run | 出力 (6) |

`d942c989` は 1/3 の squash。(4) の `cargo test` と (5) の `make deps-check` は作業木で流した。

出力 (1):

```text
$ git show fbda67aa:crates/contract/src/backend_cuda.rs | awk '/^mod dispatch_extent_tests \{$/{f=1} f{print} f&&/^}$/{f=0}' | grep -c '^[[:space:]]*#\[test\]'
4
$ git show fbda67aa:crates/contract/src/backend_cuda.rs | awk '/^mod dispatch_extent_tests \{$/{f=1} f{print} f&&/^}$/{f=0}' | grep -c '^[[:space:]]*#\[ignore' || true
0
$ git show fbda67aa:crates/contract/src/backend_cuda.rs | awk '/^mod dispatch_extent_device_tests \{$/{f=1} f{print} f&&/^}$/{f=0}' | grep -c '^[[:space:]]*#\[test\]'
4
$ git show fbda67aa:crates/contract/src/backend_cuda.rs | awk '/^mod dispatch_extent_device_tests \{$/{f=1} f{print} f&&/^}$/{f=0}' | grep -c '^[[:space:]]*#\[ignore'
4
```

出力 (2):

```text
$ git grep -n "fn the_constant_limit_follows_the_capability_and_the_driver(" fbda67aa -- crates/contract/src/backend_cuda.rs
fbda67aa:crates/contract/src/backend_cuda.rs:12558:    fn the_constant_limit_follows_the_capability_and_the_driver() {
$ git grep -n "fn an_offset_up_to_the_buffer_length_passes_and_one_more_is_rejected_with_its_slot(" fbda67aa -- crates/contract/src/backend_cuda.rs
fbda67aa:crates/contract/src/backend_cuda.rs:12576:    fn an_offset_up_to_the_buffer_length_passes_and_one_more_is_rejected_with_its_slot() {
$ git grep -n "fn constants_pass_up_to_the_limit_in_total_and_one_more_byte_is_rejected(" fbda67aa -- crates/contract/src/backend_cuda.rs
fbda67aa:crates/contract/src/backend_cuda.rs:12602:    fn constants_pass_up_to_the_limit_in_total_and_one_more_byte_is_rejected() {
$ git grep -n "fn the_offset_is_checked_before_the_constant_total(" fbda67aa -- crates/contract/src/backend_cuda.rs
fbda67aa:crates/contract/src/backend_cuda.rs:12632:    fn the_offset_is_checked_before_the_constant_total() {
$ git grep -n "fn slots_select_the_arguments_and_unknown_or_repeated_slots_are_rejected(" fbda67aa -- crates/contract/src/backend_cuda.rs
fbda67aa:crates/contract/src/backend_cuda.rs:13074:    fn slots_select_the_arguments_and_unknown_or_repeated_slots_are_rejected() {
$ git grep -n "fn an_offset_past_the_buffer_is_rejected_before_recording(" fbda67aa -- crates/contract/src/backend_cuda.rs
fbda67aa:crates/contract/src/backend_cuda.rs:13151:    fn an_offset_past_the_buffer_is_rejected_before_recording() {
$ git grep -n "fn constants_of_exactly_the_limit_launch_and_one_more_byte_is_rejected(" fbda67aa -- crates/contract/src/backend_cuda.rs
fbda67aa:crates/contract/src/backend_cuda.rs:13204:    fn constants_of_exactly_the_limit_launch_and_one_more_byte_is_rejected() {
$ git grep -n "fn constants_filling_the_rest_of_the_limit_next_to_a_pointer_arrive_whole(" fbda67aa -- crates/contract/src/backend_cuda.rs
fbda67aa:crates/contract/src/backend_cuda.rs:13253:    fn constants_filling_the_rest_of_the_limit_next_to_a_pointer_arrive_whole() {
$ git grep -n "fn dispatch_ex_adds_the_offset_to_the_pointer(" fbda67aa -- crates/contract/src/backend_cuda.rs
fbda67aa:crates/contract/src/backend_cuda.rs:12228:    fn dispatch_ex_adds_the_offset_to_the_pointer() {
$ git grep -n "fn slots_that_differ_from_the_kernel_arguments_still_create_a_pipeline(" fbda67aa -- crates/contract/src/backend_cuda.rs
fbda67aa:crates/contract/src/backend_cuda.rs:7078:    fn slots_that_differ_from_the_kernel_arguments_still_create_a_pipeline() {
$ git grep -n "fn the_pipeline_table_keeps_a_copy_of_the_layout(" fbda67aa -- crates/contract/src/backend_cuda.rs
fbda67aa:crates/contract/src/backend_cuda.rs:7093:    fn the_pipeline_table_keeps_a_copy_of_the_layout() {
$ git grep -n "fn duplicate_slots_are_invalid_argument_and_add_no_pipeline(" fbda67aa -- crates/contract/src/backend_cuda.rs
fbda67aa:crates/contract/src/backend_cuda.rs:7109:    fn duplicate_slots_are_invalid_argument_and_add_no_pipeline() {
$ git grep -n "fn dispatch_ex_rejects_an_omitted_slot_before_recording(" fbda67aa -- crates/contract/src/backend_cuda.rs
fbda67aa:crates/contract/src/backend_cuda.rs:12296:    fn dispatch_ex_rejects_an_omitted_slot_before_recording() {
$ git grep -n "fn record_rejects_duplicate_unknown_and_missing_slots_in_this_order(" fbda67aa -- crates/contract/src/backend_cuda.rs
fbda67aa:crates/contract/src/backend_cuda.rs:11761:    fn record_rejects_duplicate_unknown_and_missing_slots_in_this_order() {
$ git grep -n "fn record_rejects_an_empty_constant_with_its_slot(" fbda67aa -- crates/contract/src/backend_cuda.rs
fbda67aa:crates/contract/src/backend_cuda.rs:11729:    fn record_rejects_an_empty_constant_with_its_slot() {
$ git grep -n "fn dispatch_ex_rejects_an_empty_constant_before_recording(" fbda67aa -- crates/contract/src/backend_cuda.rs
fbda67aa:crates/contract/src/backend_cuda.rs:12262:    fn dispatch_ex_rejects_an_empty_constant_before_recording() {
```

出力 (3):

```text
$ git grep -n -F 'fn max_immediate_size(' fbda67aa -- crates/contract/src/backend_cuda.rs
fbda67aa:crates/contract/src/backend_cuda.rs:1965:fn max_immediate_size(capability: (i32, i32), driver_version: i32) -> u64 {
$ git grep -n -F 'fn check_dispatch_extents(' fbda67aa -- crates/contract/src/backend_cuda.rs
fbda67aa:crates/contract/src/backend_cuda.rs:1978:fn check_dispatch_extents(
$ git grep -n -F 'check_dispatch_extents(' fbda67aa -- crates/contract/src/backend_cuda.rs
fbda67aa:crates/contract/src/backend_cuda.rs:1978:fn check_dispatch_extents(
fbda67aa:crates/contract/src/backend_cuda.rs:4905:        check_dispatch_extents(
fbda67aa:crates/contract/src/backend_cuda.rs:12579:                check_dispatch_extents(&[bound(3, offset, 64)], &[], 4_096),
fbda67aa:crates/contract/src/backend_cuda.rs:12585:                check_dispatch_extents(&[bound(3, offset, 64)], &[], 4_096),
fbda67aa:crates/contract/src/backend_cuda.rs:12590:            check_dispatch_extents(&[bound(1, 64, 64), bound(5, 65, 64)], &[], 4_096),
fbda67aa:crates/contract/src/backend_cuda.rs:12594:            check_dispatch_extents(&[bound(0, u64::MAX, u64::MAX)], &[], 4_096),
fbda67aa:crates/contract/src/backend_cuda.rs:12611:                    check_dispatch_extents(&[], &lens, limit),
fbda67aa:crates/contract/src/backend_cuda.rs:12621:                assert_invalid(check_dispatch_extents(&[], &lens, limit), &expected);
fbda67aa:crates/contract/src/backend_cuda.rs:12625:            check_dispatch_extents(&[], &[u64::MAX, 1], 32_764),
fbda67aa:crates/contract/src/backend_cuda.rs:12634:            check_dispatch_extents(&[bound(2, 65, 64)], &[4_097], 4_096),
$ git grep -n -F 'buffer_len: entry.allocation_len' fbda67aa -- crates/contract/src/backend_cuda.rs
fbda67aa:crates/contract/src/backend_cuda.rs:4892:                            buffer_len: entry.allocation_len,
```

出力 (4):

```text
$ cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::dispatch_extent_tests 2>&1 | grep -E '^test result:|\.\.\. ignored, requires a CUDA device$'
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 212 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait --lib backend_cuda::dispatch_extent_device_tests 2>&1 | grep -E '^test result:|\.\.\. ignored, requires a CUDA device$'
test backend_cuda::dispatch_extent_device_tests::an_offset_past_the_buffer_is_rejected_before_recording ... ignored, requires a CUDA device
test backend_cuda::dispatch_extent_device_tests::constants_filling_the_rest_of_the_limit_next_to_a_pointer_arrive_whole ... ignored, requires a CUDA device
test backend_cuda::dispatch_extent_device_tests::constants_of_exactly_the_limit_launch_and_one_more_byte_is_rejected ... ignored, requires a CUDA device
test backend_cuda::dispatch_extent_device_tests::slots_select_the_arguments_and_unknown_or_repeated_slots_are_rejected ... ignored, requires a CUDA device
test result: ok. 0 passed; 0 failed; 4 ignored; 0 measured; 253 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda --test backend_cuda_unsafe_count 2>&1 | grep -E '^test result:|\.\.\. ignored, requires a CUDA device$'
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
```

出力 (5):

```text
$ git diff --stat d942c989^ fbda67aa -- Cargo.lock deps-approved.toml Cargo.toml crates/core crates/contract/Cargo.toml
$ git diff -U0 d942c989^ d942c989 -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c 'unsafe' || true
0
$ git diff -U0 6fe98fcf^ 6fe98fcf -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c 'unsafe' || true
0
$ make deps-check 2>&1 | tail -1
[deps-check.sh] ok: all dependency requirements are pinned to =x.y.z and match deps-approved.toml
```

出力 (6):

```text
$ gh run list --branch main --event push --commit fbda67aa471d61b86d199abd67d3f946c80664c0 --workflow ci.yml --json databaseId --jq '.[].databaseId'
47207510909
$ gh run view 47207510909 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
fbda67aa471d61b86d199abd67d3f946c80664c0
make deny (cargo-deny): success
make verify (fmt + clippy + test): success
make verify + build-profiles (macos-latest): success
$ gh run view 47207510909 --json jobs --jq '.jobs[]|select(.name=="make verify (fmt + clippy + test)")|.databaseId'
144615906120
$ gh run view 47207510909 --job 144615906120 --log | grep -oE 'test backend_cuda::dispatch_extent_(device_)?tests::[a-z0-9_]+ \.\.\. (ok|ignored, requires a CUDA device)' | sort | uniq -c
      2 test backend_cuda::dispatch_extent_device_tests::an_offset_past_the_buffer_is_rejected_before_recording ... ignored, requires a CUDA device
      2 test backend_cuda::dispatch_extent_device_tests::constants_filling_the_rest_of_the_limit_next_to_a_pointer_arrive_whole ... ignored, requires a CUDA device
      2 test backend_cuda::dispatch_extent_device_tests::constants_of_exactly_the_limit_launch_and_one_more_byte_is_rejected ... ignored, requires a CUDA device
      2 test backend_cuda::dispatch_extent_device_tests::slots_select_the_arguments_and_unknown_or_repeated_slots_are_rejected ... ignored, requires a CUDA device
      6 test backend_cuda::dispatch_extent_tests::an_offset_up_to_the_buffer_length_passes_and_one_more_is_rejected_with_its_slot ... ok
      6 test backend_cuda::dispatch_extent_tests::constants_pass_up_to_the_limit_in_total_and_one_more_byte_is_rejected ... ok
      6 test backend_cuda::dispatch_extent_tests::the_constant_limit_follows_the_capability_and_the_driver ... ok
      6 test backend_cuda::dispatch_extent_tests::the_offset_is_checked_before_the_constant_total ... ok
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | dispatch の offset と定数の合計の上限の照らしを実装する | #4837 |
| 2/3 | slot と offset と定数の device の要る試験を ignore 付きで足す | #4838 |
| 3/3 | 完了の条件の確かめ | #4839 |
