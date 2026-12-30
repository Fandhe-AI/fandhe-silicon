# GL の背後実装の EGL の context の作成（TASK-2599）

`backend-gl` の EGL の側（Windows 以外の target）で、context を作るところ。仕様の要点と理由は private spec 側の記録に従う（ポインタのみ）。

## 所在と動き

| 事柄 | 所在 |
| ---- | ---- |
| 開く入口 | `crates/contract/src/backend_gl/egl/display.rs` の `open_library` |
| 作り方の選び | `crates/contract/src/backend_gl/egl/creation.rs` の `create_context`（EGL の呼び出しは `ContextCalls` を通す） |
| EGL の呼び出し（`eglBindAPI`・`eglCreateContext`・`eglDestroyContext`） | `crates/contract/src/backend_gl/egl.rs` の `EglDisplay::into_context`・`EglContext` |
| surface を持たずに current にできない display の pbuffer、current にする口と、GL の関数の読み込み | 同じファイルの `EglContext`・`EglSource`（`creation.rs` の `needs_pbuffer`） |
| GL の部品を作る口 | 同じファイルの `part`（ウィンドウシステムへの接続を渡さない） |

試験は `backend_gl::egl::display::tests`・`backend_gl::egl::creation::tests` と、EGL の呼び出しの分は `backend_gl::egl::tests`（模擬の関数ポインタ。本物の EGL は呼ばない）。部品を作る口 `part` は、束ねた instance が呼ぶ（「公開の instance からの到達」）。

| 事実 | 試験 |
| ---- | ---- |
| EGL のライブラリを開けないときの理由の文は、試した名前だけを載せ、読み込みの側の失敗の文は載せない | `the_reason_for_a_missing_library_has_no_loader_text` |
| Apple の target では EGL のライブラリを開かず、`DeviceUnavailable` と理由を返す | `the_library_is_not_opened_on_apple_targets` |
| EGL が 1.5 未満で、`EGL_KHR_get_all_proc_addresses`（display の拡張）と `EGL_KHR_client_get_all_proc_addresses`（client の拡張）のどちらも無ければ、EGL の関数を呼ばずに失敗する | `without_a_way_to_look_up_the_functions_nothing_is_called` |
| EGL 1.4 以上で client API に `OpenGL` があれば、デスクトップの GL 3.3 を先に作り、作れなければ GLES 3 を作る | `desktop_gl_is_tried_first_and_gles_after_it_fails` |
| robust access は、EGL 1.5 以上は core、未満で `EGL_EXT_create_context_robustness` があれば拡張の属性。`EGL_BAD_ATTRIBUTE`・`EGL_BAD_MATCH`・`EGL_BAD_CONFIG` なら、core は拡張か無し、拡張は無しで作り直す。ほかのエラーは作り直さない。同じ API の中の作り直しを終えてから、次の API へ進む | `robust_access_falls_back_only_after_the_listed_errors`・`another_error_is_not_retried`・`desktop_gl_is_retried_without_robust_access_before_gles_is_tried` |
| `InstanceFlags::DEBUG` のとき、EGL 1.5 以上か `EGL_KHR_create_context` があれば debug の context を求める | `a_debug_context_is_asked_for_in_the_way_the_display_offers` |
| どちらの API でも作れなければ、両方の `eglGetError` の番号を載せた `DeviceUnavailable` | `when_neither_api_gives_a_context_both_errors_are_reported` |
| 選んだ config の上に、ほかの context と共有しない context を作り、落とすと context を破棄してから display を手放す | `a_context_is_created_on_the_chosen_config_and_destroyed_before_the_display`・`gles_is_bound_when_the_display_has_no_desktop_gl` |
| 作れなければ display を手放す。破棄の失敗の番号は、後の呼び出しの失敗に混ぜない | `a_display_without_a_context_is_terminated_and_nothing_is_destroyed`・`a_failed_destruction_leaves_no_error_behind` |
| context を落とすときの順は、surface の破棄・context の破棄・`eglTerminate`。GL の debug の受け取りを登録した context では、その前に、current にする・受け取りの解除・current から外す | `the_context_is_released_before_the_surface_the_context_and_the_display_are_destroyed` |
| surface・context の破棄と `eglTerminate` の失敗は返さず、番号を読んで、残りの破棄と終了を続ける | `a_failed_destruction_or_termination_is_warned_and_the_rest_still_runs` |
| その失敗は、instance の旗に依らず、番号つきの警告として破棄の失敗の置き場に積み、`enumerate_adapters` の `messages` に載せる | `a_failed_destruction_or_termination_is_warned_and_the_rest_still_runs`・`a_failed_termination_is_warned_even_without_a_context`・`a_part_hands_over_the_teardown_warnings_with_or_without_the_validation_flag` |
| EGL が 1.5 未満で `EGL_KHR_surfaceless_context` が無ければ、1×1 の pbuffer の surface を作って current にする。作れなければ context を破棄して `DeviceUnavailable` | `a_pbuffer_is_needed_only_without_a_way_to_go_surfaceless`・`a_display_without_surfaceless_contexts_gets_a_pbuffer`・`a_pbuffer_that_is_not_created_destroys_the_context` |
| 順番を取った側だけが context を current にし、落とすと外す。current にできなければ印を渡さない | `a_mark_makes_the_context_current_and_releases_it_when_dropped`・`a_context_that_cannot_be_made_current_gives_no_mark`・`threads_take_turns_making_the_context_current` |
| このスレッドで context を current にしている間は、別の context を current にしない | `a_second_context_is_not_made_current_over_the_first` |
| 操作の後は基盤の context を外すだけで、そのスレッドで前に current だった context へは戻さない。`eglBindAPI` で選んだ client API も、前の値へは戻さない | `a_mark_makes_the_context_current_and_releases_it_when_dropped` |
| 外せなかった context は、以後 current にしない。client API を選べないときは、外す呼び出しをしない | `a_failed_release_retires_the_context`・`the_release_is_not_called_when_the_api_cannot_be_bound`・`a_context_that_is_not_released_after_loading_is_not_shared` |
| GL の関数の表を作れなければ、context を外して破棄し、`DeviceUnavailable` | `a_context_whose_functions_are_not_loaded_is_released_and_destroyed` |
| 部品を作るときは、instance の旗を context の作り方の選びに渡す | `the_flags_of_the_instance_reach_the_context` |
| 記述子の `gl.gles_minor_version` は GLES の context の属性にだけ当たる。`Automatic` は minor の版を指定せず、`Version0` は 0、`Version2` は 2 を `EGL_CONTEXT_MINOR_VERSION` で指定する | `the_gles_minor_version_of_the_descriptor_reaches_the_context`・`the_minor_version_follows_the_major_only_in_the_gles_attributes`・`each_minor_version_choice_gives_its_attribute_value` |
| 記述子の `gl.debug_fns` は、デスクトップの GL と GLES の部品の列挙に届く | `forced_debug_functions_of_the_descriptor_open_no_device_on_an_unnamed_gpu` |
| 記述子の `gl.fence_behavior` は、デスクトップの GL と GLES の部品に届く | `an_auto_finish_fence_of_the_descriptor_opens_no_device` |
| robust access の作り直しでも同じ minor の版を指定し、minor の版を外した作り直しはしない | `the_minor_version_stays_in_every_retry_and_is_never_dropped` |
| デスクトップの GL の context で `Automatic` 以外が指定されていれば、adapter の列挙の警告になる | `the_ignored_minor_version_is_warned_only_on_desktop_gl` |
| 部品の作成は、context を current にして GL の関数を読み込み、current を外す。前に current だった context と client API へは戻さない | `a_display_becomes_a_part_that_lists_one_adapter` |
| sRGB の描画先を持つ display のデスクトップの GL は、読み込みの後にもう一度 current にして `FRAMEBUFFER_SRGB` を有効にする。判定は WGL の側と同じ関数（`version.rs`） | `framebuffer_srgb_is_enabled_for_a_desktop_context_on_an_srgb_display` |
| sRGB の描画先を持たない display と GLES では `glEnable` を呼ばず、current にし直さない | `framebuffer_srgb_is_left_alone_without_an_srgb_surface_or_on_gles` |
| 有効にするために current にできないとき・外せないときは、context を破棄して `DeviceUnavailable` | `a_context_that_cannot_be_made_current_to_enable_srgb_is_not_shared`・`a_context_that_is_not_released_after_enabling_srgb_is_not_shared` |
| display を使っている数はこの crate の分だけを数え、最後の 1 つが落ちると `eglTerminate` を呼ぶ | `only_the_last_use_of_a_display_terminates_it` |
| 検証の旗があり client の拡張に `EGL_KHR_debug` があれば、4 種のメッセージを有効にして受け取る関数を登録する。登録はプロセスに 1 回 | `debug_output_is_registered_once_with_all_four_types_enabled` |
| 旗か拡張が無ければ登録しない | `debug_output_is_not_registered_without_the_flag_or_the_extension` |
| `eglDebugMessageControlKHR` を引けなければ、理由を返して部品を作らない | `a_missing_control_function_is_a_failure_with_its_reason` |
| 登録の呼び出しが失敗したら受け取らないまま進み、返った番号を載せた警告を 1 件ためる。次の作成で呼び直す | `a_refused_registration_is_tried_again_and_leaves_no_error_behind` |
| critical・error は `Error`、warn は `Warning`、ほかは `Verbose` | `the_message_type_decides_the_log_kind` |
| 文は NUL か上限（`command` は 128、`message` は 4096 バイト）までを写し、null は `<none>` | `a_text_is_copied_up_to_its_end_or_the_limit`・`a_missing_text_is_told_and_taking_empties_the_store` |
| ためるのは 64 件までで、超えた分は古い順に捨て、捨てた数を 1 件で伝える | `the_oldest_messages_are_dropped_and_counted` |
| 写す長さの上限は、`command` と `message` のそれぞれの定数 | `a_received_message_reaches_the_enumeration_once_with_its_kind` |
| 部品が受けたメッセージの置き場を列挙へ渡すのは、置き場を受け取ったときだけ。受け取るのは検証の旗があるときで、`EGL_KHR_debug` が無くても受け取る | `a_part_hands_over_the_logs_only_when_it_is_given_a_store`・`debug_output_is_not_registered_without_the_flag_or_the_extension` |
| `eglDebugMessageControlKHR` を引けないときは display を得ず、部品を作らない（登録の呼び出しの失敗では部品を作る）。display の失敗の理由はそのまま返す | `a_failed_registration_opens_no_display_and_gives_its_reason`・`a_display_failure_is_returned_as_it_is` |
| ためたメッセージは `enumerate_adapters` の `messages` に 1 回だけ載る。`request_adapter` は取り出さない | `a_received_message_reaches_the_enumeration_once_with_its_kind` |
| display から作った部品は adapter を 1 件列挙し、adapter が在る間は context を壊さない | `a_display_becomes_a_part_that_lists_one_adapter` |
| ライブラリを開けない・display を得られないとき、GL だけの束ねた instance の作成は、理由の文を載せた `DeviceUnavailable` | `a_failure_before_the_display_leaves_no_gl_only_instance` |
| ライブラリを開けない・display を得られない・Apple の target で開かないとき、ほかの背後実装と束ねた instance は GL を集合から外し、理由を `backend_errors` に残す。列挙に GL の adapter は出ない | `a_failure_before_the_display_drops_gl_from_the_bundled_set` |
| context を作れなければ部品を作らず、理由の文を返して display を手放す | `a_context_that_is_not_created_gives_its_reason_without_a_part` |

受けたメッセージの置き場と受け取る関数の登録は、プロセスで 1 つ。検証の旗の instance の列挙は置き場の全部を取り出すので、別の instance や、作成に失敗した部品のときのメッセージも混ざる。
破棄の失敗の置き場もプロセスで 1 つで、件数の上限は同じ。旗に依らず、どの instance の列挙も全部を取り出す。
本物の口がこの置き場を渡すことは、字句で照らす（`the_egl_part_hands_the_failure_store_to_the_display_and_the_part`・`the_wgl_part_and_its_context_use_the_failure_store`）。
登録は、このプロセスのほかの EGL の利用者の登録を置き換える。ほかの利用者が後で登録し直すと受け取りは止まり、この crate は気付かない。登録は解除しない。
同じプロセスのほかの EGL の利用者の呼び出しのメッセージも受ける。
受け取る関数の登録はプロセスが終わるまで残るので、この crate を含むライブラリを途中で外さないことを前提にする。
破棄と `eglTerminate` は instance の列挙より後に走ることがあるので、その警告は後の instance の列挙に出る。
EGL のメッセージの受け取りも登録してあれば、1 つの失敗について、EGL が渡すメッセージとこの警告の両方が載ることがある。

## 完了の条件の確かめ（TASK-2599 の 8/8）

private spec 側の記録に従う（ポインタのみ）。
時点のコミット: `849027b96882c6438df3f2abb9a48ee656b78c57`。手元の確かめは、このコミットの作業木で、Linux で流した。

| 段 | PR | squash |
| - | -- | ------ |
| 2/8 | #23400 | `ef8772a1` |
| 3/8 | #23419 | `2925dd9d` |
| 4/8 | #23427 | `ec6ea95f` |
| 5/8 | #23430 | `d46de9fb` |
| 6/8 | #23469 | `8181a314` |
| 7/8 | #23446 | `5d119a34` |
| 追加 | #23480 | `849027b9` |

1/8 の PR は無い。表は段の番号の順で、7/8 は 6/8 より先に入った。追加は試験と事実の表だけを足した。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------ | -- | -- |
| (1) | 段の squash が時点のコミットにある | 出力 (1) | 終了コードはどれも 0 |
| (2) | 試験 | 出力 (2) の 3 つの feature の組 | どれも 0 failed |
| (3) | この頁の表の試験（時点のコミットの版の頁に限って数え、この節は入らない） | 表の試験の名前を、出力 (2) の 3 つの組の出力と照らす | 42 個がすべて出力にあり、ok |
| (4) | 依存と CI の設定 | 7 つの squash の親との差と、時点のコミットの `make deps-check`（出力 (3)） | 差は無く、終了コード 0 |
| (5) | 呼ぶ所と、利用者のビルドから届かないこと | 出力 (4) と、出力 (2) の `build_backends::tests::gl_is_never_enabled` | EGL の側の module の名前が出るのは、EGL の側の外では宣言の 1 行だけで、部品を作る口を呼ぶ所は無い。試験は ok |
| (6) | CI | 時点のコミットの main の push の run（出力 (5)） | success |

完了の条件に当たる動きと、それを照らす試験（出力 (2)）は次のとおり。

| 確かめる動き | 試験 | 結果 |
| ------ | -- | -- |
| デスクトップの GL 3.3 を先に作り、作れなければ GLES 3（major 3）を作る | `desktop_gl_is_tried_first_and_gles_after_it_fails`・`gles_is_bound_when_the_display_has_no_desktop_gl` | ok |
| robust access の方式ごとの作り直し。3 つのエラーのときだけ弱め、ほかのエラーは作り直さない（呼び出しの回数と失敗の番号を照らす） | `robust_access_falls_back_only_after_the_listed_errors`・`another_error_is_not_retried`・`desktop_gl_is_retried_without_robust_access_before_gles_is_tried` | ok |
| `InstanceFlags::DEBUG` のときの debug の context（EGL の版と拡張ごと） | `a_debug_context_is_asked_for_in_the_way_the_display_offers` | ok |
| デスクトップの GL・GLES のどちらも作れないときは失敗し、部品を作らない | `when_neither_api_gives_a_context_both_errors_are_reported`・`a_context_that_is_not_created_gives_its_reason_without_a_part` | ok |
| GL の基本の関数の番地を引けると決まっていない display では、context を作らずに失敗する | `without_a_way_to_look_up_the_functions_nothing_is_called` | ok |
| surface なしで current にできないときは 1×1 の pbuffer を作る。作れなければ失敗する | `a_pbuffer_is_needed_only_without_a_way_to_go_surfaceless`・`a_display_without_surfaceless_contexts_gets_a_pbuffer`・`a_pbuffer_that_is_not_created_destroys_the_context` | ok |
| 検証の旗と `EGL_KHR_debug` があれば、4 種のメッセージを有効にして登録する | `debug_output_is_registered_once_with_all_four_types_enabled`・`debug_output_is_not_registered_without_the_flag_or_the_extension` | ok |
| 受けたメッセージを種類ごとの重みで `enumerate_adapters` の `messages` に載せる | `the_message_type_decides_the_log_kind`・`a_received_message_reaches_the_enumeration_once_with_its_kind` | ok |
| 登録の関数を引けなければ失敗する。登録の呼び出しが失敗したら、警告を 1 件ためて部品を作る | `a_missing_control_function_is_a_failure_with_its_reason`・`a_failed_registration_opens_no_display_and_gives_its_reason`・`a_refused_registration_is_tried_again_and_leaves_no_error_behind` | ok |
| EGL のライブラリを開けない・display を得られないときは、GL を集合から外し（束ねた instance の試験は Apple の target で開かない例も含む）、列挙に GL の adapter は出ない。GL だけなら `DeviceUnavailable` | `a_failure_before_the_display_drops_gl_from_the_bundled_set`・`a_failure_before_the_display_leaves_no_gl_only_instance` | ok |
| GL の関数の表を、版と拡張が持つ分だけ作る（`gl::load`） | `versions_and_extensions_choose_the_optional_functions`・`a_context_below_the_minimum_loads_nothing_but_the_version`・`a_required_function_without_an_address_is_named` | ok |

この節の範囲は次のとおり。

- 時点のコミットには、部品を作る口 `part` を呼ぶ製品のコードは無い。作成の失敗は、部品の口と、差し替えの口を束ねた instance で照らした
- 束ねた instance の 2 本の試験は、`part` そのものではなく、`part` と同じ組み立ての関数に失敗を渡す口を使う
- 受けたメッセージの重みは `Error`・`Warning`・`Verbose` の 3 つで、info とほかの種類はどちらも `Verbose`
- 時点のコミットでは、本物の EGL と GL を、どの OS でも流していない

出力 (1):

```text
$ for c in ef8772a1 2925dd9d ec6ea95f d46de9fb 8181a314 5d119a34 849027b9; do git merge-base --is-ancestor $c 849027b96882c6438df3f2abb9a48ee656b78c57; echo "$c exit=$?"; done
ef8772a1 exit=0
2925dd9d exit=0
ec6ea95f exit=0
d46de9fb exit=0
8181a314 exit=0
5d119a34 exit=0
849027b9 exit=0
```

出力 (2)（`running` と `test result:` の行。`finished in` から後は省く）:

```text
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib --test backend_gl_unsafe_count --test common_unsafe_count_samples
running 745 tests
test result: ok. 745 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
running 16 tests
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl,graphics,native-blocking-wait,sync-request,test-support --lib
running 843 tests
test result: ok. 843 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl,api-validation --lib
running 748 tests
test result: ok. 748 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

出力 (3):

```text
$ for c in ef8772a1 2925dd9d ec6ea95f d46de9fb 8181a314 5d119a34 849027b9; do echo "== $c"; git diff --stat $c^ $c -- Cargo.lock deps-approved.toml Cargo.toml '*/Cargo.toml' .github; done
== ef8772a1
== 2925dd9d
== ec6ea95f
== d46de9fb
== 8181a314
== 5d119a34
== 849027b9
$ make deps-check > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (4):

```text
$ git grep -nE '\begl(::|;)' 849027b9 -- crates/contract/src ':!crates/contract/src/backend_gl/egl.rs' ':!crates/contract/src/backend_gl/egl'
849027b9:crates/contract/src/backend_gl.rs:6:mod egl;
```

出力 (5):

```text
$ gh run view 52511951088 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
849027b96882c6438df3f2abb9a48ee656b78c57
make deny (cargo-deny): success
make verify (fmt + clippy + test): success
make verify + build-profiles (macos-latest): success
```

時点のコミットの試験は模擬の関数だけを使い、本物の GL の context では流していない。

## 公開の instance からの到達（TASK-2600 のポインタ）

| 事実 | 確かめ方 |
| ---- | -------- |
| `enabled_backends()` は、feature `backend-gl` かつ wasm32 でも Windows でもないビルドで GL を数える | `gl_is_enabled_only_with_the_feature_off_wasm32_and_windows`・`gl_build_off_windows_counts_gl` |
| `BundledInstance::new` と `request_with` は、同じ部品の表（`instance.rs` の `PARTS`）で GL の部品を作る。ほかの背後実装の行は無い | `the_product_parts_hold_gl_wherever_it_is_counted`（表の行だけを見る） |
| Apple の target では数えるが、ライブラリを開かず、GL だけの記述子は理由つきの `DeviceUnavailable` | `gl_is_unavailable_without_opening_a_library_on_apple_targets`（macOS で流れる） |
| 本物の口から instance・adapter・device まで届く | `gl_is_reached_through_the_public_entry_points`（`#[ignore]`） |
| `new` と `request_with` は、部品の表 `PARTS` を渡す（字句の照らし） | `new_passes_the_product_parts`・`request_with_passes_the_product_parts` |
| Windows の target の検査は、GL を数える形を通さない | `build_backends.rs` の `const _`（`make gl-windows-clippy` が評価する） |
| `enumerate_adapters`・`request_adapter`・`request_adapter_then` は、呼ぶたびに context を current にして外す。条件に合う adapter が無くても同じ | `a_bundled_instance_makes_the_context_current_each_time_it_lists_adapters` |

呼ぶ側への影響は次のとおり。

- 記述子の `backends` に GL があると（既定の記述子を含む）、端末の EGL のライブラリとドライバーを開いて初期化する
- GL を開いた後は、次の呼び出しが、呼んだスレッドの current の context と client API を置き換えて、戻さない。`BundledInstance::new`・`request_with`、返した instance の `enumerate_adapters`・`request_adapter`・`request_adapter_then`、GL の device の作成・GL を呼ぶ操作・破棄。検証の旗で作ったときは、GL の部品の最後の持ち主（instance・adapter・device のどれか）の破棄も。自分の GL か EGL の context を使うなら、呼んだ後に current にし直すか、別のスレッドで呼ぶ。GL が要らなければ記述子から外す
- 検証の旗で EGL か GL の受け取りを登録した後は、この crate を含むライブラリをプロセスから外さない（外すと、GL か EGL が無くなった関数を呼びうる）
- この crate の最後の GL の部品を落とすと、同じ display をほかの利用者が使っていても `eglTerminate` を呼ぶ

試験の決まり。既定で流れる試験は、本物のライブラリを開かない。公開の口を呼ぶ試験は、`tests/bundled_instance.rs` の `descriptor_opening_nothing` のように GL を外した記述子を使う。本物を開く試験は `#[ignore]` にし、名指しで 1 本ずつ別のプロセスで流す。

```text
cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl,native-blocking-wait --lib backend_gl::egl::tests::real_library::<名前> -- --exact --ignored --test-threads=1
cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --test bundled_instance gl_is_reached_through_the_public_entry_points -- --exact --ignored --test-threads=1
```

`real_library` の試験は、部品の作成・adapter の一覧・device の作成・確保・対応付けの書き込み・バッファ間のコピー・投入・読み戻しの値の照らし（feature `native-blocking-wait` のビルドでは待ちも）・全部を落とすまでを、検証の旗の有無のそれぞれで通す。同じプロセスでの作り直し、2 つの部品の片方を先に落とした後の残り、複数のスレッドでの同時の作成と破棄、別のスレッドでの使用と破棄も通す（`dyn Device` は `Send` でないので、スレッドをまたぐのは部品と adapter）。GL の受け取りの登録と解除は `a_real_gl_context_registers_the_debug_callback_and_releases_it` が通す。

これらは、ソフトウェア描画の Mesa で流した。GPU のドライバーでは流していない。

## 関連

- [gl-egl-setup](gl-egl-setup.md)
- [gl-backend-skeleton](gl-backend-skeleton.md)
- [gl-egl-context-lifetime](gl-egl-context-lifetime.md)

## GL の debug のメッセージ（TASK-2600 のポインタ）

context の側のメッセージで、上の EGL のメッセージとは別の置き場にためる。登録の関数は `debug.rs` の `receive_messages`、受け取り関数と `glDebugMessageCallback` の呼び出しは `gl.rs` にある。EGL と WGL の部品を作る道が、context を作った直後に呼ぶ（WGL の側は [gl-wgl-context](gl-wgl-context.md)）。下の表の試験は、模擬の呼び出しと模擬の関数ポインタで流す。本物の GL の context での登録と解除は、上の節の `a_real_gl_context_registers_the_debug_callback_and_releases_it` が通す。

| 事実 | 試験 |
| ---- | ---- |
| `InstanceFlags::VALIDATION` があり、context が debug の関数を持つとき（デスクトップの GL 4.3・GLES 3.2 以上か `GL_KHR_debug`）だけ、受け取る関数を登録して `GL_DEBUG_OUTPUT` を有効にする。旗が無ければ current にしない | `the_callback_is_registered_only_with_the_flag_and_the_functions` |
| 利用者が作った context には登録しない | `a_context_made_by_the_user_is_left_alone` |
| current にできないときは登録せず、部品の作成は失敗にしない | `a_context_that_cannot_be_made_current_registers_nothing` |
| 登録の後に current を外せないときは、番号を表から外し、部品を作らずに `DeviceUnavailable` | `a_context_that_is_not_released_after_registering_the_debug_callback_gives_no_part` |
| GL に渡すのは番号で、番号は使い回さない。番号が尽きたら有効にしない | `ids_are_not_reused_after_a_registration_is_dropped`・`nothing_is_enabled_when_the_ids_run_out` |
| メッセージは番号の context の置き場にだけ積む。表に無い番号と、context を落とした後に届いたものは捨てる | `a_message_goes_only_to_the_context_of_its_id_until_it_is_dropped` |
| 受け取り関数は別のスレッドから呼べる。`message` が null か長さが負なら読まず、長さは診断の本文の上限で切る。中の panic は外へ出さない | `the_debug_callback_is_safe_to_call_from_another_thread`・`the_debug_callback_reads_only_a_present_message_of_a_length_that_is_not_negative`・`the_debug_callback_cuts_a_message_at_the_body_limit`・`a_panic_in_the_delivery_does_not_leave_the_debug_callback` |
| 重大度の `HIGH`・`MEDIUM`・`LOW`・`NOTIFICATION` は `Error`・`Warning`・`Info`・`Verbose`、ほかは `Warning`。本文は `GL debug message: ` と受けた文 | `the_severity_decides_the_log_kind`・`a_missing_text_and_bad_utf8_are_kept_as_messages` |
| 置き場の件数の上限は EGL の置き場と同じで、捨てた数の 1 件は `GL` の名で出る | `dropped_messages_are_counted_under_the_gl_name` |
| ためたメッセージは `enumerate_adapters` の `messages` に 1 回だけ載る | `a_gl_debug_message_reaches_the_enumeration_once_through_the_egl_part` |
| context を落とすとき、先に番号を表から外し、順番を待たずに current にできれば受け取りを解除する。できなければ解除を飛ばす | `dropping_the_context_releases_the_registration_when_it_can_be_made_current`・`an_id_is_removed_even_when_the_context_cannot_be_made_current_to_release_it`・`a_context_without_a_registration_is_not_made_current_when_dropped` |

同期の出力（`GL_DEBUG_OUTPUT_SYNCHRONOUS`）は有効にしないので、メッセージは生んだ呼び出しの後に届くことがある。debug でない context では、何も届かないことがある。関数が無い・current にできない・番号が尽きたのどれかで登録しなかったときは、その理由を `messages` に載せない。
