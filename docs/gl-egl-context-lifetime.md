# GL の背後実装の EGL の context の動きの確かめ（TASK-2600）

EGL の context の sRGB の有効化・debug のメッセージ・順番・破棄の、完了の条件の確かめ。事実の表は [gl-egl-context](gl-egl-context.md) と [gl-device](gl-device.md) にある。

## 完了の条件の確かめ（TASK-2600 の 6/6）

private spec 側の記録に従う（ポインタのみ）。
時点のコミット: `6fa23ad26f884c43dcde6fe22d2384bfd87a0a40`。手元の確かめは、このコミットの作業木で、Linux で流した。

| 段 | PR | squash |
| --- | --- | --- |
| 2/6 | #23487 | `442e2b2d` |
| 3/6 | #23489 | `f31f508c` |
| 4/6 | #23496 | `eb37cd56` |
| 5/6 | #23503 | `e56c74a6` |
| 追加 | #23520 | `63887434` |
| 追加 | #23522 | `35787cfb` |

1/6 の PR は無い。追加の 2 つは順に、公開の instance への接続と、破棄の失敗の警告。

| # | 確かめる項目 | 方法 | 結果 |
| --- | --- | --- | --- |
| (1) | 段の squash が時点のコミットにある | 出力 (1) | 終了コードはどれも 0 |
| (2) | 試験 | 出力 (2) の 3 つの feature の組 | どれも 0 failed |
| (3) | [gl-egl-context](gl-egl-context.md) の表の試験（時点のコミットの版の、「所在と動き」・「GL の debug のメッセージ（TASK-2600 のポインタ）」の節） | 表の試験の名前を、出力 (2) の 3 つの組の出力と照らす | 74 個がすべて出力にあり、ok |
| (4) | 依存と CI の設定 | 段の squash の親との差と、時点のコミットの `make deps-check`（出力 (3)） | 差は無く、終了コード 0 |
| (5) | `unsafe` | 段の squash の親との差の `unsafe` を含む行の数と、個数の表の `gl.rs` の値（出力 (4)） | 足した行は 2/6 が 1（コメントの行）・4/6 が 6 で、追加の 2 つは無い。個数は 4/6 で `gl.rs` の block が 74 から 77、fn が 65 から 68 |
| (6) | GL の背後実装を外から使う所と、数える target | 出力 (5) と、出力 (2) の `build_backends::tests::gl_is_enabled_only_with_the_feature_off_wasm32_and_windows` | 指す行は `instance.rs` の部品の表の 1 行だけ。Windows と wasm32 では GL を数えない。試験は ok |
| (7) | CI | 時点のコミットの main の push の run（出力 (6)） | success |

完了の条件に当たる動きと、それを照らす試験（出力 (2)）は次のとおり。

| 確かめる動き | 試験 | 結果 |
| --- | --- | --- |
| sRGB の描画先を持つ display のデスクトップの GL だけ、context の作成のときに `FRAMEBUFFER_SRGB` を有効にする。有効にする前後に current にできないか外せなければ部品を作らない | `framebuffer_srgb_is_enabled_for_a_desktop_context_on_an_srgb_display`・`framebuffer_srgb_is_left_alone_without_an_srgb_surface_or_on_gles`・`a_context_that_cannot_be_made_current_to_enable_srgb_is_not_shared`・`a_context_that_is_not_released_after_enabling_srgb_is_not_shared` | ok |
| 検証の旗があり context が debug の関数を持つときだけ、受け取りを登録して有効にする | `the_callback_is_registered_only_with_the_flag_and_the_functions`・`a_context_made_by_the_user_is_left_alone`・`a_context_that_cannot_be_made_current_registers_nothing` | ok |
| 番号で置き場を引き、番号は使い回さない。別のスレッドから受けられ、panic を外へ出さず、列挙の `messages` に 1 回だけ載る | `a_message_goes_only_to_the_context_of_its_id_until_it_is_dropped`・`ids_are_not_reused_after_a_registration_is_dropped`・`nothing_is_enabled_when_the_ids_run_out`・`the_debug_callback_is_safe_to_call_from_another_thread`・`a_panic_in_the_delivery_does_not_leave_the_debug_callback`・`a_gl_debug_message_reaches_the_enumeration_once_through_the_egl_part` | ok |
| ラベルの最大長以上の名前は送らずに数える | `a_label_of_the_limit_or_longer_is_counted_and_not_sent` | ok |
| context を使えるのは 1 度に 1 つのスレッドで、使う間だけ current にする | `only_one_thread_is_inside_at_a_time`・`threads_take_turns_making_the_context_current`・`a_mark_makes_the_context_current_and_releases_it_when_dropped` | ok |
| 順番が来なければ GL を呼ばずに失敗を返す。上限は試験を走らせた target の値を照らす | `the_wait_limit_depends_on_the_target`・`a_turn_that_never_comes_makes_no_call`・`a_turn_that_never_comes_is_a_failure_and_makes_no_call`・`without_the_turn_an_allocation_times_out_and_a_release_waits_for_the_next_one` | ok |
| context を落とすときは、current にする・受け取りの解除・current から外す・surface と context の破棄・`eglTerminate` の順。解除できなくても番号は表から外す | `the_context_is_released_before_the_surface_the_context_and_the_display_are_destroyed`・`dropping_the_context_releases_the_registration_when_it_can_be_made_current`・`an_id_is_removed_even_when_the_context_cannot_be_made_current_to_release_it` | ok |
| 破棄と終了の失敗は返さず、残りを続ける。instance の旗に依らず警告に積み、列挙の `messages` に載る | `a_failed_destruction_or_termination_is_warned_and_the_rest_still_runs`・`a_failed_termination_is_warned_even_without_a_context`・`a_part_hands_over_the_teardown_warnings_with_or_without_the_validation_flag`・`the_display_is_given_the_store_that_the_part_hands_over`・`the_egl_part_hands_the_failure_store_to_the_display_and_the_part`・`a_failed_destruction_leaves_no_error_behind` | ok |
| feature `backend-gl` の、Windows でも wasm32 でもないビルドは GL を数え、`BundledInstance::new` と `request_with` が部品の表で GL の部品を作る | `gl_is_enabled_only_with_the_feature_off_wasm32_and_windows`・`gl_build_off_windows_counts_gl`・`the_product_parts_hold_gl_wherever_it_is_counted`・`new_passes_the_product_parts`・`request_with_passes_the_product_parts` | ok |
| 束ねた instance の列挙と選択は、呼ぶたびに context を current にして外す | `a_bundled_instance_makes_the_context_current_each_time_it_lists_adapters` | ok |
| `eglTerminate` は display の最後の利用者が落ちるときに呼ぶ | `only_the_last_use_of_a_display_terminates_it` | ok |
| device を落とすときは context を current にしてから物を 1 回ずつ消す。順番が来なければ GL を呼ばずに物を残す | `opening_makes_the_objects_and_dropping_deletes_each_once`・`without_the_turn_nothing_is_called_and_the_objects_are_left` | ok |
| display を得る前の失敗は、差し替えた部品の作り方を束ねる口で、GL だけなら instance の作成の失敗になり、ほかの背後実装があれば GL を外して理由を残す | `a_failure_before_the_display_leaves_no_gl_only_instance`・`a_failure_before_the_display_drops_gl_from_the_bundled_set` | ok |

この節の範囲は次のとおり。

- 出力の試験は、模擬の呼び出し・模擬の関数ポインタ・ソースの字句の照らし。本物の EGL を開く `#[ignore]` の試験は含まない（流し方と範囲は [gl-egl-context](gl-egl-context.md) の「公開の instance からの到達」）
- `GL_MAX_LABEL_LENGTH` は控えず、名前を付けるたびに読む
- 破棄の失敗の置き場はプロセスで 1 つで、破棄が instance の列挙より後なら、警告は後の instance の列挙に出る
- 利用者の context を取り込む公開の口は無い
- context を落とすときの受け取りの解除は、順番を待たず、current にできなければ飛ばす
- 作成の失敗が instance の作成の失敗になることは、差し替えた部品の作り方を束ねる口で照らした。`BundledInstance::new` の経路で本物のライブラリを失敗させてはいない

出力 (1):

```text
$ for c in 442e2b2d f31f508c eb37cd56 e56c74a6 63887434 35787cfb; do git merge-base --is-ancestor $c 6fa23ad26f884c43dcde6fe22d2384bfd87a0a40; echo "$c exit=$?"; done
442e2b2d exit=0
f31f508c exit=0
eb37cd56 exit=0
e56c74a6 exit=0
63887434 exit=0
35787cfb exit=0
```

出力 (2)（`running` と `test result:` の行。`finished in` から後は省く）:

```text
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib --test backend_gl_unsafe_count --test common_unsafe_count_samples --test backend_gl_parts_source --test backend_gl_failure_store_source --test build_backends
running 834 tests
test result: ok. 823 passed; 0 failed; 11 ignored; 0 measured; 0 filtered out
running 2 tests
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
running 2 tests
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
running 8 tests
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
running 16 tests
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl,graphics,native-blocking-wait,sync-request,test-support --lib
running 932 tests
test result: ok. 921 passed; 0 failed; 11 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl,api-validation --lib
running 837 tests
test result: ok. 826 passed; 0 failed; 11 ignored; 0 measured; 0 filtered out
```

出力 (3):

```text
$ for c in 442e2b2d f31f508c eb37cd56 e56c74a6 63887434 35787cfb; do echo "== $c"; git diff --stat $c^ $c -- Cargo.lock deps-approved.toml Cargo.toml '*/Cargo.toml' .github; done
== 442e2b2d
== f31f508c
== eb37cd56
== e56c74a6
== 63887434
== 35787cfb
$ make deps-check > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (4):

```text
$ for c in 442e2b2d f31f508c eb37cd56 e56c74a6 63887434 35787cfb; do echo "$c +$(git diff -U0 $c^ $c -- crates | grep '^+' | grep -v '^+++ ' | grep -v -e 'forbid(unsafe_code)' | grep -c unsafe) -$(git diff -U0 $c^ $c -- crates | grep '^-' | grep -v '^--- ' | grep -v -e 'forbid(unsafe_code)' | grep -c unsafe)"; done
442e2b2d +1 -0
f31f508c +0 -0
eb37cd56 +6 -0
e56c74a6 +0 -0
63887434 +0 -0
35787cfb +0 -0
$ git show eb37cd56:crates/contract/tests/backend_gl_unsafe_count.rs | grep -A8 'path: "src/backend_gl/gl.rs"' | grep -E 'path:|block:|func:'
        path: "src/backend_gl/gl.rs",
            block: 77,
            func: 68,
```

出力 (5):

```text
$ git grep -nE 'backend_gl::|GlPart' 6fa23ad26f884c43dcde6fe22d2384bfd87a0a40 -- crates/contract/src ':!crates/contract/src/backend_gl' ':!crates/contract/src/backend_gl.rs'; echo "exit=$?"
6fa23ad26f884c43dcde6fe22d2384bfd87a0a40:crates/contract/src/instance.rs:50:    (BackendKind::Gl, &crate::backend_gl::part),
exit=0
```

出力 (6):

```text
$ gh run view 52710082791 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
6fa23ad26f884c43dcde6fe22d2384bfd87a0a40
make verify (fmt + clippy + test): success
make deny (cargo-deny): success
make verify + build-profiles (macos-latest): success
```

## 関連

- [gl-egl-context](gl-egl-context.md)
- [gl-device](gl-device.md)
