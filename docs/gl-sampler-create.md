# GL の背後実装のサンプラーの作成（TASK-2653）

GL の背後実装が、サンプラーの値を GL の番号へ写す関数と、device の内側でサンプラーを作って破棄する関数の所在と、模擬で確かめた動きを置く。
対応は TASK-2653（private spec 側の記録に従う。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 写す関数 | `crates/contract/src/backend_gl/sampler.rs` の `settings`。`#![forbid(unsafe_code)]` で、GL を呼ばない | 同ファイル |
| GL の呼び出し | `crates/contract/src/backend_gl/gl.rs` の `Current::create_sampler`・`set_sampler`・`delete_sampler`（[gl-backend-skeleton](gl-backend-skeleton.md)） | 同ファイル |
| 作成と破棄 | `crates/contract/src/backend_gl/device/samplers.rs` の `GlDevice::create_sampler`・`destroy_sampler` | 同ファイル |
| 呼ぶ所 | `GlDevice` の作成と破棄を呼ぶのは試験だけ。`Device::textures()` を持つ GL の device は無い | `grep -rnE '\.(create\|destroy)_sampler\(' crates/contract/src/backend_gl`（`gl.` で呼ぶ行は `Current` の関数）と `the_device_offers_no_texture_operations` |
| 前提 | `check_sampler_descriptor` が返した値を受ける（[sampler-types](sampler-types.md)） | `settings` と `create_sampler` の署名 |

## 値の写し

試験は `backend_gl::sampler::tests`。

| 項目 | 事実 | 試験 |
| ---- | ---- | ---- |
| filter とアドレスモードと LOD の範囲 | どのサンプラーにも設定する。縮小側は mip の filter と組にする | `a_default_sampler_sets_only_filters_wraps_and_the_lod_range`・`the_min_filter_combines_with_the_mipmap_filter`・`each_axis_keeps_its_address_mode`・`the_lod_range_is_passed_unchanged` |
| 境界色 | `ClampToBorder` の軸があるときだけ設定する。小数 4 つで渡す | `a_border_axis_sets_the_border_color` |
| 異方性 | 1 より大きいときだけ設定する | `anisotropy_is_set_only_above_one` |
| 比較 | 比較関数があるときだけ、比較の方式と関数を設定する | `a_comparison_sets_the_mode_and_the_function` |
| LOD の偏り | 設定しない | `a_default_sampler_sets_only_filters_wraps_and_the_lod_range` |

コマンドは `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl::sampler`。

## 作成と破棄

試験は `backend_gl::device::samplers::tests`。

| 事実 | 試験 |
| ---- | ---- |
| 溜まっていたエラーを読み切り、名前を作り、全部の値を設定して、エラーを読み切る | `a_sampler_is_created_with_its_settings_counted_and_deleted_once` |
| 1 つの device が同時に持てるのは 4,000 個まで。超える作成は `CapacityExceeded`（`capacity` は 4,000）。device は使い続けられ、数が減ればまた作れる | `a_device_holds_at_most_4000_samplers` |
| 上の数には、作っている途中の物と、破棄を受け付けて GL から消していない物が入り、作れなかった物は入らない | 同上 |
| 上限で断るとき、消していない物が無ければ、順番を待たず、GL も context を使えるようにする関数も呼ばない。在れば、先に順番を取って、使い終えた物を消してから照らす | 同上 |
| 上限で断る前に順番が取れなければ `Timeout`、context を使い続けられなければ `DeviceLost` | `a_full_device_names_the_reason_it_could_not_make_room` |
| 送った命令が使っているサンプラーは、使った投入の完了を確かめるまで消さない（[gl-submit](gl-submit.md)） | `backend_gl::device::submission::tests` の `a_texture_and_a_sampler_in_use_are_deleted_after_their_submission_completes` |
| 設定の後のエラーは、物を消して、GL の名前を載せた `BackendFailure`。device は使い続けられる | `a_later_error_deletes_the_sampler_and_is_named` |
| メモリ不足と、名前もエラーも得られないときは `DeviceLost`。同じ context の別の device も、次の作成で `DeviceLost` | `running_out_of_memory_loses_every_device_of_the_context` |
| 名前を作れず、メモリ不足でないエラーが読めたときは、そのエラーの `BackendFailure` | `a_missing_name_with_another_error_is_that_error` |
| 作成の前から溜まっていたほかのエラーは、context に取っておき、作成は失敗しない | `an_earlier_error_is_kept_and_does_not_fail_the_creation` |
| 破棄は GL の物を 1 回だけ消す。知らないハンドルでは何もしない | `a_sampler_is_created_with_its_settings_counted_and_deleted_once`・`a_handle_the_device_does_not_hold_destroys_nothing` |
| 順番が取れない破棄は、次に順番を取ったときに消す | `without_the_turn_a_sampler_waits_for_the_next_creation` |
| device を落とすと、残っている物を全部消す | `dropping_the_device_deletes_every_sampler_that_is_left` |
| ロストの後の作成は、GL を呼ばずに `DeviceLost`。破棄はできる | `a_lost_device_creates_nothing_and_still_deletes` |
| 数は `sampler_counts` が答える。公開の計数器（`internal_counters`）には載せない | `a_sampler_is_created_with_its_settings_counted_and_deleted_once` |

- 名前は `create_labelled_sampler` が受け、[gl-device](gl-device.md) の「物に名前を付ける」のとおり扱う。`create_sampler` は名前を渡さない
- 模擬は、ドライバーの動きを持たない。照らすのは呼び出しの列と引数

コマンドは `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl::device::samplers`。

## 完了の条件の確かめ（TASK-2653 の 4/4）

private spec 側の記録に従う（ポインタのみ）。
時点のコミット: `7a20bc8578f89843df1f98be548fed144a155107`。手元の確かめは、このコミットの作業木で、Linux で流した。

| 段 | PR | squash |
| -- | -- | ------ |
| 1/4 | #23229 | `fc60e6b4` |
| 2/4 | #23325 | `fe1e133f` |
| 3/4 | #23333 | `2b83e414` |

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 段の squash が時点のコミットにある | 出力 (1) | 終了コードはどれも 0 |
| (2) | 試験 | 出力 (2) の 3 つの feature の組 | どれも 0 failed |
| (3) | この頁の試験 | 「値の写し」と「作成と破棄」の試験の名前を、出力 (2) の 1 つ目の出力と照らす | 19 個がすべて出力にあり、ok |
| (4) | 依存と CI の設定 | 3 つの squash の親との差と、時点のコミットの `make deps-check`（出力 (3)） | 差は無く、終了コード 0 |
| (5) | unsafe | 3 つの squash の親との差の `unsafe` を含む行と、個数の表の `gl.rs` の値（出力 (4)） | 足したのは 2/4 の 5 行だけ。block は 42 から 45、fn は 39 から 41 |
| (6) | 利用者のビルドから届かないこと | 出力 (2) の `build_backends::tests::gl_is_never_enabled` と `the_device_offers_no_texture_operations` | どちらも ok |
| (7) | CI | 時点のコミットの main の push の run（出力 (5)） | success |

出力 (1):

```text
$ for c in fc60e6b4 fe1e133f 2b83e414; do git merge-base --is-ancestor $c 7a20bc85; echo "$c exit=$?"; done
fc60e6b4 exit=0
fe1e133f exit=0
2b83e414 exit=0
```

出力 (2)（`running` と `test result:` の行。`finished in` から後は省く）:

```text
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib --test backend_gl_unsafe_count --test common_unsafe_count_samples
running 498 tests
test result: ok. 498 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
running 16 tests
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl,graphics,native-blocking-wait,sync-request,test-support --lib
running 591 tests
test result: ok. 591 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl,api-validation --lib
running 500 tests
test result: ok. 500 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

出力 (3):

```text
$ for c in fc60e6b4 fe1e133f 2b83e414; do echo "== $c"; git diff --stat $c^ $c -- Cargo.lock deps-approved.toml Cargo.toml '*/Cargo.toml' .github; done
== fc60e6b4
== fe1e133f
== 2b83e414
$ make deps-check > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (4):

```text
$ for c in fc60e6b4 fe1e133f 2b83e414; do echo "$c +$(git diff -U0 $c^ $c -- crates | grep '^+' | grep -v -e '^+++ ' -e 'forbid(unsafe_code)' | grep -c unsafe) -$(git diff -U0 $c^ $c -- crates | grep '^-' | grep -v -e '^--- ' -e 'forbid(unsafe_code)' | grep -c unsafe)"; done
fc60e6b4 +0 -0
fe1e133f +5 -0
2b83e414 +0 -0
$ git show fe1e133f^:crates/contract/tests/backend_gl_unsafe_count.rs | grep -B1 -A3 'backend_gl/gl.rs'
    ExpectedFile {
        path: "src/backend_gl/gl.rs",
        source: include_str!("../src/backend_gl/gl.rs"),
        expected: UnsafeCounts {
            block: 42,
            func: 39,
$ git show fe1e133f:crates/contract/tests/backend_gl_unsafe_count.rs | grep -B1 -A3 'backend_gl/gl.rs'
    ExpectedFile {
        path: "src/backend_gl/gl.rs",
        source: include_str!("../src/backend_gl/gl.rs"),
        expected: UnsafeCounts {
            block: 45,
            func: 41,
```

出力 (5):

```text
$ gh run view 52337661535 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
7a20bc8578f89843df1f98be548fed144a155107
make deny (cargo-deny): success
make verify (fmt + clippy + test): success
make verify + build-profiles (macos-latest): success
```

試験は模擬の口だけを使う。本物の GL の context での結果は、この頁に無い。

## 関連

- [gl-backend-skeleton](gl-backend-skeleton.md)
- [gl-device](gl-device.md)
- [gl-buffer-create](gl-buffer-create.md)
- [sampler-types](sampler-types.md)
