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

## 完了の条件の確かめ（TASK-2598 の 8/8）

private spec 側の記録に従う（ポインタのみ）。
時点のコミット: `ef6912100c38f8ecf6e647430c7c6e9f924a4dd1`。手元の確かめは、このコミットの作業木で流した。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 2/8・3/8 の squash と PR | `git merge-base --is-ancestor <squash> <時点のコミット>` | `ccdfb0dd`（#23048）・`b1332212`（#23055）。どちらも終了コード 0 |
| 2 | `backend-gl` だけの組の単体試験と `unsafe` の個数の試験（手元） | `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib --test backend_gl_unsafe_count --test common_unsafe_count_samples` | 終了コード 0。`--lib` は 146 passed、`backend_gl_unsafe_count` は 1 passed、`common_unsafe_count_samples` は 16 passed。どれも 0 failed |
| 3 | この頁の表と、[gl-backend-skeleton](gl-backend-skeleton.md) の「EGL の呼び出し」の表の試験（手元） | `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl::egl` | 終了コード 0（37 passed・0 failed）。この頁の表の 10 個と、「EGL の呼び出し」の表の 7 個は、どれも出力にあって ok |
| 4 | 製品のコードから `egl::open` を呼ぶ所が無いこと | `git grep -n -e 'egl::open' -e 'egl::' <時点のコミット> -- crates/contract/src ':!crates/contract/src/backend_gl/egl.rs' ':!crates/contract/src/backend_gl/egl/'` | 出力は空（終了コード 1） |
| 5 | main の push の CI | `gh run view 51704129738 --json status,conclusion,headSha` と `git merge-base --is-ancestor b1332212 266134556f8987b9421df9373a5c1ab8281b7893` | run `51704129738`（headSha `266134556f8987b9421df9373a5c1ab8281b7893`）は completed / success。祖先の確かめは終了コード 0 |
| 6 | 依存の記録が変わっていないこと | `git show --name-only --format= <squash> -- Cargo.lock deps-approved.toml`（2/8・3/8 の squash ごと） | どちらも出力は空 |

試験は EGL のライブラリを開かない。本物のライブラリでの結果は、この頁に無い。

## 関連

- [gl-backend-skeleton](gl-backend-skeleton.md)
- [unsafe-policy](unsafe-policy.md)
