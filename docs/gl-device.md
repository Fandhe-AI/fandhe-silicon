# GL の背後実装の device（TASK-2607）

GL の背後実装の context の順番と、device を開く処理・落とすときの片付けの所在と、模擬で確かめた動きを置く。
対応は TASK-2607（private spec 側の記録に従う。ポインタのみ）。

## context の順番

`crates/contract/src/backend_gl/context.rs` にある（TASK-2607 のポインタ）。`#![forbid(unsafe_code)]` で、公開の項目を持たない。
`SharedContext` は、context を current にする口（`MarkSource`）1 つと、使う順番を持つ。GL を呼ぶ側は `enter` が返す値を持つ間だけ GL を呼べる。

| 項目 | 事実 | 試験（`backend_gl::context::tests`） |
| ---- | ---- | ---- |
| 排他 | 同時に中に居るのは 1 つのスレッドだけ | `only_one_thread_is_inside_at_a_time` |
| 待つ時間の上限 | EGL の context は 6 秒、WGL の context は 1 秒 | `the_wait_limit_depends_on_the_target` |
| 順番が来ないとき | 上限まで待って失敗する。current にする呼び出しも GL の呼び出しもしない。順番を持っているスレッドが重ねて呼んだときも同じ | `a_turn_that_never_comes_makes_no_call` |
| 順番が来たとき | 待っているスレッドが取る | `a_waiting_thread_takes_the_turn_when_it_is_released` |
| 放す順 | 印を落としてから、順番を次へ渡す | `the_mark_is_dropped_before_the_turn_is_released` |
| 印を作れない・持っている間の panic | 順番は放される | `a_failed_mark_and_a_panic_release_the_turn` |

- 口は、取った順番の値を引数に受ける。その値は `context.rs` の外では作れない
- 待つ部品は標準ライブラリの `Mutex` と `Condvar` だけで作る。錠の中で走るのは、使用中かどうかの読み書きだけ
- 試験は模擬の口を使い、上限を縮めた値で流す
- CI が `the_wait_limit_depends_on_the_target` を実行するのは Windows 以外の target だけ。Windows の 1 秒は CI では型検査までで、実行して確かめない

コマンドは `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl::context`。

## device を開く処理と片付け

`crates/contract/src/backend_gl/device.rs` にある（TASK-2607 のポインタ）。`#![forbid(unsafe_code)]` で、公開の項目を持たない。
context を current にする口（`MarkSource`）を実装する型は試験のビルドにだけ在り、`BundledInstance::new` は GL の部品を渡さないので、この device は利用者のビルドでは作られない。

| 項目 | 事実 | 試験（`backend_gl::device::tests`） |
| ---- | ---- | ---- |
| 開く | 順番を取り、`GL_UNPACK_ALIGNMENT`・`GL_PACK_ALIGNMENT` を 1 にし、vertex array object（作って束縛する）、0 で埋めた 256 KiB のバッファ、描画用とコピー用の framebuffer を順に作る。最後に `glGetError` を読み切る | `opening_makes_the_objects_and_dropping_deletes_each_once` |
| 落とす | 順番を取り、作ったのと逆の順に 1 回ずつ消す | 同上 |
| 名前を作れないとき | そこで止め、エラーを読み切り、それまでに作った物を 1 回ずつ消して `DeviceUnavailable` | `each_failed_creation_deletes_what_was_made_and_ends_the_context` |
| 最後にエラーがあるとき | 全部の物を 1 回ずつ消して `DeviceUnavailable` | `an_error_at_the_end_deletes_everything` |
| メモリ不足の後 | 名前を作れなかったか、読んだエラーに `GL_OUT_OF_MEMORY` があった context では、次からは GL の関数を呼ばずに `DeviceUnavailable`。ほかのエラーの後は、もう 1 回開ける | `each_failed_creation_deletes_what_was_made_and_ends_the_context`・`an_error_at_the_end_deletes_everything`・`a_context_that_failed_without_running_out_of_memory_opens_again` |
| エラーが無くならないとき | 16 回で読むのをやめ、エラーがあったものとして扱う | `a_driver_that_repeats_an_error_does_not_hang_the_opening` |
| 順番が来ないとき | 開く処理は `DeviceUnavailable`。落とすときは物を残す。どちらも呼び出しは 1 回もしない | `without_the_turn_nothing_is_called_and_the_objects_are_left` |
| 印を作れないとき | 順番が来ないときと同じで、GL の関数は呼ばない | `a_missing_mark_calls_no_gl_function` |
| 要求 | `Shared`・`Imported` は `Unsupported`、`CpuOnly` は `InvalidCombination`、`Graphics` は feature `graphics` が無ければ `InvalidCombination`。順番を取る前に返す。feature `graphics` があれば `Graphics` の要求で開ける | `a_request_it_cannot_serve_is_rejected_before_any_call`・`a_graphics_request_opens_with_the_feature` |
| device の情報 | 世代は作るたびに増え、診断の背後実装の名前は `gl`。device が在る間は context が落ちない | `the_device_describes_itself_and_keeps_the_context_alive` |
| 操作 | メモリと投入の操作は `Unsupported`、投入の印の問合せは `Lost`、上限はどれも 0。GL の関数は呼ばない | `every_operation_is_unsupported_and_calls_no_gl_function` |

- 残した物は、context が終わるまで消えない
- 失敗の文字列は約束にしない
- `a_graphics_request_opens_with_the_feature` は、feature `graphics` を足した組（`--features backend-gl,graphics`）にだけ在る

コマンドは `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl::device`。

## 関連

- [gl-adapter](gl-adapter.md)
- [gl-backend-skeleton](gl-backend-skeleton.md)
