# GL の背後実装の EGL の display の用意（TASK-2598）

得た EGL の display を初期化して config を選ぶ処理の、判断だけを持つ子モジュールの所在と、その動きを確かめる試験を置く。
対応は TASK-2598（private spec 側の記録に従う。ポインタのみ）。display を得る経路と EGL の呼び出しは [gl-backend-skeleton](gl-backend-skeleton.md) にある。

## 所在と動き

`crates/contract/src/backend_gl/egl/setup.rs` にある。`#![forbid(unsafe_code)]` で、EGL の関数もネイティブのポインタも持たない。

| 項目 | 事実 | 試験（`backend_gl::egl::setup::tests`） |
| ---- | ---- | ---- |
| 使っている数 | `DisplayUses` が display の番地ごとに数える。初期化の失敗は数えず、終了の呼び出しは最後の 1 つだけが行う | `only_the_last_use_of_a_display_terminates_it`・`a_failed_initialization_is_not_counted`・`a_panic_inside_a_call_leaves_the_counts_usable` |
| 文字列 | vendor と拡張のどちらかを読めなければ失敗 | `an_unreadable_string_is_a_failure`・`the_strings_and_the_version_are_kept` |
| config の段 | `NativeRender`・`Presentation`・`OffScreen` の順に試し、最初に見つかったものを使う。Android は `NativeRender` を試さない | `the_first_config_from_the_highest_tier_is_used` |
| 段の条件 | 前の段の属性の並びに足す。`EGL_SURFACE_TYPE` は 2 回並ぶ。sRGB を持つときは `EGL_ALPHA_SIZE` 8 を足す | `each_tier_adds_to_the_conditions_of_the_previous_one` |
| 段のエラー | 番号を控えて次の段へ進む | `an_error_from_one_tier_moves_on_to_the_next` |
| config が無いとき | 失敗。控えた番号を持つ | `no_config_in_any_tier_is_a_failure` |
| 表示に使えるか | 選んだ段が `NativeRender`（Android と OHOS は `Presentation`）以上なら使える | `the_first_config_from_the_highest_tier_is_used` |
| sRGB の方式 | EGL 1.5 以上は core、1.5 未満で `EGL_KHR_gl_colorspace` があれば KHR、どちらも無ければ持たない。拡張の名前は全体で比べる | `the_srgb_kind_follows_the_version_and_the_extension` |

失敗は `SetupFailure` で、どれも `ContractError::DeviceUnavailable` になる（`every_failure_is_device_unavailable_with_its_reason`）。

コマンドは `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl::egl::setup`。

## 関連

- [gl-backend-skeleton](gl-backend-skeleton.md)
- [unsafe-policy](unsafe-policy.md)
