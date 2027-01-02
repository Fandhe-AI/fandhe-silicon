# Metal の背後実装の能力不足の模擬と能力の要求の照らし（TASK-176）の所在と本リポの現状

TASK-176 の作業のうち、Metal の背後実装の device に故障の差し込みのデコレータを被せ、能力不足の模擬が返す値とほかの失敗との区別を公開の口から照らす試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-176。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| デコレータ | `crates/core/src/fault/decorator.rs` の `FaultInjecting`・`FaultScript` | `git grep -n "pub struct FaultInjecting" -- crates/core/src/fault/decorator.rs` |
| 能力の問合せ | [metal-capability-query](metal-capability-query.md) | 同左 |
| 模擬のロスト | [metal-device-lost](metal-device-lost.md) | 同左 |
| 初期化の失敗の差し込み | [metal-device-request](metal-device-request.md) | 同左 |
| 試験 | `crates/contract/tests/backend_metal_capability_insufficient.rs` | 下の「能力不足の模擬の device の要る試験（1/6）」 |
| compute の受け付け | `accept_compute_request`（`crates/contract/src/backend_metal.rs`） | `git grep -n "fn accept_compute_request" -- crates/contract/src/backend_metal.rs` |
| compute の生成 | `create_pipeline_with_requirements` の上書き | `git grep -n "fn create_pipeline_with_requirements" -- crates/contract/src/backend_metal.rs` |
| dispatch の当て直し | `dispatch_ex`（`crates/contract/src/backend_metal.rs`） | `git grep -n "fn dispatch_ex" -- crates/contract/src/backend_metal.rs` |
| 描画の生成 | `create_render_pipeline_with_requirements`・`create_render_pipeline_with_depth_and_requirements` の上書き（`graphics` の裏）と `new_render_pipeline_requiring` | `git grep -n "fn new_render_pipeline_requiring" -- crates/contract/src/backend_metal.rs` |

## 能力不足の模擬の device の要る試験（1/6）

公開の口（`Device` の能力の問合せ・`Device::compute`・`Device::queue`・`Device::memory`・`Device::fault_hooks`）と、デコレータの `create_pipeline_with`・`poll_ex_with`・`query`・`query_ex` を呼ぶ統合の試験。どの試験も本体を別のスレッドで流し、30 秒で打ち切る。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `a_simulated_shortage_names_the_feature_and_both_levels_over_the_metal_device` | `feature:SHADER_FLOAT32_ATOMIC` を `S2` で要る筋書き `CapabilityInsufficient` と、筋書き `PassThrough` のデコレータを同じ device に被せ、問合せとパイプラインの生成を呼ぶ | device の問合せの元の値を保存し、差し込みの前後でその値が変わらないことを確かめる（元の値は固定しない）。筋書き `CapabilityInsufficient` の問合せは `Unsupported`（`query_ex` の理由は `NotSupported`、根拠は無し）で、`feature:EXPERIMENTAL_MESH_SHADER` の `query_ex` は device の値と同じ。生成は内側を 0 回呼び、`CapabilityInsufficient { feature: feature:SHADER_FLOAT32_ATOMIC, required: S2, actual: Unsupported }` を返し、種類は `Capability`。筋書き `PassThrough` の生成は前後とも `Ok` |
| `the_simulated_shortage_is_distinct_from_the_other_failures_over_the_metal_device` | 同じ device で、能力不足の模擬の生成、空の投入の印への筋書き `RuntimeError`・`CompletionUnknown` の `poll_ex`、模擬のロストの後の `allocate`・`poll_ex` を呼び、初期化の失敗の差し込みの `request` を呼ぶ | 能力不足は上と同じ値。`poll_ex` は `RuntimeError`・`Unknown`、ロストの後の `allocate` は `DeviceLost { generation }`（device の世代）、`poll_ex` は `Lost`。能力不足・初期化の失敗・ロストの 3 つの値は互いに異なり、種類は順に `Capability`・`Initialization`・`DeviceLost`・`Runtime`・`CompletionUnknown` で互いに異なる |

| 項目 | 値 |
| ---- | -- |
| ファイル | `crates/contract/tests/backend_metal_capability_insufficient.rs` |
| `required-features` | `backend-metal`・`fault-injection`（`crates/contract/Cargo.toml` の `[[test]]`） |
| cfg | `#![cfg(target_os = "macos")]`（macOS 以外では 0 件） |
| `#[ignore]` | `touches the Metal device; run only in a dedicated device session` |

## compute のパイプラインの生成（2/6）

`create_pipeline_with_requirements` は、ロスト、実験機能の承諾（`check_experimental_use`。承諾の無い device で実験機能を宣言すれば `InvalidArgument`）、宣言のまとめ（`merge_requirements`）、入力の分類、コンパイルの計画・`layout.slots`・function constant の検査、能力の照らし（`check_requirements`。最初の不足 1 件）の順に行い、そのあとで Metal の API を呼ぶ。通れば、まとめた要求の列を持つ handle を返す。`create_pipeline` は空の宣言のままで、能力を問い合わせない。

変換の口がある WGSL の入力は、宣言のまとめの後に `layout.slots` の重複、能力の照らし、WGSL の検証、変換の順に進み、変換した MSL を上の順に通す。製品のビルドで口があるのは `Wgsl` だけで、`WgslWithOptions` は入力の分類で `Unsupported` になる。順の表は [metal-wgsl-input](metal-wgsl-input.md) の「段の順」。

device の要らない単体試験（`crates/contract/src/backend_metal.rs` の `compute_requirement_tests`。どの OS でも流れる）:

| 試験 | 入力 | 照らす値 |
| ---- | ---- | -------- |
| `declared_s0_or_unsupported_is_invalid_before_classification` | `S0`・`Unsupported` の宣言と、分類で落ちる入力・重複した slot | `merge_requirements` と同じ `InvalidArgument`。問合せは 0 回 |
| `input_plan_slot_and_constant_checks_come_before_the_capability_check` | 不足する宣言と、`CudaC`・`Wgsl`・重複した slot・重複した function constant | 入力・slot・定数の `Err`。問合せは 0 回 |
| `a_vulkan_only_feature_is_short_with_unsupported` | `feature:VULKAN_EXTERNAL_MEMORY_FD` を `S1` で要る宣言 | `CapabilityInsufficient { required: S1, actual: Unsupported }`。問合せは 1 回 |
| `a_failed_capture_is_short_with_s0` | 捕捉の失敗の能力で `feature:SHADER_F16` を `S1` で要る宣言 | `actual: S0` の `CapabilityInsufficient` |
| `an_s2_requirement_accepts_s3_and_s2_and_rejects_s1` | `S2` を要る宣言に `S3`・`S2`・`S1` の機能 | 前の 2 つは `Ok`、`S1` は `CapabilityInsufficient` |
| `only_the_first_shortage_is_reported` | 満たす 1 件のあとに不足 2 件の宣言。同じ機能の `S1`・`S2` の宣言 | 最初の不足だけ・問合せは 2 回。`S2` の 1 件にまとまる |
| `an_empty_declaration_does_not_query` | 空の宣言 | `Ok`・まとめた列は空・問合せは 0 回 |

device の要る試験は 1 本（`create_pipeline_with_requirements_keeps_the_merged_requirements`）で、`#[ignore = "touches the Metal device; run only in a dedicated device session"]` を付ける。まとめた要求の列が handle に載り、パイプラインの表が 1 件増え、`create_pipeline` の handle の列は空であることを照らす。

## dispatch の当て直し（3/6）

`dispatch_ex` は、引数の検査の後に、パイプラインの handle が持つ能力の要求の列を能力の問合せに当て直す。

| 順 | 照らすもの | 外れたときの値 |
| -- | ---------- | -------------- |
| 1 | ロスト | `DeviceLost` |
| 2 | 記録先 | `InvalidArgument` |
| 3 | パイプラインの device と表 | `DeviceMismatch`・`InvalidArgument` |
| 4 | 束縛のバッファ | `DeviceMismatch`・`InvalidArgument` |
| 5 | 引数の値（定数の長さの整列の `validate_constant_alignment`、続けて `check_dispatch_args`） | `InvalidArgument` |
| 6 | handle の要求の当て直し | 最初の不足 1 件の `CapabilityInsufficient` |

- 拒否は記録先を変えない
- `dispatch` は既定の本体から、`dispatch_checked` は引数の宣言の検査の後に `dispatch_ex` へ届く
- 要求の列が空なら問い合わせない

device の要る試験（`requirement_dispatch_device_tests`。cfg は `test` と `fault-injection`。どれも `#[ignore = "touches the Metal device; run only in a dedicated device session"]`）:

| 試験 | 入力 | 照らす値 |
| ---- | ---- | -------- |
| `dispatch_ex_rechecks_the_pipeline_requirements_before_recording` | `feature:VULKAN_EXTERNAL_MEMORY_FD` を `S1` で要るパイプラインと空のパイプラインを `dispatch_ex` へ | 前者は `CapabilityInsufficient { required: S1, actual: Unsupported }` で記録は増えず、後者は `Ok` で 1 件増える |
| `dispatch_and_dispatch_checked_reach_the_same_recheck` | 同じ 2 つを `dispatch`・`dispatch_checked` へ（2 回） | 前者は同じ不足で記録は不変、後者は `Ok` |
| `dispatch_checks_the_record_operands_before_the_pipeline_requirements` | 不足するパイプラインに、開いていない記録先・0 の次元・配置に無い slot・宣言の無い束縛、ロストの後の各入力 | 引数の `InvalidArgument` が先、ロストでは `DeviceLost` が先。記録は不変 |

## 描画のパイプラインの生成（4/6）

2 つの口は、次の順で照らしてから `new_render_pipeline` を呼ぶ。

| 順 | 照らすもの | 外れたときの値 |
| -- | ---------- | -------------- |
| 1 | ロスト | `DeviceLost` |
| 2 | 実験機能の承諾（`check_experimental_use`） | `InvalidArgument` |
| 3 | 宣言のまとめ（`merge_requirements`） | `InvalidArgument` |
| 4 | 入力（`check_render_inputs`） | `InvalidArgument`・`ArtifactRejected` |
| 5 | 能力（`check_requirements`。最初の不足 1 件） | `CapabilityInsufficient` |
| 6 | 色・深度の形式の写しと Metal の API | 既存の `new_render_pipeline` のとおり |

- 不足のときは描画の表の件数も次の番号も変わらない
- 空の宣言は能力を問い合わせず、handle の要求の列は空
- 既存の `create_render_pipeline`・`create_render_pipeline_with_depth` は宣言なしのまま

module `requirement_render_device_tests`（cfg は `test`・`graphics`・`fault-injection`。各試験は `#[ignore]` 付き）。

| 試験 | 入力 | 照らす値 |
| ---- | ---- | -------- |
| `a_render_pipeline_with_a_short_requirement_is_rejected` | `feature:VULKAN_EXTERNAL_MEMORY_FD` を `S1` で要る宣言を 2 つの口へ | `CapabilityInsufficient { required: S1, actual: Unsupported }`・表は不変 |
| `a_render_pipeline_keeps_the_declared_requirements` | 空の宣言と、満たす機能の `S1` を 2 件重ねた宣言 | 空は空の列、後者はまとめた列と device の識別子を持ち、表が 2 件増え、深度つきの項目の深度は `Depth32Float` |
| `the_render_input_checks_come_before_the_capability_check` | 重複した slot と不足の宣言・`S0` の宣言、ロストの後の同じ入力 | `InvalidArgument`・`merge_requirements` と同じ `InvalidArgument`・`DeviceLost`。表は不変 |

## 描画の記録の当て直し

`draw`・`draw_ex` は、引数の検査の後に、パイプラインの handle が持つ能力の要求の列を能力の問合せに当て直す。

| 順 | 照らすもの | 外れたときの値 |
| -- | ---------- | -------------- |
| 1 | ロスト | `DeviceLost` |
| 2 | 記録先・パイプライン・頂点バッファの device の識別子 | `DeviceMismatch` |
| 3 | 記録先が持つ拒否の値 | その値 |
| 4 | 記録先・パイプライン・頂点バッファの表 | `InvalidArgument` |
| 5 | 引数の値（定数・配置・頂点数・形式） | `InvalidArgument` |
| 6 | handle の要求 | 最初の不足 1 件の `CapabilityInsufficient` |

- 拒否は何も記録せず、記録先は続けて使える

device の要る試験（`render_draw_device_tests`。cfg は `test` と `graphics`。どれも `#[ignore = "touches the Metal device; run only in a dedicated device session"]`）:

| 試験 | 入力 | 照らす値 |
| ---- | ---- | -------- |
| `draw_and_draw_ex_recheck_the_pipeline_requirements_before_recording` | `feature:VULKAN_EXTERNAL_MEMORY_FD` を `S1` で要る handle を `draw`、定数なしの `draw_ex`、定数 1 件の `draw_ex` へ（記録の前と後の 2 回） | `CapabilityInsufficient { required: S1, actual: Unsupported }` で記録は増えず、同じ記録先に元の handle で記録できる |
| `draw_checks_the_arguments_before_the_pipeline_requirements` | 不足する handle に、別の device の頂点バッファ・拒否の値を持つ記録先・超過する頂点数・配置に無い slot の定数・色の形式の違う記録先を 1 つずつ組にする | それぞれ `DeviceMismatch`・記録先の値・`InvalidArgument` が先に返り、記録は不変 |

流し方:

```bash
cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal,graphics --lib render_draw_device_tests
```

macOS では 18 件が `ignored` と数えられ、macOS 以外では 0 件になる。

## 宣言の無い機能を使うシェーダー

試験 `a_shader_using_a_feature_the_device_lacks_is_observed_at_creation`（`render_pipeline_device_tests`。cfg は `test` と `graphics`。device が要る）は、能力の要求を引数に取らない `create_render_pipeline` へ MSL を渡し、戻り値と描画の表を読む。作られるか拒まれるかのどちらでも通り、どちらだったかを 1 行で表示する。作成だけで、描画も投入もしない。

`per_vertex_fragment` は、`vertex_value<float4>` の入力に `get(vertex_index::first)` と `get(vertex_index::second)` を呼ぶ。試験は最初に `supportsFamily(MTLGPUFamily::Apple10)` を読み、`true` を返す device では失敗する。

| 順 | 渡すもの | 照らす値 |
| -- | -------- | -------- |
| 1 | 補間の組（`tinted_vertex` と、補間した値を受ける `interpolated_fragment`） | `Ok`。描画の表は 1 件、次の番号は 2 |
| 2 | 頂点ごとの値の組（`tinted_vertex` と `per_vertex_fragment`） | `Ok` か `ContractError::ArtifactRejected`（`kind` は `msl` か `render-pipeline`）。`Ok` なら描画の表は 2 件、次の番号は 3。拒まれれば表と次の番号は変わらない |
| 3 | 1 と同じ組 | `Ok`。描画の表は 2 の後より 1 件増え、次の番号は 1 つ進む |
| 4 | なし（`Device::destroy` を呼ぶ） | 戻る |

2 のソースは 1 のソースの後ろに `per_vertex_fragment` をつないだ文字列で、Metal 4.0 より前の版では `#error` になる。`--nocapture` を付けると、2 の後に次の形の行を表示する。`outcome` が `created` のとき、`kind` と `reason` は `-`。`library` の欄は 2 のソースを `newLibraryWithSource_options_error` に直接渡したときの成否で、assert の対象ではない。

```text
lacking_feature: family10=<bool> library=<ok|err> outcome=<created|rejected> kind=<kind> reason=<reason の 1 行目>
```

流し方:

```bash
cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal,graphics --lib a_shader_using_a_feature_the_device_lacks_is_observed_at_creation
```

macOS では 1 件が `ignored` と数えられ、macOS 以外では 0 件になる。

## 公開の口からの実の不足（5/6）

`Device::compute()` の `create_pipeline_with_requirements`・`create_pipeline_checked_with_requirements` と、`Profile::Graphics` の device の `graphics()` の宣言つきの 2 つの生成に、`feature:VULKAN_EXTERNAL_MEMORY_FD` を `S1` で要る宣言を渡す。この機能は Metal では常に `Unsupported` を返す。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `a_real_shortage_is_reported_through_the_compute_port` | `compute()` の `create_pipeline_with_requirements`（不足の宣言と空の宣言） | 不足の宣言は `CapabilityInsufficient { required: S1, actual: Unsupported }`・種類は `Capability`。空の宣言の同じ入力は `Ok` |
| `a_real_shortage_is_reported_through_the_checked_compute_port` | `compute()` の `create_pipeline_checked_with_requirements` を 2 回ずつ（件数と次元数の合う引数の宣言に、不足の宣言と空の宣言。件数の合わない引数の宣言に、不足の宣言） | 順に、上と同じ `CapabilityInsufficient`・`Ok`・`C1:` で始まる `InvalidArgument` |
| `a_satisfied_requirement_passes_through_the_compute_port` | 実行時に `query` が `S1` 以上を返す最初の機能を選び、その機能を `S1` で要る宣言を渡す | 生成は `Ok`。handle の `__backend_requirements` が `merge_requirements` の値と等しく、空でない |
| `a_real_shortage_differs_from_the_simulated_one_and_the_loss` | 実の不足、1/6 の模擬の不足、初期化の失敗の差し込みの `request`、模擬のロストの後の `allocate` | 実の不足と模擬の不足は値が違い種類は同じ `Capability`。初期化の失敗・ロストとは値も種類も違う |
| `a_real_shortage_is_reported_through_the_graphics_ports` | `graphics()` の `create_render_pipeline_with_requirements`・`create_render_pipeline_with_depth_and_requirements`（`DepthFormat::Depth32Float`）。cfg は `graphics` | 2 つとも compute と同じ `CapabilityInsufficient`。空の宣言は 2 つとも `Ok` |

どの試験も `#[ignore = "touches the Metal device; run only in a dedicated device session"]` を付け、本体を別のスレッドで流して 30 秒で打ち切る。

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection --test backend_metal_capability_insufficient
```

macOS では 6 件が `ignored` と数えられ、macOS 以外では `running 0 tests` になる。

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection,graphics --test backend_metal_capability_insufficient
```

macOS では 7 件が `ignored` と数えられ、macOS 以外では `running 0 tests` になる。

```bash
cargo test -p fandhe-silicon-contract --features backend-metal --lib compute_requirement_tests
```

どの OS でも 7 件が通る（`--ignored` は付けない）。

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection --lib requirement_dispatch_device_tests
```

macOS では 3 件が `ignored` と数えられ、macOS 以外では 0 件になる。

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection,graphics --lib requirement_render_device_tests
```

macOS では 3 件が `ignored` と数えられ、macOS 以外では 0 件になる。

## 完了の条件の確かめ（6/6）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-176。ポインタのみ）。

時点のコミット: `baa576bb`（`a6aefd6d` を祖先に持つ main の commit。push の CI が `success`）。`docs/spec` の gitlink は `e6a53745ab803d3e0d7f080e21e784122c4cc8e1`。cargo と make は作業木（`2c12f102`）で流した。計数と名前は `git show`・`git grep` で `baa576bb` から引いた。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 試験の宣言（統合の試験） | `grep -c '#\[test\]'`、`grep -c '^[[:space:]]*#\[ignore'`（どちらも `crates/contract/tests/backend_metal_capability_insufficient.rs`） | `#[test]` は 6、`#[ignore` は 6 |
| 2 | 試験の宣言（device の要らない単体試験） | `crates/contract/src/backend_metal.rs` の列 0 の `mod compute_requirement_tests` を範囲に切り、同じ 2 つの `grep -c` | `#[test]` は 7、`#[ignore` は 0 |
| 3 | 試験の宣言（device の要る単体試験） | 同じファイルの 4 スペースの字下げの `mod requirement_dispatch_device_tests`・`mod requirement_render_device_tests` を範囲に切り、同じ 2 つの `grep -c` | どちらも `#[test]` は 3、`#[ignore` は 3 |
| 4 | 単独の試験の宣言 | `git grep -n -B3 "fn create_pipeline_with_requirements_keeps_the_merged_requirements" baa576bb -- crates/contract/src/backend_metal.rs` | `#[test]` と `#[ignore = "touches the Metal device; run only in a dedicated device session"]` が直前にある（下の (4) の出力） |
| 5 | 試験の名前 | 20 件の名前を `fn <名前>(` の形で 1 行ずつ書いたファイルを `git grep -n -F -f` に渡す（下の (5) の出力） | 20 行 |
| 6 | macOS の型検査 | `cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --features backend-metal,fault-injection -- -D warnings`、`--features backend-metal,fault-injection,graphics`、`--all-features` の 3 通り | どれも終了コード 0 |
| 7 | 依存 0・unsafe 0 | 5 つの squash を 1 つずつ `git diff --stat <c>^ <c>` と、`crates` の差分の `unsafe` を含む `+`・`-` の行の数、`git diff --stat beca022a baa576bb -- Cargo.lock deps-approved.toml crates/core`、`make deps-check`、`backend_metal_unsafe_count` | 下の (7) の出力。`unsafe` の行は 5 つとも 0、`Cargo.lock`・`deps-approved.toml`・`crates/core` の diff は出力なし、`make deps-check` は終了コード 0、`backend_metal_unsafe_count` は `1 passed` |
| 8 | device の要らない単体試験 | `cargo test -p fandhe-silicon-contract --features backend-metal --lib compute_requirement_tests` | `7 passed; 0 failed`（`--ignored` は付けていない） |
| 9 | CI | `gh run view 47574128146 --json conclusion,headSha,jobs`（`baa576bb` の main の push） | run の conclusion `success`、headSha `baa576bb6c6c0bc69e2d456dd9dcc06de36e9ee0`。`make verify (fmt + clippy + test)`・`make verify + build-profiles (macos-latest)`・`make deny (cargo-deny)`・`ci-complete` などが `success`、`PR title (Conventional Commits)` は `skipped` |
| 10 | CI の macOS のビルド | `gh run view 47574128146 --log --job 145843719832`（`make verify + build-profiles (macos-latest)`）の `backend_metal_capability_insufficient` の部分 | `running 6 tests`、6 件とも `ignored`、`test result: ok. 0 passed; 0 failed; 6 ignored`（下の (10) の出力） |

device の要る試験は `--ignored` を付けていない。

(4) の出力。

```text
baa576bb:crates/contract/src/backend_metal.rs-9641-        /// 要求つきの生成は、宣言をまとめた列を handle に持たせ、表に 1 件足す。`create_pipeline` の handle は空の列を持つ。
baa576bb:crates/contract/src/backend_metal.rs-9642-        #[test]
baa576bb:crates/contract/src/backend_metal.rs-9643-        #[ignore = "touches the Metal device; run only in a dedicated device session"]
baa576bb:crates/contract/src/backend_metal.rs:9644:        fn create_pipeline_with_requirements_keeps_the_merged_requirements() {
```

(5) の出力（検索の範囲は `-- crates/contract/src/backend_metal.rs crates/contract/tests/backend_metal_capability_insufficient.rs`）。

```text
crates/contract/src/backend_metal.rs:9644:        fn create_pipeline_with_requirements_keeps_the_merged_requirements() {
crates/contract/src/backend_metal.rs:16898:        fn dispatch_ex_rechecks_the_pipeline_requirements_before_recording() {
crates/contract/src/backend_metal.rs:16924:        fn dispatch_and_dispatch_checked_reach_the_same_recheck() {
crates/contract/src/backend_metal.rs:16947:        fn dispatch_checks_the_record_operands_before_the_pipeline_requirements() {
crates/contract/src/backend_metal.rs:17110:        fn a_render_pipeline_with_a_short_requirement_is_rejected() {
crates/contract/src/backend_metal.rs:17126:        fn a_render_pipeline_keeps_the_declared_requirements() {
crates/contract/src/backend_metal.rs:17170:        fn the_render_input_checks_come_before_the_capability_check() {
crates/contract/src/backend_metal.rs:23576:    fn declared_s0_or_unsupported_is_invalid_before_classification() {
crates/contract/src/backend_metal.rs:23597:    fn input_plan_slot_and_constant_checks_come_before_the_capability_check() {
crates/contract/src/backend_metal.rs:23655:    fn a_vulkan_only_feature_is_short_with_unsupported() {
crates/contract/src/backend_metal.rs:23672:    fn a_failed_capture_is_short_with_s0() {
crates/contract/src/backend_metal.rs:23686:    fn an_s2_requirement_accepts_s3_and_s2_and_rejects_s1() {
crates/contract/src/backend_metal.rs:23708:    fn only_the_first_shortage_is_reported() {
crates/contract/src/backend_metal.rs:23740:    fn an_empty_declaration_does_not_query() {
crates/contract/tests/backend_metal_capability_insufficient.rs:138:fn a_simulated_shortage_names_the_feature_and_both_levels_over_the_metal_device() {
crates/contract/tests/backend_metal_capability_insufficient.rs:186:fn the_simulated_shortage_is_distinct_from_the_other_failures_over_the_metal_device() {
crates/contract/tests/backend_metal_capability_insufficient.rs:316:fn a_real_shortage_is_reported_through_the_compute_port() {
crates/contract/tests/backend_metal_capability_insufficient.rs:333:fn a_satisfied_requirement_passes_through_the_compute_port() {
crates/contract/tests/backend_metal_capability_insufficient.rs:357:fn a_real_shortage_differs_from_the_simulated_one_and_the_loss() {
crates/contract/tests/backend_metal_capability_insufficient.rs:433:fn a_real_shortage_is_reported_through_the_graphics_ports() {
```

(7) の出力。

```text
== 582a7393
crates/contract/Cargo.toml                         |   4 +
.../tests/backend_metal_capability_insufficient.rs | 270 +++++++++++++++++++++
docs/metal-capability-insufficient.md              |  42 ++++
3 files changed, 316 insertions(+)
unsafe lines: 0
== dd234a68
crates/contract/src/backend_metal.rs  | 386 ++++++++++++++++++++++++++++++++++
docs/metal-capability-insufficient.md |  26 +++
2 files changed, 412 insertions(+)
unsafe lines: 0
== af112d93
crates/contract/src/backend_metal.rs  | 253 ++++++++++++++++++++++++++++++++++
docs/metal-capability-insufficient.md |  32 +++++
2 files changed, 285 insertions(+)
unsafe lines: 0
== 257a7b55
crates/contract/src/backend_metal.rs  | 257 ++++++++++++++++++++++++++++++++++
docs/metal-capability-insufficient.md |  31 ++++
2 files changed, 288 insertions(+)
unsafe lines: 0
== a6aefd6d
.../tests/backend_metal_capability_insufficient.rs | 215 +++++++++++++++++++++
docs/metal-capability-insufficient.md |  21 +-
2 files changed, 235 insertions(+), 1 deletion(-)
unsafe lines: 0
```

(10) の出力。

```text
Running tests/backend_metal_capability_insufficient.rs (target/debug/build/fandhe-silicon-contract/de2a75963875fadb/out/backend_metal_capability_insufficient-de2a75963875fadb)

running 6 tests
test a_real_shortage_differs_from_the_simulated_one_and_the_loss ... ignored, touches the Metal device; run only in a dedicated device session
test a_real_shortage_is_reported_through_the_compute_port ... ignored, touches the Metal device; run only in a dedicated device session
test a_real_shortage_is_reported_through_the_graphics_ports ... ignored, touches the Metal device; run only in a dedicated device session
test a_satisfied_requirement_passes_through_the_compute_port ... ignored, touches the Metal device; run only in a dedicated device session
test a_simulated_shortage_names_the_feature_and_both_levels_over_the_metal_device ... ignored, touches the Metal device; run only in a dedicated device session
test the_simulated_shortage_is_distinct_from_the_other_failures_over_the_metal_device ... ignored, touches the Metal device; run only in a dedicated device session

test result: ok. 0 passed; 0 failed; 6 ignored; 0 measured; 0 filtered out; finished in 0.00s
```
