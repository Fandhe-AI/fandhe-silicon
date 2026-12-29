# GL の背後実装の EGL の context の作成（TASK-2599）

`backend-gl` の EGL の側（Windows 以外の target）で、context を作るところ。仕様の要点と理由は private spec 側の記録に従う（ポインタのみ）。

## 所在と動き

| 事柄 | 所在 |
| ---- | ---- |
| 開く入口 | `crates/contract/src/backend_gl/egl/display.rs` の `open_library` |
| 作り方の選び | `crates/contract/src/backend_gl/egl/creation.rs` の `create_context`（EGL の呼び出しは `ContextCalls` を通す） |
| EGL の呼び出し（`eglBindAPI`・`eglCreateContext`・`eglDestroyContext`） | `crates/contract/src/backend_gl/egl.rs` の `EglDisplay::into_context`・`EglContext` |

試験は `backend_gl::egl::display::tests`・`backend_gl::egl::creation::tests` と、EGL の呼び出しの分は `backend_gl::egl::tests`（模擬の関数ポインタ。本物の EGL は呼ばない）。呼ぶ製品のコードは無い。

| 事実 | 試験 |
| ---- | ---- |
| Apple の target では EGL のライブラリを開かず、`DeviceUnavailable` と理由を返す | `the_library_is_not_opened_on_apple_targets` |
| EGL が 1.5 未満で、`EGL_KHR_get_all_proc_addresses`（display の拡張）と `EGL_KHR_client_get_all_proc_addresses`（client の拡張）のどちらも無ければ、EGL の関数を呼ばずに失敗する | `without_a_way_to_look_up_the_functions_nothing_is_called` |
| EGL 1.4 以上で client API に `OpenGL` があれば、デスクトップの GL 3.3 を先に作り、作れなければ GLES 3 を作る | `desktop_gl_is_tried_first_and_gles_after_it_fails` |
| robust access は、EGL 1.5 以上は core、未満で `EGL_EXT_create_context_robustness` があれば拡張の属性。`EGL_BAD_ATTRIBUTE`・`EGL_BAD_MATCH`・`EGL_BAD_CONFIG` なら、core は拡張か無し、拡張は無しで作り直す。ほかのエラーは作り直さない。同じ API の中の作り直しを終えてから、次の API へ進む | `robust_access_falls_back_only_after_the_listed_errors`・`another_error_is_not_retried`・`desktop_gl_is_retried_without_robust_access_before_gles_is_tried` |
| `InstanceFlags::DEBUG` のとき、EGL 1.5 以上か `EGL_KHR_create_context` があれば debug の context を求める | `a_debug_context_is_asked_for_in_the_way_the_display_offers` |
| どちらの API でも作れなければ、両方の `eglGetError` の番号を載せた `DeviceUnavailable` | `when_neither_api_gives_a_context_both_errors_are_reported` |
| 選んだ config の上に、ほかの context と共有しない context を作り、落とすと context を破棄してから display を手放す | `a_context_is_created_on_the_chosen_config_and_destroyed_before_the_display`・`gles_is_bound_when_the_display_has_no_desktop_gl` |
| 作れなければ display を手放す。破棄の失敗の番号は読み捨てる | `a_display_without_a_context_is_terminated_and_nothing_is_destroyed`・`a_failed_destruction_leaves_no_error_behind` |

## 関連

- [gl-egl-setup](gl-egl-setup.md)
- [gl-backend-skeleton](gl-backend-skeleton.md)
