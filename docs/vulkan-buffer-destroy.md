# Vulkan の背後実装のバッファの明示の破棄（TASK-337）の所在と本リポの現状

TASK-337 の作業のうち、Vulkan の背後実装の内部の入口 `destroy_buffer` の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-337。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 入口 | `crates/contract/src/backend_vulkan.rs` の `VulkanDevice::destroy_buffer`。`BufferHandle` を値で受け、戻り値は無い。共通の口（`MemoryOps`）には足さず、この module の試験だけが呼ぶ | `git grep -n "fn destroy_buffer" -- crates/contract/src/backend_vulkan.rs` |
| `free` との違い | `free` は全バイトを 0 にして再利用の一覧へ回す。`destroy_buffer` は 0 埋めも再利用の一覧への回しもせず、`destroy_raw_buffer` で native の資源として手放す | `git grep -n "fn release_entry" -- crates/contract/src/backend_vulkan.rs` |
| 手放しの行き先 | 列挙 `ReleaseTo`（`Pool`・`Native`）を `BufferEntry` の欄 `release_to` に持つ。`allocate` は `Pool` で作り、`destroy_buffer` が `Native` に替える | `git grep -n "ReleaseTo" -- crates/contract/src/backend_vulkan.rs` |
| 表から外す | `free` と共通の `take_issued_buffer`。別 device・表に無い識別子・世代の違うハンドルは何もしない（panic しない）。外せたら解決先の台帳も更新する | `git grep -n "fn take_issued_buffer" -- crates/contract/src/backend_vulkan.rs` |
| 使用中でないとき | 最後に使った投入が無いか `submission_unfinished` が偽なら、呼び出しの中で手放す | `git grep -n "fn plan_release" -- crates/contract/src/backend_vulkan.rs` |
| 使用中のとき | 待たず拒まず、`free` と同じ列 `pending` に積む。既存の回収の点（`retire_finished`）で、最後に使った投入が終わった項目を `release_entry` が行き先どおりに手放す。回収の点は足していない | `git grep -n "release_entry" -- crates/contract/src/backend_vulkan.rs` |
| 完了を観測していない投入 | 判定は `submission_unfinished`（`Submissions::is_unfinished`）だけ。真の間は手放さず列に残る | 同上 |
| 件数 | `pending_release_count` は、`free` と `destroy_buffer` が遅らせたバッファ（`pending.len()`）に、解放を遅らせた描画先（feature `graphics`）を足した数（`pending_releases()`） | `git grep -n "fn pending_release_count" -- crates/contract/src/backend_vulkan.rs` |

## 試験（device に触らない）

`crates/contract/src/backend_vulkan.rs` の module `copy_clear_tests`。

| 試験 | 照らす値 |
| ---- | -------- |
| `plan_release_decides_now_or_after_from_the_last_submission` | 投入が無ければ判定を呼ばず `Now`。終わっていれば `Now`、終わっていなければ `After(通し番号)` |
| `pending_releases_keep_order_and_release_to` | 行き先の違う項目を積んでも、`take_finished` が積んだ順と各項目の `release_to` を保つ |
| `pending_len_counts_entries_from_both_paths` | 行き先が `Pool` の項目と `Native` の項目を同じ列で数える |
| `take_issued_buffer_ignores_foreign_unknown_and_stale_handles` | 別 device・表に無い識別子・世代違いは `None` で表が変わらず、正しいハンドルは `Some` で表から外れる |

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib -- plan_release pending_ take_issued
cargo test -p fandhe-silicon-contract --test backend_vulkan_unsafe_count
```

## 試験（device の要る）

`crates/contract/src/backend_vulkan.rs` の module `buffer_destroy_device_tests`。どの試験も `#[ignore = "requires a Vulkan device"]` 付きで、本体を別のスレッドで流して 30 秒で打ち切る。
束縛を使う dispatch の試験は置いていない（Vulkan の `dispatch_ex` は `unsupported` を返す）。

| 試験 | 照らす値 |
| ---- | -------- |
| `destroying_an_unused_buffer_releases_it_without_the_reuse_pool` | 使っていないバッファの破棄の後、解放の保留の数は `Some(0)`・再利用の一覧の長さは 0・表の件数は 0。同じ手順の `free` は一覧の長さが 1 になる |
| `destroying_foreign_unknown_or_stale_handles_is_ignored` | 識別子 0・`u64::MAX`・破棄済み・世代違い・別の device の識別子のハンドルの破棄は何も変えず、自分のバッファは表に残って `upload` が通り、後で破棄できる。2 つの device の同じ識別子のバッファは、一方の device の破棄でもう一方が外れない |
| `a_destroyed_buffer_is_rejected_by_later_records_and_submissions` | 破棄したバッファを使うコピーの記録は `InvalidArgument("unknown buffer handle")`。記録の後に元を破棄したコピーの投入は `InvalidArgument` で、投入済みの表の件数は変わらず、次の投入の通し番号は 1 進む |
| `destroying_after_a_simulated_loss_removes_the_buffer_once`（feature `fault-injection`） | 模擬のロストの後の破棄は panic せず表の件数が 0 になる。同じ写しの 2 回目の破棄でも 0 のままで、再利用の一覧の長さは 0 |

一覧の確かめ方（device は要らない）:

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection --lib buffer_destroy_device_tests -- --list --ignored
```

## 試験（使用中のバッファの破棄・device の要る）

同じ module `buffer_destroy_device_tests` の中で、feature `fault-injection` と `native-blocking-wait` の下にある。どの試験も `#[ignore = "requires a Vulkan device"]` 付きで、30 秒で打ち切る。
行き先が `Native` の項目を `release_entry` が native の資源として手放した回数を数える欄 `native_destroy_calls` は、試験のビルドだけにある（製品のビルドには存在しない）。
回収の点を 1 回通す呼び出しには、期限つきの `wait_blocking` を使う。

| 試験 | 照らす値 |
| ---- | -------- |
| `destroying_a_source_of_a_gated_copy_waits_for_completion_and_keeps_the_copy` | 門で止めたコピーの元を破棄した直後は、解放の保留の数が `Some(1)`・投入済みの表の件数が 1・`poll` が `Pending`・手放しの回数が 0。門を開けただけでも変わらない。`wait_blocking` が `Ok` を返した後は、解放の保留の数が `Some(0)`・表の件数が 0・手放しの回数が 1・再利用の一覧の長さが 0。コピー先の読み戻しは元の内容と一致する |
| `destroying_a_buffer_keeps_it_while_a_timed_wait_returns_timeout` | 門を開けずに期限つきの `wait_blocking` が `Timeout` を返した後も、解放の保留の数が `Some(1)`・手放しの回数が 0・表の件数が 1・`poll` が `Pending`。門を開けて完了を待つと、解放の保留の数が `Some(0)`・手放しの回数が 1・表の件数が 0 |
| `free_returns_a_used_buffer_to_the_reuse_pool_but_destroy_does_not` | 使用中でなくなったバッファは、`free` で再利用の一覧の長さが 1 になり、破棄では増えず手放しの回数が 1 になる。使用中に呼んだ `free` と破棄は、合わせて解放の保留の数が `Some(2)`。完了の後は解放の保留の数が `Some(0)`・一覧の長さが 2（`free` の分）・手放しの回数が 2（破棄の分） |

一覧の確かめ方（device は要らない）:

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,native-blocking-wait --lib buffer_destroy_device_tests -- --list --ignored
```

## 確かめ方と出力の読み方

device に触らない試験（上の表の 4 本）は、次の 2 つで流す。

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib -- plan_release pending_ take_issued
cargo test -p fandhe-silicon-contract --test backend_vulkan_unsafe_count
```

- 1 つ目の出力では、表の 4 本が `test backend_vulkan::copy_clear_tests::<名前> ... ok` の行で出る。末尾の `test result: ok.` の行で失敗の数が 0 であることを見る。フィルタに当たるほかの試験の行も同じ形で並ぶ
- 2 つ目の出力は、`test result: ok.` の行を見る
- device の要る試験は、`--ignored` を付けない限り `... ignored, requires a Vulkan device` の行で出て、流れない

## device の要る試験の流し方

試験の名前は、上の「試験（device の要る）」と「試験（使用中のバッファの破棄・device の要る）」の表にある。

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,native-blocking-wait --lib backend_vulkan::buffer_destroy_device_tests -- --ignored
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,native-blocking-wait --lib backend_vulkan::buffer_destroy_device_tests::destroying_a_source_of_a_gated_copy_waits_for_completion_and_keeps_the_copy -- --ignored --exact
```

- 2 つ目は 1 本だけ流す形で、`--exact` を付けるときは完全なパスを渡す
- feature `fault-injection` を外すと、模擬のロストの 1 本と使用中の 3 本がビルドされない
- feature `native-blocking-wait` を外すと、使用中の 3 本がビルドされない

## 完了の条件の確かめ（4/4）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-337。ポインタのみ）。

時点のコミット: `dcb88c0e`。`docs/spec` の gitlink は `c668517fef0b495bb417db26c37e8dff1aaa0556`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の名前 | `git grep -n "fn <名前>(" dcb88c0e -- crates` を 11 本で 1 つずつ引く | 出力 (1) |
| (2) | 入口と module の所在 | `git grep -n` で 2 つの module・`destroy_buffer`・`pending_release_count` を引く | 出力 (2) |
| (3) | 共通の口 | `MemoryOps` の定義に `destroy` が無いことと、1/4 から 3/4 の間の `crates/core` の差が無いこと | 出力 (3) |
| (4) | 依存 | 1/4 から 3/4 の間の依存の定義の差と `make deps-check` の終了コード | 出力 (4) |
| (5) | unsafe | 1/4・2/4・3/4 の squash ごとの `unsafe` を含む差の行数と、個数の試験 | 出力 (5) |
| (6) | CI | 3/4 の squash を祖先に持つ main の push の run | 出力 (6) |

1/4・2/4・3/4 の squash は `55088003`・`0b4724bf`・`59c3092c`（各段の Issue を閉じた PR の merge commit）。3/4 の squash の push の run は後の push で `cancelled` になったため、(6) は 3/4 の squash を祖先に持つ後の push の run を使う。(4)・(5) の `make deps-check` と個数の試験は作業木で流し、作業木の `backend_vulkan.rs` は `dcb88c0e` と同じ内容である。

出力 (1):

```text
$ git grep -n "fn plan_release_decides_now_or_after_from_the_last_submission(" dcb88c0e -- crates
dcb88c0e:crates/contract/src/backend_vulkan.rs:7966:    fn plan_release_decides_now_or_after_from_the_last_submission() {
$ git grep -n "fn pending_releases_keep_order_and_release_to(" dcb88c0e -- crates
dcb88c0e:crates/contract/src/backend_vulkan.rs:7985:    fn pending_releases_keep_order_and_release_to() {
$ git grep -n "fn pending_len_counts_entries_from_both_paths(" dcb88c0e -- crates
dcb88c0e:crates/contract/src/backend_vulkan.rs:8005:    fn pending_len_counts_entries_from_both_paths() {
$ git grep -n "fn take_issued_buffer_ignores_foreign_unknown_and_stale_handles(" dcb88c0e -- crates
dcb88c0e:crates/contract/src/backend_vulkan.rs:8014:    fn take_issued_buffer_ignores_foreign_unknown_and_stale_handles() {
$ git grep -n "fn destroying_an_unused_buffer_releases_it_without_the_reuse_pool(" dcb88c0e -- crates
dcb88c0e:crates/contract/src/backend_vulkan.rs:10465:    fn destroying_an_unused_buffer_releases_it_without_the_reuse_pool() {
$ git grep -n "fn destroying_foreign_unknown_or_stale_handles_is_ignored(" dcb88c0e -- crates
dcb88c0e:crates/contract/src/backend_vulkan.rs:10485:    fn destroying_foreign_unknown_or_stale_handles_is_ignored() {
$ git grep -n "fn a_destroyed_buffer_is_rejected_by_later_records_and_submissions(" dcb88c0e -- crates
dcb88c0e:crates/contract/src/backend_vulkan.rs:10547:    fn a_destroyed_buffer_is_rejected_by_later_records_and_submissions() {
$ git grep -n "fn destroying_after_a_simulated_loss_removes_the_buffer_once(" dcb88c0e -- crates
dcb88c0e:crates/contract/src/backend_vulkan.rs:10587:    fn destroying_after_a_simulated_loss_removes_the_buffer_once() {
$ git grep -n "fn destroying_a_source_of_a_gated_copy_waits_for_completion_and_keeps_the_copy(" dcb88c0e -- crates
dcb88c0e:crates/contract/src/backend_vulkan.rs:10653:    fn destroying_a_source_of_a_gated_copy_waits_for_completion_and_keeps_the_copy() {
$ git grep -n "fn destroying_a_buffer_keeps_it_while_a_timed_wait_returns_timeout(" dcb88c0e -- crates
dcb88c0e:crates/contract/src/backend_vulkan.rs:10691:    fn destroying_a_buffer_keeps_it_while_a_timed_wait_returns_timeout() {
$ git grep -n "fn free_returns_a_used_buffer_to_the_reuse_pool_but_destroy_does_not(" dcb88c0e -- crates
dcb88c0e:crates/contract/src/backend_vulkan.rs:10720:    fn free_returns_a_used_buffer_to_the_reuse_pool_but_destroy_does_not() {
```

出力 (2):

```text
$ git grep -n -e '^mod copy_clear_tests' -e '^mod buffer_destroy_device_tests' -e 'fn destroy_buffer(' -e 'fn pending_release_count(' dcb88c0e -- crates/contract/src/backend_vulkan.rs
dcb88c0e:crates/contract/src/backend_vulkan.rs:3937:    fn pending_release_count(&self) -> Option<u64> {
dcb88c0e:crates/contract/src/backend_vulkan.rs:3949:    fn destroy_buffer(&self, buffer: BufferHandle) {
dcb88c0e:crates/contract/src/backend_vulkan.rs:7534:mod copy_clear_tests {
dcb88c0e:crates/contract/src/backend_vulkan.rs:10351:mod buffer_destroy_device_tests {
```

出力 (3):

```text
$ git grep -n 'fn destroy(' dcb88c0e -- crates/core/src/memory/ops.rs
$ git diff --stat 55088003^ 59c3092c -- crates/core
```

出力 (4):

```text
$ git diff --stat 55088003^ 59c3092c -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml
$ make deps-check > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (5):

```text
$ for s in 55088003 0b4724bf 59c3092c; do git diff -U0 $s^ $s -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe; done
0
0
0
$ cargo test -p fandhe-silicon-contract --test backend_vulkan_unsafe_count 2>&1 | grep -oE '^test result: ok\.'
test result: ok.
```

出力 (6):

```text
$ gh run list --branch main --event push --commit 59c3092cf8302e9ae074ce4809b72488dccc05f3 --workflow ci.yml --json databaseId,conclusion --jq '.[]|"\(.databaseId) \(.conclusion)"'
48912021306 cancelled
$ git merge-base --is-ancestor 59c3092c dcb88c0e; echo "exit=$?"
exit=0
$ gh run view 48913287927 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
dcb88c0e08e26744755443bc7b2e80e55b275650
make deny (cargo-deny): success
make verify (fmt + clippy + test): success
make verify + build-profiles (macos-latest): success
$ gh run view --job 150436798416 --log | grep -oE 'buffer_destroy_device_tests::[a-z_0-9]+ \.\.\. ignored, requires a Vulkan device' | sort -u
buffer_destroy_device_tests::a_destroyed_buffer_is_rejected_by_later_records_and_submissions ... ignored, requires a Vulkan device
buffer_destroy_device_tests::destroying_a_buffer_keeps_it_while_a_timed_wait_returns_timeout ... ignored, requires a Vulkan device
buffer_destroy_device_tests::destroying_a_source_of_a_gated_copy_waits_for_completion_and_keeps_the_copy ... ignored, requires a Vulkan device
buffer_destroy_device_tests::destroying_after_a_simulated_loss_removes_the_buffer_once ... ignored, requires a Vulkan device
buffer_destroy_device_tests::destroying_an_unused_buffer_releases_it_without_the_reuse_pool ... ignored, requires a Vulkan device
buffer_destroy_device_tests::destroying_foreign_unknown_or_stale_handles_is_ignored ... ignored, requires a Vulkan device
buffer_destroy_device_tests::free_returns_a_used_buffer_to_the_reuse_pool_but_destroy_does_not ... ignored, requires a Vulkan device
```

## 段

| 段 | 題 | Issue |
| -- | -- | ----- |
| 1/4 | バッファの明示の破棄の内部の入口を実装する | #13875 |
| 2/4 | 破棄したバッファの扱いの device の要る試験を足す | #13876 |
| 3/4 | 使用中のバッファの破棄と `free` との違いの device の要る試験を足す | #13877 |
| 4/4 | 完了の条件の確かめ | #13878 |

## 共通の口からの呼び出し（TASK-324）

`destroy_buffer` は、共通の口 `MemoryOps::destroy` の実装（`impl MemoryOps` の `fn destroy`）から呼ばれる。上の節の「共通の口には足さず」の行は、`destroy_buffer` を呼ぶ入口が `MemoryOps` に無かった時点の記述である。

```sh
git grep -n "fn destroy(&self" -- crates/contract/src/backend_vulkan.rs
```

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-324。ポインタのみ）。Metal の所在は [metal-buffer-destroy.md](metal-buffer-destroy.md)。

## 今の値の補い（base fd09a0cd）

上の節の値のうち、TASK-791 で変わったもの。上の節の行は作成時の記録のまま書き換えず、現行の値はこの節だけに書く。所在の詳細は [vulkan-dispatch-record](vulkan-dispatch-record.md)。

| 節と値 | 今の値 | 確かめ方 |
| ------ | ------ | -------- |
| 「試験（device の要る）」の、Vulkan の `dispatch_ex` が `unsupported` を返すという文 | 契約の crate の単体試験のビルドの `dispatch_ex` は記録先に積む。ほかのビルドは `Unsupported`。束縛を使う dispatch の試験は `compute.rs` の `mod dispatch_device_tests` にあり、使用中のバッファの `free` は `buffers_freed_while_a_dispatch_is_running_are_kept_until_it_finishes` が扱う | `grep -n 'fn buffers_freed_while_a_dispatch_is_running' crates/contract/src/backend_vulkan/compute.rs` |
