# CUDA の `dispatch_ex` の空の定数と `offset` の拒否の試験の対応（TASK-813）

TASK-813 の作業のうち、CUDA の背後実装の `dispatch_ex` が空の定数と確保の長さを超える `offset` を拒む試験について、入力・入口・試験・期待の値・`#[ignore]` の有無の対応を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-813。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 口 | `crates/contract/src/backend_cuda.rs` の `impl CommandQueue for CudaDevice` の `dispatch_ex`。ファイル全体は `lib.rs` で `#[cfg(all(feature = "backend-cuda", not(target_arch = "wasm32")))]` の下にある | `git grep -n -F "fn dispatch_ex(" -- crates/contract/src/backend_cuda.rs` |
| 空の定数の拒否 | 記録の前の照らし `check_dispatch_record` が `constant slot {slot} is empty` で拒み、`dispatch_ex: ` を前置する。照らす順は [cuda-dispatch-record](cuda-dispatch-record.md) | `git grep -n -F "constant slot {slot} is empty" -- crates/contract/src/backend_cuda.rs` |
| `offset` の拒否 | `offset` と定数の合計の照らし `check_dispatch_extents` が `binding slot {} offset exceeds the buffer length` で拒む。詳しくは [cuda-dispatch-extents](cuda-dispatch-extents.md) | `git grep -n -F "offset exceeds the buffer length" -- crates/contract/src/backend_cuda.rs` |

試験の module ごとの `cfg` と、流すのに要る feature は次のとおり。

| module | `cfg` | feature |
| ------ | ----- | ------- |
| `dispatch_record_tests` | `#[cfg(test)]` | `backend-cuda` |
| `dispatch_extent_tests` | `#[cfg(test)]` | `backend-cuda` |
| `dispatch_device_tests` | `#[cfg(all(test, feature = "native-blocking-wait"))]` | `backend-cuda,native-blocking-wait` |
| `dispatch_extent_device_tests` | 同上 | 同上 |
| `requirement_dispatch_device_tests` | `#[cfg(all(test, feature = "fault-injection"))]` | `backend-cuda,fault-injection` |
| `cuda_dispatch_checked_device_tests` の `device` | `lib.rs` 側が `#[cfg(all(test, feature = "backend-cuda", feature = "native-blocking-wait", feature = "test-support", not(target_arch = "wasm32")))]` | `backend-cuda,native-blocking-wait,test-support` |

device の要る試験には `#[ignore = "requires a CUDA device"]` が付き、本体を別のスレッドで流して 一定の時間以内に終わらなければ失敗とする。時間の上限は `backend_cuda.rs` の試験では 30 秒、`cuda_dispatch_checked_device_tests.rs` の `device` では 60 秒。

## 試験と入力の対応

ファイルは、最後の行を除きすべて `crates/contract/src/backend_cuda.rs`。試験は `module::fn` の形で書く。

| 入力 | 入口 | 試験 | 期待の値 | `#[ignore]` |
| ---- | ---- | ---- | -------- | ----------- |
| 空の `bytes` の定数（slot 3）と、空でない 4 バイトの定数（slot 2・4）、束縛 2 件。パイプラインは `SCALE` | `dispatch_ex` | `dispatch_device_tests::dispatch_ex_rejects_an_empty_constant_before_recording` | `InvalidArgument("dispatch_ex: constant slot 3 is empty")`。記録先の記録は 0 件 | あり |
| 配置 `[0, 3]`・束縛 slot 0・空の定数 slot 3。配置 `[0, 3, 5]` で slot 5 を渡さない入力も流す | `check_dispatch_record`（device に触らない） | `dispatch_record_tests::record_rejects_an_empty_constant_with_its_slot` | `dispatch_ex: constant slot 3 is empty`。slot 5 を渡さない入力では `dispatch_ex: slot 5 of the binding layout is not provided` が先に当たる | なし |
| 空の定数 slot 0 と、共有メモリ `[u32::MAX, 1]` | `check_dispatch_record` | `dispatch_record_tests::record_rejects_a_shared_memory_total_that_overflows` | `dispatch_ex: constant slot 0 is empty`。`dispatch_ex: threadgroup memory total overflows` より先に当たる | なし |
| 束縛なしで空の定数 slot 0 だけ。能力の要求を満たさない印のパイプラインで流し、模擬のロストの後にも流す | `dispatch_ex` | `requirement_dispatch_device_tests::dispatch_checks_the_record_operands_before_the_pipeline_requirements` | 不足する印でも `dispatch_ex: constant slot 0 is empty` が先に返る。ロストの後は `DeviceLost { generation }` が先に返る。記録先の記録は変わらない | あり |
| 配置 `[3, 4, 5]`・束縛なし。定数を `[(5, 空), (3, 空), (4, 4 バイト)]` と `[(3, 空), (5, 空), (4, 4 バイト)]` の順で渡す。配置 `[0]` で空の定数 slot 0 の 1 件だけの入力も流す | `check_dispatch_record` | `dispatch_record_tests::record_names_the_first_empty_constant_when_several_are_empty` | 渡した順で最初の空の定数の slot を文に含む（`slot 5`・`slot 3`・`slot 0`） | なし |
| 1 行目と同じパイプライン・束縛（32 要素）で空の定数 slot 3 を渡す。続けて同じ記録先に `k = 3.0`・`bias = 0.5`・`n = 32` で `dispatch_ex` を記録し、`submit`・`wait_blocking` する | `dispatch_ex`・`submit`・`wait_blocking` | `dispatch_device_tests::a_rejected_empty_constant_leaves_the_record_target_usable` | 1 回目は `InvalidArgument("dispatch_ex: constant slot 3 is empty")` で記録は 0 件。2 回目で記録は 1 件。出力が要素ごとに `input[i] * 3.0 + 0.5` とビットで一致する | あり |
| 長さ 64 のバッファを slot 2 に `offset` 65 と `u64::MAX` で束縛する。続けて `offset` 64 でも流す。パイプラインは `DIFF` | `dispatch_ex` | `dispatch_extent_device_tests::an_offset_past_the_buffer_is_rejected_before_recording` | `offset` 65 と `u64::MAX` は `dispatch_ex: binding slot 2 offset exceeds the buffer length` で記録は 0 件。`offset` 64 は記録 1 件・投入・待ちを経て、結果が 64 | あり |
| 長さ 64 で slot 3 の `offset` 0・63・64・65・`u64::MAX`。slot 1（64）と slot 5（65）を並べた入力と、長さ `u64::MAX` に `offset` `u64::MAX` の入力も流す | `check_dispatch_extents`（device に触らない） | `dispatch_extent_tests::an_offset_up_to_the_buffer_length_passes_and_one_more_is_rejected_with_its_slot` | 0・63・64 は `Ok(())`。65 と `u64::MAX` は `dispatch_ex: binding slot 3 offset exceeds the buffer length`。並べた入力は slot 5 の文。長さ `u64::MAX` の入力は `Ok(())` | なし |
| 長さ 4096 のバッファに `offset` 16 と 4096 | `dispatch_ex` | `dispatch_device_tests::dispatch_ex_adds_the_offset_to_the_pointer` | カーネルが書く 2 つのポインタの差が `offset` と同じ（ポインタに `offset` を足す） | あり |
| 配置 `[0]`・束縛 slot 0 の `offset` が `u64::MAX` | `check_dispatch_record` | `dispatch_record_tests::record_keeps_the_offset_without_an_upper_check` | 記録の層は上限を比べず、`offset: u64::MAX` のまま記録する | なし |
| 宣言の必要バイト数（400）より小さい 16 バイトの束縛 | `dispatch_checked`（共通の crate の既定の本体） | `crates/contract/src/cuda_dispatch_checked_device_tests.rs` の `device::operand_c4_rejects_a_binding_smaller_than_the_declared_bytes` | `C4: slot 0: required bytes (400) exceed remaining buffer capacity (16)` で拒み、`dispatch_ex` は呼ばれない。詳しくは [cuda-dispatch-operand-check](cuda-dispatch-operand-check.md) | あり |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::dispatch_record_tests
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::dispatch_extent_tests
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait --lib -- backend_cuda::dispatch_device_tests backend_cuda::dispatch_extent_device_tests
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --lib backend_cuda::requirement_dispatch_device_tests
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib cuda_dispatch_checked_device_tests
cargo clippy -p fandhe-silicon-contract --all-targets --features backend-cuda,native-blocking-wait,fault-injection,test-support -- -D warnings
```

device の無い環境では、device の要る試験は `ignored` と数えられる。device のある環境では `-- --ignored` を付けて流す。

## 完了の条件の確かめ（3/3）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-813。ポインタのみ）。

時点のコミット: `35f94fd2`。`docs/spec` の gitlink は `c4ee3ed818c59c8c453ffd15c8642bbc4910c2cb`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | `35f94fd2` の `crates/contract/src/backend_cuda.rs` の `dispatch_record_tests`・`dispatch_device_tests`・`dispatch_extent_tests`・`dispatch_extent_device_tests` に `grep -c` を当てる | 出力 (1) |
| (2) | 試験の名前 | `git grep -n` で 4 本の名前を引く | 出力 (2) |
| (3) | 頁の行 | `git grep -n -c` で上の対応の表の 4 本の名前を含む行を数える | 出力 (3) |
| (4) | device に触らない試験と unsafe の個数テスト | `cargo test -p fandhe-silicon-contract` の 4 つの実行 | 出力 (4) |
| (5) | 依存と unsafe の差 | `ac4829fe^ ac4829fe` と `0cd1423c^ 0cd1423c` の差、unsafe の行の数、`make deps-check` | 出力 (5) |
| (6) | CI | 2/3 のマージを祖先に持つ main の push の run | 出力 (6) |

`ac4829fe` は 1/3 の squash、`0cd1423c` は 2/3 の squash。(4) の `cargo test` と (5) の `make deps-check` は作業木（`c776606b`）で流した。

出力 (1):

```text
$ git show 35f94fd2:crates/contract/src/backend_cuda.rs | awk '/^mod dispatch_record_tests \{$/{f=1} f{print} f&&/^}$/{f=0}' | grep -c '^[[:space:]]*#\[test\]'
10
$ （同じ module に '^[[:space:]]*#\[ignore' を当てる）
0
$ （dispatch_device_tests に '#\[test\]' を当てる）
11
$ （dispatch_device_tests に '#\[ignore' を当てる）
11
$ （dispatch_extent_tests に '#\[test\]' を当てる）
4
$ （dispatch_extent_tests に '#\[ignore' を当てる）
0
$ （dispatch_extent_device_tests に '#\[test\]' を当てる）
4
$ （dispatch_extent_device_tests に '#\[ignore' を当てる）
4
```

出力 (2):

```text
$ git grep -n -e "fn record_names_the_first_empty_constant_when_several_are_empty(" -e "fn a_rejected_empty_constant_leaves_the_record_target_usable(" -e "fn an_offset_up_to_the_buffer_length_passes_and_one_more_is_rejected_with_its_slot(" -e "fn an_offset_past_the_buffer_is_rejected_before_recording(" 35f94fd2 -- crates/contract/src/backend_cuda.rs
35f94fd2:crates/contract/src/backend_cuda.rs:14750:    fn record_names_the_first_empty_constant_when_several_are_empty() {
35f94fd2:crates/contract/src/backend_cuda.rs:15353:    fn a_rejected_empty_constant_leaves_the_record_target_usable() {
35f94fd2:crates/contract/src/backend_cuda.rs:15695:    fn an_offset_up_to_the_buffer_length_passes_and_one_more_is_rejected_with_its_slot() {
35f94fd2:crates/contract/src/backend_cuda.rs:16550:    fn an_offset_past_the_buffer_is_rejected_before_recording() {
```

出力 (3):

```text
$ git grep -n -c -e "dispatch_record_tests::record_names_the_first_empty_constant_when_several_are_empty" -e "dispatch_device_tests::a_rejected_empty_constant_leaves_the_record_target_usable" -e "dispatch_extent_tests::an_offset_up_to_the_buffer_length_passes_and_one_more_is_rejected_with_its_slot" -e "dispatch_extent_device_tests::an_offset_past_the_buffer_is_rejected_before_recording" 35f94fd2 -- docs/cuda-empty-constant-offset.md
35f94fd2:docs/cuda-empty-constant-offset.md:4
```

出力 (4):

```text
$ cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::dispatch_record_tests 2>&1 | grep -E '^test result:|\.\.\. ignored, requires a CUDA device$'
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 328 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::dispatch_extent_tests 2>&1 | grep -E '^test result:|\.\.\. ignored, requires a CUDA device$'
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 334 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait --lib -- backend_cuda::dispatch_device_tests backend_cuda::dispatch_extent_device_tests 2>&1 | grep -E '^test result:|\.\.\. ignored, requires a CUDA device$'
（出力は 15 件の ignored の行と結果の行。次は足した 2 本の行と結果の行だけ）
test backend_cuda::dispatch_device_tests::a_rejected_empty_constant_leaves_the_record_target_usable ... ignored, requires a CUDA device
test backend_cuda::dispatch_extent_device_tests::an_offset_past_the_buffer_is_rejected_before_recording ... ignored, requires a CUDA device
test result: ok. 0 passed; 0 failed; 15 ignored; 0 measured; 365 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-cuda --test backend_cuda_unsafe_count 2>&1 | grep -E '^test result:'
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.09s
```

出力 (5):

```text
$ git diff --stat ac4829fe^ ac4829fe -- Cargo.lock deps-approved.toml Cargo.toml crates/core crates/contract/Cargo.toml
$ git diff --stat 0cd1423c^ 0cd1423c -- Cargo.lock deps-approved.toml Cargo.toml crates/core crates/contract/Cargo.toml
$ git diff -U0 ac4829fe^ ac4829fe -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c 'unsafe' || true
0
$ git diff -U0 0cd1423c^ 0cd1423c -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c 'unsafe' || true
0
$ make deps-check 2>&1 | tail -1
[deps-check.sh] ok: all dependency requirements are pinned to =x.y.z and match deps-approved.toml
```

出力 (6):

```text
$ gh run list --branch main --event push --commit 35f94fd2bc1602de3b32359b22a7af940f9af923 --workflow ci.yml --json databaseId --jq '.[].databaseId'
48459782749
$ gh run view 48459782749 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
35f94fd2bc1602de3b32359b22a7af940f9af923
make deny (cargo-deny): success
make verify (fmt + clippy + test): success
make verify + build-profiles (macos-latest): success
$ gh run view 48459782749 --job 148857203418 --log | grep -oE 'test backend_cuda::dispatch_(record|device|extent|extent_device)_tests::(…4 本の名前…) \.\.\. (ok|ignored, requires a CUDA device)' | sort | uniq -c
      2 test backend_cuda::dispatch_device_tests::a_rejected_empty_constant_leaves_the_record_target_usable ... ignored, requires a CUDA device
      2 test backend_cuda::dispatch_extent_device_tests::an_offset_past_the_buffer_is_rejected_before_recording ... ignored, requires a CUDA device
      6 test backend_cuda::dispatch_extent_tests::an_offset_up_to_the_buffer_length_passes_and_one_more_is_rejected_with_its_slot ... ok
      6 test backend_cuda::dispatch_record_tests::record_names_the_first_empty_constant_when_several_are_empty ... ok
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | 空の定数と `offset` の拒否の試験を足す | #14593 |
| 2/3 | 試験と入力の対応の頁を足す | #14594 |
| 3/3 | 完了の条件の確かめ | #14595 |
