# Metal の背後実装の device の今の値の補いと確かめ（TASK-158）

[metal-device-request](metal-device-request.md) から分けた節。本文中の「冒頭の」節と「振る舞い」は分けた元の頁を、「対応するテスト」は [metal-device-request-tests](metal-device-request-tests.md) を指す。

## 今の値の補い（base d533488）

冒頭の「記録の所在」の依存の承認の件数と、`create_pipeline` の入力の分類の行は記録時点の値で、書き換えない。今の値は次のとおり。

- 依存の承認: `deps-approved.toml` の `[[approval]]` は 5 件（上の 4 件と `cudarc`）。数えたコマンド: `grep -c '^\[\[approval\]\]' deps-approved.toml`
- `create_pipeline` の入力の分類（TASK-774 のポインタ）: `Msl`・`MslSpecialized` に加えて `MslWithOptions`・`MslSpecializedWithOptions` も受け付ける。`MslWithOptions`・`MslSpecializedWithOptions` を `Unsupported` とする記述は今は当たらない。`Wgsl` は `Unsupported`（`classify_marks_wgsl_unsupported`）、`SpirV`・`CudaC`・`Ptx`・`Dxil` は `ArtifactRejected { kind: "unsupported-input" }` のまま。その理由の文は `pipeline input <variant> is not accepted by the Metal backend; accepted inputs are Msl, MslSpecialized, MslWithOptions, MslSpecializedWithOptions and Metallib` の形（`Metallib` は [metal-metallib-input](metal-metallib-input.md)）。確かめ方: `grep -n 'COMPUTE_INPUTS\|RENDER_INPUTS' crates/contract/src/backend_metal.rs`
- オプション付きの入力の生成の所在と試験は [metal-compile-options](metal-compile-options.md) に置く。
- 行頭の `#[ignore` の件数（`crates/contract/tests/backend_metal_device.rs`）は 52。数えたコマンド: `grep -cE '^\s*#\[ignore' crates/contract/tests/backend_metal_device.rs`

## 今の値の補い（base dd1a116）

記録時点の表と既存の節は書き換えない。以下は base `dd1a116` で観測した今の値（実行環境は GPU なしの Linux）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「今の値の補い（base d533488）」の行頭の `#[ignore` の件数（`crates/contract/tests/backend_metal_device.rs`） | 52 → 53 | `grep -cE '^\s*#\[ignore' crates/contract/tests/backend_metal_device.rs` |

## 今の値の補い（base dd1a116、submit_many の検査の順）

上の `submit_many` の検査の順（空の列、`wait`、`after` の各印の照合、全記録先の所属）と、`precheck_tests` の行の「`submit_many` の検査の順（空の列、`wait`、`after`）」は記録時点の値で、書き換えない。今の値は次のとおり。

- `submit_many` の device に触る前の検査（`precheck_submit_many`）の順は、`after` の各印の照合（別 device は `DeviceMismatch`、世代違いは `DeviceLost`）、空の列（`InvalidArgument`）、`wait`（`Unsupported`）。CUDA の背後実装の同名の検査と同じ順で、複数の不正が重なるときはこの順で最初のものが返る。そのあとに全記録先の所属（`InvalidArgument`）を検査する流れは変わらない。
- 重なる不正の順は `precheck_tests` の `submit_many_checks_after_then_empty_then_wait`（他 device の印と空の列と空でない `wait` の組を含む）で確かめる。どの OS でも流れる。確かめ方: `grep -n 'fn precheck_submit_many' crates/contract/src/backend_metal.rs`

製品のビルドでは、コピーとクリアだけの投入のほかの記録のある投入は `Unsupported` で拒む（`DISPATCH_EXECUTION_ENABLED`。[metal-buffer-copy-clear](metal-buffer-copy-clear.md)）。カーネルが触る範囲の保証が入るまで、拒む記録の積み込みの形は単体試験のビルドだけが確かめる。

## 今の値の補い（base ad1e625）

記録時点の表と既存の節は書き換えない。以下は base `ad1e625` で観測した今の値（実行環境は GPU なしの Linux）。

- 「所在」の表の `unsafe` の行: 読み書きのコピー 2 つと function constant の設定 1 つに加えて、compute encoder への設定の関数 `set_bindings`・`set_constants`・`set_threadgroup_memory` が `unsafe` を持つ。個数は `crates/contract/tests/backend_metal_unsafe_count.rs` の表が持つ。確かめ方: `grep -n 'fn set_bindings\|fn set_constants\|fn set_threadgroup_memory' crates/contract/src/backend_metal.rs`
- 「所在」の表の依存の行: `objc2-metal` の feature に `MTLCommandEncoder`・`MTLComputeCommandEncoder`・`MTLTypes` が加わった。crate と版は変わらない。確かめ方: `grep -n 'objc2-metal' crates/contract/Cargo.toml`
- `free` は、最後に使った投入が終わっていないバッファを解放の保留に置く。使用中のバッファへの `upload` は `InvalidArgument` で拒む。`download_blocking`・`download_async` は使った投入が終わった後に読む。
- dispatch の記録と積みの所在・試験は [metal-dispatch-record](metal-dispatch-record.md) に置く。
- 行頭の `#[ignore` の件数（`crates/contract/tests/backend_metal_device.rs`）は 53 → 55。数えたコマンド: `grep -cE '^\s*#\[ignore' crates/contract/tests/backend_metal_device.rs`

## 今の値の補い（base f433877）

記録時点の表と既存の節は書き換えない。

- 行頭の `#[ignore` の件数（`crates/contract/tests/backend_metal_device.rs`）は 55 → 59。数えたコマンド: `grep -cE '^\s*#\[ignore' crates/contract/tests/backend_metal_device.rs`
- 増えた 4 本の所在は [metal-dispatch-checked](metal-dispatch-checked.md) に置く。

## 今の値の補い（base da4f3d1）

記録時点の表と既存の節は書き換えない。

- 「所在」の表の依存の行: `objc2-metal` の feature に `MTLArgument` が加わった。crate と版は変わらない。確かめ方: `grep -n 'objc2-metal' crates/contract/Cargo.toml`
- パイプラインの reflection の取り出しの所在と試験は [metal-pipeline-reflection](metal-pipeline-reflection.md) に置く。

## 今の値の補い（base 3cd4a0c）

記録時点の表と既存の節は書き換えない。

- 「所在」の表の依存の行: feature `artifact-inspection` を付けたビルドでは、`objc2-metal` の feature `MTLBinaryArchive` が加わる。crate と版は変わらない。確かめ方: `grep -n 'artifact-inspection =\|objc2-metal' crates/contract/Cargo.toml`
- 成果物の検査の口（`Device::artifact_hooks()`）の所在と試験は [metal-artifact-hooks](metal-artifact-hooks.md) に置く（TASK-492）。

## 別の device のバッファを渡した dispatch の拒否の試験（1/2）

`crates/contract/tests/backend_metal_device.rs` の `two_devices_reject_each_others_buffers_in_dispatch_and_keep_their_own_records`。`backend-metal` と `native-blocking-wait` を有効にしたビルドの macOS で、device に触るので `#[ignore]` 付き（device の要る専用の回で流す）。

- 入力: 2 回の request で得た 2 つの device。各 device の最初のバッファは同じ識別子を持つ。2 つ目の device のバッファに `0xAA` を書き、2 つ目の device でパイプラインと記録先を作り、1 つ目の device のバッファを束縛に入れた簡易版の `dispatch` を呼ぶ。
- 期待: `Err(ContractError::DeviceMismatch)`。その後、2 つ目の device のバッファを読み戻すと `0xAA` のまま。
- 確かめ: Linux では 0 件で成功する。macOS 向けの型検査と lint は `cargo clippy --target aarch64-apple-darwin -p fandhe-silicon-contract --all-targets --features backend-metal,native-blocking-wait -- -D warnings`。

## 完了の条件の確かめ（2/2）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-158。ポインタのみ）。

時点のコミット: `4aceda1`

1/2 で足した試験は `crates/contract/tests/backend_metal_device.rs` の `two_devices_reject_each_others_buffers_in_dispatch_and_keep_their_own_records`（`#[ignore]` 付き）。device の要る試験は流していない（`--ignored` なし）。

| # | 確かめ | コマンド | 結果 |
| - | ------ | -------- | ---- |
| 1 | 1/2 の試験の宣言 | `grep -n -B4 'fn two_devices_reject_each_others_buffers_in_dispatch_and_keep_their_own_records' crates/contract/tests/backend_metal_device.rs` | 直前に `#[test]` と `#[ignore = "touches the Metal device; run only in a dedicated device session"]` が付く |
| 2 | device の要る試験のファイル（Linux） | `cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait --test backend_metal_device` | 0 件、終了コード 0 |
| 3 | device に触らない単体 | `cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection,native-blocking-wait --lib backend_metal` | 159 passed; 0 failed、終了コード 0 |
| 4 | aarch64-apple-darwin の clippy | `cargo clippy --target aarch64-apple-darwin -p fandhe-silicon-contract --all-targets --features <組> -- -D warnings` | `backend-metal,native-blocking-wait` と `backend-metal,fault-injection,native-blocking-wait` の 2 組とも終了コード 0 |
| 5 | 行頭の `#[ignore` の件数 | `grep -cE '^\s*#\[ignore' <ファイル>` | 下の件数 |
| 6 | 依存 | `make deps-check`、`git diff --stat 0fd20b6 4aceda1 -- Cargo.lock deps-approved.toml` | 終了コード 0、差分 0 行、`deps-approved.toml` の `[[approval]]` は 5 件 |

(2) の出力:

```text
running 0 tests
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

(3) の出力:

```text
running 159 tests
test result: ok. 159 passed; 0 failed; 0 ignored; 0 measured; 13 filtered out; finished in 0.01s
```

(5) のファイルごとの件数:

| ファイル | 件数 |
| -------- | ---- |
| `crates/contract/tests/backend_metal_device.rs` | 60 |
| `crates/contract/src/backend_metal.rs` | 85 |
| `crates/contract/tests/backend_metal_fault.rs` | 3 |
| `crates/contract/tests/backend_metal_ext_interop.rs` | 3 |

## 今の値の補い（base 2e4bee0）

記録時点の表と既存の節は書き換えない。

`Capabilities` の `query`・`query_ex` は、device を作るときに捕捉した Apple の GPU family と能力の表から答える（詳しくは [metal-capability-query](metal-capability-query.md)、TASK-173）。
表に行の無い機能 ID（例 `feature:any`）は `Unsupported`・`UnknownFeature`・`None` を返す。

## 今の値の補い（base 6e269d6b）

記録時点の表と既存の節は書き換えない。「振る舞い」の「投入するコマンドバッファが持つ記録の操作は compute の dispatch だけで、コピー・クリア・描画は持たない」と、「対応するテスト」の `crates/contract/tests/backend_metal_no_recording.rs` の行は記録時点の値である。今の値は次のとおり。

- 単体試験のビルドでは、投入するコマンドバッファは、compute の dispatch の記録に加えて、バッファのコピー・クリアの記録（blit encoder の生成・バッファ間のコピー・0 埋め）も積む。製品のビルドでは、記録の照らし（記録したバッファの検査）を通った記録のある投入を、コピー・クリアだけの投入も含め、何も積まずに `Unsupported` で拒む（`DISPATCH_EXECUTION_ENABLED`）。照らしで落ちる投入は、`Unsupported` の前に照らしの失敗を返す。所在と試験は [metal-buffer-copy-clear](metal-buffer-copy-clear.md) に置く（TASK-610）。
- `backend_metal_no_recording.rs` の試験は 9 本ある。どれも `src/backend_metal.rs` と `Cargo.toml` のソースの文字列だけを読み、device に触らない。

| 試験 | 照らす値 |
| ---- | -------- |
| `backend_metal_code_has_no_words_beyond_compute_dispatch` | コード本体（行頭の空白の後が `//` の行を除く）の各行に、`FORBIDDEN_WORDS` の 12 語のどれもが、大文字と小文字を区別しない部分一致で現れないこと（次の行の例外の 1 行を除く）。12 語は描画・イベント・完了ハンドラなどの語で、コピー・クリアの語（`blitCommandEncoder`・`copyFromBuffer`・`fillBuffer`）は入っていない |
| `the_gate_wait_is_the_only_event_wait_and_sits_in_the_fault_injection_gate` | 上の照らしの例外の条件。例外は、語が `encodeWaitForEvent` で、前後の空白を除いた行が `buffer.encodeWaitForEvent_value(event, value);` と一致するときだけ。その行がコード本体にちょうど 1 つ、前の空白を除いて `fn encode_gate_wait(` で始まる行もちょうど 1 つで、待ちの行が宣言の行より後にあり、その間のコード本体の行に `fn ` を部分一致で含む行が無いこと。さらに、宣言の行より前のコード本体の行のうち、前の空白を除いて `#[` で始まる最後の行が `#[cfg(feature = "fault-injection")]` と一致すること（宣言の行と隣り合うかは照らさない。TASK-319） |
| `objc2_metal_features_do_not_include_other_encoder_headers` | `objc2-metal` の依存の行の feature に `MTLRenderCommandEncoder`・`MTLBlitPass`・`MTLComputePass`・`MTLRenderPass` が無いこと |
| `backend_metal_contents_safety_comments_state_the_completed_submission_rationale` | 下の印のどれも含まない `// SAFETY:` がちょうど 2 つで、どちらも `contents()` と根拠の語句を含むこと |
| `backend_metal_encoder_safety_comments_state_the_cpu_side_preconditions` | 4 つの呼び出し（`setBuffer_offset_atIndex`・`setBytes_length_atIndex`・`setThreadgroupMemoryLength_atIndex`・`copyFromBuffer_sourceOffset_toBuffer_destinationOffset_size`）の `// SAFETY:` がそれぞれちょうど 1 つで、前提の語句を含み、`contents()` を含まないこと |
| `backend_metal_target_descriptor_safety_comments_state_the_validated_size` | 描画先の記述子の `setWidth`・`setHeight` の `// SAFETY:` がそれぞれちょうど 1 つで、大きさの検査の語句を含み、`contents()` を含まないこと |
| `backend_metal_constant_safety_comment_keeps_its_rationale` | 関数の定数の設定（`setConstantValue_type_atIndex`）の `// SAFETY:` がちょうど 1 つで、根拠の語句を含み、`contents()` を含まないこと |
| `backend_metal_descriptor_safety_comment_keeps_its_rationale` | テクスチャの記述子を作る呼び出し（`texture2DDescriptorWithPixelFormat_width_height_mipmapped`）の `// SAFETY:` がちょうど 1 つで、根拠の語句を含み、`contents()` を含まないこと |
| `backend_metal_dispatch_execution_gate_stays_closed_outside_unit_tests` | `const DISPATCH_EXECUTION_ENABLED: bool = cfg!(test);` と、記録のある投入を拒む `commit_records` の条件の行がソースにあること |

- 確かめ方: `grep -n '^fn \|^const ' crates/contract/tests/backend_metal_no_recording.rs`

## 今の値の補い（base 1f31a93）

記録時点の表と既存の節は書き換えない。「振る舞い」の節の `wait_blocking` の行に加えて、今のコードの `wait_blocking` は、ロスト・印の持ち主・世代の照らしの後に、この device の `submit` が返していない番号（0 を含む）を `timeout` によらず待たずに `Err(InvalidArgument(..))` で返し、投入済みの表を変えない。所在と試験は `docs/metal-wait-blocking.md`。

## 今の値の補い（base 3ae802a0）

記録時点の表と既存の節は書き換えない。

- `poll_ex` の「`Error` で終わった列（失敗の集合にある番号を含む）は `RuntimeError`」は、エラーの値がロストとして扱う 4 つ（2・4・7・11）のどれでもない投入の値。その 4 つの値で終わった投入を先頭の照らしで見つけた `poll_ex` は、device をロストへ移して `Lost` を返す。`poll` は今までどおり `Lost`。値の表と試験は [metal-device-loss-detection](metal-device-loss-detection.md)
- 確かめ方: `grep -n 'const DEVICE_LOSS_CODES' crates/contract/src/backend_metal.rs`

## 今の値の補い（base 1f797625）

記録時点の表と既存の節は書き換えない。「対応するテスト」の `create_pipeline` の行に加えて、function constant の設定（`set_constant`）と、`MslSpecialized` の定数の値が dispatch の出力に出ることを確かめる試験がある（TASK-773 のポインタ）。実装の行・`unsafe` の個数・依存は変わらない。

`create_pipeline` からは、`prepare_constants` が範囲外の番号をコンパイルの前に拒み、種別に合う長さのバイト列だけを渡す。`set_constant` の拒否の枝には直の呼び出しでだけ届くので、次の試験は関数を直に呼ぶ。

`crates/contract/src/backend_metal.rs` の `imp::set_constant_tests`（feature `backend-metal` の macOS。device に触らず、`#[ignore]` は付かない）:

| 試験 | 入力 | 期待 |
| ---- | ---- | ---- |
| `an_index_past_65535_is_invalid_argument` | 番号 65536 と `u32::MAX`（`UInt`・`Bool`、長さは種別どおり） | `InvalidArgument`。文は `function constant index out of range: <番号> (max 65535)` |
| `both_ends_of_the_index_range_are_accepted` | 番号 0 と 65535（`UInt`・`Bool`） | `Ok` |
| `a_byte_length_that_differs_from_the_kind_is_a_backend_failure` | 番号 0 で、`UInt` に 0・1・3・5・8 バイト、`Bool` に 0・2・3・4・8 バイト | `BackendFailure { op: "create_pipeline", backend: Metal }`。文は `function constant size does not match its type` |

同じファイルの `imp::device_tests::dispatch`（feature `backend-metal` の macOS。device に触るので `#[ignore]` 付き）:

| 試験 | 入力 | 期待 |
| ---- | ---- | ---- |
| `msl_specialized_constant_values_decide_the_dispatched_output` | 同じソースの `MslSpecialized` に `(7, true)`・`(9, true)`・`(9, false)`・`(u32::MAX, true)` の定数。4 つのパイプラインを作ってから 1 回ずつ流す | 出力の 1 語目が `U32` の値。2 語目は `Bool` が真のとき 1、偽のとき流す前に書いた値のまま |
| `msl_specialized_ignores_constants_the_function_does_not_declare` | 宣言のある番号 0・1 に加えて、宣言の無い番号 2 と 65535 の定数 | 生成が `Ok` で、出力は宣言のある定数の値だけで決まる |
| `set_constant_rejections_keep_the_values_used_for_specialization` | 番号 0 と 65535 を宣言したカーネル。両端に値を設定した後、範囲外の番号と長さの違うバイト列を同じ入れ物へ渡す。文法の誤ったソースと範囲外の番号を `create_pipeline` に渡す | 範囲外は `InvalidArgument`、長さの違いは `BackendFailure`。その入れ物で特殊化したパイプラインの出力は先に設定した 2 つの値。`create_pipeline` はコンパイルの失敗より先に `InvalidArgument` |

確かめ方:

```text
cargo clippy --target aarch64-apple-darwin -p fandhe-silicon-contract --all-targets --features backend-metal -- -D warnings
cargo test -p fandhe-silicon-contract --features backend-metal --test backend_metal_unsafe_count
cargo test -p fandhe-silicon-contract --features backend-metal --lib set_constant_tests
```

1 本目は macOS 向けの型検査と lint で、Linux でも流れる。3 本目は macOS で 3 本が流れ、macOS 以外では 0 本になる。device の試験の枠で流すときのコマンドの形は次のとおり。

```text
cargo test -p fandhe-silicon-contract --features backend-metal --lib -- --ignored <試験の名前>
```

## 今の値の補い（base 420345fa）

記録時点の表と既存の節は書き換えない。以下は base `420345fa` に対するこの変更の後の今の値。

- `contents()` 越しの読み書きの `unsafe` の同期の根拠と、`free` の保留・使用中のバッファの読み書きの拒否は、最後に使った投入 1 つではなく、そのバッファを使った投入が全部完了していることの確かめに置く。所在と試験は [metal-buffer-copy-clear](metal-buffer-copy-clear.md) の「使用中の判定」
- 確かめ方: `grep -n 'fn in_use' crates/contract/src/backend_metal.rs`
- 「今の値の補い（base 6e269d6b）」の `backend_metal_no_recording.rs` の試験の数は 9 → 12、`FORBIDDEN_WORDS` の語の数は 12 → 26。足した語は、使わない blit の操作（テクスチャ・テンソル・間接コマンド・カウンタ・fence など）の語。確かめ方: `grep -c '^#\[test\]' crates/contract/tests/backend_metal_no_recording.rs`、`sed -n '/^const FORBIDDEN_WORDS/,/^];/p' crates/contract/tests/backend_metal_no_recording.rs | grep -c '^    "'`

## 今の値の補い（base 61915dc7）

記録時点の表と既存の節は書き換えない。以下は base `61915dc7` に対する今の値。

- 「今の値の補い（base 6e269d6b）」の表の `objc2_metal_features_do_not_include_other_encoder_headers` の行（依存の行に `MTLBlitPass` などが無いこと）は、今の試験と異なる。この試験は `objc2-metal` の依存の行について次を照らす
    - 禁止の一覧（`MTLRenderCommandEncoder`・`MTLBlitPass`・`MTLComputePass`・`MTLRenderPass`）のうち、問合せの組の表（`MTLCounters`・`MTLBlitPass`）に無いものが、依存の行に無いこと。残る禁止は `MTLRenderCommandEncoder`・`MTLComputePass`・`MTLRenderPass`
    - 問合せの組の表の 2 つの feature が、依存の行にちょうど 1 回ずつあり、マニフェスト全体にもちょうど 1 回ずつ現れ、`objc2-metal?/` の転送の形では現れないこと
    - `MTLComputePass` がマニフェストのどこにも現れないこと
- 描画の header の feature は、別の試験 `render_headers_are_enabled_only_through_the_graphics_forwarding` が照らす。`MTLRenderPass`・`MTLRenderCommandEncoder`・`MTLDepthStencil` は `graphics` の転送の行にだけあり、`graphics` の転送の中の `objc2-metal?/` の feature の集合は、描画の feature の表（`MTLPixelFormat`・`MTLRenderPipeline`・`MTLTexture`・`MTLRenderPass`・`MTLRenderCommandEncoder`・`MTLDepthStencil`）とちょうど一致する
- マニフェストの注記が `MTLBlitPass` などの feature 名を含むと上の「ちょうど 1 回」の照らしが外れるため、`crates/contract/Cargo.toml` の注記には feature 名を書かない
- 所在: 描画の記録先は [metal-render-encoder](metal-render-encoder.md)（TASK-843）、問合せの組は [metal-query-set](metal-query-set.md)（TASK-609）
- `backend_metal_no_recording.rs` の試験の数は 16。確かめ方: `grep -c '^#\[test\]' crates/contract/tests/backend_metal_no_recording.rs`、`cargo test -p fandhe-silicon-contract --test backend_metal_no_recording`

## 今の値の補い（base 379cf402）

記録時点の表と既存の節は書き換えない。以下は base `379cf402` に対するこの変更の後の今の値。

- 冒頭の「振る舞い」の投入の行の「`after` は照合だけで、追加の待ちは入れない」は今は当たらない。別の queue の印を渡した投入の呼び出しは、先の投入が終わるまで戻らない。同じ queue の印では待たずに戻り、先の投入が終わるまで後の投入は未完了と答える。どちらも、先の投入の失敗は後の投入の失敗になる。所在と試験は [metal-multi-queue](metal-multi-queue.md)（TASK-326 のポインタ）

## 今の値の補い（base 2ff141ab）

記録時点の表と既存の節は書き換えない。以下は base `2ff141ab` の今の形。

- 「今の値の補い（base ad1e625）」が引く「所在」の表の `unsafe` の行の文言は、記録時点のものである。今の行は使い道だけを書く。場所と個数は `crates/contract/tests/backend_metal_unsafe_count.rs` の表が持つ
- 「今の値の補い（base d533488）」の依存の記録の件数は、記録時点の値である。その後に `block2`・`ash`・`libloading` の記録が加わった。今の記録は `deps-approved.toml` を見る

## 今の値の補い（検証を有効にしたパイプラインを使う投入、TASK-1570 のポインタ）

記録時点の表と既存の節は書き換えない。feature `shader-validation` のビルドで、`Enabled` で作ったパイプラインを 1 つでも使う投入にだけ当たる。

- 冒頭の「振る舞い」の `on_complete` の行の「完了ハンドラも使わない」は当たらない。ログを読む完了の通知を、確定の前に登録する。callback はその通知の中では呼ばず、今までどおり駆動の呼び出しの中で呼ぶ
- `wait_blocking` の「失敗した投入は `BackendFailure`」に、検証の報告があった投入は `ValidationFailed` で返す、が加わる。詳しくは [debug-labels](debug-labels.md)
