# CUDA の背後実装のバッファの明示の破棄の内部の入口（TASK-350）の所在と本リポの現状

TASK-350 の作業のうち、CUDA の背後実装の内部の入口 `destroy_buffer` と、手放しの行き先を持つ項目の型の所在、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-350。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 入口 | `crates/contract/src/backend_cuda.rs` の `CudaDevice::destroy_buffer`。`MemoryOps::destroy` の実装と、この module の試験が呼ぶ（下の「共通の口からの呼び出し（TASK-324）」） | `git grep -n "fn destroy_buffer" -- crates/contract/src/backend_cuda.rs` |
| `free` との違い | `free` はゼロ化して再利用の一覧へ回す。`destroy_buffer` はゼロ化も一覧への回しもせず、`release_block` から `release_slice` に渡して手放す。一時資源だけは、どちらも 0 で埋めて領域の中の場所を戻す（[transient-buffer](transient-buffer.md)）。`Unified`・`CpuVisible` の確保は、どちらもゼロ化と一覧への回しをせず、`release_unpooled_block` に渡す（[memory-placement](memory-placement.md)） | `git grep -n "fn release_slice\|fn retire_entry" -- crates/contract/src/backend_cuda.rs` |
| 共通の検査 | 別 device の識別子・表に無い識別子・世代の違うハンドルは何もしない。表から外すときに `resolves.release` も呼ぶ | `remove_issued_on_held_entries_ignores_forged_ids` |
| 手放しの行き先 | 手放しを遅らせる列の項目 `Held` が `ReleaseTo`（`Pool`・`Native`）を持つ。`free` は `Pool` で積む | `git grep -n "enum ReleaseTo\|struct Held" -- crates/contract/src/backend_cuda.rs` |
| 次の一歩 | 純粋関数 `release_step`。`Pool` は使った投入の全部の完了だけで決まる。`Native` は完了を確かめていない投入がある、または解決の転送が残る間は手放さない | `release_step_holds_native_items_while_a_transfer_remains` |
| 使用中のとき | 待たず、拒まない。手放しを遅らせる列（`pending`）に行き先つきで積み、既存の回収の点（`release_finished` の呼び出し元）で手放す。回収の点は足していない | `pending_releases_take_ready_keeps_order_and_destination`・`take_ready_with_release_step_holds_native_until_the_transfer_ends` |
| 完了を確かめていない投入 | 判定は `Submissions::is_unfinished` だけで行う。投入済みの処理は打ち切らず、トークンの状態も変えない | `git grep -n "fn is_unfinished" -- crates/contract/src/backend_cuda.rs` |
| 件数 | `pending_release_count` は `free` と破棄が手放しを遅らせたバッファの合計（手放しを遅らせる列の長さに、解放を待つ managed とホストの確保の一覧の長さを足した値）。ゼロ化の完了待ちは数えない | `git grep -n "fn pending_release_count" -- crates/contract/src/backend_cuda.rs` |
| 破棄の後の参照 | 表から外れているので、`free` の後と同じ既存の拒否になる。新しい拒否は足していない | 同上の表の外し方 |

破棄の入口は unsafe を足していない。`Unified`・`CpuVisible` でない確保の破棄には新しい同期・待ちが無い（`release_slice` を呼ぶだけ）。`Unified`・`CpuVisible` の確保の破棄は `release_unpooled_block` を通り、stream に印を積む（積めないか完了を確かめられないときは同期する。[memory-placement](memory-placement.md)）。

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda --lib tests::
cargo test -p fandhe-silicon-contract --features backend-cuda --test backend_cuda_unsafe_count
```

device に触らない試験だけで、`--ignored` は付けない。

## device の要る試験（2/4）

`crates/contract/src/backend_cuda.rs` の module `destroy_buffer_device_tests`（`#[cfg(all(test, feature = "fault-injection"))]`）に置く。`--features backend-cuda` だけのビルドにはこの module が無い。どの試験も本体を別のスレッドで流して 30 秒で打ち切る。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `destroying_an_unused_buffer_hands_it_back_without_the_pool` | `destroy_buffer`・対照の `free` | 表から外れる・解放の保留の数が 0・再利用の一覧の件数が増えない・手放した数が 1 増える。対照の `free` は一覧の件数が 1 増え、手放した数は変わらない |
| `destroying_foreign_unknown_or_stale_handles_changes_nothing` | `destroy_buffer` | 別 device・表に無い識別子・世代の違う写し・`free` 済みと破棄済みの写しで、表の件数・一覧の件数・保留の数・手放した数が変わらない。自 device と別 device の同じ識別子のバッファが残り、後で破棄できる |
| `a_destroyed_buffer_is_rejected_by_later_records_and_by_the_submit` | `copy_buffer_to_buffer`・`clear_buffer`・`submit` | 破棄したバッファの記録が `InvalidArgument`。破棄の前に記録したコピーを含む投入が `InvalidArgument` で、投入の数と投入済みの表の件数が変わらない |
| `a_destroyed_bound_buffer_is_rejected_by_dispatch_and_by_the_submit` | `dispatch`・`dispatch_ex`・`submit` | 破棄したバッファを束縛する dispatch が `dispatch_ex: unknown buffer handle` で、記録先の記録が変わらない。束縛を記録した後の破棄で、投入が slot を含む `InvalidArgument` になり、投入の数が進まない |
| `destroying_after_a_simulated_loss_removes_the_entry_without_panicking` | `destroy_buffer` | 模擬のロストの後でも panic せず表から外れる。写しの破棄は何も変えない |

device の要る試験なので `#[ignore = "requires a CUDA device"]` を付けている。

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --lib backend_cuda::destroy_buffer_device_tests
```

device の無い環境では 5 件が `ignored` と数えられる。

## device の要る試験（3/4）

`crates/contract/src/backend_cuda.rs` の module `destroy_in_use_device_tests`（`#[cfg(all(test, feature = "fault-injection", feature = "native-blocking-wait"))]`）に置く。`--features backend-cuda` だけ、または `fault-injection` だけのビルドにはこの module が無い。どの試験も本体を別のスレッドで流して 30 秒で打ち切る。門は仕込む前に、バッファの確保と書き込みを済ませる。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `destroying_the_source_of_a_gated_copy_releases_it_after_completion` | `destroy_buffer`・`poll`・`upload` | 門で止めたコピーの元を破棄すると、解放の保留の数が 1・投入済みの表の件数が 1・手放した数が変わらない。完了の前の `poll` は `Pending` で、同じ値のまま。門を開けて 4 バイトを書いて stream を同期しても変わらない。完了の後の `poll` で保留が 0・手放した数が 1 増え、再利用の一覧の件数は変わらない。コピー先の読み戻しは元の内容と一致する |
| `a_timed_out_wait_keeps_a_destroyed_buffer_until_completion` | `destroy_buffer`・`wait_blocking`・`poll_ex` | 期限つきの `wait_blocking` が `Timeout` を返した後も、保留の数・投入済みの表の件数・手放した数が変わらず、`poll_ex` は `Pending`。門を開けて完了まで待つ `wait_blocking` の後に保留が 0・手放した数が 1 増える。読み戻しは元の内容と一致する |
| `free_returns_a_gated_buffer_to_the_pool_while_destroy_does_not` | `free`・`destroy_buffer`・`poll` | 腕ごとに新しい device で、門で止めたコピーの元を手放す。どちらも完了の前は保留が 1。完了の後の回収の点で保留が 0 になり、`free` は再利用の一覧の件数が 1 増えて手放した数は変わらない。破棄は一覧の件数が変わらず、手放した数が 1 増える |
| `destroy_and_free_on_one_submission_are_counted_together` | `destroy_buffer`・`free`・`poll` | 同じ投入の元を破棄し、先を `free` すると、保留の数は合計 2。完了の後の回収の点で 0 になり、一覧の件数が 1 増え、手放した数が 1 増える |

device の要る試験なので `#[ignore = "requires a CUDA device"]` を付けている。

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait --lib backend_cuda::destroy_in_use_device_tests
```

device の無い環境では 5 件が `ignored` と数えられる（下の「共通の口を通す device の要る試験」の 1 件を含む）。

## 完了の条件の確かめ（4/4）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-350。ポインタのみ）。

時点のコミット: `b5c0e378`。`docs/spec` の gitlink は `c668517fef0b495bb417db26c37e8dff1aaa0556`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 入口と行き先の型・純粋関数の所在 | `b5c0e378` に `git grep -n -F` を当てる | 出力 (1) |
| (2) | 試験の名前と行 | `git grep -n` で device に触らない 4 本と device の要る 9 本の名前、module の行と直前の `#[cfg(...)]` の行を引く | 出力 (2) |
| (3) | 行頭の `#[ignore` の数 | 2 つの module の `#[ignore = "requires a CUDA device"]` を `awk` と `grep -c` で数える。段ごとの足した行は `git diff -U0` | 出力 (3) |
| (4) | 依存の差 | 3 つの squash ごとの `git diff --stat`（空であること）、`make deps-check` | 出力 (4) |
| (5) | unsafe の差 | 3 つの squash ごとの差の unsafe の行の数と、個数テストの `src/backend_cuda.rs` の行 | 出力 (5) |
| (6) | CI | `b5c0e378` の main の push の run | 出力 (6) |

`7de6b818`・`de58d3be`・`b5c0e378` は、それぞれ 1/4・2/4・3/4 の squash。(4) の `make deps-check` は作業木で流した。

### `cargo test` の確かめ方と出力の読み方

device に触らない試験（device の無い環境で流せる）:

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda --lib tests::
cargo test -p fandhe-silicon-contract --features backend-cuda --test backend_cuda_unsafe_count
```

device の要る試験の名前の一覧を出す（試験は流れない）:

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --lib backend_cuda::destroy_buffer_device_tests -- --list
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait --lib backend_cuda::destroy_in_use_device_tests -- --list
```

device の要る試験を流す（CUDA の device がある環境で流す）:

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --lib backend_cuda::destroy_buffer_device_tests -- --ignored
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait --lib backend_cuda::destroy_in_use_device_tests -- --ignored
```

出力の読み方:

- 試験の名前は `backend_cuda::<module>::<試験名>` の形で出る。`--list` は名前の後ろに `: test` を付けて並べる
- `--ignored` を付けない実行では、device の要る試験は `ignored` と数えられ、`test result:` の行の `ignored` の欄に入る
- `--ignored` を付けた実行では、各試験が `ok` か `FAILED` で並び、`test result: ok.` で終われば全部通った
- どの試験も本体を別のスレッドで流して 30 秒で打ち切るので、打ち切りは失敗として出る

出力 (1):

```text
$ git grep -n -F -e 'fn destroy_buffer(' -e 'enum ReleaseTo' -e 'fn release_step(' b5c0e378 -- crates/contract/src/backend_cuda.rs
b5c0e378:crates/contract/src/backend_cuda.rs:3759:enum ReleaseTo {
b5c0e378:crates/contract/src/backend_cuda.rs:3786:fn release_step(to: ReleaseTo, unfinished: bool, transfer_left: bool) -> ReleaseStep {
b5c0e378:crates/contract/src/backend_cuda.rs:5301:    fn destroy_buffer(&self, buffer: BufferHandle) {
```

出力 (2):

```text
$ git grep -n -E -e 'fn (release_step_holds_native_items_while_a_transfer_remains|pending_releases_take_ready_keeps_order_and_destination|take_ready_with_release_step_holds_native_until_the_transfer_ends|remove_issued_on_held_entries_ignores_forged_ids|destroying_an_unused_buffer_hands_it_back_without_the_pool|destroying_foreign_unknown_or_stale_handles_changes_nothing|a_destroyed_buffer_is_rejected_by_later_records_and_by_the_submit|a_destroyed_bound_buffer_is_rejected_by_dispatch_and_by_the_submit|destroying_after_a_simulated_loss_removes_the_entry_without_panicking|destroying_the_source_of_a_gated_copy_releases_it_after_completion|a_timed_out_wait_keeps_a_destroyed_buffer_until_completion|free_returns_a_gated_buffer_to_the_pool_while_destroy_does_not|destroy_and_free_on_one_submission_are_counted_together)\(' -e 'mod destroy_(buffer|in_use)_device_tests' b5c0e378 -- crates/contract/src/backend_cuda.rs
b5c0e378:crates/contract/src/backend_cuda.rs:12836:    fn release_step_holds_native_items_while_a_transfer_remains() {
b5c0e378:crates/contract/src/backend_cuda.rs:12859:    fn pending_releases_take_ready_keeps_order_and_destination() {
b5c0e378:crates/contract/src/backend_cuda.rs:12881:    fn take_ready_with_release_step_holds_native_until_the_transfer_ends() {
b5c0e378:crates/contract/src/backend_cuda.rs:12918:    fn remove_issued_on_held_entries_ignores_forged_ids() {
b5c0e378:crates/contract/src/backend_cuda.rs:13361:mod destroy_buffer_device_tests {
b5c0e378:crates/contract/src/backend_cuda.rs:13483:    fn destroying_an_unused_buffer_hands_it_back_without_the_pool() {
b5c0e378:crates/contract/src/backend_cuda.rs:13510:    fn destroying_foreign_unknown_or_stale_handles_changes_nothing() {
b5c0e378:crates/contract/src/backend_cuda.rs:13561:    fn a_destroyed_buffer_is_rejected_by_later_records_and_by_the_submit() {
b5c0e378:crates/contract/src/backend_cuda.rs:13605:    fn a_destroyed_bound_buffer_is_rejected_by_dispatch_and_by_the_submit() {
b5c0e378:crates/contract/src/backend_cuda.rs:13653:    fn destroying_after_a_simulated_loss_removes_the_entry_without_panicking() {
b5c0e378:crates/contract/src/backend_cuda.rs:13678:mod destroy_in_use_device_tests {
b5c0e378:crates/contract/src/backend_cuda.rs:13782:    fn destroying_the_source_of_a_gated_copy_releases_it_after_completion() {
b5c0e378:crates/contract/src/backend_cuda.rs:13817:    fn a_timed_out_wait_keeps_a_destroyed_buffer_until_completion() {
b5c0e378:crates/contract/src/backend_cuda.rs:13879:    fn free_returns_a_gated_buffer_to_the_pool_while_destroy_does_not() {
b5c0e378:crates/contract/src/backend_cuda.rs:13891:    fn destroy_and_free_on_one_submission_are_counted_together() {
$ git grep -n -B1 -E 'mod destroy_(buffer|in_use)_device_tests' b5c0e378 -- crates/contract/src/backend_cuda.rs
b5c0e378:crates/contract/src/backend_cuda.rs-13360-#[cfg(all(test, feature = "fault-injection"))]
b5c0e378:crates/contract/src/backend_cuda.rs:13361:mod destroy_buffer_device_tests {
--
b5c0e378:crates/contract/src/backend_cuda.rs-13677-#[cfg(all(test, feature = "fault-injection", feature = "native-blocking-wait"))]
b5c0e378:crates/contract/src/backend_cuda.rs:13678:mod destroy_in_use_device_tests {
```

出力 (3):

```text
$ git show b5c0e378:crates/contract/src/backend_cuda.rs | awk '/^mod destroy_buffer_device_tests \{$/{f=1} f{print} f&&/^}$/{f=0}' | grep -c '^[[:space:]]*#\[ignore = "requires a CUDA device"\]' || true
5
$ git show b5c0e378:crates/contract/src/backend_cuda.rs | awk '/^mod destroy_in_use_device_tests \{$/{f=1} f{print} f&&/^}$/{f=0}' | grep -c '^[[:space:]]*#\[ignore = "requires a CUDA device"\]' || true
4
$ git diff -U0 7de6b818^ 7de6b818 -- crates | grep -c '^+[[:space:]]*#\[ignore' || true
0
$ git diff -U0 de58d3be^ de58d3be -- crates | grep -c '^+[[:space:]]*#\[ignore' || true
5
$ git diff -U0 b5c0e378^ b5c0e378 -- crates | grep -c '^+[[:space:]]*#\[ignore' || true
4
```

出力 (4):

```text
$ git diff --stat 7de6b818^ 7de6b818 -- Cargo.lock deps-approved.toml Cargo.toml crates/core crates/contract/Cargo.toml
$ git diff --stat de58d3be^ de58d3be -- Cargo.lock deps-approved.toml Cargo.toml crates/core crates/contract/Cargo.toml
$ git diff --stat b5c0e378^ b5c0e378 -- Cargo.lock deps-approved.toml Cargo.toml crates/core crates/contract/Cargo.toml
$ make deps-check 2>&1 | tail -1
[deps-check.sh] ok: all dependency requirements are pinned to =x.y.z and match deps-approved.toml
```

出力 (5):

```text
$ git diff -U0 7de6b818^ 7de6b818 -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe || true
0
$ git diff -U0 de58d3be^ de58d3be -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe || true
0
$ git diff -U0 b5c0e378^ b5c0e378 -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe || true
0
$ git show b5c0e378:crates/contract/tests/backend_cuda_unsafe_count.rs | grep -n -A6 -F 'path: "src/backend_cuda.rs"'
13:        path: "src/backend_cuda.rs",
14-        source: include_str!("../src/backend_cuda.rs"),
15-        expected: UnsafeCounts {
16-            block: 8,
17-            func: 1,
18-            ..UnsafeCounts::ZERO
19-        },
```

出力 (6):

```text
$ gh run list -R Fandhe-AI/fandhe-silicon --branch main --event push --commit b5c0e3788c40af9ccceaf7ac871d693e371d56b5 --workflow ci.yml --json databaseId --jq '.[].databaseId'
48925022275
$ gh run view 48925022275 -R Fandhe-AI/fandhe-silicon --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
b5c0e3788c40af9ccceaf7ac871d693e371d56b5
make deny (cargo-deny): success
make verify (fmt + clippy + test): success
make verify + build-profiles (macos-latest): success
```

## 共通の口からの呼び出し（TASK-324）

`destroy_buffer` は、共通の口 `MemoryOps::destroy` の実装（`impl MemoryOps` の `fn destroy`）から呼ばれる。

```sh
git grep -n "fn destroy(&self" -- crates/contract/src/backend_cuda.rs
```

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-324。ポインタのみ）。Metal の所在は [metal-buffer-destroy.md](metal-buffer-destroy.md)。

## 共通の口を通す device の要る試験（TASK-350）

`crates/contract/src/backend_cuda.rs` の module `destroy_in_use_device_tests`（`#[cfg(all(test, feature = "fault-injection", feature = "native-blocking-wait"))]`）に置く。本体を別のスレッドで流して 30 秒で打ち切る。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `destroy_through_the_memory_ops_hands_buffers_back_without_the_pool` | `Device::memory` の `destroy`・`pending_release_count`・`upload`・`download_blocking`、`poll` | 使っていないバッファの破棄は、呼び出しの中で手放した数が 1 増え、解放の保留の数は 0。門で止めたコピーの元の破棄は、完了の前は保留が 1 のまま、完了の後の `poll` で 0 になって手放した数がもう 1 増える。再利用の一覧の件数はどちらでも変わらない。コピー先の読み戻しは元の内容と一致する |

device の要る試験なので `#[ignore = "requires a CUDA device"]` を付けている。

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait --lib destroy_through_the_memory_ops
```

device の無い環境では 1 件が `ignored` と数えられる。
