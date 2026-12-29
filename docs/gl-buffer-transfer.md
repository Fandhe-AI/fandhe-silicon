# GL の背後実装のバッファの 0 クリアとコピー（TASK-2680）

GL の背後実装が、バッファの 0 クリアとバッファ間のコピーを記録する公開の操作と、投入の中で実行する関数の所在と、模擬で確かめた動きを置く。
対応は TASK-2680（private spec 側の記録に従う。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 記録と実行 | `crates/contract/src/backend_gl/device/transfers.rs` の `GlDevice::record_clear`・`record_copy` が記録し、`run_clear`・`run_copy` が投入の中で実行する。公開の `MemoryOps` の `clear_buffer`・`copy_buffer_to_buffer` が記録の側を呼ぶ | 同ファイル |
| 命令 | `Command` の `ClearBuffer`・`CopyBuffer`（[gl-command-encoder](gl-command-encoder.md)） | `crates/contract/src/backend_gl/encoder.rs` |
| 実行の順 | 投入が、記録した順に実行する（[gl-submit](gl-submit.md)） | `crates/contract/src/backend_gl/device/submission.rs` |

## 動き

試験は `backend_gl::device::transfers::tests`。

| 事実 | 試験 |
| ---- | ---- |
| `clear_buffer` は GL を呼ばずに記録する。照らす順は、ロスト、記録先、device、世代と表と大きさ、用途（`UPLOAD`）、範囲、4 の倍数。長さ 0 は、照らしを通れば何も記録しない | `a_clear_is_checked_when_it_is_recorded` |
| GL の buffer は、device の 0 で埋めた 256 KiB のバッファから分けて写す。束縛する target は、用途が `INDEX` なら `GL_ELEMENT_ARRAY_BUFFER`、ほかは `GL_ARRAY_BUFFER` で、終わりに解く | `a_clear_of_a_gl_buffer_copies_the_zero_buffer_in_chunks_to_its_target` |
| GL の buffer を持たないバッファは、GL を呼ばずに CPU 側のメモリを 0 にする。書くのは `submit` が命令を順に実行するときで、記録のときには書かない | `a_clear_of_a_cpu_buffer_happens_at_the_submission_without_gl` |
| 実行の時点に範囲が表の長さに収まらない命令は、何も書かず、残りの命令は続ける。その投入の待ちは `BackendFailure`（`op` はその操作の名前） | `a_range_that_does_not_fit_fails_only_its_submission_and_writes_nothing`・`a_copy_whose_range_does_not_fit_writes_nothing_and_fails_its_submission` |
| `copy_buffer_to_buffer` は GL を呼ばずに記録する。照らす順は、ロスト、記録先、device、世代と表と大きさ、用途（元は `DOWNLOAD`、先は `UPLOAD`）、範囲、4 の倍数、同じバッファ（区間が重ならなくても断る）。元だけが GL の buffer を持つ組は `Unsupported` | `a_copy_is_checked_when_it_is_recorded` |
| GL の buffer どうしは `glCopyBufferSubData` で写し、終わりに束縛を解く。target は、元と先の用途の target が同じなら写し専用の 2 つ、元が index なら元は写し専用で先は `GL_ELEMENT_ARRAY_BUFFER`、ほかはそれぞれの target | `a_copy_between_gl_buffers_picks_the_targets_from_the_usages` |
| GL の buffer を持たないバッファどうしは、GL を呼ばずに CPU 側のメモリを写す。`submit` が積んだ順に実行するので、後の命令は写した結果を見る | `a_copy_between_cpu_buffers_happens_in_the_recorded_order_without_gl` |
| 元だけが GL の buffer を持たないときは、その命令を実行するときの CPU 側のメモリを `glBufferSubData` で先へ書く。先の投入が書いた内容は、その投入が終わっていなくても含む。先の target は GL の buffer どうしと同じ選び方 | `contents_on_the_cpu_side_reach_a_gl_buffer_at_the_position_of_the_copy`・`a_later_submission_reads_what_an_unfinished_one_wrote_to_the_cpu_side` |
| 記録の後、投入の前に解放したバッファを使う投入は `InvalidArgument` | `a_submission_with_a_released_buffer_is_refused`・`a_submission_with_a_released_copy_operand_is_refused` |
| 投入の番号を付けた後に解放したバッファは、GL の名前も CPU 側のメモリも、完了を確かめるまで残り、確かめた後に消す | `a_buffer_released_while_its_submission_runs_keeps_its_contents`・`a_released_gl_buffer_is_kept_until_its_submission_is_confirmed` |

コマンドは `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl::device::transfers`。

## 完了の条件の確かめ（TASK-2680 の 8/8）

private spec 側の記録に従う（ポインタのみ）。
時点のコミット: `a010a220a09660f6bc0854d0f04df5c2cfc2381b`。手元の確かめは、このコミットの作業木で、Linux で流した。

| 段 | PR | squash |
| -- | -- | ------ |
| 2/8 | #23409 | `8c8c2ae4` |
| 3/8 | #23413 | `3e0c19e4` |
| 4/8 | #23414 | `e8674041` |

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 段の squash が時点のコミットにある | 出力 (1) | 終了コードはどれも 0 |
| (2) | 試験 | 出力 (2) の 3 つの feature の組 | どれも 0 failed |
| (3) | この頁の表の試験 | 「動き」の表の試験の名前を、出力 (2) の 1 つ目の出力と照らす | 14 個がすべて出力にあり、ok |
| (4) | 依存と CI の設定 | 3 つの squash の親との差と、時点のコミットの `make deps-check`（出力 (3)） | 差は無く、終了コード 0 |
| (5) | unsafe | 3 つの squash の親との差の `unsafe` を含む行と、個数の表の `gl.rs` の値（出力 (4)） | 足したのは 4/8 の 4 行だけ。block は 58 から 60、fn は 53 から 55 |
| (6) | 利用者のビルドから届かないこと | 出力 (2) の `build_backends::tests::gl_is_never_enabled` | ok |
| (7) | CI | 時点のコミットの main の push の run（出力 (5)） | success |

出力 (1):

```text
$ for c in 8c8c2ae4 3e0c19e4 e8674041; do git merge-base --is-ancestor $c a010a220a09660f6bc0854d0f04df5c2cfc2381b; echo "$c exit=$?"; done
8c8c2ae4 exit=0
3e0c19e4 exit=0
e8674041 exit=0
```

出力 (2)（`running` と `test result:` の行。`finished in` から後は省く）:

```text
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib --test backend_gl_unsafe_count --test common_unsafe_count_samples
running 547 tests
test result: ok. 547 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
running 16 tests
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl,graphics,native-blocking-wait,sync-request,test-support --lib
running 644 tests
test result: ok. 644 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl,api-validation --lib
running 549 tests
test result: ok. 549 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

出力 (3):

```text
$ for c in 8c8c2ae4 3e0c19e4 e8674041; do echo "== $c"; git diff --stat $c^ $c -- Cargo.lock deps-approved.toml Cargo.toml '*/Cargo.toml' .github; done
== 8c8c2ae4
== 3e0c19e4
== e8674041
$ make deps-check > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (4):

```text
$ for c in 8c8c2ae4 3e0c19e4 e8674041; do echo "$c +$(git diff -U0 $c^ $c -- crates | grep '^+' | grep -v -e '^+++ ' -e 'forbid(unsafe_code)' | grep -c unsafe) -$(git diff -U0 $c^ $c -- crates | grep '^-' | grep -v -e '^--- ' -e 'forbid(unsafe_code)' | grep -c unsafe)"; done
8c8c2ae4 +0 -0
3e0c19e4 +0 -0
e8674041 +4 -0
```

```text
$ git show e8674041^:crates/contract/tests/backend_gl_unsafe_count.rs | grep -B1 -A3 'backend_gl/gl.rs'
    ExpectedFile {
        path: "src/backend_gl/gl.rs",
        source: include_str!("../src/backend_gl/gl.rs"),
        expected: UnsafeCounts {
            block: 58,
            func: 53,
$ git show e8674041:crates/contract/tests/backend_gl_unsafe_count.rs | grep -B1 -A3 'backend_gl/gl.rs'
    ExpectedFile {
        path: "src/backend_gl/gl.rs",
        source: include_str!("../src/backend_gl/gl.rs"),
        expected: UnsafeCounts {
            block: 60,
            func: 55,
```

出力 (5):

```text
$ gh run view 52449613171 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
a010a220a09660f6bc0854d0f04df5c2cfc2381b
make deny (cargo-deny): success
make verify (fmt + clippy + test): success
make verify + build-profiles (macos-latest): success
```

試験は模擬の関数だけを使う。本物の GL の context での結果は、この頁に無い。

## 関連

- [gl-submit](gl-submit.md)
- [gl-command-encoder](gl-command-encoder.md)
- [gl-buffer-create](gl-buffer-create.md)
- [gl-device](gl-device.md)
