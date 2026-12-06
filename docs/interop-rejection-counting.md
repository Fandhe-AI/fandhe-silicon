# 同一 GPU の拒否の後の共有の操作の計数（TASK-753）の所在と本リポの現状

TASK-753 の作業の所在と、本リポの現状の事実を置く。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-753。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 |
| ---- | ---- |
| ファイル | `crates/core/tests/interop_rejection_no_calls.rs` |
| `[[test]]` | `crates/core/Cargo.toml` の `interop_rejection_no_calls`。`required-features = ["ext-interop"]` |
| スタブ | このファイルの中だけにあり、公開 API ではない。`ExternalInterop` の 8 操作を数える |
| device | 触れない。`#[ignore]` なし。どの OS でも流れる |
| 製品のコード | 変えていない。外部依存・unsafe の追加なし |

## 試験（1/3）

| 試験 | 入力 | 照らす値 |
| ---- | ---- | -------- |
| `a_mismatch_rejection_calls_none_of_the_eight_operations` | export 元と取り込み先で `device_uuid` の 1 バイトが違う組を 4 つの入口へ | 4 つとも `DeviceIdentityMismatch { reason: Mismatch }`、8 操作の計数が全部 0 |
| `an_undeterminable_target_rejection_calls_none_of_the_eight_operations` | 取り込み先が `None`（export 元は `Some`） | 4 つとも `Undeterminable`、全部 0 |
| `an_undeterminable_source_rejection_calls_none_of_the_eight_operations` | export 元が `None`（取り込み先は `Some`） | 4 つとも `Undeterminable`、全部 0 |
| `a_match_calls_only_the_import_of_its_own_entry` | 同じ識別子の組を、入口ごとに新しいスタブで 1 つずつ | 自分の取り込みだけが 1 回、ほかの 7 操作は 0 回 |

## 試験（2/3）

スタブは `MemoryOps` の全メソッドも数える（`memory_total()` が呼び出しの合計を返す）。

| 試験 | 入力 | 照らす値 |
| ---- | ---- | -------- |
| `a_rejection_does_not_switch_to_the_copy_path` | 試験（1/3）の拒否の 3 通りを、通りごとに新しいスタブで 4 つの入口へ | 4 つとも拒否の `Err`、8 操作の計数が全部 0、`MemoryOps` の呼び出しの合計が 0 |
| `a_match_does_not_use_the_copy_path` | 同じ識別子の組を 1 つのスタブで 4 つの入口へ | 呼ばれるのは入口ごとの取り込み 1 回だけ、`MemoryOps` の呼び出しの合計が 0 |

## 確かめ方

```bash
cargo test -p fandhe-silicon-core --features ext-interop --test interop_rejection_no_calls
cargo clippy -p fandhe-silicon-core --all-targets --features ext-interop -- -D warnings
```

## 完了の条件の確かめ（3/3）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-753。ポインタのみ）。

時点のコミット: `f9f5bf39`。`docs/spec` の gitlink は `e6a53745ab803d3e0d7f080e21e784122c4cc8e1`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 試験の宣言 | `grep -c '#\[test\]'`、`grep -c '^[[:space:]]*#\[ignore'`（どちらも `crates/core/tests/interop_rejection_no_calls.rs`） | `#[test]` は 6、`#[ignore` は 0 |
| 2 | 試験の名前 | 下の (2) の `git grep` | 下の (2) の出力（6 行） |
| 3 | 型検査 | `cargo clippy -p fandhe-silicon-core --all-targets --features ext-interop -- -D warnings`、`cargo clippy -p fandhe-silicon-core --all-targets --all-features -- -D warnings` | どちらも終了コード 0 |
| 4 | 依存 0・unsafe 0 | `git show --stat --format= 2c12f102 a9b48057 -- Cargo.lock deps-approved.toml crates/core/src crates/contract crates/exec`、`git show --format= 2c12f102 a9b48057 -- crates` の足した行の `unsafe` の数、`make deps-check` | stat は出力なし、`unsafe` は 0、`make deps-check` は終了コード 0 |
| 5 | main の push の CI | `gh run view 47581877772 --json conclusion,headSha,jobs`。`a9b48057` は headSha の祖先 | run の conclusion `success`、headSha `f9f5bf39cebc581e05a7a87d0d0c8a7ebe473442`。`make verify (fmt + clippy + test)`・`make verify + build-profiles (macos-latest)`・`make deny (cargo-deny)` が `success` |

(4) の `2c12f102`・`a9b48057` は、1/3・2/3 のコミット。

(2) の出力（`git grep -n -e "fn a_mismatch_rejection_calls_none_of_the_eight_operations" -e "fn an_undeterminable_target_rejection_calls_none_of_the_eight_operations" -e "fn an_undeterminable_source_rejection_calls_none_of_the_eight_operations" -e "fn a_match_calls_only_the_import_of_its_own_entry" -e "fn a_rejection_does_not_switch_to_the_copy_path" -e "fn a_match_does_not_use_the_copy_path" -- crates/core/tests`）。

```text
crates/core/tests/interop_rejection_no_calls.rs:293:fn a_mismatch_rejection_calls_none_of_the_eight_operations() {
crates/core/tests/interop_rejection_no_calls.rs:305:fn an_undeterminable_target_rejection_calls_none_of_the_eight_operations() {
crates/core/tests/interop_rejection_no_calls.rs:315:fn an_undeterminable_source_rejection_calls_none_of_the_eight_operations() {
crates/core/tests/interop_rejection_no_calls.rs:325:fn a_match_calls_only_the_import_of_its_own_entry() {
crates/core/tests/interop_rejection_no_calls.rs:373:fn a_rejection_does_not_switch_to_the_copy_path() {
crates/core/tests/interop_rejection_no_calls.rs:393:fn a_match_does_not_use_the_copy_path() {
```

(5) の出力（`make verify (fmt + clippy + test)` のログの `interop_rejection_no_calls` の試験の部分）。

```text
running 6 tests
test a_match_calls_only_the_import_of_its_own_entry ... ok
test a_mismatch_rejection_calls_none_of_the_eight_operations ... ok
test a_match_does_not_use_the_copy_path ... ok
test a_rejection_does_not_switch_to_the_copy_path ... ok
test an_undeterminable_source_rejection_calls_none_of_the_eight_operations ... ok
test an_undeterminable_target_rejection_calls_none_of_the_eight_operations ... ok

test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```
