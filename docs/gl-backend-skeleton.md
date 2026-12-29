# GL の背後実装の骨格の所在

契約の crate（`crates/contract`）にある GL（GLES）の背後実装の feature・モジュール・target ごとの子・試験用の模擬と照らす道具と、それを確かめる型検査・試験の所在を置く。
対応は TASK-2583・TASK-2587・TASK-2597・TASK-2598・TASK-2643（private spec 側の記録に従う。ポインタのみ）。

## feature とモジュール

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| feature | `backend-gl = ["contract-core", "sync-request", "dep:libloading"]`。`default` に入っていない | `grep -n '^backend-gl\|^default' crates/contract/Cargo.toml` |
| モジュール | `lib.rs` の `pub mod backend_gl`。feature `backend-gl` を有効にし、かつ wasm32 でないときだけ在る。宣言に `#[allow(unsafe_code)]` が付く | `grep -n -B 3 'pub mod backend_gl' crates/contract/src/lib.rs` |
| 子 | `egl`（中に `display`・`setup`）・`wgl`・`adapter`・`bind_group`・`binding`・`buffer`・`clear`・`context`・`debug`・`device`（中に `bind_groups`・`query_sets`・`readback`・`samplers`・`submission`・`textures`）・`encoder`・`fence`・`format`・`gl`（中に `load`）・`info`・`query`・`sampler`・`texture`・`version` の 19 個と、試験のビルドにだけ在る `checks`・`simulation`・`values` の 3 つ。どれも private で、公開の項目を持たない | `cat crates/contract/src/backend_gl.rs crates/contract/src/backend_gl/*.rs crates/contract/src/backend_gl/{device,egl,gl}/*.rs` |
| 外部の依存 | `libloading` の 1 件。呼ぶのは `egl` だけ | `grep -n '^backend-gl\|^libloading' crates/contract/Cargo.toml` |

## target ごとの子

`crates/contract/src/backend_gl.rs` の `cfg` で決まる。

| 子 | 条件 | Windows | Windows 以外 | wasm32 |
| -- | ---- | ------- | ------------ | ------ |
| `egl` | `not(target_os = "windows")` | 無い | 在る | 無い（親のモジュールが無い） |
| `wgl` | `target_os = "windows"` | 在る | 無い | 無い（同上） |
| `adapter` | なし | 在る | 在る | 無い（同上） |
| `binding` | なし | 在る | 在る | 無い（同上） |
| `buffer` | なし | 在る | 在る | 無い（同上） |
| `clear` | なし | 在る | 在る | 無い（同上） |
| `context` | なし | 在る | 在る | 無い（同上） |
| `debug` | なし | 在る | 在る | 無い（同上） |
| `device` | なし | 在る | 在る | 無い（同上） |
| `encoder` | なし | 在る | 在る | 無い（同上） |
| `fence` | なし | 在る | 在る | 無い（同上） |
| `format` | なし | 在る | 在る | 無い（同上） |
| `gl` | なし | 在る | 在る | 無い（同上） |
| `info` | なし | 在る | 在る | 無い（同上） |
| `query` | なし | 在る | 在る | 無い（同上） |
| `sampler` | なし | 在る | 在る | 無い（同上） |
| `texture` | なし | 在る | 在る | 無い（同上） |
| `version` | なし | 在る | 在る | 無い（同上） |
| `checks`・`simulation`・`values` | `test` | 試験のビルドにだけ在る | 試験のビルドにだけ在る | 無い（同上） |

## EGL の display を得る経路

`crates/contract/src/backend_gl/egl/display.rs` にある（TASK-2597 のポインタ）。`#![forbid(unsafe_code)]` で、EGL の関数もネイティブのポインタも持たない。
`select` が上の行から順に見て、最初に当てはまる経路を選ぶ。

| 経路 | 選ぶとき | 呼び出し |
| ---- | -------- | -------- |
| `Wayland` | Wayland で、`EGL_EXT_platform_wayland` がある | `eglGetPlatformDisplay`（`0x31D8`） |
| `X11` | Xlib で、`EGL_EXT_platform_x11` がある | `eglGetPlatformDisplay`（`0x31D5`） |
| `AngleX11` | Xlib で、`EGL_ANGLE_platform_angle` がある | `eglGetPlatformDisplay`（`0x3202`）。debug layers の属性は `InstanceFlags::VALIDATION` に従う |
| `Xcb` | XCB で、`EGL_EXT_platform_xcb` がある | `eglGetPlatformDisplay`（`0x31DC`）。属性で screen の番号を渡す |
| `Surfaceless` | `EGL_MESA_platform_surfaceless` がある | `eglGetPlatformDisplay`（`0x31DD`） |
| `Default` | 上のどれでもない | `eglGetDisplay` |

- 上の 4 行は、`eglGetPlatformDisplay` があるときだけ選ぶ。`Surfaceless` の行に当てはまって `eglGetPlatformDisplay` が無いときは失敗になる（`without_the_platform_function_only_the_default_display_is_left`）
- 拡張の名前は、空白で区切った 1 つずつの全体で比べる（`extension_names_are_compared_whole`）
- `open_display` は、拡張の文字列を読み、経路を選び、取得を 1 回だけ呼ぶ。失敗しても、ほかの経路は試さない（`a_failed_platform_call_is_returned_without_trying_another_route`）
- 拡張の文字列が読めないときは、空と同じに扱う（`unreadable_extensions_leave_the_default_display`）
- 開くライブラリの名前は `library_names` が持つ。Apple の target は `libEGL.dylib`、ほかは `libEGL.so.1`・`libEGL.so` の順（`library_names_are_tried_in_order`）。開く入口は Apple の target で開かない（[gl-egl-context](gl-egl-context.md)）
- 失敗は `OpenFailure` で、どれも `ContractError::DeviceUnavailable` になる（`every_failure_is_device_unavailable_with_its_reason_and_cause`）

### EGL の呼び出し

`crates/contract/src/backend_gl/egl.rs` にある。

| 型・関数 | 事実 | 試験（`backend_gl::egl::tests`） |
| -------- | ---- | ---- |
| `Functions` | EGL の関数ポインタの表。`eglGetPlatformDisplay` は無くてもよく、ほかの 6 つ（`eglGetError`・`eglQueryString`・`eglGetDisplay`・`eglInitialize`・`eglTerminate`・`eglChooseConfig`）は、無ければ失敗。開いたライブラリは、プロセスが終わるまで閉じない | `a_library_that_does_not_exist_is_not_opened`・`a_library_without_the_functions_is_a_failure` |
| `NativeDisplay` | ウィンドウシステムへの接続。`unsafe fn` の `new` で作る。得た `Display` は、もとの接続より長く生きない。接続は、`Initialized` を破棄するまで閉じない約束 | `each_route_passes_its_pointer_and_terminated_attributes` |
| `Initialized` | 初期化した display。drop で、同じ display のほかの値が残っていなければ `eglTerminate` を呼ぶ | `a_display_is_initialized_for_each_value_and_terminated_with_the_last`・`a_failed_initialization_is_not_terminated` |
| `EglDisplay` | 初期化した display と、版・拡張・config の答え。用意の途中で失敗したら、初期化を取り消す | `a_failure_after_the_initialization_terminates_the_display`・`only_a_counted_config_that_is_not_null_is_used` |
| `open` | ライブラリを開き、経路を選んで display を得て、初期化して config を選ぶ | — |

- 試験は模擬の関数ポインタを使い、EGL のライブラリを開かない
- `eglChooseConfig` に渡す並びは、名前と値の組の後が `EGL_NONE` のものだけで、違えば panic する（`attributes_that_end_in_the_place_of_a_value_are_not_passed`・`attributes_that_do_not_end_in_egl_none_are_not_passed`）
- 経路と接続の種類が合わないとき、`eglGetPlatformDisplay` が無いときは、呼ばずに失敗を返す（`a_missing_platform_function_or_another_window_system_is_not_called`）

## GL の関数の表と印

`crates/contract/src/backend_gl/gl.rs` にある（TASK-2587・TASK-2607・TASK-2608 のポインタ）。

| 型 | 事実 | 試験（`backend_gl::gl::tests`） |
| -- | ---- | ---- |
| `Functions` | GL の関数ポインタの表。情報を読む関数 3 つ、エラーを読む `glGetError`、画素の行をそろえる `glPixelStorei`、vertex array object・バッファ・framebuffer を作る・使う・消す関数 9 つ、シェーダーとプログラムを作る・確かめる・消す関数 10 個、sync を作る・確かめる・待つ・消す関数 4 つ、`glFlush`・`glFinish`、`glMemoryBarrier`（[gl-device](gl-device.md)）、テクスチャと renderbuffer の関数 15 個（[gl-texture-create](gl-texture-create.md)）、sampler を作る・設定する・消す関数 4 つ（[gl-sampler-create](gl-sampler-create.md)）、query の関数 7 つ（[gl-query-set](gl-query-set.md)）を持つ。`unsafe fn` の `new` で作り、呼ぶには `Current` が要る | `driver_strings_are_copied` |
| `Current` | このスレッドで context が current であることの印。`unsafe fn` の `new` で作り、`Send` でも `Sync` でもない。drop で、渡された `HoldsCurrent` の値を捨てる。同じ `Functions` で作る印は、同じ context の印に限る（`new` の条件） | `the_mark_stays_on_its_thread`・`dropping_the_mark_releases_the_holder` |
| 作った物の名前の型 | [gl-texture-create](gl-texture-create.md) の「作った物の名前の型」 | - |
| `IntegerName` | 整数の問い合わせの名前。値を 1 つだけ書く名前の定数だけを持ち、ほかの番号からは作れない | `driver_integer_is_zero_when_nothing_is_written` |

- 文字列は写して返す。null は `None`、UTF-8 でない並びは置き換える
- 拡張の名前は、1 つでも null なら全体が `None` になる（`driver_extensions_need_every_name`）

## 模擬

試験のビルドにだけ在り、ドライバーもライブラリも呼ばない。どのファイルも `#![forbid(unsafe_code)]`。

| 置き場 | 持つもの |
| ------ | -------- |
| `crates/contract/src/backend_gl/values.rs` | GL・EGL・WGL の値の表（`Values`）と、土台の表 `SAMPLE`。表の出どころは `Source` で、作った値は `Simulated`、ドライバーの値を書き取ったものは `Recorded` |
| `crates/contract/src/backend_gl/simulation.rs` | 呼び出しの名前の一覧（`GlCall`・`EglCall`・`WglCall`）、失敗の差し込み、回ごとに変わる値の返し、受けた順の記録（`Simulation`） |
| `crates/contract/src/backend_gl/checks.rs` | 呼び出しの列を期待の表（`Row` の並び）と照らす `compare_calls`・`assert_calls` と、拒否の間に呼び出しが無いことを照らす `rejected_before_gl` |

- `Current::simulated` で作った印は、`gl` の同じ関数から表の値を返す。ドライバーの関数には届かない
- 失敗は、呼び出しの名前と回（毎回か、何回目か）で差し込む。失敗した呼び出しは値を作らず、番号を返す
- `Simulation::unused_failures` は、1 回も当たらなかった失敗を返す
- 値の表に無い整数を読むと panic する
- 物を作る呼び出しに失敗を差し込むと、名前が 0 のときと同じになる。コンパイルとリンクの成否の問い合わせに差し込むと、コンパイルやリンクの失敗と同じになる（どちらも `gl::tests::simulated_failures_look_like_the_driver_ones`）。`glGetError` に差し込むと、差し込んだ番号がエラーとして読まれる（`gl::tests::simulated_objects_are_logged_with_their_arguments`）
- `Values::record_lines` は `gl-env: <欄>=<値>` の行を返す。`source` の行が `simulated` か `recorded:<名前>` になる
- 呼び出しの名前を足すときは `calls!` に 1 行足す。`each_call_fails_alone` が一覧の全部を回る

コマンドは `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl`。

## 模擬の使い方

`backend_gl` の子の単体試験から使う（TASK-2643 のポインタ）。

| すること | 使うもの | 試験（`backend_gl` の下） |
| -------- | -------- | ---- |
| 版・拡張・整数の値を決める | `Values`・`GlValues` の表。`..SAMPLE.gl` で一部の欄だけを替える | `values::tests::every_combination_of_version_and_extensions_is_returned` |
| GL のエラー・作った物の名前・sync object の状態・query の結果を決める | `Simulation::answering(呼び出し, 値の並び)`。`Simulation::answer` が渡した順に 1 つずつ返し、残りが無ければ panic する | `simulation::tests::answers_are_returned_in_order_for_each_call`・`a_missing_answer_is_not_zero` |
| 呼び出しを失敗させる | `Simulation::failing(呼び出し, 回, 番号)`。失敗した呼び出しは値を使わない | `simulation::tests::a_failed_call_keeps_its_answer` |
| 模擬の印を作る | `Current::simulated(模擬, 値, Box::new(NoContext))` | `checks::tests::the_calls_of_the_gl_functions_match_the_table` |
| 1 つの操作の間の呼び出しだけを取り出す | `Simulation::during(操作)` | `checks::tests::only_the_calls_of_the_operation_are_returned` |
| 呼び出しの列を表と照らす | `assert_calls(受けた列, &[Row::passes(呼び出し, 引数), Row::fails(呼び出し, 引数)])`。名前・引数・失敗の有無・順番・数の最初の違いを示して panic する | `checks::tests::every_kind_of_difference_is_shown` |
| 照らした結果を共通の試験の枠へ渡す | `Verdict::from(&compare_calls(..))`。feature `test-support` のビルドだけ（[test-frame](test-frame.md)） | `checks::tests::the_result_becomes_a_verdict_of_the_test_frame` |
| 契約の側の拒否が GL に届かないことを照らす | `rejected_before_gl(模擬, 操作)`。失敗の値を返すので、種類は試験の側で照らす | `checks::tests::a_rejection_without_calls_returns_its_error`・`checks::layer_tests::a_layer_rejection_does_not_reach_gl` |

- `rejected_before_gl` は、模擬が操作の前に呼び出しを 1 回も受けていないと panic する
- 試験の終わりに `Simulation::unused_answers`・`unused_failures` が空であることを照らすと、使われなかった値と失敗が分かる
- 共通の試験の枠の `Backend`・`MachineCombination` に GL の値は無い。`judge` は `MachineCombination` の宣言を受けるので、模擬の試験では使わない
- `checks::layer_tests` は feature `api-validation` のビルドで流れ、`ValidationLayer`（[validation-layer](validation-layer.md)）で包んだ試験用の device を使う

コマンドは `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl,test-support,api-validation --lib backend_gl`。

## 型検査の所在

| 検査 | 置き場 | 確かめること | コマンド | 走る場所 |
| ---- | ------ | ------------ | -------- | -------- |
| `backend_gl_module_is_visible` | `crates/contract/tests/backend_cfg_gate.rs` | モジュールのパスが解決できる | `cargo test -p fandhe-silicon-contract --features backend-gl --test backend_cfg_gate` | 手元と CI（`make verify`・`make build-profiles` でも流れる） |
| `make wasm-backend-check` | `scripts/wasm-backend-check.sh` | wasm32 に `backend_gl` が無い（[wasm32-backend-check](wasm32-backend-check.md)） | `make wasm-backend-check` | 手元と CI |
| `make gl-target-check` | `scripts/gl-target-check.sh` | `x86_64-unknown-linux-gnu` と `x86_64-pc-windows-msvc` の 2 つの target で、在る子は private のエラー（`E0603`）、無い子は解決できないエラー（`E0432`）になることを行ごとに照らす | `make gl-target-check` | 手元と CI（`verify` ジョブ） |
| `make gl-windows-clippy` | `scripts/gl-windows-clippy.sh` | `x86_64-pc-windows-msvc` で、契約の crate の `backend-gl` だけの組が、試験を含めて clippy の警告なしで通る | `make gl-windows-clippy` | 手元と CI（`verify` ジョブ） |

- `make gl-target-check` は型検査だけでリンクしない。2 つの target の依存を先に取得する。target が未導入のときと、依存を取得できないときは終了コード 2 で止まる
- `make gl-target-check` の回帰テストは `make test-gl-target-check`（`scripts/test-gl-target-check.sh`）
- `make gl-windows-clippy` の回帰テストは `make test-gl-windows-clippy`（`scripts/test-gl-windows-clippy.sh`）

## `unsafe` の個数の試験

| 置き場 | 試験 | コマンド |
| ------ | ---- | -------- |
| `crates/contract/tests/backend_gl_unsafe_count.rs` | `backend_gl_unsafe_count_matches_expected` | `cargo test -p fandhe-silicon-contract --features backend-gl --test backend_gl_unsafe_count` |

個数が変わるときの扱いは [unsafe-policy](unsafe-policy.md)。

## 関連

- [unsafe-policy](unsafe-policy.md)
- [gl-egl-setup](gl-egl-setup.md)
- [gl-texture-create](gl-texture-create.md)
- [gl-buffer-create](gl-buffer-create.md)
- [gl-binding-slots](gl-binding-slots.md)
- [contract-backend-set](contract-backend-set.md)
- [wasm32-backend-check](wasm32-backend-check.md)
- [contract-feature-check](contract-feature-check.md)
- [gl-adapter](gl-adapter.md)
- [gl-command-encoder](gl-command-encoder.md)

## 完了の条件の確かめ（6/6）

private spec 側の記録に従う（ポインタのみ）。
時点のコミット: `5f7d6f13a73deebe16a10a80fe12b844c8b15b97`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 1/6〜5/6 の squash と PR | `git merge-base --is-ancestor <squash> <時点のコミット>` | `aa36e20b`（#22779）・`683fe762`（#22794）・`cade26af`（#22841）・`cb3259ed`（#22854）・`d77c2c5d`（#22860）。どれも終了コード 0 |
| 2 | 2 つの target の型検査（手元） | `make gl-target-check` | 終了コード 0。10 行がすべて `result=ok` |
| 3 | 型検査の回帰テスト（手元） | `make test-gl-target-check` | 終了コード 0。67 passed、0 failed |
| 4 | wasm32 の検査（手元） | `make wasm-backend-check` | 終了コード 0。4 構成がすべて一致 |
| 5 | モジュールの可視性と `unsafe` の個数（手元） | `cargo test -p fandhe-silicon-contract --features backend-gl --test backend_cfg_gate --test backend_gl_unsafe_count` | 終了コード 0。`backend_gl_module_is_visible` と `backend_gl_unsafe_count_matches_expected` が ok |
| 6 | 依存の増減 0 | 5 つの squash ごとに `git show --name-only --format= <squash> -- '*.lock' deps-approved.toml Cargo.toml .github` と `crates/contract/Cargo.toml` の差 | 前者の出力は空。後者の差は 1/6 の feature の行とコメントだけ |
| 7 | main の push の CI | `gh run view 51085731230` と `git merge-base --is-ancestor d77c2c5d e3bde0d7` | run `51085731230`（headSha `e3bde0d7ab4ce794c7182788822a5c1ba8e2f57d`）は completed / success。祖先の確かめは終了コード 0 |

上の時点のコミットでは、`make gl-target-check` と `make test-gl-target-check` は CI では流れない。

`make gl-target-check` と `make wasm-backend-check` の `record:` の行。

```text
record: probe=linux_module target=x86_64-unknown-linux-gnu features=backend-gl path=backend_gl expect=pass code=- result=ok
record: probe=linux_egl target=x86_64-unknown-linux-gnu features=backend-gl path=backend_gl::egl expect=fail code=E0603 result=ok
record: probe=linux_gl target=x86_64-unknown-linux-gnu features=backend-gl path=backend_gl::gl expect=fail code=E0603 result=ok
record: probe=linux_wgl target=x86_64-unknown-linux-gnu features=backend-gl path=backend_gl::wgl expect=fail code=E0432 result=ok
record: probe=linux_off target=x86_64-unknown-linux-gnu features=contract-core path=backend_gl expect=fail code=E0432 result=ok
record: probe=windows_module target=x86_64-pc-windows-msvc features=backend-gl path=backend_gl expect=pass code=- result=ok
record: probe=windows_wgl target=x86_64-pc-windows-msvc features=backend-gl path=backend_gl::wgl expect=fail code=E0603 result=ok
record: probe=windows_gl target=x86_64-pc-windows-msvc features=backend-gl path=backend_gl::gl expect=fail code=E0603 result=ok
record: probe=windows_egl target=x86_64-pc-windows-msvc features=backend-gl path=backend_gl::egl expect=fail code=E0432 result=ok
record: probe=windows_off target=x86_64-pc-windows-msvc features=contract-core path=backend_gl expect=fail code=E0432 result=ok
record: commit=5f7d6f13a73d configs=4 check=4/4 module=4/4 sdk_wasm32_total=0 sdk_native_total=3
```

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

## CI の実行（TASK-2584 の 4/4）

private spec 側の記録に従う（ポインタのみ）。
時点のコミット: `9f20d15c09a8ae41c0ec2000ace510e0f3c26774`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 1/4〜3/4 の squash と PR | `git merge-base --is-ancestor <squash> <時点のコミット>` | `35ed0e6c`（#22884）・`1fdd5834`（#22888）・`66f57007`（#22922）。どれも終了コード 0 |
| 2 | main の push の CI | `gh run view 51300689131 --json status,conclusion,headSha` と `git merge-base --is-ancestor 66f57007 66f57007159252fa67623134d441037ddadce8de` | run `51300689131`（headSha `66f57007159252fa67623134d441037ddadce8de`）は completed / success。祖先の確かめは終了コード 0 |
| 3 | `verify` ジョブに足した 5 つの step | 下のコマンド | `Install Rust target (x86_64-pc-windows-msvc)`・`make gl-target-check`・`make test-gl-target-check`・`make gl-windows-clippy`・`make test-gl-windows-clippy` がすべて success |
| 4 | 2 つの target の型検査（CI） | 同じジョブのログの `record:` の行 | 10 行がすべて `result=ok` |
| 5 | 回帰テスト 2 本（CI） | 同じジョブのログの `passed` の行 | `test-gl-target-check` は 67 passed、0 failed。`test-gl-windows-clippy` は 11 passed、0 failed |
| 6 | Linux の `backend-gl` だけの組の build・clippy・test（CI） | 同じジョブのログの `[build-profiles.sh]` の行と、`make build-profiles` の step の結論 | 下の 3 行が流れ、step は success |

step の結論を取ったコマンド。

```bash
gh run view 51300689131 --json jobs --jq '.jobs[] | select(.name | startswith("make verify (")) | .steps[] | select(.name | test("gl-|pc-windows")) | "\(.name) \(.conclusion)"'
```

`make gl-target-check` の `record:` の行と、`backend-gl` だけの組の `[build-profiles.sh]` の行。

```text
record: probe=linux_module target=x86_64-unknown-linux-gnu features=backend-gl path=backend_gl expect=pass code=- result=ok
record: probe=linux_egl target=x86_64-unknown-linux-gnu features=backend-gl path=backend_gl::egl expect=fail code=E0603 result=ok
record: probe=linux_gl target=x86_64-unknown-linux-gnu features=backend-gl path=backend_gl::gl expect=fail code=E0603 result=ok
record: probe=linux_wgl target=x86_64-unknown-linux-gnu features=backend-gl path=backend_gl::wgl expect=fail code=E0432 result=ok
record: probe=linux_off target=x86_64-unknown-linux-gnu features=contract-core path=backend_gl expect=fail code=E0432 result=ok
record: probe=windows_module target=x86_64-pc-windows-msvc features=backend-gl path=backend_gl expect=pass code=- result=ok
record: probe=windows_wgl target=x86_64-pc-windows-msvc features=backend-gl path=backend_gl::wgl expect=fail code=E0603 result=ok
record: probe=windows_gl target=x86_64-pc-windows-msvc features=backend-gl path=backend_gl::gl expect=fail code=E0603 result=ok
record: probe=windows_egl target=x86_64-pc-windows-msvc features=backend-gl path=backend_gl::egl expect=fail code=E0432 result=ok
record: probe=windows_off target=x86_64-pc-windows-msvc features=contract-core path=backend_gl expect=fail code=E0432 result=ok
[build-profiles.sh] cargo build -p fandhe-silicon-contract --no-default-features --features backend-gl
[build-profiles.sh] cargo clippy -p fandhe-silicon-contract --all-targets --no-default-features --features backend-gl -- -D warnings
[build-profiles.sh] cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl
```

## 完了の条件の確かめ（TASK-2643 の 4/4）

private spec 側の記録に従う（ポインタのみ）。
時点のコミット: `006039d0f7ebbb366ea9f47a3cba92e445b986ff`。手元の確かめは、このコミットにこの頁の変更を当てた作業木で流した。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 1/4〜3/4 の squash と PR | `git merge-base --is-ancestor <squash> <時点のコミット>` | `39c102bc`（#22938）・`c04a31bb`（#22942）・`006039d0`（#22943）。どれも終了コード 0 |
| 2 | `backend-gl` だけの組の単体試験と `unsafe` の個数の試験（手元） | `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib --test backend_gl_unsafe_count --test common_unsafe_count_samples` | 終了コード 0。`--lib` は 36 passed、`backend_gl_unsafe_count` は 1 passed、`common_unsafe_count_samples` は 16 passed。どれも 0 failed |
| 3 | 3 つの feature の組の単体試験（手元） | `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl,test-support,api-validation --lib backend_gl` | 終了コード 0。33 passed、0 failed |
| 4 | 「模擬の使い方」の表の試験（手元） | 3 の出力にある試験の名前との照らし | 表の 10 個がすべて出力にあり、ok |
| 5 | main の push の CI | `gh run view 51351848888` と `git merge-base --is-ancestor 006039d0 006039d0f7ebbb366ea9f47a3cba92e445b986ff` | run `51351848888`（headSha `006039d0f7ebbb366ea9f47a3cba92e445b986ff`）は completed / success。祖先の確かめは終了コード 0 |

## 完了の条件の確かめ（TASK-2597 の 8/8）

private spec 側の記録に従う（ポインタのみ）。
時点のコミット: `8d96a517875e73ad10286656790e46a8d9cb6c8d`。手元の確かめは、このコミットの写しの上で流した。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 2/8〜4/8 の squash と PR | `git merge-base --is-ancestor <squash> <時点のコミット>` | `4b18e4f6`（#22964）・`c055f020`（#22971）・`0ef2c419`（#23002）。どれも終了コード 0 |
| 2 | `backend-gl` だけの組の単体試験と `unsafe` の個数の試験（手元） | `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib --test backend_gl_unsafe_count --test common_unsafe_count_samples` | 終了コード 0。`--lib` は 117 passed、`backend_gl_unsafe_count` は 1 passed、`common_unsafe_count_samples` は 16 passed。どれも 0 failed |
| 3 | 経路ごとの display の取得 | 2 の出力の `each_route_makes_one_platform_call` | ok |
| 4 | 版が 1.4 のとき | 2 の出力の `version_1_4_gets_the_default_display_or_fails_for_surfaceless` | ok |
| 5 | display の取得の失敗 | 2 の出力の `a_failed_platform_call_is_returned_without_trying_another_route`・`a_missing_default_display_is_a_failure` | どちらも ok |
| 6 | ライブラリの名前の順と、ライブラリが無いとき | 2 の出力の `library_names_are_tried_in_order`・`a_missing_library_keeps_every_cause` | どちらも ok |
| 7 | 失敗の種類 | 2 の出力の `every_failure_is_device_unavailable_with_its_reason_and_cause` | ok |
| 8 | main の push の CI | `gh run view 51581749202 --json status,conclusion,headSha` と `git merge-base --is-ancestor 0ef2c419 ec571fccf40a7af8f43ba0094b2faf337f98ef67` | run `51581749202`（headSha `ec571fccf40a7af8f43ba0094b2faf337f98ef67`）は completed / success。祖先の確かめは終了コード 0 |

試験は EGL のライブラリを開かない。本物のライブラリでの結果は、この頁に無い。
