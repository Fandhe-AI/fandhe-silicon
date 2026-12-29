# GL の模擬の完了の条件の確かめ（TASK-2587）

模擬と照らす道具の説明は [gl-backend-skeleton](gl-backend-skeleton.md) にある。下の節は、その頁から原文のまま移した。

## 完了の条件の確かめ（TASK-2587 の 4/4）

private spec 側の記録に従う（ポインタのみ）。
時点のコミット: `415b260162d914094ce06c855ad3719223272feb`。手元の確かめは、このコミットにこの頁の変更を当てた作業木で流した。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 1/4〜3/4 の squash と PR | `git merge-base --is-ancestor <squash> <時点のコミット>` | `be764fe8`（#22894）・`d32e5e48`（#22903）・`415b2601`（#22914）。どれも終了コード 0 |
| 2 | 表の値がそのまま返る（手元） | 下の `cargo test` の `simulated_values_match_the_table`・`values_pass_through_unchanged` | どちらも ok |
| 3 | 失敗が 1 つずつ効く（手元） | 下の `cargo test` の `each_call_fails_alone`・`simulated_failures_look_like_the_driver_ones` | どちらも ok |
| 4 | 単体試験と `unsafe` の個数の試験（手元） | `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib --test backend_gl_unsafe_count --test common_unsafe_count_samples` | 終了コード 0。`--lib` は 25 passed、`backend_gl_unsafe_count` は 1 passed、`common_unsafe_count_samples` は 16 passed。どれも 0 failed |
| 5 | Windows 向けの clippy（手元） | `cargo clippy -p fandhe-silicon-contract --target x86_64-pc-windows-msvc --all-targets --no-default-features --features backend-gl -- -D warnings` | 終了コード 0 |
| 6 | `make` の各ターゲット（手元） | `check`・`verify`・`build-profiles`・`deny`・`profile-test-count-check`・`public-api-check`・`public-name-check`・`wasm-backend-check`・`darwin-clippy`・`gl-target-check`・`test-gl-target-check` | どれも終了コード 0。`verify` は 8031 passed・0 failed・664 ignored、`build-profiles` は 28208 passed・0 failed・1468 ignored、`gl-target-check` は 10 行が `result=ok`、`test-gl-target-check` は 67 passed・0 failed |
| 7 | 依存・CI・`lib.rs`・`crates/core` の変更 0 | 3 つの squash ごとに `git show --name-only --format= <squash> -- '*.lock' '*.toml' deps-approved.toml .github crates/contract/src/lib.rs crates/core` | どれも出力は空 |
| 8 | main の push の CI | `gh run view 51271700519` と `git merge-base --is-ancestor 415b2601 415b2601` | run `51271700519`（headSha `415b260162d914094ce06c855ad3719223272feb`）は completed / success。祖先の確かめは終了コード 0 |
