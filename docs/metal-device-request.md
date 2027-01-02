# Metal の背後実装の device の取得・診断・確保（TASK-158）の所在と本リポの現状

TASK-158 の作業のうち、Metal の背後実装の `DeviceProvider::request`・診断・確保の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。ポインタ: TASK-265・TASK-121・TASK-122。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-158。ポインタのみ）。内容・理由・経緯は本書に置かない。
依存の承認の記録は `deps-approved.toml`（`objc2`・`objc2-foundation`・`objc2-metal`・`objc2-core-graphics`・`block2` の 5 件）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装 | `crates/contract/src/backend_metal.rs` と `crates/contract/src/backend_metal/` 配下。device に触る実装と、provider・ネイティブの物の受け渡しの関数は `cfg(target_os = "macos")` の内側にある。モジュールの宣言は feature `backend-metal` だけでゲートするので、macOS 以外（Linux・wasm32）では、それだけなら公開の項目を持たず、`native-handles` を付けると型 `NativeDeviceObjects` が公開になる（この型の値を作る公開の口は macOS 以外に無い）。device に触らない純粋な検査・判定の関数などは `cfg` の外に置き、どの OS でも試験で確かめる | `crates/contract/src/backend_metal.rs` |
| 公開の型 | `MetalDeviceProvider`。feature `fault-injection` の裏に `MetalDefaultDeviceNoneProvider`・`MetalCommandQueueNoneProvider`（実際の故障ではない差し込み）と関数 `request_call_count`（`request` が呼ばれた回数）。feature `native-handles` の裏に型 `NativeDeviceObjects`、`unsafe fn` の `native_device_objects`・`buffer_from_native`、さらに `graphics` を付けたときの `texture_from_native`。device の型 `MetalDevice` は非公開で、`request` は `Box<dyn Device>` を返す | `grep -n 'pub ' crates/contract/src/backend_metal.rs` |
| 依存 | macOS 向けだけ・optional の 5 crate（`objc2-metal` は feature `objc2-core-foundation` を付け、`GPUStartTime`・`GPUEndTime` を使う。`create_pipeline` のために `MTLComputePipeline`・`MTLDataType`・`MTLFunctionConstantValues` も付ける。feature `shader-validation` のビルドは `MTLPipeline`・`MTLFunctionLog` も付ける）。`backend-metal` から `dep:` で有効にする。`block2` は、シェーダーのログを受ける関数を渡すために使う（[metal-shader-log](metal-shader-log.md)）。`dispatch2` はコンパイルされない（`cargo tree` に出ない）。`dispatch2` は `objc2-core-foundation` の弱い依存のために `Cargo.lock` と `cargo metadata` にだけ載り、`scripts/dep-graph-wgpu-check.sh` の `METADATA_ONLY_CRATES` の 1 件として確かめる | `crates/contract/Cargo.toml`、`cargo tree -p fandhe-silicon-contract --target aarch64-apple-darwin -e features --features backend-metal,fault-injection` |
| Core Graphics のリンク | コマンドラインのプログラムで既定の device を得るため、`use objc2_core_graphics as _;` で参照を置く。試験の実行ファイルに CoreGraphics が載る | `otool -L target/debug/deps/backend_metal_request-*` |
| `unsafe` | Metal の binding が `unsafe` とする API の呼び出し、バッファの中身を指すポインタや Objective-C のオブジェクトを指すポインタの扱い、feature `native-handles` の裏の `unsafe fn` などに使う。場所と個数は `crates/contract/tests/backend_metal_unsafe_count.rs` の表と [unsafe-policy](unsafe-policy.md) を見る | `crates/contract/tests/backend_metal_unsafe_count.rs`、[unsafe-policy](unsafe-policy.md) |

## 振る舞い

`request` が要求を照らす順（最初に当たったものを返す。device を得た後の照らしも続けて並べる）:

| 順 | 条件 | 返す値 |
| -- | ---- | ------ |
| 1 | 背後実装が Metal でない | `InvalidCombination` |
| 2 | ビルドに含まれない背後実装の要求（`check_backend_in_build`） | `InvalidCombination` |
| 3 | `Graphics` で、contract の feature `graphics` が無効 | `InvalidCombination` |
| 4 | `CpuOnly`・未知の `profile` | `InvalidCombination` |
| 5 | `Shared` | 検査では拒まず、既定の device の取得へ進む。同じスレッド・同じ `profile` の生きている device があれば、それを共有して返す |
| 6 | `Imported` の中身が Metal の device への参照を保持する値でない | `InvalidCombination`（取り込む型を名指す。device を作る前） |
| 7 | ログの指定の照らし（`log_buffer_of`。`request` は既定の指定を渡す） | 同関数が返す値 |
| 8 | 既定の device が得られない（合う `Imported` では既定の device を取らないので、この行は当たらない） | `DeviceUnavailable` |
| 9 | 得た device（`Imported` を含む）が、作成で必ず送る selector（`REQUIRED_DEVICE_SELECTORS`）のどれかに `respondsToSelector:` で応えない。ほかのメッセージを送る前に照らす | `DeviceUnavailable`（selector の名前を含む） |
| 10 | 閾値の値を読めるかの照らし（`check_thresholds_readable`） | 同関数が返す値 |
| 11 | コマンドキューが得られない | `DeviceUnavailable` |

- `ProductIndependent` は呼ぶたびに新しい device とコマンドキューを作り、共有しない
- device の識別子はプロセスの中で device ごとに別の値、世代は Metal の背後実装の中で後に作った device ほど大きい値（1 以上）
- `diagnostics()` は `adapter_name`（`MTLDevice` の名前）と `backend_name: "metal"`
- `Capabilities`: `query` と `query_ex` は、作成のときに捕捉した能力の材料と、機能ごとの行の表（`METAL_FEATURE_TABLE`）から答え、問合せのときに Metal の API を呼ばない。表に行も専用の答えも無い機能は `Unsupported`（理由 `UnknownFeature`）。`limits()` の `max_buffer_bytes` は `MTLDevice` の `maxBufferLength`、`max_dispatch_dims` は `[u32::MAX; 3]`、`max_texture_size` は 16384
- `MemoryOps`: shared の storage で確保する（`allocate_placed` の `GpuOnly` を除く。[memory-placement](memory-placement.md)）。確保の上限（`limits().max_buffer_bytes`）を超えると `InvalidArgument`。バッファの識別子は device ごとに払い出す（別々の device の最初のバッファは同じ識別子を持つ）。返すハンドルの `size`・`usage` は確保で渡した値
- `allocate` は長さ 0 を `InvalidArgument` で拒む（`imp` の非公開の関数 `validate_allocation_request` が 0 の判定のあとに共通の `validate_allocation_size` を呼ぶ。共通の関数は 0 を見ないままで、この拒否は Metal の背後実装の中だけ）
- 再利用の一覧（pool）とゼロ化（`MemoryOps::allocate`・`free`）:
    - 以下の一覧へ回す動きは `Performance` の device のもの。ヒントが `MemoryUsage` の device は、`allocate` の系で確保して解放したバッファをゼロ化も一覧へ回すこともせず、使った投入の完了を確かめた後に手放す（[metal-device-descriptor](metal-device-descriptor.md)）
    - `free` は、`GpuOnly` のバッファを除き（ゼロ化も一覧へ回すこともせず、ネイティブの資源を手放す。[memory-placement](memory-placement.md)）、表から外したバッファの全バイトを 0 にしてから、同じ大きさ（`byte_len`）・同じ確保の種類（置き場・write-combined の指定。[memory-placement](memory-placement.md)）ごとの一覧へ回す。一覧に入っているのは全バイトが 0 のバッファだけ。`allocate` は、同じ大きさで置き場を指定せずに確保した種類の一覧にあればそれを返し、無ければ Metal のバッファを新しく作る（Metal の確保 API が全バイトを 0 にする）。大きさか確保の種類の異なるバッファは再利用しない。ヒープに置いたバッファは、0 で埋めた後に場所を空きへ戻し、一覧へは回さない（[memory-heap](memory-heap.md)）
    - 一覧の分類は、ハンドルが申告する大きさではなく Metal のバッファの実際の長さで決める
    - 一覧の上限は、件数 16 と、大きさの合計 64 MiB（計算は `checked_add`）。超える分は一覧に入れずに解放する。ゼロ化に失敗したバッファも一覧に入れずに解放する。一覧が受け入れない大きさはゼロ化もしない（ゼロ化の前に確かめ、入れるときに再度確かめる）。一覧に入ったバッファは `release_cached_memory` で手放すか、device の Drop まで保持される（合計 64 MiB まで）。解放と一覧への流れは、バッファの型とゼロ化の関数を引数にした純粋な関数（`retire`）を通る
    - ハンドルの識別子は再利用のたびに新しく払い出す。解放したハンドルは、同じ大きさの再利用の後も新しいバッファに当たらず `InvalidArgument`。Metal のバッファごとの内部の識別子（slot）は一覧を出入りしても変わらない
    - ゼロ化は `upload` と同じ書き込みの関数（`write_range`）を通す。`write_range` は表の項目を `&mut` で受け、共有参照からは書けない。ゼロ化のための `unsafe` ブロックは足していない
    - 一覧から取り出した回数と、取り出した slot が直前に一覧へ入れた slot と一致した回数を、試験専用の口（`#[cfg(test)]`）で読む。公開の API は増えない
- ハンドルの照合: 払い出し元の device が違えば `DeviceMismatch`、表に無い識別子は `InvalidArgument`。範囲の検査は非公開の関数 `host_range` が共通の `validate_buffer_range` を呼んで行い（確保長は確保したときに表の項目に持った長さ）、検査を通った値を `usize` に直す。`upload` の宛先と `download_*` の元が同じ関数を通る。`free` は別の device のハンドルを何も解放せず、自 device の同じ識別子のバッファを残す。解放したハンドルでの `upload`・`download_*` は `InvalidArgument`。範囲外の `upload`・`download_*`（終端が確保長を超える、`offset` が `u64::MAX`、終端が `u64` であふれる）は `InvalidArgument` で、`upload` はバッファの内容を変えない。終端が確保長ちょうど、`len` が 0 で `offset` が確保長ちょうどの範囲は通る
- `download_async` は、呼んだ時点の検査に当たるとき・長さ 0・使った投入が全部終わっているときはその場で `callback` を 1 回だけ呼ぶ（失敗も渡す）。終わっていない投入があるときは登録して戻り、その投入が終わった後の駆動の中で 1 回だけ渡す。`download_blocking` は feature `native-blocking-wait` の裏
- 投入（`Device::queue()` が返す `CommandQueue`。ポインタ: TASK-592）:
    - `create_encoder` は記録先の識別子（プロセス全体の通し番号。device をまたいで重ならない）を払い出し、この device の「開いている集合」に入れるだけで、コマンドバッファを作らず何も投入しない。投入せずに破棄すると集合から外れる
    - `submit` は、空でない `wait` を何も投入せず `Unsupported` で拒み（`submit_ex` も同じ経路）、記録先がこの device の開いている集合に無ければ（別 device の記録先を含む）`InvalidArgument` で何も投入しない。通れば、記録先に積んだ dispatch の記録を全束縛の有効性の確認の後に compute encoder へ積み（記録が無ければ空のまま）、コマンドバッファを 1 つ作って確定し、device ごとに 1 から数える通し番号の印を返す。束縛のバッファが表に無い・世代が違うときは `InvalidArgument` で何も積まず、通し番号も進めない
    - `submit_many` は、空の列（`InvalidArgument`）、`wait`（`Unsupported`）、`after` の各印の照合（別 device は `DeviceMismatch`、世代違いは `DeviceLost`）、全記録先の所属（`InvalidArgument`）の順に検査し、通れば全記録先の記録を 1 つのコマンドバッファに積んで確定し（記録先どうしは encoder を共有しない。件数が多くてもキューの未完了の上限で詰まらない）、印を 1 つ返す。`after` は照合だけで、追加の待ちは入れない（単一の列で完了は投入順）
    - `poll` は、列の全部が完了なら `Complete`、どれかが `Error` なら `Lost`、他は `Pending`。別 device・世代違いの印は `Lost`。回収済みの番号は watermark と失敗の集合で答える（失敗の集合は watermark 以下の失敗した番号だけを持つので、増えるのは失敗の件数だけ）。失敗した投入を `Complete` とは返さない
    - `poll_ex` は、未完了は `Pending`、完了は `Complete`、`Error` で終わった列（失敗の集合にある番号を含む）は `RuntimeError`。別 device・世代違いの印は `Lost`。表にも失敗の集合にも無く watermark を超える番号（0 と払い出していない番号を含む）は `Unknown`。回収済みの番号は `Complete`。失敗した投入と払い出していない番号を `Complete` とは返さない。`poll` は失敗した列と払い出していない番号を `Lost` とし、`poll_ex` はこれを `RuntimeError`・`Unknown` に分ける（`Pending`・`Complete` は `poll` と同じ）。別 device・世代違いの印のほかに `Lost` を返す経路は持たない
    - `wait_blocking` は、失敗した投入を `DeviceLost` ではなく `BackendFailure` で返す。`None` なら表の錠を放してからコマンドバッファの完了を待ち、`Some` なら 1 ms 間隔で `poll` を確かめて期限で `Timeout`。`on_complete` は待たずに戻り、終端の状態（`Complete` か `Lost`。`Pending` は渡さない）で callback をちょうど 1 回呼ぶ。別 device の印・世代違いの印・払い出していない番号・完了済みの番号は登録の呼び出しの中でその場で呼ぶ。未完了なら登録し、`submit`・`submit_many`・`poll`・`poll_ex`・`wait_blocking`・`allocate` のどれかの中で終端と分かった時に、その呼び出しを行ったスレッドで呼ぶ（待ちのスレッドも完了ハンドラも使わない）。登録の表は投入済みの表と同じ錠の中にあり、callback は錠を放してから呼ぶので、callback の中から `poll`・`submit`・`on_complete` を呼んでも詰まらない。callback が panic しても残りは呼び切り（2 個目以降の panic の中身の `Drop` が panic しても止めて残りを呼ぶ）、最初の panic はその駆動の呼び出しから伝わる（登録の呼び出しの中でその場で呼んだ callback の panic は `on_complete` から伝わり、その場で呼ぶときも錠の外で呼ぶので、表の錠は毒化しない）。`MetalDevice` を落とすときに登録が残っていれば、その列の完了を待ってから `poll` と同じ判定の値で 1 回ずつ呼ぶ（`Drop` からは panic を伝えない）。
        - 注意: 駆動する呼び出し以外（`upload`・`download_*`・`free` など）では callback を呼ばない。呼ばれるには駆動する呼び出しを続ける必要があり、駆動しなければ `MetalDevice` を落とすまで残る
        - callback の panic は駆動した呼び出し（`submit` 系・`allocate`・`poll`・`wait_blocking`）から伝わる。登録の呼び出しの中でその場で呼んだ callback の panic は `on_complete` から伝わる（錠の外で呼ぶので毒化せず、そのあとも登録・駆動を続けられる）。`submit` 系に渡した `CommandEncoder` は閉じられて戻らず、`wait_blocking` は結果を返さずに巻き戻る。利用者の callback の panic を伝えるもので、背後実装自身は panic しない
        - `Drop` の待ちに上限は無く、確定済みの command buffer が終わるまで戻らない（この前提は投入するコマンドバッファの内容に依るので、記録の操作を足す変更では見直す）。`Drop` で出た callback の panic と、その中身の破棄の panic は捨てる
    - `gpu_timing`（ポインタ: TASK-596）は読み取り専用で、回収も `on_complete` の駆動も状態の変更もしない。時刻は device ごとの表（上限 1,024 件。超えたら通し番号の最も小さいものから捨てる）に、feature `native-blocking-wait` の `wait_blocking(token, None)` が完了を検出した時にだけ書く（`poll`・`poll_ex`・`submit` の回収と、`Some` の期限付きの待ち、`on_complete` は書かない）。`wait_blocking(None)` が観測する前に `poll` などで回収済みだった投入は時刻を残さず、`gpu_timing` は `Reclaimed` を返す。時刻は列のコマンドバッファの `GPUStartTime` の最小と `GPUEndTime` の最大（秒）で、有限でない値・0 以下の値（時刻を得られないときの 0 を含む）・終了が開始より前の組は残さない。返し:
        - 表に時刻がある: `Available { start_seconds, end_seconds }`（終了は開始以上。差分は呼び出し側）
        - 投入済みで未完了: `Pending`
        - 完了して回収された、時刻を残さずに完了した（完了済みで未回収を含む）、表から捨てられた: `Reclaimed`
        - `Error` で終わった投入、別 device の印、世代違いの印、払い出していない番号（0 を含む）: `Unavailable`
    - 投入済みの表は device の錠の中にあり、`MetalDevice` は `Send`・`Sync` ではない（`unsafe impl` は足していない）。ロストを返す経路は持たない
- 投入するコマンドバッファが持つ記録の操作は compute の dispatch（compute encoder の生成・パイプライン・バッファ・定数・共有メモリの設定・dispatch）だけで、コピー・クリア・描画は持たない。`contents()` 越しの読み書きの `unsafe` の同期の根拠は、そのバッファを最後に使った投入が完了していることの確かめに置く。記録の操作を足す変更では根拠を書き直す

## 対応するテスト

[metal-device-request-tests](metal-device-request-tests.md) に置く。

## 確かめ方

- 既定の確かめ（device に触らない）: `cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection,native-blocking-wait`
- device に触る試験（専用の実機の回だけ）: 同じ組に `-- --ignored` を付ける。手順は [metal-run-procedure](metal-run-procedure.md)
- `request_returns_a_device_that_reports_diagnostics_and_round_trips_bytes` は、得た `adapter_name` を `adapter_name=<値>` の 1 行で標準出力に出す（`-- --ignored --show-output` で見える）。この出力は照合に使わない
- 他の OS で壊れていないこと: `cargo clippy --workspace --all-targets --all-features --target x86_64-unknown-linux-gnu -- -D warnings`、`make wasm-backend-check`

## 今の値の補い

今の値の補い、dispatch の拒否の試験、完了の条件の確かめは [metal-device-request-supplements](metal-device-request-supplements.md) に置く。
