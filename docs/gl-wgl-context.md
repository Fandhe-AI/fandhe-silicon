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

## 使う context を決める流れ（TASK-2602 のポインタ）

同じファイルの `settle_context`。呼び出しは `ExtensionCalls` を通す。

| 事実 | 確かめ方（試験） |
| ---- | ---------------- |
| `WGL_ARB_create_context_profile` と `wglCreateContextAttribsARB` が在れば版 3.3 の core の profile の context を作り直して最初の context を消し、current の間に読み込みを行ってから外す。`InstanceFlags::DEBUG` のときは debug の旗の属性を足す | `a_core_context_replaces_the_initial_one_and_is_released` |
| 作り直すとき、`WGL_ARB_create_context_robustness` が在れば robust access の旗を足す。範囲外アクセスの守りとしては数えない | `robust_access_is_asked_for_only_when_the_extension_is_listed` |
| robust access を求めた作成が失敗したら、無しで 1 回だけ作り直す。作り直しで外すのは robust access の旗だけで、版・profile・debug の旗は最初の作成と同じ。debug の旗が原因の失敗は作り直しても残り、作成の失敗になる | `a_context_refused_with_robust_access_is_created_without_it` |
| どちらかが無ければ、最初の context を使う | `the_initial_context_is_kept_without_the_extension_or_the_function` |
| 作成・読み込み・外しの失敗では、作った context を全部消す。失敗は段の名前を載せた `DeviceUnavailable` | `a_failure_while_settling_deletes_every_context`・`a_core_context_that_cannot_be_made_current_is_deleted_with_the_initial_one` |

版を指定しないと既定は 1.0 で、3.2 より前の版を求めた作成では profile の指定が無視される（`WGL_ARB_create_context` の拡張の本文）。そのため版を指定する。3.3 で作れなければ失敗を返し、最初の context は使わない。

順番に並べて使う値は `PooledContext`。current にするのは `make_current` が返す値の間だけ。

| 事実 | 確かめ方（試験） |
| ---- | ---------------- |
| 返す値の間だけ current で、落とすと外す | `a_pooled_context_is_current_only_while_it_is_bound` |
| このスレッドで別の context を current にしている間は、呼び出しをせずに断る | `a_second_context_is_not_made_current_over_the_first` |
| このスレッドで context を current にしたままなら、context を作らずに失敗する | `no_context_is_created_while_one_is_bound_on_the_thread` |
| current にできなければ値を返さず、外せなかった context は以後 current にしない | `a_context_that_is_not_made_current_or_released_is_reported` |

## ライブラリと非表示のウィンドウ

ライブラリの順と失敗は `crates/contract/src/backend_gl/wgl.rs`、ウィンドウは `wgl/window.rs`（`#![forbid(unsafe_code)]`）にある。

| 事実 | 確かめ方（試験） |
| ---- | ---------------- |
| `opengl32.dll` を最初に開き、開けないライブラリの名前を載せた `DeviceUnavailable` を返す | `a_library_that_is_not_opened_is_reported_by_name` |
| 専用のスレッドがウィンドウと device context を作り、値を落とすと同じスレッドが返して壊す | `one_thread_creates_the_window_and_destroys_it_when_dropped` |
| ウィンドウクラスの登録はプロセスに 1 回で、失敗したときだけ次に登録し直す | `the_class_is_registered_once_and_again_only_after_a_failure` |
| 登録・ウィンドウ・device context の失敗は、段の名前を載せた `DeviceUnavailable`。作ったウィンドウは壊す | `each_failure_is_reported_under_its_step_and_leaves_no_window` |
| クラスの名前は番地を含み、NUL で終わる | `the_class_name_holds_the_address_and_ends_with_nul` |
| NUL で終わらない名前は、OS に渡す前に失敗にする（`system` が使う照らし） | `a_name_that_does_not_end_with_nul_is_refused` |

## Win32 と WGL の宣言

`crates/contract/src/backend_gl/wgl/system.rs` にある。Windows の target だけでコンパイルし、試験は無い（`make gl-windows-clippy` は型検査だけ）。次は、コードの形の説明。

- ライブラリはリンクせず、`libloading` の `load_with_flags` に `LOAD_LIBRARY_SEARCH_SYSTEM32` を渡して開く。実行ファイルの横・`PATH`・作業ディレクトリからは探さないので、横に置いた別の実装の GL を使う形は取れない。
- 同じ名前のモジュールがプロセスに読み込み済みなら、OS は探さずにそれを返す。
- 番地が全部そろったら、ライブラリを閉じずに番地を控える。途中で失敗したら、開いたライブラリを閉じる。
- `open_hidden_context` は、読み込み、ウィンドウ、context の順に組み立てる。組み立てた値は欄の順に、context を消してからウィンドウを壊す。

| 事実 | 確かめ方 |
| ---- | -------- |
| `PIXELFORMATDESCRIPTOR` と `WNDCLASSEXW` の大きさと欄の位置は、`const` の表明で確かめる | `make gl-windows-clippy`（前者は `wgl/context.rs` にあり、どの target の試験のビルドでも評価する） |
| `unsafe` の個数 | `backend_gl_unsafe_count`・`common_unsafe_count_samples` |

## 関連

- [gl-backend-skeleton](gl-backend-skeleton.md)
