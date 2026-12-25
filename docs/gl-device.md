# GL の背後実装の device（TASK-2607）

GL の背後実装の context の順番の所在と、模擬で確かめた動きを置く。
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

## 関連

- [gl-adapter](gl-adapter.md)
- [gl-backend-skeleton](gl-backend-skeleton.md)
