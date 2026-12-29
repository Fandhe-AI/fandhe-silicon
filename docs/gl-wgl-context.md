# GL の背後実装の WGL の context の作成（TASK-2601）

`backend-gl` の Windows の側で、context を作るところ。仕様の要点と理由は private spec 側の記録に従う（ポインタのみ）。

`wgl` の子は、試験のビルドではどの target でもコンパイルする。試験は模擬の呼び出しで流し、Windows の実物では流していない。呼ぶ製品のコードは無い。

## pixel format と最初の context

`crates/contract/src/backend_gl/wgl/context.rs` にある。`#![forbid(unsafe_code)]` で、WGL と Win32 の関数を持たない。

| 事実 | 確かめ方（試験） |
| ---- | ---------------- |
| ウィンドウに描ける・OpenGL を持つ・2 枚の buffer・RGBA・8 ビットの色で選び、context を作って current にする。落とすと消す | `the_context_is_made_current_and_deleted_when_dropped` |
| 落とすときは消す呼び出しだけをする。先に作った context を落としても、後の context は current のまま | `dropping_an_earlier_context_leaves_the_later_one_current` |
| 選んだ番号が現在の番号と同じなら、設定しない | `the_format_is_not_set_again_when_it_is_already_current` |
| 呼び出しの失敗は、段の名前を載せた `DeviceUnavailable`。current にできない context は消す | `each_failing_call_is_reported_under_its_step` |
| 設定された format が OpenGL を持たないか RGBA でなければ、context を作らない | `a_format_without_opengl_or_rgba_is_refused` |

## 関連

- [gl-backend-skeleton](gl-backend-skeleton.md)
