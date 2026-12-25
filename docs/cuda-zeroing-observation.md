# CUDA のゼロ化の完了待ちの数を読む試験（TASK-563）の所在と本リポの現状

TASK-563 の作業のうち、CUDA の背後実装で 0 埋めの投入をくり返す間に、解放の保留の数・投入済みの表の件数・ゼロ化の完了を待つバッファの数を読んで最大値を出す試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-563。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

どれも `crates/contract/src/backend_cuda.rs` の module `release_backlog_device_tests`（`#[cfg(all(test, feature = "fault-injection"))]`）にある。解放の保留の数・投入済みの表の件数の試験は [cuda-release-backlog](cuda-release-backlog.md) にある。

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| `held` | `pending_release_count` が `Some(n)` なら `n`、`None` なら失敗とする補助の関数 | `git grep -n "fn held" -- crates/contract/src/backend_cuda.rs` |
| `submitted` | 投入済みの表の件数を `u64` で返す補助の関数 | `git grep -n "fn submitted" -- crates/contract/src/backend_cuda.rs` |
| `zeroing` | 再利用の一覧でゼロ化の完了を待つバッファの数を返す補助の関数 | `git grep -n "fn zeroing" -- crates/contract/src/backend_cuda.rs` |
| `RoundSample` | 3 つの件数を持つ 1 回の標本。`new` と `total` がある | `git grep -n "struct RoundSample" -- crates/contract/src/backend_cuda.rs` |
| `Maxima` | 標本をためて各件数の最大値などを持つ型。`record` と `line` がある | `git grep -n "struct Maxima" -- crates/contract/src/backend_cuda.rs` |
| device に触らない試験 5 本 | `maxima_keep_the_largest_value_of_each_count`・`the_line_shows_each_non_zero_field_in_its_place`・`total_is_the_sum_of_the_table_count_and_the_zeroing_count`・`zeroing_samples_count_only_non_zero_zeroing`・`the_line_has_the_fixed_shape` | `git grep -n "fn maxima_keep\|fn the_line_\|fn total_is\|fn zeroing_samples" -- crates/contract/src/backend_cuda.rs` |
| device の要る試験 1 本 | `zeroing_is_read_at_two_points_over_ten_thousand_rounds` | `git grep -n "fn zeroing_is_read_at_two_points" -- crates/contract/src/backend_cuda.rs` |
| event に聞く補助と試験 2 本 | 下の「event に終わったかを聞く試験」 | `git grep -n "fn submission_answers\|fn zeroing_answers\|struct AnswerMaxima\|fn the_answer_line\|fn unfinished_work_is_asked" -- crates/contract/src/backend_cuda.rs` |

## 数える量

| 量 | 数える場所 |
| -- | ---------- |
| 解放の保留の数 | `held`（`pending_release_count`） |
| 投入済みの表の件数 | `submitted`（`lock_submissions().pending.len()`） |
| ゼロ化の完了を待つバッファの数 | `zeroing`（`d.lock().pool.zeroing.len()`） |
| 合計 | `RoundSample::total`。投入済みの表の件数とゼロ化の完了を待つ数の和で、あふれたら `u64::MAX` |

- 合計は GPU が完了していない作業の個数そのものではない。投入済みの表は先頭から決着したものを外す（`Submissions::reclaim`。`observe_completions` などから呼ばれる）ので、完了していても回収の前の投入は表に残りうる
- 1 つの標本は `held`、`submitted`、`zeroing` の順に呼び、錠を別々に取る。3 つは同じ時点の値ではない

## 数える点

1 回の中に標本は 2 つある。10,000 回で 20,000 標本（出力の `samples=` の値）になる。

| 点 | 位置 |
| -- | ---- |
| 1 つ目 | `submit_clear` の直後（`free` の前） |
| 2 つ目 | `free` の直後 |

上限 9 を照らすのは、2 つ目の点の `held` と `submitted` だけ。`zeroing` には上限も最後の値も照らさない。

## 出力の行

くり返しの後に、`Maxima::line` の 1 行を標準出力に出す。

```text
max_pending_release_count=<数> max_submissions=<数> max_zeroing=<数> max_total=<数> zeroing_samples=<数> samples=<数>
```

全部の印を `poll` で `Complete` まで待ち、最後の印にもう 1 回 `poll` を呼んだ後に、次の 1 行を出す。

```text
final_zeroing=<数>
```

その後 `pending_release_count` が `Some(0)`、投入済みの表の件数が 0 であることを照らす。`final_zeroing` の値は照らさない。

## device に触らない試験

| 試験 | 入力 | 照らす値 |
| ---- | ---- | -------- |
| `maxima_keep_the_largest_value_of_each_count` | 標本 (1,2,0)・(3,1,5)・(0,0,2) | 各件数の最大は 3・2・5、合計の最大は 6 |
| `the_line_shows_each_non_zero_field_in_its_place` | 同じ 3 標本 | 1 行は `max_pending_release_count=3 max_submissions=2 max_zeroing=5 max_total=6 zeroing_samples=2 samples=3` |
| `total_is_the_sum_of_the_table_count_and_the_zeroing_count` | (1,2,3)・(0,`u64::MAX`,1) | 合計は 5 と `u64::MAX` |
| `zeroing_samples_count_only_non_zero_zeroing` | `zeroing` が 0・0・4・1 の 4 標本 | `zeroing_samples=2`・`samples=4` |
| `the_line_has_the_fixed_shape` | 標本なし | 全部 0 の固定の 1 行 |

## device の要る試験

| 項目 | 値 |
| ---- | -- |
| 試験 | `zeroing_is_read_at_two_points_over_ten_thousand_rounds` |
| `#[ignore]` | `requires a CUDA device` |
| 上限 | 全体 130 秒。各回の初めに 120 秒を照らす |
| 回数・窓 | 10,000 回・未完了の投入を 8 件まで |

各回は、窓に印が 8 つあればいちばん古い印を `poll` で `Complete` まで待ち、確保・0 埋めの投入の後に 1 つ目の点で標本を取り、`free` の後に 2 つ目の点で標本を取る。

## event に終わったかを聞く試験

`unfinished_work_is_asked_after_each_free_over_ten_thousand_rounds`（`#[ignore = "requires a CUDA device"]`）。くり返しの回数・窓・上限は上の試験と同じ。標本は各回の `free` の直後の 1 つで、10,000 回で 10,000 標本になる。

| 順 | すること | 関数 |
| -- | -------- | ---- |
| 1 | 解放の保留の数を読む | `held` |
| 2 | 投入済みの表の 1 件ずつに、終わったかを聞く | `submission_answers` |
| 3 | ゼロ化の完了を待つ列の 1 件ずつに、終わったかを聞く | `zeroing_answers` |

- 聞くのは `event_state`（event を待たずに問い合わせる関数）。表と列は変えず、stream に何も積まない。問合せが失敗したら試験は失敗する
- 3 つは 1 つのスレッドで順に行う

くり返しの後に、`AnswerMaxima::line` の 1 行を標準出力に出す。どの値も照らさない。

```text
max_excess=<整数> excess_rounds=<数> max_unfinished_submissions=<数> submissions_over_held_rounds=<数> max_unfinished_zeroing=<数> unfinished_zeroing_rounds=<数> max_finished_zeroing=<数> rounds=<数>
```

| 欄 | 値 |
| -- | -- |
| `max_excess` | 終わっていない投入とゼロ化の件数の和から、解放の保留の数を引いた値の最大。負にもなる |
| `excess_rounds` | 上の値が正だった回の数 |
| `max_unfinished_submissions` | 終わっていない投入の件数の最大 |
| `submissions_over_held_rounds` | 終わっていない投入の件数だけで、解放の保留の数を超えた回の数 |
| `max_unfinished_zeroing` | 終わっていないゼロ化の件数の最大 |
| `unfinished_zeroing_rounds` | 終わっていないゼロ化が 1 件以上あった回の数 |
| `max_finished_zeroing` | 終わったと答えたが列にあるゼロ化の件数の最大 |
| `rounds` | 回の数 |

device に触らない試験 `the_answer_line_shows_the_excess_over_the_held_count` は、答えの数え方と、5 回分の値をためた後の 1 行を照らす。

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --lib release_backlog_device_tests
```

6 本が通り、5 件が `ignored` と数えられる（module 全体の数。device の要る試験の 2 本を含む）。device の要る試験を流すコマンドは次のとおり。

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --lib release_backlog_device_tests::zeroing_is_read_at_two_points_over_ten_thousand_rounds -- --ignored --nocapture
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --lib release_backlog_device_tests::unfinished_work_is_asked_after_each_free_over_ten_thousand_rounds -- --ignored --nocapture
```

## 完了の条件の確かめ（4/4）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-563。ポインタのみ）。

時点のコミット: `82d6a5b0`。`docs/spec` の gitlink は `c4ee3ed818c59c8c453ffd15c8642bbc4910c2cb`。

1/4・2/4・3/4 の squash は、それぞれ `01b2e9c7`・`a4374dbe`・`dd27fc19`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言の数 | module `release_backlog_device_tests` の行頭の `#[test]`・`#[ignore` を module の終わりまでで `grep -c` で数える | 下の出力 (1) |
| (2) | 補助と試験の宣言 | 補助の型・関数と 6 本の試験を `git grep -n` で 1 つずつ引く。module の中の関数は module を切り出した出力に `grep -n` を当てる | 下の出力 (2) |
| (3) | 足した宣言の数 | 1/4・2/4 の squash の差分の `+` 行の `#[test]`・`#[ignore`・補助の宣言を数える | 下の出力 (3) |
| (4) | device に触らない試験 | `--lib release_backlog_device_tests` を流す | 下の出力 (4) |
| (5) | 依存の差 | 3 つの squash のそれぞれの `Cargo.lock`・`deps-approved.toml`・`Cargo.toml` の差分 | 下の出力 (5) |
| (6) | unsafe の差 | 3 つの squash のそれぞれの差分の `+`・`-` 行の `unsafe` を数える | 下の出力 (6) |
| (7) | CI | `dd27fc19` を祖先に持つ main の push の run のジョブの conclusion と headSha、`verify` のログの `ignored` の行 | 下の出力 (7) |

出力 (1):

```text
$ awk '/^mod release_backlog_device_tests \{$/{f=1} f{print} f&&/^}$/{exit}' crates/contract/src/backend_cuda.rs | grep -c '^[[:space:]]*#\[test\]'
9
$ awk '/^mod release_backlog_device_tests \{$/{f=1} f{print} f&&/^}$/{exit}' crates/contract/src/backend_cuda.rs | grep -c '^[[:space:]]*#\[ignore'
4
```

出力 (2):

```text
$ git grep -n "fn submitted(d" -- crates
crates/contract/src/backend_cuda.rs:12956:    fn submitted(d: &CudaDevice) -> u64 {
crates/contract/src/backend_vulkan.rs:9180:    fn submitted(d: &VulkanDevice) -> u64 {
$ git grep -n "fn zeroing(d" -- crates
crates/contract/src/backend_cuda.rs:12961:    fn zeroing(d: &CudaDevice) -> usize {
$ git grep -n "struct RoundSample" -- crates
crates/contract/src/backend_cuda.rs:12967:    struct RoundSample {
$ git grep -n "struct Maxima" -- crates
crates/contract/src/backend_cuda.rs:12991:    struct Maxima {
$ (module の中の行) grep -n -E 'fn held\(|fn new\(|fn total\(|fn record\(|fn line\(|^    impl '
66:    fn held(d: &CudaDevice) -> u64 {
91:    impl RoundSample {
93:        fn new(held: u64, submitted: u64, zeroing: usize) -> Self {
102:        fn total(&self) -> u64 {
118:    impl Maxima {
120:        fn record(&mut self, s: RoundSample) {
132:        fn line(&self) -> String {
$ git grep -n "fn maxima_keep_the_largest_value_of_each_count" -- crates
crates/contract/src/backend_cuda.rs:13233:    fn maxima_keep_the_largest_value_of_each_count() {
$ git grep -n "fn the_line_shows_each_non_zero_field_in_its_place" -- crates
crates/contract/src/backend_cuda.rs:13246:    fn the_line_shows_each_non_zero_field_in_its_place() {
$ git grep -n "fn total_is_the_sum_of_the_table_count_and_the_zeroing_count" -- crates
crates/contract/src/backend_cuda.rs:13260:    fn total_is_the_sum_of_the_table_count_and_the_zeroing_count() {
$ git grep -n "fn zeroing_samples_count_only_non_zero_zeroing" -- crates
crates/contract/src/backend_cuda.rs:13268:    fn zeroing_samples_count_only_non_zero_zeroing() {
$ git grep -n "fn the_line_has_the_fixed_shape" -- crates
crates/contract/src/backend_cuda.rs:13280:    fn the_line_has_the_fixed_shape() {
$ git grep -n "fn zeroing_is_read_at_two_points_over_ten_thousand_rounds" -- crates
crates/contract/src/backend_cuda.rs:13294:    fn zeroing_is_read_at_two_points_over_ten_thousand_rounds() {
```

出力 (3):

```text
$ git diff -U0 01b2e9c7^..01b2e9c7 -- crates | grep -c '^+[[:space:]]*#\[test\]'
5
$ git diff -U0 01b2e9c7^..01b2e9c7 -- crates | grep -c '^+[[:space:]]*#\[ignore'
0
$ git diff -U0 a4374dbe^..a4374dbe -- crates | grep -c '^+[[:space:]]*#\[test\]'
1
$ git diff -U0 a4374dbe^..a4374dbe -- crates | grep -c '^+[[:space:]]*#\[ignore'
1
$ git diff -U0 01b2e9c7^..01b2e9c7 -- crates | grep -E '^\+[[:space:]]*(fn|struct|impl) '
+    struct RoundSample {
+    impl RoundSample {
+        fn new(held: u64, submitted: u64, zeroing: usize) -> Self {
+        fn total(&self) -> u64 {
+    struct Maxima {
+    impl Maxima {
+        fn record(&mut self, s: RoundSample) {
+        fn line(&self) -> String {
+    fn maxima_keep_the_largest_value_of_each_count() {
+    fn the_line_shows_each_non_zero_field_in_its_place() {
+    fn total_is_the_sum_of_the_table_count_and_the_zeroing_count() {
+    fn zeroing_samples_count_only_non_zero_zeroing() {
+    fn the_line_has_the_fixed_shape() {
```

出力 (4):

```text
$ cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --lib release_backlog_device_tests
running 9 tests
test result: ok. 5 passed; 0 failed; 4 ignored; 0 measured; 385 filtered out; finished in 0.00s
```

出力 (5):

```text
$ git diff --stat 01b2e9c7^..01b2e9c7 -- Cargo.lock deps-approved.toml Cargo.toml '**/Cargo.toml'
$ git diff --stat a4374dbe^..a4374dbe -- Cargo.lock deps-approved.toml Cargo.toml '**/Cargo.toml'
$ git diff --stat dd27fc19^..dd27fc19 -- Cargo.lock deps-approved.toml Cargo.toml '**/Cargo.toml'
```

出力 (6):

```text
$ git diff -U0 01b2e9c7^..01b2e9c7 | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe
0
$ git diff -U0 a4374dbe^..a4374dbe | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe
0
$ git diff -U0 dd27fc19^..dd27fc19 | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe
0
```

出力 (7):

```text
$ gh run view 48447760961 --json conclusion,headSha,jobs --jq '"\(.conclusion) \(.headSha)", (.jobs[]|select(.name|test("verify|deny"))|"\(.name) \(.conclusion)")'
success dd27fc194b1a61ba73c056d9c87fbb8c665b35ea
make verify (fmt + clippy + test) success
make deny (cargo-deny) success
make verify + build-profiles (macos-latest) success
$ git merge-base --is-ancestor dd27fc19 dd27fc194b1a61ba73c056d9c87fbb8c665b35ea && echo yes
yes
$ gh run view 48447760961 --job 148815862582 --log | grep -oE 'test backend_cuda::release_backlog_device_tests::zeroing_is_read_at_two_points_over_ten_thousand_rounds \.\.\. ignored, requires a CUDA device' | sort | uniq -c
      2 test backend_cuda::release_backlog_device_tests::zeroing_is_read_at_two_points_over_ten_thousand_rounds ... ignored, requires a CUDA device
```
