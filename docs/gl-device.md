# GL の背後実装の device（TASK-2599・TASK-2607・TASK-2608・TASK-2610）

GL の背後実装の context の順番と、device を開く処理・落とすときの片付け・sRGB のクリアのプログラム・名前を送るかの門・GL の関数の読み込みの所在と、模擬で確かめた動きを置く。
対応は TASK-2599・TASK-2607・TASK-2608・TASK-2610（private spec 側の記録に従う。ポインタのみ）。

## context の順番

`crates/contract/src/backend_gl/context.rs` にある（TASK-2607 のポインタ）。`#![forbid(unsafe_code)]` で、公開の項目を持たない。
`SharedContext` は、context を current にする口（`MarkSource`）1 つと、使う順番を持つ。GL を呼ぶ側は `enter` が返す値を持つ間だけ GL を呼べる。

| 項目 | 事実 | 試験（`backend_gl::context::tests`） |
| ---- | ---- | ---- |
| 排他 | 同時に中に居るのは 1 つのスレッドだけ | `only_one_thread_is_inside_at_a_time` |
| 待つ時間の上限 | EGL の context は 6 秒、WGL の context は 1 秒 | `the_wait_limit_depends_on_the_target` |
| 順番が来ないとき | 上限まで待って失敗する。current にする呼び出しも GL の呼び出しもしない。順番を持っているスレッドが重ねて呼んだときも同じ | `a_turn_that_never_comes_makes_no_call` |
| 順番が来たとき | 待っているスレッドが取る | `a_waiting_thread_takes_the_turn_when_it_is_released` |
| 先を譲る（`let_waiting_threads_go_first`） | 順番を待っているスレッドがあれば、そのうちの 1 つが順番を取るまで戻らない。順番は取らない | `a_released_turn_goes_to_the_waiting_thread_first`・`giving_way_ends_when_one_of_the_waiting_threads_has_the_turn` |
| 先を譲る時間 | 待っているスレッドが無いときと、順番がもう取られているときは、すぐ返る。誰も順番を取らなくても、10 ミリ秒で返る | `giving_way_returns_at_once_when_nobody_waits`・`giving_way_returns_at_once_when_a_waiting_thread_already_has_the_turn`・`giving_way_is_bounded_when_no_waiting_thread_takes_the_turn` |
| 待っているスレッドの数 | 順番を取れずに時間切れになったスレッドと、順番を持ったまま panic したスレッドは、数に残らない | `a_thread_that_stops_waiting_is_no_longer_counted` |
| 順番を待たない（`try_enter_now`） | 順番が空いていなければ、待たずに失敗する | `a_taken_turn_is_not_waited_for_when_asked_not_to` |
| 放す順 | 印を落としてから、順番を次へ渡す | `the_mark_is_dropped_before_the_turn_is_released` |
| 印を作れない・持っている間の panic | 順番は放される | `a_failed_mark_and_a_panic_release_the_turn` |
| 失敗の見分け | `try_enter` は、順番が来ないときと印を作れないときを別の値で返す。`enter` は同じ理由を文字列で返す | `a_turn_that_never_comes_and_a_missing_mark_are_told_apart` |
| 取っておくエラー | `keep_errors` に渡した GL のエラーは、`take_kept_errors` が取り出すまで、読んだ順に残る。同じ番号は 1 つにする | `kept_errors_stay_in_order_until_they_are_taken_once` |

- 口は、取った順番の値を引数に受ける。その値は `context.rs` の外では作れない
- 待つ部品は標準ライブラリの `Mutex` と `Condvar` だけで作る。錠の中で走るのは、使用中かどうか・待っている数・順番が取られた回数の読み書きだけ
- 試験は模擬の口を使い、上限を縮めた値で流す
- CI が `the_wait_limit_depends_on_the_target` を実行するのは Windows 以外の target だけ。Windows の 1 秒は CI では型検査までで、実行して確かめない

コマンドは `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl::context`。

## device を開く処理と片付け

`crates/contract/src/backend_gl/device.rs` にある（TASK-2607 のポインタ）。`#![deny(unsafe_code)]`（`unsafe` を持つ子は `compute_dispatch` と `indirect_dispatch` だけで、ほかの子は各自が `forbid` する）で、公開の項目を持たない。
context を current にする口（`MarkSource`）を製品の側で実装する型は `EglSource`（`egl.rs`）と `WglSource`（`wgl/system.rs`。Windows だけ）。利用者のビルドでは、束ねた instance の GL の部品から作る（[gl-egl-context](gl-egl-context.md) の「公開の instance からの到達」）。

| 項目 | 事実 | 試験（`backend_gl::device::tests`） |
| ---- | ---- | ---- |
| 開く | 順番を取り、`GL_UNPACK_ALIGNMENT`・`GL_PACK_ALIGNMENT` を 1 にし、vertex array object（作って束縛する）、0 で埋めた 256 KiB のバッファ、描画用とコピー用の framebuffer を順に作る。最後に `glGetError` を読み切る | `opening_makes_the_objects_and_dropping_deletes_each_once` |
| 落とす | 順番を取り、作ったのと逆の順に 1 回ずつ消す | 同上 |
| 名前を作れないとき | そこで止め、エラーを読み切り、それまでに作った物を 1 回ずつ消して `DeviceUnavailable` | `each_failed_creation_deletes_what_was_made_and_ends_the_context` |
| 最後にエラーがあるとき | 全部の物を 1 回ずつ消して `DeviceUnavailable` | `an_error_at_the_end_deletes_everything` |
| 前の device が残したエラー | 2 回目からは、物を作る前に読み切って取っておき、次の投入の失敗にする。続けられないエラーなら `DeviceUnavailable` | `an_error_left_by_an_earlier_device_is_kept_and_the_next_one_opens`・`a_fatal_error_left_by_an_earlier_device_stops_the_next_opening` |
| メモリ不足の後 | 名前を作れなかったか、読んだエラーに `GL_OUT_OF_MEMORY` があった context では、次からは GL の関数を呼ばずに `DeviceUnavailable`。ほかのエラーの後は、もう 1 回開ける | `each_failed_creation_deletes_what_was_made_and_ends_the_context`・`an_error_at_the_end_deletes_everything`・`a_context_that_failed_without_running_out_of_memory_opens_again` |
| エラーが無くならないとき | 16 回で読むのをやめ、エラーがあったものとして扱う | `a_driver_that_repeats_an_error_does_not_hang_the_opening` |
| 順番が来ないとき | 開く処理は `DeviceUnavailable`。落とすときは物を残す。どちらも呼び出しは 1 回もしない | `without_the_turn_nothing_is_called_and_the_objects_are_left` |
| 印を作れないとき | 順番が来ないときと同じで、GL の関数は呼ばない | `a_missing_mark_calls_no_gl_function` |
| 要求 | `Shared`・`Imported` は `Unsupported`、`CpuOnly` は `InvalidCombination`、`Graphics` は feature `graphics` が無ければ `InvalidCombination`。順番を取る前に返す。feature `graphics` があれば `Graphics` の要求で開ける | `a_request_it_cannot_serve_is_rejected_before_any_call`・`a_graphics_request_opens_with_the_feature` |
| device の情報 | 世代は作るたびに増え、診断の背後実装の名前は `gl`。device が在る間は context が落ちない | `the_device_describes_itself_and_keeps_the_context_alive` |
| 操作 | バッファの確保と解放・メモリの報告と最大の戻し（[gl-buffer-create](gl-buffer-create.md)）と、0 クリアとコピー（[gl-buffer-transfer](gl-buffer-transfer.md)）、対応付け・解除とビュー（[gl-buffer-map](gl-buffer-map.md)）のほかは、メモリの操作は `Unsupported`、この device が返していない投入の印の問合せは `Lost`、上限はどれも 0。投入と待ちは [gl-submit](gl-submit.md)。`Unsupported` を返す操作と、返していない印の問合せ・上限の問合せは、GL の関数を呼ばない | `every_other_operation_is_unsupported_and_calls_no_gl_function` |
| バッファの計数器と割り当ての報告 | 開いた直後は、作成と解放も下位の確保も 0、報告は空。遅延解放の件数は 0。開くときに作る 0 で埋めたバッファは数えない（[device-resource-report](device-resource-report.md)） | 同上 |

- 残した物は、context が終わるまで消えない
- 失敗の文字列は約束にしない
- `a_graphics_request_opens_with_the_feature` は、feature `graphics` を足した組（`--features backend-gl,graphics`）にだけ在る

コマンドは `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl::device`。

## sRGB のクリアのプログラム

`crates/contract/src/backend_gl/clear.rs` の `create_program` と、`crates/contract/src/backend_gl/shaders/` の `clear.vert`・`clear.frag` にある（TASK-2608 のポインタ）。
adapter が「シェーダーでクリアする」と決めた context（[gl-adapter](gl-adapter.md) の「sRGB のクリアの判定」）の device だけが、開くときに作る。

| 項目 | 事実 | 試験（`backend_gl` の下） |
| ---- | ---- | ---- |
| 作るとき | framebuffer の後に、頂点とフラグメントのシェーダーを順に作ってコンパイルし、プログラムを作って付け、リンクし、シェーダーを消す。`glGetError` を読み切るのはその後 | `device::tests::the_clear_program_is_made_last_and_deleted_first` |
| 落とすとき | プログラムを最初に消す | 同上 |
| 要らないとき | シェーダーもプログラムも作らない | `adapter::tests::a_device_has_a_clear_program_only_for_an_affected_renderer`・`device::tests::opening_makes_the_objects_and_dropping_deletes_each_once` |
| コンパイルかリンクの失敗 | 作った物を 1 回ずつ消して `DeviceUnavailable`。文字列に、クリアのシェーダーと、失敗した処理を書く。`GL_OUT_OF_MEMORY` が無ければ、同じ context でもう 1 回開ける | `device::tests::a_clear_shader_that_does_not_build_fails_the_opening_and_leaves_nothing`・`device::tests::a_context_whose_clear_shader_failed_opens_again` |
| シェーダーかプログラムの名前を作れないとき | ほかの物と同じ。作った物を 1 回ずつ消して `DeviceUnavailable` にし、その context では次からも開けない | 上の行の 1 つ目の試験・`device::tests::an_injected_failure_while_building_the_clear_program_leaves_nothing` |
| 最後にエラーがあるとき | プログラムも消す | `device::tests::an_error_after_the_clear_program_deletes_it_too` |
| ソースの先頭の版 | デスクトップの context は `#version 330 core`、GLES の context は `#version 300 es`。後ろのソースは同じ | `clear::tests::the_sources_start_with_the_version_of_the_context` |

- ドライバーが返すコンパイルとリンクの記録の文は読まない
- 模擬はシェーダーをコンパイルしない
- `precision` の行は GLSL ES のためにある

コマンドは `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl`。

## 名前を送るかの門

`crates/contract/src/backend_gl/debug.rs` の `Labels` にある（TASK-2610 のポインタ）。`#![forbid(unsafe_code)]`。device が開くときに 1 つ持つ。

| 項目 | 事実 | 試験 |
| ---- | ---- | ---- |
| 送る条件 | adapter が debug の関数を使うと選び（[gl-adapter](gl-adapter.md) の「debug の関数の選び方」）、instance の旗に `DISCARD_HAL_LABELS` が無い。ほかの旗は見ない | `backend_gl::debug::tests::labels_are_sent_only_without_the_discard_flag`・`backend_gl::adapter::tests::a_device_sends_labels_by_the_choice_and_the_flags_with_the_same_calls` |
| 開く処理 | 送るかどうかで GL の呼び出しは変わらない | 同上（後ろの試験） |
| 途中に NUL を含む名前 | 送るかどうかに依らず `InvalidArgument`。文に載せるのは NUL の位置だけで、名前の中身は載せない | `backend_gl::debug::tests::a_nul_byte_is_rejected_whether_or_not_the_label_is_sent` |
| 空の名前・ASCII でない名前 | 受ける | 同上 |

- 門を通した名前は、次の節のとおり物に付ける

## 物に名前を付ける

`device.rs` の `GlDevice::name_object` が、作ったばかりの物に `glObjectLabel` で付ける（TASK-2610 のポインタ）。

| 項目 | 事実 | 試験（`backend_gl::device::` の下） |
| ---- | ---- | ---- |
| 付ける物 | テクスチャ・renderbuffer・サンプラー | `textures::tests::a_label_is_attached_after_the_storage_is_allocated`・`samplers::tests::a_sampler_takes_its_label_after_the_settings` |
| 時点 | 物の確保か設定をして、GL のエラーを読み切った後 | 同上 |
| 送らないとき | 門が閉じているか、名前が無ければ、GL を呼ばない | `textures::tests::without_the_gate_or_a_name_no_label_call_is_made` |
| 長さ | バイト数が `GL_MAX_LABEL_LENGTH` 以上なら送らない。作成は成功し、命名の失敗の数（`internal_counters`）に 1 足す | `textures::tests::a_label_of_the_limit_or_longer_is_counted_and_not_sent` |
| 呼んだ後のエラー | 続けられないエラーでなければ、作成は成功し、命名の失敗の数に 1 足す | `textures::tests::an_error_of_the_label_call_is_counted_and_keeps_the_texture` |
| 続けられないエラー | 作った物を消して、確保の失敗にする。context のロストとメモリ不足は `DeviceLost` | `textures::tests::a_fatal_error_after_the_label_call_deletes_the_texture_and_loses_the_device`・`samplers::tests::a_fatal_error_after_the_label_call_deletes_the_sampler` |
| 途中の NUL | GL を呼ぶ前に `InvalidArgument`。問合せの組も同じ | `textures::tests::a_nul_byte_in_a_label_is_refused_before_any_gl_call`・`samplers::tests::a_nul_byte_in_a_label_is_refused_before_any_gl_call` |

- 上限（`GL_MAX_LABEL_LENGTH`）より短い名前は、関数のポインタが無い context では送らず、命名の失敗に数えない
- バッファは名前を受ける引数が無く、付けない。問合せの組の query は、使うまで GL の物でないので付けない
- 基盤が内側で使う物（vertex array object・0 で埋めたバッファ・framebuffer・シェーダーとプログラム）と sync には付けない
- 記録先の名前を debug の組にする動きは [gl-submit](gl-submit.md) の「記録先の名前」

コマンドは `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl`。

## GL の関数の読み込み

`crates/contract/src/backend_gl/gl/load.rs` の `load` にある（TASK-2599 のポインタ）。GL の名前から番地を返す口を呼び手から受け取り、関数の表を作る。このスレッドで context が current であることは呼び手の条件で、`load` は `unsafe fn`。

版と拡張で分かれる欄は次のとおり。ほかの欄は、下限の版（GL 3.3・GLES 3.0）の関数で、引けなければ表を作らない。

| 関数 | デスクトップの GL で入れる条件 | GLES で入れる条件（名前） |
| ---- | ---- | ---- |
| `glBufferStorage` | 拡張 `GL_ARB_buffer_storage` か `GL_EXT_buffer_storage` | 同じ（`glBufferStorageEXT`） |
| `glGetBufferSubData` | 常に（引けなければ表を作らない） | 入れない |
| `glObjectLabel` | 4.3 以上か `GL_KHR_debug` | 3.2 以上（`glObjectLabel`）か `GL_KHR_debug`（`glObjectLabelKHR`） |
| `glPushDebugGroup`・`glPopDebugGroup` | 4.3 以上か `GL_KHR_debug` | 3.2 以上か `GL_KHR_debug`（名前に `KHR` が付く） |
| `glDebugMessageCallback` | 4.3 以上か `GL_KHR_debug` | 3.2 以上（`glDebugMessageCallback`）か `GL_KHR_debug`（`glDebugMessageCallbackKHR`） |
| `glTexStorage2D`・`glTexStorage3D` | 4.2 以上か `GL_ARB_texture_storage` | 常に |
| `glTexStorage2DMultisample` | 4.3 以上か `GL_ARB_texture_storage_multisample` | 3.1 以上 |
| `glTexImage2DMultisample` | 常に（引けなければ表を作らない） | 入れない |
| `glQueryCounter` | 常に（引けなければ表を作らない） | 入れない |
| `glGetQueryObjectui64v` | 常に（引けなければ表を作らない） | 入れない |
| `glMemoryBarrier` | 4.2 以上 | 3.1 以上 |
| `glGetProgramResourceIndex` | 4.3 以上 | 3.1 以上 |
| `glShaderStorageBlockBinding` | 4.3 以上 | 入れない |
| `glDispatchCompute` | 4.3 以上 | 3.1 以上 |
| `glDispatchComputeIndirect` | 4.3 以上 | 3.1 以上 |

| 事実 | 試験（`backend_gl::gl::load::tests`） |
| ---- | ---- |
| どの欄にも、欄の名前で引いた番地が入る | `each_field_holds_the_address_of_its_own_name` |
| 版と拡張で、上の表のとおりに分かれる | `versions_and_extensions_choose_the_optional_functions`・`the_debug_callback_function_is_loaded_only_where_it_is_offered` |
| 版が下限に満たないときと読めないときは、`glGetString` だけを引いて版の理由を返す | `a_context_below_the_minimum_loads_nothing_but_the_version`・`an_old_context_without_the_newer_queries_is_reported_by_its_version` |
| 無くては動かない関数の番地が null か 1・2・3・-1 なら、その名前を返す | `a_required_function_without_an_address_is_named` |
| 版か拡張が持つはずで番地の引けない、無くても動く欄は、空のままにする | `an_optional_function_without_an_address_is_left_out` |

- `load` は EGL と WGL の context を作る所が呼ぶ。上の試験は模擬の口だけを使い、本物の GL を呼ばない

## 完了の条件の確かめ（TASK-2607 の 4/4）

private spec 側の記録に従う（ポインタのみ）。
時点のコミット: `ef252d2193d7c5de3c21322d85ce59dc33b6429b`。手元の確かめは、このコミットにこの頁の変更を当てた作業木で流した。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 1/4・2/4・3/4 の squash と PR | `git merge-base --is-ancestor <squash> <時点のコミット>` | `72b7808b`（#23115）・`075eb674`（#23123）・`a88d74d0`（#23141）。どれも終了コード 0 |
| 2 | `backend-gl` だけの組の単体試験と `unsafe` の個数の試験 2 つ（手元） | `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib --test backend_gl_unsafe_count --test common_unsafe_count_samples` | 終了コード 0。`--lib` は 175 passed、`backend_gl_unsafe_count` は 1 passed、`common_unsafe_count_samples` は 16 passed。どれも 0 failed |
| 3 | この頁の context の順番の表と device の表の試験（手元） | `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl::context`、同じ組の `--lib backend_gl::device`、`--features backend-gl,graphics` の組の `--lib backend_gl::device` | どれも終了コード 0、0 failed。順に 6 passed・10 passed・11 passed。`a_graphics_request_opens_with_the_feature` は 3 つ目の出力にある。表の試験がすべて出力にあり、ok |
| 4 | 口を実装する型が試験のビルドにだけ在ることと、GL を数えないことの試験 | `git grep -n 'MarkSource for' <時点のコミット> -- crates`、`git grep -n -A1 'cfg(test)' <時点のコミット> -- crates/contract/src/backend_gl.rs crates/contract/src/backend_gl/context.rs`、`cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib build_backends::tests::gl_is_never_enabled` | 実装は 3 件。`context.rs` の 2 件は `#[cfg(test)]` の付いた `tests` の中、`simulation.rs` の 1 件は `#[cfg(test)]` で取り込む module の中。試験は終了コード 0、1 passed |
| 5 | main の push の CI | `gh run view 51833550710 --json status,conclusion,headSha` と `git merge-base --is-ancestor a88d74d0 a88d74d0ff85bd59abaaba77ac7d452f0c89f61b` | run `51833550710`（headSha `a88d74d0ff85bd59abaaba77ac7d452f0c89f61b`）は completed / success。祖先の確かめは終了コード 0 |
| 6 | 依存の記録が変わっていないこと | `git diff --name-only <squash>~1 <squash> -- Cargo.lock deps-approved.toml` を squash ごと | 3 つとも出力は空 |

試験は模擬の口だけを使う。本物の GL の context での結果は、この頁に無い。

## 完了の条件の確かめ（TASK-2610 の 4/4）

private spec 側の記録に従う（ポインタのみ）。
時点のコミット: `83d6ec8ff2308a4a1d12409fde08e147070943df`。手元の確かめは、このコミットの作業木で、Linux で流した。

| 段 | PR | squash |
| -- | -- | ------ |
| 1/4 | #23167 | `eecfd6db` |
| 2/4 | #23238 | `da409c92` |
| 3/4 | #23365 | `7ee74c80` |

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 段の squash が時点のコミットにある | 出力 (1) | 終了コードはどれも 0 |
| (2) | 試験 | 出力 (2) の 3 つの feature の組 | どれも 0 failed |
| (3) | 名前を送る所の試験 | この頁の「名前を送るかの門」「物に名前を付ける」と [gl-adapter](gl-adapter.md) の「debug の関数の選び方」の試験の名前を、出力 (2) の 1 つ目の出力と照らす | 18 個がすべて出力にあり、ok |
| (4) | 依存と CI の設定 | 3 つの squash の親との差と、時点のコミットの `make deps-check` | 差は無く、終了コード 0 |
| (5) | unsafe | 3 つの squash の親との差の `unsafe` を含む行と、個数の表の `gl.rs` の値 | 足したのは 3/4 の 4 行だけ。block は 46 から 48、fn は 42 から 44 |
| (6) | 利用者のビルドから届かないこと | 出力 (2) の `build_backends::tests::gl_is_never_enabled` と、出力 (5) | 試験は ok。`egl.rs` に `object_label` の行は無い |
| (7) | CI | 時点のコミットの main の push の run（出力 (6)） | success |

出力 (1):

```text
$ for c in eecfd6db da409c92 7ee74c80; do git merge-base --is-ancestor $c 83d6ec8f; echo "$c exit=$?"; done
eecfd6db exit=0
da409c92 exit=0
7ee74c80 exit=0
```

出力 (2)（`running` と `test result:` の行。`finished in` から後は省く）:

```text
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib --test backend_gl_unsafe_count --test common_unsafe_count_samples
running 465 tests
test result: ok. 465 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
running 16 tests
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl,graphics,native-blocking-wait,sync-request,test-support --lib
running 556 tests
test result: ok. 556 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl,api-validation --lib
running 467 tests
test result: ok. 467 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

出力 (3):

```text
$ for c in eecfd6db da409c92 7ee74c80; do echo "== $c"; git diff --stat $c^ $c -- Cargo.lock deps-approved.toml Cargo.toml '*/Cargo.toml' .github; done
== eecfd6db
== da409c92
== 7ee74c80
$ make deps-check > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (4):

```text
$ for c in eecfd6db da409c92 7ee74c80; do echo "$c +$(git diff -U0 $c^ $c -- crates | grep '^+' | grep -v -e '^+++ ' -e 'forbid(unsafe_code)' | grep -c unsafe) -$(git diff -U0 $c^ $c -- crates | grep '^-' | grep -v -e '^--- ' -e 'forbid(unsafe_code)' | grep -c unsafe)"; done
eecfd6db +0 -0
da409c92 +0 -0
7ee74c80 +4 -0
$ git show 7ee74c80^:crates/contract/tests/backend_gl_unsafe_count.rs | grep -B1 -A3 'backend_gl/gl.rs'
    ExpectedFile {
        path: "src/backend_gl/gl.rs",
        source: include_str!("../src/backend_gl/gl.rs"),
        expected: UnsafeCounts {
            block: 46,
            func: 42,
$ git show 7ee74c80:crates/contract/tests/backend_gl_unsafe_count.rs | grep -B1 -A3 'backend_gl/gl.rs'
    ExpectedFile {
        path: "src/backend_gl/gl.rs",
        source: include_str!("../src/backend_gl/gl.rs"),
        expected: UnsafeCounts {
            block: 48,
            func: 44,
```

出力 (5):

```text
$ git grep -c object_label 83d6ec8f -- crates/contract/src/backend_gl/egl.rs; echo "exit=$?"
exit=1
```

出力 (6):

```text
$ gh run view 52320530310 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
83d6ec8ff2308a4a1d12409fde08e147070943df
make deny (cargo-deny): success
make verify (fmt + clippy + test): success
make verify + build-profiles (macos-latest): success
```

試験は模擬の口だけを使う。本物の GL の context での結果は、この頁に無い。

## 完了の条件の確かめ（TASK-2608 の 4/4）

private spec 側の記録に従う（ポインタのみ）。
時点のコミット: `d4f9ddec12b557282de85a27653bb7629acc43a5`。手元の確かめは、このコミットの作業木で、Linux で流した。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 1/4・2/4・3/4 の squash と PR | `git merge-base --is-ancestor <squash> <時点のコミット>` | `e350c0a9`（#23161）・`cc396b87`（#23198）・`b6079465`（#23211）。どれも終了コード 0 |
| 2 | `backend-gl` だけの組の単体試験と `unsafe` の個数の試験 2 つ（手元） | `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib --test backend_gl_unsafe_count --test common_unsafe_count_samples` | 終了コード 0。`--lib` は 823 passed・11 ignored、`backend_gl_unsafe_count` は 1 passed、`common_unsafe_count_samples` は 16 passed。どれも 0 failed |
| 3 | [gl-adapter](gl-adapter.md) の「sRGB のクリアの判定」とこの頁の「sRGB のクリアのプログラム」の表の試験 | 表の試験の名前を 2 の出力と 1 本ずつ照らす | 10 個がすべて出力にあり、ok |
| 4 | `MarkSource` の実装の所在 | `git grep -n 'MarkSource for' <時点のコミット> -- crates` | 製品の実装は `egl.rs` の `EglSource` と `wgl/system.rs` の `WglSource`。ほかの 5 件は試験の module と `simulation.rs`。3 の試験は本物の GL を呼ばない |
| 5 | 3/4 を含む main の push の CI | `gh run view 51967065039 --json status,conclusion,headSha` と `git merge-base --is-ancestor b6079465 7da1ded4038efe757030ecdd355d5625e941b329` | run `51967065039`（headSha `7da1ded4038efe757030ecdd355d5625e941b329`）は completed / success。祖先の確かめは終了コード 0 |
| 6 | 依存の記録が変わっていないこと | `git diff --name-only <squash>~1 <squash> -- Cargo.lock deps-approved.toml` を squash ごと | 3 つとも出力は空 |

上の試験は模擬の口だけを使う。本物の GL の context で回避策のシェーダーを流した結果は、この頁に無い。

## 関連

- [gl-adapter](gl-adapter.md)
- [gl-backend-skeleton](gl-backend-skeleton.md)
- [gl-command-encoder](gl-command-encoder.md)
- [gl-fence](gl-fence.md)
- [gl-submit](gl-submit.md)
