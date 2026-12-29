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

試験は `backend_gl::egl::display::tests`・`backend_gl::egl::creation::tests` と、EGL の呼び出しの分は `backend_gl::egl::tests`（模擬の関数ポインタ。本物の EGL は呼ばない）。呼ぶ製品のコードは無い。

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
| 作れなければ display を手放す。破棄の失敗の番号は読み捨てる | `a_display_without_a_context_is_terminated_and_nothing_is_destroyed`・`a_failed_destruction_leaves_no_error_behind` |
| EGL が 1.5 未満で `EGL_KHR_surfaceless_context` が無ければ、1×1 の pbuffer の surface を作って current にする。作れなければ context を破棄して `DeviceUnavailable` | `a_pbuffer_is_needed_only_without_a_way_to_go_surfaceless`・`a_display_without_surfaceless_contexts_gets_a_pbuffer`・`a_pbuffer_that_is_not_created_destroys_the_context` |
| 順番を取った側だけが context を current にし、落とすと外す。current にできなければ印を渡さない | `a_mark_makes_the_context_current_and_releases_it_when_dropped`・`a_context_that_cannot_be_made_current_gives_no_mark`・`threads_take_turns_making_the_context_current` |
| このスレッドで context を current にしている間は、別の context を current にしない | `a_second_context_is_not_made_current_over_the_first` |
| 操作の後は基盤の context を外すだけで、そのスレッドで前に current だった context へは戻さない。`eglBindAPI` で選んだ client API も、前の値へは戻さない | `a_mark_makes_the_context_current_and_releases_it_when_dropped` |
| 外せなかった context は、以後 current にしない。client API を選べないときは、外す呼び出しをしない | `a_failed_release_retires_the_context`・`the_release_is_not_called_when_the_api_cannot_be_bound`・`a_context_that_is_not_released_after_loading_is_not_shared` |
| GL の関数の表を作れなければ、context を外して破棄し、`DeviceUnavailable` | `a_context_whose_functions_are_not_loaded_is_released_and_destroyed` |
| 部品を作るときは、instance の旗を context の作り方の選びに渡す | `the_flags_of_the_instance_reach_the_context` |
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
| 部品が置き場を列挙へ渡すのは、置き場を受け取ったときだけ。置き場を受け取るのは、受け取る関数を登録したときと、登録の呼び出しが失敗したとき | `a_part_hands_over_the_logs_only_when_it_is_given_a_store`・`a_refused_registration_is_tried_again_and_leaves_no_error_behind` |
| 登録の失敗では display を得ず、部品を作らない。display の失敗の理由はそのまま返す | `a_failed_registration_opens_no_display_and_gives_its_reason`・`a_display_failure_is_returned_as_it_is` |
| ためたメッセージは `enumerate_adapters` の `messages` に 1 回だけ載る。`request_adapter` は取り出さない | `a_received_message_reaches_the_enumeration_once_with_its_kind` |
| display から作った部品は adapter を 1 件列挙し、adapter が在る間は context を壊さない | `a_display_becomes_a_part_that_lists_one_adapter` |
| ライブラリを開けない・display を得られないとき、GL だけの束ねた instance の作成は、理由の文を載せた `DeviceUnavailable` | `a_failure_before_the_display_leaves_no_gl_only_instance` |
| ライブラリを開けない・display を得られない・Apple の target で開かないとき、ほかの背後実装と束ねた instance は GL を集合から外し、理由を `backend_errors` に残す。列挙に GL の adapter は出ない | `a_failure_before_the_display_drops_gl_from_the_bundled_set` |
| context を作れなければ部品を作らず、理由の文を返して display を手放す | `a_context_that_is_not_created_gives_its_reason_without_a_part` |

メッセージの置き場と受け取る関数の登録は、プロセスで 1 つ。どの instance の列挙も置き場の全部を取り出すので、別の instance や、作成に失敗した部品のときのメッセージも混ざる。
登録は、このプロセスのほかの EGL の利用者の登録を置き換える。ほかの利用者が後で登録し直すと受け取りは止まり、この crate は気付かない。登録は解除しない。
同じプロセスのほかの EGL の利用者の呼び出しのメッセージも受ける。

## 関連

- [gl-egl-setup](gl-egl-setup.md)
- [gl-backend-skeleton](gl-backend-skeleton.md)
