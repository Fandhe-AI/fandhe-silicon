# GL の背後実装の WGL の context の作成（TASK-2601）

`backend-gl` の Windows の側で、context を作るところ。仕様の要点と理由は private spec 側の記録に従う（ポインタのみ）。

`wgl` の子は、試験のビルドではどの target でもコンパイルする。試験は模擬の呼び出しで流し、Windows の実物では流していない。束ねた instance の部品の表には入るが、Windows では GL を数えないので呼ばれない。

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
| デスクトップの GL の版が 3.0 以上なら、拡張の名前を見ずに `FRAMEBUFFER_SRGB` を有効にする。関数の表の読み込みが 3.3 未満を断るので、作った部品では常に有効 | `framebuffer_srgb_is_enabled_by_the_version_of_a_desktop_context`（`backend_gl::version::tests`。EGL の側と同じ関数） |
| どちらかが無ければ、最初の context を使う | `the_initial_context_is_kept_without_the_extension_or_the_function` |
| 作成・読み込み・外しの失敗では、作った context を全部消す。失敗は段の名前を載せた `DeviceUnavailable` | `a_failure_while_settling_deletes_every_context`・`a_core_context_that_cannot_be_made_current_is_deleted_with_the_initial_one` |

版を指定しないと既定は 1.0 で、3.2 より前の版を求めた作成では profile の指定が無視される（`WGL_ARB_create_context` の拡張の本文）。そのため版を指定する。3.3 で作れなければ失敗を返し、最初の context は使わない。

順番に並べて使う値は `PooledContext`。current にするのは `make_current` が返す値の間だけ。

| 事実 | 確かめ方（試験） |
| ---- | ---------------- |
| 返す値の間だけ current で、落とすと外す | `a_pooled_context_is_current_only_while_it_is_bound` |
| このスレッドで別の context を current にしている間は、呼び出しをせずに断る | `a_second_context_is_not_made_current_over_the_first` |
| このスレッドで `make_current` の値が在る間は、context を作らずに失敗し、先に作った最初の context は消す。最初の context が current なことは、この印に数えない | `no_context_is_created_while_one_is_bound_on_the_thread` |
| current にできなければ値を返さず、外せなかった context は以後 current にしない | `a_context_that_is_not_made_current_or_released_is_reported` |

## ライブラリと非表示のウィンドウ

ライブラリの順と失敗は `crates/contract/src/backend_gl/wgl.rs`、ウィンドウは `wgl/window.rs`（`#![forbid(unsafe_code)]`）にある。

| 事実 | 確かめ方（試験） |
| ---- | ---------------- |
| `opengl32.dll` を最初に開き、開けないライブラリの名前を載せた `DeviceUnavailable` を返す | `a_library_that_is_not_opened_is_reported_by_name` |
| 専用のスレッドがウィンドウと device context を作り、値を落とすと同じスレッドが返して壊す | `one_thread_creates_the_window_and_destroys_it_when_dropped` |
| ウィンドウクラスの登録はプロセスに 1 回で、失敗したときだけ次に登録し直す | `the_class_is_registered_once_and_again_only_after_a_failure` |
| スレッドの作成・登録・ウィンドウ・device context の失敗は、段の名前を載せた `DeviceUnavailable`。スレッドを作れないか、結果を返さずに終わったときも失敗にし、作ったウィンドウは壊す | `a_thread_that_is_not_created_is_reported_and_nothing_is_called`・`a_thread_that_ends_without_a_result_is_reported`・`each_failure_is_reported_under_its_step_and_leaves_no_window` |
| クラスの名前は番地を含み、NUL で終わる | `the_class_name_holds_the_address_and_ends_with_nul` |
| NUL で終わらない名前は、OS に渡す前に失敗にする（`system` が使う照らし） | `a_name_that_does_not_end_with_nul_is_refused` |

部品の作成は、呼んだスレッドの current の context を置き換える。前に current だった context は外れ、戻さない。
GL の操作も、呼んだスレッドの current の context を置き換える。終わった後は current の context が無い。

## GL の debug のメッセージ（TASK-2602 のポインタ）

部品を作る道の `wgl.rs` の `part_of` が、context を作った直後に `debug.rs` の `receive_messages` を呼ぶ。受け取りと解除の動きは EGL の部品と同じ（[gl-egl-context](gl-egl-context.md) の「GL の debug のメッセージ」）。
試験は模擬の呼び出しと、context とウィンドウを持つ型の代わりの印の口で流す。`system.rs` の `part` が `part_of` を呼ぶ所は Windows の型検査（`make gl-windows-clippy`）だけで、本物の WGL の context では流していない。

| 事実 | 確かめ方（試験） |
| ---- | ---------------- |
| `InstanceFlags::VALIDATION` があるときだけ受け取りを 1 回登録し、部品の最後の持ち主が落ちるときに、context を current にできれば、context とウィンドウを持つ型が落ちるより前に解除する | `a_wgl_part_registers_the_debug_callback_once_and_releases_it_before_the_context_goes`・`a_wgl_part_without_the_validation_flag_registers_nothing` |
| 登録の後に current を外せないときは、番号を表から外し、部品を作らずに理由を返す | `a_wgl_context_that_is_not_released_after_registering_gives_no_part` |
| context を作るまでの失敗の理由はそのまま返す | `a_wgl_context_that_is_not_created_gives_its_reason_without_a_part` |
| ためたメッセージは `enumerate_adapters` の `messages` に 1 回だけ載る | `a_gl_debug_message_of_a_wgl_part_reaches_the_enumeration_once` |

`wglDeleteContext` の失敗は、instance の旗に依らず、WGL の置き場に警告として積み、後の列挙の `messages` に載せる（`a_context_that_is_not_deleted_is_warned`・`a_wgl_part_hands_over_the_deletion_warnings_with_or_without_the_validation_flag`）。ウィンドウと DC の片付けの失敗は積まない。

検証の旗で受け取りを登録した部品は、最後の持ち主が落ちるときに解除のために context を current にする。落としたスレッドの current の context は置き換わり、戻さない。
解除できないことがあるので、この crate を含むライブラリを途中で外さないことを前提にする。

## GLES の minor の版の指定（TASK-2609 のポインタ）

WGL の context はデスクトップの GL なので、記述子の `gl.gles_minor_version` は context の作り方を変えない。

| 事実 | 確かめ方（試験） |
| ---- | ---------------- |
| `Automatic` 以外が指定されていれば、部品の列挙が警告を返す | `a_wgl_part_warns_when_a_gles_minor_version_is_specified` |

## debug の関数の指定（TASK-2609 のポインタ）

| 事実 | 確かめ方（試験） |
| ---- | ---------------- |
| 記述子の `gl.debug_fns` は部品の列挙に届く。`ForceEnabled` は、GPU の名前が `mali` を含むか読めなければ、device の作成が `Unsupported` | `forced_debug_functions_open_no_device_on_mali_or_an_unnamed_gpu` |

## fence の動作の指定（TASK-2609 のポインタ）

| 事実 | 確かめ方（試験） |
| ---- | ---------------- |
| 記述子の `gl.fence_behavior` は部品に届く。`AutoFinish` は、device の作成が `Unsupported` | `an_auto_finish_fence_opens_no_device` |

## Win32 と WGL の宣言

`crates/contract/src/backend_gl/wgl/system.rs` にある。Windows の target だけでコンパイルし、試験は無い（`make gl-windows-clippy` は型検査だけ）。次は、コードの形の説明。

- ライブラリはリンクせず、`libloading` の `load_with_flags` に `LOAD_LIBRARY_SEARCH_SYSTEM32` を渡して開く。実行ファイルの横・`PATH`・作業ディレクトリからは探さないので、横に置いた別の実装の GL を使う形は取れない。
- 同じ名前のモジュールがプロセスに読み込み済みなら、OS は探さずにそれを返す。
- 番地が全部そろったら、ライブラリを閉じずに番地を控える。途中で失敗したら、開いたライブラリを閉じる。
- `part` は、読み込み、ウィンドウ、最初の context、使う context、GL の関数の表の順に組み立て、できた context を `wgl.rs` の `part_of` に渡して部品にする。組み立てた値は欄の順に、context を消してからウィンドウを壊す。
- 拡張の関数の番地は `wglGetProcAddress` で、context が current の間だけ引く。GL の関数の番地を `wglGetProcAddress` が返さないときは、`opengl32.dll` から引く。

| 事実 | 確かめ方 |
| ---- | -------- |
| `PIXELFORMATDESCRIPTOR` と `WNDCLASSEXW` の大きさと欄の位置は、`const` の表明で確かめる | `make gl-windows-clippy`（前者は `wgl/context.rs` にあり、どの target の試験のビルドでも評価する） |
| `unsafe` の個数 | `backend_gl_unsafe_count`・`common_unsafe_count_samples` |

## 完了の条件の確かめ（TASK-2601 の 8/8）

private spec 側の記録に従う（ポインタのみ）。
時点のコミット: `5d119a34b24ae7fba4b551dca89cd4cb20b89a27`。手元の確かめは、このコミットの作業木で、Linux で流した。

| 段 | PR | squash |
| -- | -- | ------ |
| 2/8 | #23438 | `0ca98cdf` |
| 3/8 | #23442 | `c627c2ff` |
| 4/8 | #23444 | `533382a3` |
| 5/8 | #23445 | `9ad9cfa2` |

1/8・6/8・7/8 の PR は無い。6/8 と 7/8 の試験は、2/8・3/8・5/8 に入れた。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 段の squash が時点のコミットにある | 出力 (1) | 終了コードはどれも 0 |
| (2) | 試験 | 出力 (2) の 3 つの feature の組 | どれも 0 failed |
| (3) | この頁の表の試験（時点のコミットの版の頁。後から足した TASK-2602 の節は入らない） | 表の試験の名前を、出力 (2) の 1 つ目の出力と照らす | 11 個がすべて出力にあり、ok。ファイルの名前で書いた個数の試験 2 本も、同じコマンドで流した |
| (4) | 依存と CI の設定 | 4 つの squash の親との差と、時点のコミットの `make deps-check`（出力 (3)） | 差は無く、終了コード 0 |
| (5) | unsafe | 4 つの squash の親との差の `unsafe` を含む行と、個数の表の `wgl/system.rs` の値（出力 (4)） | 足したのは 4/8 と 5/8。block は 0 から 16、16 から 30。fn は 0 から 15 で、5/8 では増えない |
| (6) | 呼ぶ所と、利用者のビルドから届かないこと | 出力 (5) と、出力 (2) の `build_backends::tests::gl_is_never_enabled` | `wgl` の外で使う所は無い（`git grep` の終了コード 1）。試験は ok |
| (7) | Windows の target | 時点のコミットの main の push の run の、型検査と clippy の段（出力 (6)） | どれも success。Windows の実物では流していない |
| (8) | CI | 時点のコミットの main の push の run（出力 (6)） | success |

出力 (1):

```text
$ for c in 0ca98cdf c627c2ff 533382a3 9ad9cfa2; do git merge-base --is-ancestor $c 5d119a34; echo "$c exit=$?"; done
0ca98cdf exit=0
c627c2ff exit=0
533382a3 exit=0
9ad9cfa2 exit=0
```

出力 (2)（`running` と `test result:` の行。`finished in` から後は省く）:

```text
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib --test backend_gl_unsafe_count --test common_unsafe_count_samples
running 632 tests
test result: ok. 632 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
running 16 tests
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl,graphics,native-blocking-wait,sync-request,test-support --lib
running 730 tests
test result: ok. 730 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl,api-validation --lib
running 634 tests
test result: ok. 634 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

出力 (3):

```text
$ for c in 0ca98cdf c627c2ff 533382a3 9ad9cfa2; do echo "== $c"; git diff --stat $c^ $c -- Cargo.lock deps-approved.toml Cargo.toml '*/Cargo.toml' .github; done
== 0ca98cdf
== c627c2ff
== 533382a3
== 9ad9cfa2
$ make deps-check > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (4):

```text
$ for c in 0ca98cdf c627c2ff 533382a3 9ad9cfa2; do echo "$c +$(git diff -U0 $c^ $c -- crates | grep '^+' | grep -v -e '^+++ ' -e 'forbid(unsafe_code)' | grep -c unsafe) -$(git diff -U0 $c^ $c -- crates | grep '^-' | grep -v -e '^--- ' -e 'forbid(unsafe_code)' | grep -c unsafe)"; done
0ca98cdf +0 -0
c627c2ff +0 -0
533382a3 +31 -0
9ad9cfa2 +14 -0
```

```text
$ git show 533382a3:crates/contract/tests/backend_gl_unsafe_count.rs | grep -A4 'backend_gl/wgl/system.rs"'
        path: "src/backend_gl/wgl/system.rs",
        source: include_str!("../src/backend_gl/wgl/system.rs"),
        expected: UnsafeCounts {
            block: 16,
            func: 15,
            ..UnsafeCounts::ZERO
$ git show 9ad9cfa2:crates/contract/tests/backend_gl_unsafe_count.rs | grep -A4 'backend_gl/wgl/system.rs"'
        path: "src/backend_gl/wgl/system.rs",
        source: include_str!("../src/backend_gl/wgl/system.rs"),
        expected: UnsafeCounts {
            block: 30,
            func: 15,
            ..UnsafeCounts::ZERO
```

出力 (5):

```text
$ git grep -nE 'wgl::' 5d119a34 -- crates/contract/src ':!crates/contract/src/backend_gl/wgl.rs' ':!crates/contract/src/backend_gl/wgl'; echo "exit=$?"
exit=1
```

出力 (6):

```text
$ gh run view 52471722044 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
5d119a34b24ae7fba4b551dca89cd4cb20b89a27
make verify (fmt + clippy + test): success
make deny (cargo-deny): success
make verify + build-profiles (macos-latest): success
```

```text
$ gh run view 52471722044 --json jobs --jq '.jobs[]|select(.name|startswith("make verify (fmt"))|.steps[]|select(.name|test("gl-target-check|gl-windows-clippy"))|"\(.name): \(.conclusion)"'
make gl-target-check: success
make test-gl-target-check: success
make gl-windows-clippy: success
make test-gl-windows-clippy: success
```

試験は模擬の呼び出しだけを使う。Windows の実物と本物の GL の context での結果は、この頁に無い。

## 関連

- [gl-backend-skeleton](gl-backend-skeleton.md)
