# GL の背後実装の用途の遷移（TASK-2685）

GL の背後実装が、バッファとテクスチャの用途の遷移を `glMemoryBarrier` にする所の所在と、模擬で確かめた動きを置く。
対応は TASK-2685（private spec 側の記録に従う。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 用途と旗 | `crates/contract/src/backend_gl/transition.rs`。`#![forbid(unsafe_code)]` で、GL を呼ばない | 同ファイル |
| 命令の記録と実行 | `crates/contract/src/backend_gl/device/transitions.rs` の `GlDevice::record_buffer_transitions`・`record_texture_transitions`・`run_buffer_barrier` | 同ファイル |
| GL の呼び出し | `crates/contract/src/backend_gl/gl.rs` の `Current::memory_barrier`（[gl-device](gl-device.md) の「GL の関数の読み込み」） | 同ファイル |
| 呼ぶ所 | 記録の関数を呼ぶのは試験だけ。公開の投入がこの命令を実行することは無い | `grep -rnE '\.record_(buffer\|texture)_transitions\(' crates/contract/src/backend_gl` |

## 動き

試験は `backend_gl::transition::tests` と `backend_gl::device::transitions::tests`。

| 事実 | 試験 |
| ---- | ---- |
| 読み方の用途どうしと、それに書き方の用途の一部を足した範囲の間には、順序づけが要らない。この用途を返す 2 つの関数を呼ぶのは試験だけで、記録の判定は使わない | `the_ordered_buffer_usages_are_the_inclusive_ones_and_map_write`・`the_ordered_texture_usages_are_the_inclusive_ones_and_the_two_attachment_writes` |
| barrier は、遷移の元が storage への書き込みのときだけ送る | `only_a_transition_from_a_storage_write_needs_a_barrier` |
| 旗は遷移の先の用途で決まる。コピーの用途の旗は、画素の転送に加えて `glCopyBufferSubData`・`glBufferSubData`・`glGetTexImage` などにも効くものを持つ。テクスチャは 1 回の記録の旗を 1 つにまとめる | `each_buffer_usage_has_its_bit_and_target`・`each_texture_usage_has_its_bit` |
| 記録した barrier は、投入の中で、ほかの命令との記録の順のまま送る | `a_recorded_buffer_barrier_is_sent_in_the_submission`・`a_recorded_texture_barrier_is_sent_in_the_submission`・`barriers_keep_their_places_among_the_other_commands` |
| 版で `glMemoryBarrier` を持つ context でも、GL の関数が無ければ、バッファとテクスチャのどちらの barrier の命令を含む投入も、GL へ送らずに `Unsupported` | `a_barrier_without_its_function_is_refused_at_the_submission` |
| バッファは、先の用途が持つ target の全部に束縛してから barrier を 1 回送り、束縛を解く。GL の buffer を持たないバッファは束縛しない | `each_destination_binds_its_target_around_the_barrier`・`several_destination_usages_are_one_barrier_with_every_target`・`a_buffer_without_a_gl_object_gets_the_barrier_without_a_binding` |
| storage への書き込みでない用途からのバッファの遷移は、何も送らない | `a_buffer_transition_from_anything_but_a_storage_write_sends_nothing` |
| `glMemoryBarrier` を持たない版（GL 4.2 未満、GLES 3.1 未満）の context では何も記録しない | `a_context_without_memory_barriers_records_nothing` |
| 1 つでもバッファを断れば何も記録しない。記録の後に解放したバッファを含む投入は `InvalidArgument` | `a_refused_buffer_records_nothing`・`a_buffer_freed_after_the_record_fails_the_submission` |
| 記録中でない記録先は `InvalidArgument`、ロストした device は `DeviceLost`。どちらもバッファの遷移を何も記録しない | `a_closed_record_or_a_lost_device_refuses_a_buffer_transition` |
| テクスチャの barrier はテクスチャを束縛しない。storage への書き込みの遷移の旗だけを 1 回にまとめる | `each_texture_destination_sends_its_bit_without_a_binding`・`the_texture_transitions_of_one_record_are_one_barrier`・`a_texture_transition_from_anything_but_a_storage_write_sends_nothing` |
| テクスチャでも版の扱いは同じ。1 つでも断れば何も記録しない。記録の後に破棄したテクスチャは投入を失敗させない | `a_texture_barrier_follows_the_version_of_the_context`・`a_refused_texture_records_nothing_and_a_destroyed_one_stays_recorded` |
| 記録中でない記録先と、ロストした device の扱いは、テクスチャの遷移でも同じ | `a_closed_record_or_a_lost_device_refuses_a_texture_transition` |

コマンドは `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl`。
本物の GL の context での結果は、この頁に無い。

## 完了の条件の確かめ（TASK-2685 の 6/6）

private spec 側の記録に従う（ポインタのみ）。
時点のコミット: `533382a31517df5397a4ef94b8ea9dd91729d345`。手元の確かめは、このコミットの作業木で、Linux で流した。

| 段 | PR | squash |
| -- | -- | ------ |
| 2/6 | #23433 | `0a8acdff` |
| 3/6 | #23436 | `c9aa674e` |
| 4/6 | #23437 | `a3a74bce` |
| 5/6 | #23440 | `ea343402` |

1/6 の PR は無い。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 段の squash が時点のコミットにある | 出力 (1) | 終了コードはどれも 0 |
| (2) | 試験 | 出力 (2) の 3 つの feature の組 | どれも 0 failed |
| (3) | この頁の表の試験 | 「動き」の表の試験の名前を、出力 (2) の 1 つ目の出力と照らす | 23 個がすべて出力にあり、ok |
| (4) | 依存と CI の設定 | 4 つの squash の親との差と、時点のコミットの `make deps-check`（出力 (3)） | 差は無く、終了コード 0 |
| (5) | unsafe | 4 つの squash の親との差の `unsafe` を含む行と、個数の表の `gl.rs` の値（出力 (4)） | 足したのは 2/6 だけ。block は 64 から 65、fn は 58 から 59 |
| (6) | 呼ぶ所と、利用者のビルドから届かないこと | 出力 (5) と、出力 (2) の `build_backends::tests::gl_is_never_enabled` | 記録の関数を呼ぶのは試験だけ。試験は ok |
| (7) | CI | 時点のコミットの main の push の run（出力 (6)） | success |

出力 (1):

```text
$ for c in 0a8acdff c9aa674e a3a74bce ea343402; do git merge-base --is-ancestor $c 533382a3; echo "$c exit=$?"; done
0a8acdff exit=0
c9aa674e exit=0
a3a74bce exit=0
ea343402 exit=0
```

出力 (2)（`running` と `test result:` の行。`finished in` から後は省く）:

```text
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib --test backend_gl_unsafe_count --test common_unsafe_count_samples
running 624 tests
test result: ok. 624 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
running 16 tests
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl,graphics,native-blocking-wait,sync-request,test-support --lib
running 722 tests
test result: ok. 722 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl,api-validation --lib
running 626 tests
test result: ok. 626 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

出力 (3):

```text
$ for c in 0a8acdff c9aa674e a3a74bce ea343402; do echo "== $c"; git diff --stat $c^ $c -- Cargo.lock deps-approved.toml Cargo.toml '*/Cargo.toml' .github; done
== 0a8acdff
== c9aa674e
== a3a74bce
== ea343402
$ make deps-check > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (4):

```text
$ for c in 0a8acdff c9aa674e a3a74bce ea343402; do echo "$c +$(git diff -U0 $c^ $c -- crates | grep '^+' | grep -v -e '^+++ ' -e 'forbid(unsafe_code)' | grep -c unsafe) -$(git diff -U0 $c^ $c -- crates | grep '^-' | grep -v -e '^--- ' -e 'forbid(unsafe_code)' | grep -c unsafe)"; done
0a8acdff +2 -0
c9aa674e +0 -0
a3a74bce +0 -0
ea343402 +0 -0
```

```text
$ git show 0a8acdff^:crates/contract/tests/backend_gl_unsafe_count.rs | grep -B1 -A3 'backend_gl/gl.rs'
    ExpectedFile {
        path: "src/backend_gl/gl.rs",
        source: include_str!("../src/backend_gl/gl.rs"),
        expected: UnsafeCounts {
            block: 64,
            func: 58,
$ git show 0a8acdff:crates/contract/tests/backend_gl_unsafe_count.rs | grep -B1 -A3 'backend_gl/gl.rs'
    ExpectedFile {
        path: "src/backend_gl/gl.rs",
        source: include_str!("../src/backend_gl/gl.rs"),
        expected: UnsafeCounts {
            block: 65,
            func: 59,
```

出力 (5)（2 つ目は、`transitions.rs` の試験より前の行で呼ぶ所の数）:

```text
$ git grep -nE '\.record_(buffer|texture)_transitions\(' 533382a3 -- crates/contract/src/backend_gl ':!crates/contract/src/backend_gl/device/transitions.rs'; echo "exit=$?"
exit=1
$ git show 533382a3:crates/contract/src/backend_gl/device/transitions.rs | awk '/^#\[cfg\(test\)\]/{exit} {print}' | grep -cE '\.record_(buffer|texture)_transitions\('
0
```

出力 (6):

```text
$ gh run view 52467695123 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
533382a31517df5397a4ef94b8ea9dd91729d345
make deny (cargo-deny): success
make verify (fmt + clippy + test): success
make verify + build-profiles (macos-latest): success
```

試験は模擬の関数だけを使う。本物の GL の context での結果は、この頁に無い。
