# Metal の背後実装の描画のパイプラインの作成（TASK-842）の所在と本リポの現状

Metal の背後実装は、feature `graphics` の下で、`Profile::Graphics` で作った device の `Device::graphics()` から描画のパイプラインを作る 2 つ（`create_render_pipeline`・`create_render_pipeline_with_depth`）を返す。その所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-842。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 入力の照らし | `crates/contract/src/backend_metal.rs` の `check_render_inputs`（`imp` の外。`classify_pipeline_input`（MSL の分類は compute と同じ `classify_msl_input`）と、compute と同じ `compile_plan`・`check_unique_slots`・`prepare_constants` を呼ぶ） | 同ファイル |
| エラーの写し | 同ファイルの `RenderStage`（`imp` の外。`map_error`・`wrong_function_kind`） | 同ファイル |
| 作成の手順 | `imp` の中の `MetalDevice` の `new_render_pipeline`・`render_function`。関数は compute と分け合う `compile_function_of` で作る | 同ファイル |
| 表 | `imp` の中の `Pipelines` の `render`（項目は `RenderPipelineEntry`）。番号の源 `next_id` は compute の表と 1 つ | 同ファイル |
| 作成の 2 つ | `imp` の中の `impl GraphicsOps for MetalDevice` の `create_render_pipeline`・`create_render_pipeline_with_depth` | 同ファイル |
| 試験の module | `backend_metal::render_pipeline_input_tests`（`#[cfg(all(test, feature = "graphics"))]`。device に触らない） | 下の「確かめ方」 |
| device の要る試験 | `backend_metal` の `imp::render_pipeline_device_tests`（`#[cfg(all(test, feature = "graphics"))]`）と `crates/contract/tests/backend_metal_render_pipeline.rs`（`#![cfg(target_os = "macos")]`） | 下の「確かめ方（4/6・5/6）」 |
| feature | `crates/contract/Cargo.toml` の `graphics`（`objc2-metal` の `MTLRenderPipeline` を `?` 付きで有効にする） | `crates/contract/Cargo.toml` |
| SAFETY の分類 | `crates/contract/tests/backend_metal_no_recording.rs` の `backend_metal_color_attachment_safety_comment_keeps_its_rationale` | 同ファイル |
| `unsafe` の個数 | `crates/contract/tests/backend_metal_unsafe_count.rs` の `EXPECTED` | 同ファイル |

## 描画のパイプラインの作成（1/6〜3/6）

- `create_render_pipeline(vs, fs, layout)` は、次の順に照らしてから作る:
    1. ロストの後は、入力を照らす前に、呼んだ時点の `generation()` を載せた `DeviceLost`。
    2. 頂点の入力、フラグメントの入力の順に種類を照らす。受けるのは `Msl`・`MslSpecialized`・`MslWithOptions`・`MslSpecializedWithOptions` の 4 つで、2 つの段のどの組（16 組）も通る。`SpirV`・`CudaC`・`Ptx`・`Dxil`・`Metallib` は `ArtifactRejected { kind: "unsupported-input", .. }` で、理由に段の名前・受け取った variant・受ける variant を載せる。`Wgsl` は `Unsupported { op: <呼ばれた操作の名前>, backend: Metal }`。
    3. `layout.slots` に同じ番号が 2 つ以上あれば `InvalidArgument`。
    4. 頂点、フラグメントの順に、function constant の番号の範囲と重複を照らす。当たれば、文の頭に段の名前を付けた `InvalidArgument`。
    5. 頂点の関数を作る。`create_pipeline` と同じ手順でライブラリをコンパイルし、必須の function constant がそろっていることを確かめ、要るなら特殊化し、できた関数が頂点関数であることを照らす。どの失敗も `ArtifactRejected { kind: "msl", .. }` で、理由の頭に段の名前を付ける。
    6. 頂点の段が終わってから、フラグメントの関数を 5 と同じ手順で作り、フラグメント関数であることを照らす。
- 2 と 4 で両方の段が当たるときは、頂点の段のエラーを返す。
- パイプライン状態は、色の添え物 0 を `RGBA8Unorm`、深度なしで作る。頂点の記述子・混合・サンプル数は設定しない。Metal が作れなければ `ArtifactRejected { kind: "render-pipeline", .. }` で、理由に Metal の説明文を載せる。
- `create_render_pipeline_with_depth(vs, fs, layout, depth_format)` は同じ手順で、深度の添え物の形式も作成の時点で指定する。渡せる形式は `Depth32Float`（`DepthFormat` の値はこの 1 つ）。
- コンパイルのオプションは `create_pipeline` と同じで、`Safe` なら数学モードを、`Precise` なら関数の精度を設定し、ほかは設定しない（[metal-compile-options](metal-compile-options.md)）。
- 返す handle の番号は compute のパイプラインと 1 つの源から払い出し、device の識別子は device の値。作ったパイプラインは compute とは別の表に、色の形式・深度の形式・`layout` の写しと一緒に置く。失敗した作成は表を変えない。破棄の口は無く、device を破棄するまで表に残る。
- 描画のパイプラインの handle を `dispatch_ex` に渡すと、compute の表に無い handle として `InvalidArgument` を返す。
- `layout` はシェーダーの引数とは突き合わせない。
- `draw`・`draw_ex` は記録先に描画を記録するだけで、`set_pipeline`・`set_vertex_buffer`・`set_index_buffer`・`set_immediates`・`set_bind_group` は `Unsupported` を返す。`render_pipeline_binding_layout` も `Unsupported` を返す。`copy_target_to_buffer` は製品のビルドで `Unsupported` を返す（[metal-target-copy](metal-target-copy.md)）。`submit_render` は製品のビルドでは `Unsupported` を返すので、製品のビルドに作ったパイプラインを走らせる口は無い（契約の crate の単体試験のビルドだけが投入する）。
- feature `graphics` の無い組には、この節のコードは入らない。

### 確かめ方

device の要らない試験（Linux でも流れる）:

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib render_pipeline_input_tests
```

`test result: ok. 8 passed; 0 failed; 0 ignored` の形で通る。

| 試験 | 確かめる動き |
| ---- | ------------ |
| `every_pair_of_msl_inputs_is_accepted` | 受ける 4 つの入力の頂点とフラグメントの 16 組が、照らしを通る |
| `other_languages_are_rejected_with_the_stage_and_the_variant` | `SpirV`・`CudaC`・`Ptx`・`Dxil`・`Metallib`・`CudaCWithOptions` を頂点・フラグメントに渡した 12 通りが `unsupported-input` で、理由に段の名前・variant・受ける 4 つがある |
| `wgsl_is_unsupported_with_the_called_operation` | `Wgsl` を頂点・フラグメントに渡すと、呼ばれた操作の名前を載せた `Unsupported` |
| `duplicate_slots_and_bad_constants_are_invalid_arguments` | `slots` の重複と、function constant の番号の重複・範囲外が `InvalidArgument` |
| `the_input_language_is_checked_before_slots_and_constants` | 入力の種類、`slots`、定数の順に照らす |
| `the_vertex_stage_error_is_returned_when_both_stages_are_bad` | 両方の段の入力の種類が悪いとき、両方の段の function constant が悪いときに、頂点の段のエラーを返す |
| `errors_of_the_shared_parts_take_the_operation_and_the_stage` | compute と分け合う部品のエラーの `op` が呼ばれた操作の名前に替わり、文の頭に段の名前が付く。`DeviceLost` は変わらない |
| `a_function_of_another_kind_is_an_msl_rejection` | 段と種類の合わない関数のエラーの値 |

上の試験が受けるのは、2〜4 の照らしとエラーの写し。Metal の device での作成・表への登録・ロストの後の返し・`dispatch_ex` の拒否を受ける試験は、下の「device の要る試験（4/6・5/6）」にある。

macOS の型検査と unsafe の守り:

```bash
cargo clippy --target aarch64-apple-darwin -p fandhe-silicon-contract --all-targets --features backend-metal,graphics -- -D warnings
cargo test -p fandhe-silicon-contract --all-features --test backend_metal_unsafe_count --test backend_metal_no_recording
```

## device の要る試験（4/6・5/6）

どの試験も Metal の device に触るので `#[ignore]` を付けてあり、専用の device の回でだけ流す。シェーダーは試験のファイルの中の MSL を使う。

`crates/contract/src/backend_metal.rs` の `imp::render_pipeline_device_tests` の 10 本は、表の項目も読む。

| 試験 | 確かめる動き |
| ---- | ------------ |
| `two_vertex_functions_make_two_entries_without_depth` | 頂点関数を変えた 2 回の `create_render_pipeline` が通り、番号が 1・2。表の項目は `Rgba8Unorm`・深度なし・`slots` が `[0, 1]` で、状態の device がこの device |
| `the_depth_entry_point_records_the_depth_format` | `create_render_pipeline_with_depth` が通り、表の項目に `Depth32Float` が残る |
| `every_pair_of_msl_inputs_makes_a_pipeline` | 受ける 4 つの入力の 16 組がどれも通り、表が 16 件になる |
| `rejected_sources_name_the_stage_and_leave_the_tables_unchanged` | 壊れた MSL・無い入口・必須の function constant の不足が、悪い段の名前を載せた `msl` の拒否。壊れた MSL と無い入口は、両方の段に渡すと頂点の段の拒否。表と次の番号は変わらない |
| `functions_of_another_kind_are_rejected_before_the_pipeline_state` | 頂点の段の compute・フラグメントの関数、フラグメントの段の compute・頂点の関数が、2 つの口とも `msl` の拒否。表と次の番号は変わらない |
| `vertex_function_with_stage_in_and_no_vertex_descriptor_is_rejected` | `[[stage_in]]` の頂点関数が `render-pipeline` の拒否。表と次の番号は変わらない |
| `fragment_function_with_an_integer_output_is_handled_without_abort` | 整数を返すフラグメント関数が、作られるか `render-pipeline` の拒否のどちらかで、表がその結果と合う。どちらになったかは標準エラーに 1 行出す |
| `fragment_function_writing_color_1_is_handled_without_abort` | 形式を設定していない色の添え物 1 にも書くフラグメント関数で、上と同じ |
| `compute_and_render_pipelines_share_one_id_sequence` | compute と描画を交互に作ると番号が 1〜4 で、それぞれの表にだけ入る |
| `a_shader_using_a_feature_the_device_lacks_is_observed_at_creation` | device に無い機能を中身で使うフラグメント関数が、作られるか、`msl` か `render-pipeline` の拒否のどちらかで、表がその結果と合う。どちらになったかは標準出力に 1 行出す（[metal-capability-insufficient](metal-capability-insufficient.md) の「宣言の無い機能を使うシェーダー」） |

`crates/contract/tests/backend_metal_render_pipeline.rs` の 5 本は、公開の口（`MetalDeviceProvider::request` が返す `Box<dyn Device>`）だけを呼ぶ。

| 試験 | 確かめる動き |
| ---- | ------------ |
| `graphics_device_creates_two_pipelines_from_two_vertex_functions` | 頂点関数を変えた 2 回の作成が番号の違う handle を返し、device の識別子が同じ device のバッファと等しい |
| `graphics_device_creates_a_pipeline_with_depth` | 深度つきの作成が handle を返す |
| `empty_requirements_create_pipelines_through_both_entry_points` | 要求の宣言が空の `create_render_pipeline_with_requirements`・`create_render_pipeline_with_depth_and_requirements` も handle を返す |
| `a_render_pipeline_is_rejected_by_dispatch` | 描画の handle を `dispatch_ex` に渡すと `InvalidArgument` |
| `creation_after_a_simulated_loss_is_device_lost_before_the_input_checks` | 模擬のロストの後は、2 つの口とも、受ける入力・受けない入力・重複した slot のどれにも、呼んだ時点の世代の `DeviceLost` |

### 確かめ方（4/6・5/6）

macOS で、device を使わずに数だけ確かめる（`--ignored` は付けない）:

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib render_pipeline_device_tests
cargo test -p fandhe-silicon-contract --features backend-metal,graphics,fault-injection --test backend_metal_render_pipeline
```

前者は `10 ignored`、後者は `5 ignored` の形で通る。Linux では前者の module はコンパイルされず、後者は `running 0 tests` になる。
Metal の API の検証の下で流すには、`scripts/metal-session.sh run` の `--validation-layer` を使う（[metal-run-procedure](metal-run-procedure.md)）。

## 完了の条件の確かめ（6/6）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-842。ポインタのみ）。

時点のコミット: `d63f8cae`。

内容の項目を、試験の名前で引く。device の要る試験は名前と `#[ignore]` の数だけを確かめ、`--ignored` は付けていない。

| 内容の項目 | 引く試験 | device |
| ---------- | -------- | ------ |
| 頂点関数を変えた 2 回の `create_render_pipeline` が `Ok(PipelineHandle)` | `imp::render_pipeline_device_tests` の `two_vertex_functions_make_two_entries_without_depth`、統合試験の `graphics_device_creates_two_pipelines_from_two_vertex_functions` | 要る（`#[ignore]`） |
| `create_render_pipeline_with_depth` が `Ok(PipelineHandle)` で、表の項目に `Depth32Float` が残る | `the_depth_entry_point_records_the_depth_format`、統合試験の `graphics_device_creates_a_pipeline_with_depth` | 要る（`#[ignore]`） |
| 受ける 4 つの入力の 16 組と、受けない言語の拒否 | `render_pipeline_input_tests` の `every_pair_of_msl_inputs_is_accepted`・`other_languages_are_rejected_with_the_stage_and_the_variant`・`wgsl_is_unsupported_with_the_called_operation`、`render_pipeline_device_tests` の `every_pair_of_msl_inputs_makes_a_pipeline` | 前者は要らない、後者は要る |
| 段と種類の合わない関数を、記述子の前で断る | `render_pipeline_input_tests` の `a_function_of_another_kind_is_an_msl_rejection`、`render_pipeline_device_tests` の `functions_of_another_kind_are_rejected_before_the_pipeline_state` | 前者は要らない、後者は要る |
| 公開の口だけを呼ぶ契約テスト | `backend_metal_render_pipeline.rs` の 5 本（`graphics_device_creates_two_pipelines_from_two_vertex_functions`・`graphics_device_creates_a_pipeline_with_depth`・`empty_requirements_create_pipelines_through_both_entry_points`・`a_render_pipeline_is_rejected_by_dispatch`・`creation_after_a_simulated_loss_is_device_lost_before_the_input_checks`） | 要る（`#[ignore]`） |
| 照らす順・エラーの写し | `render_pipeline_input_tests` の `duplicate_slots_and_bad_constants_are_invalid_arguments`・`the_input_language_is_checked_before_slots_and_constants`・`the_vertex_stage_error_is_returned_when_both_stages_are_bad`・`errors_of_the_shared_parts_take_the_operation_and_the_stage` | 要らない |

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 試験の宣言 | `render_pipeline_device_tests` と `backend_metal_render_pipeline.rs` を `awk`・`grep -c '^[[:space:]]*#\[test\]'`・`grep -c '^[[:space:]]*#\[ignore'` で数える。名前は下の (1)・(2) の `git grep` | module は `#[test]` が 9、`#[ignore` が 9。統合試験は `#[test]` が 5、`#[ignore` が 5。`git grep` の出力は 12 行と 5 行 |
| 2 | device に触らない試験 | `cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib render_pipeline_input_tests` | `test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 350 filtered out` |
| 3 | device の要る試験を流さずに数える | `cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib render_pipeline_device_tests`、`cargo test -p fandhe-silicon-contract --features backend-metal,graphics,fault-injection --test backend_metal_render_pipeline`（`--ignored` は付けていない） | 前者は `running 0 tests`・`0 passed; 0 failed; 0 ignored; 0 measured; 358 filtered out`、後者は `running 0 tests`（この環境では module も試験のファイルも対象にならない） |
| 4 | 型検査 | `cargo clippy --target aarch64-apple-darwin -p fandhe-silicon-contract --all-targets --features backend-metal,graphics -- -D warnings`、`cargo clippy -p fandhe-silicon-contract --all-targets --all-features -- -D warnings` | 2 つとも警告なしで `Finished` |
| 5 | 依存 | `git diff --stat <sq>^ <sq> -- Cargo.lock deps-approved.toml` を 2 つの段の squash で別々に流す。`git diff <sq>^ <sq> -- crates/contract/Cargo.toml`。`make deps-check` | `Cargo.lock`・`deps-approved.toml` の差は 2 つとも出力なし。`Cargo.toml` の差は、`b3f3a3fe` が feature `graphics` に `objc2-metal?/MTLRenderPipeline` を足したもの、`31705608` が `[[test]] name = "backend_metal_render_pipeline"`（`required-features = ["backend-metal", "graphics", "fault-injection"]`）を足したもの。`make deps-check` は終了コード 0 |
| 6 | unsafe | `cargo test -p fandhe-silicon-contract --all-features --test backend_metal_unsafe_count --test backend_metal_no_recording`。`git diff -U0 <sq>^ <sq> -- crates` の追加・削除の行のうち `unsafe` を含む行の数 | `test result: ok. 19 passed; 0 failed` と `test result: ok. 1 passed; 0 failed`。`unsafe` を含む行は `b3f3a3fe` が 1、`31705608` が 0 |
| 7 | main の push の CI | `gh run view 47943204949 --json conclusion,headSha,jobs`。`git merge-base --is-ancestor <sq> <headSha>` | run の conclusion `success`、headSha `0b5ee30be01c88643471565fd45eb814847a0c50`。`make verify (fmt + clippy + test)`・`make verify + build-profiles (macos-latest)`・`make deny (cargo-deny)` が `success`。`b3f3a3fe`・`31705608` はどちらも headSha の祖先（終了コード 0） |

(5)・(6) の `<sq>^` は、各段の squash の 1 つ前のコミット。`b3f3a3fe` は 1/6〜3/6、`31705608` は 4/6・5/6 の squash。

(1) の出力（`git grep -n -e "fn <名前>" d63f8cae -- crates/contract/src/backend_metal.rs`）。

```text
d63f8cae:crates/contract/src/backend_metal.rs:4162:    fn every_pair_of_msl_inputs_is_accepted() {
d63f8cae:crates/contract/src/backend_metal.rs:4191:    fn other_languages_are_rejected_with_the_stage_and_the_variant() {
d63f8cae:crates/contract/src/backend_metal.rs:4247:    fn wgsl_is_unsupported_with_the_called_operation() {
d63f8cae:crates/contract/src/backend_metal.rs:4268:    fn duplicate_slots_and_bad_constants_are_invalid_arguments() {
d63f8cae:crates/contract/src/backend_metal.rs:4297:    fn the_input_language_is_checked_before_slots_and_constants() {
d63f8cae:crates/contract/src/backend_metal.rs:4320:    fn the_vertex_stage_error_is_returned_when_both_stages_are_bad() {
d63f8cae:crates/contract/src/backend_metal.rs:4358:    fn errors_of_the_shared_parts_take_the_operation_and_the_stage() {
d63f8cae:crates/contract/src/backend_metal.rs:4394:    fn a_function_of_another_kind_is_an_msl_rejection() {
d63f8cae:crates/contract/src/backend_metal.rs:19282:        fn two_vertex_functions_make_two_entries_without_depth() {
d63f8cae:crates/contract/src/backend_metal.rs:19296:        fn the_depth_entry_point_records_the_depth_format() {
d63f8cae:crates/contract/src/backend_metal.rs:19313:        fn every_pair_of_msl_inputs_makes_a_pipeline() {
d63f8cae:crates/contract/src/backend_metal.rs:19430:        fn functions_of_another_kind_are_rejected_before_the_pipeline_state() {
```

(2) の出力（`git grep -n -e "fn <名前>" d63f8cae -- crates/contract/tests/backend_metal_render_pipeline.rs`）。

```text
d63f8cae:crates/contract/tests/backend_metal_render_pipeline.rs:79:fn graphics_device_creates_two_pipelines_from_two_vertex_functions() {
d63f8cae:crates/contract/tests/backend_metal_render_pipeline.rs:93:fn graphics_device_creates_a_pipeline_with_depth() {
d63f8cae:crates/contract/tests/backend_metal_render_pipeline.rs:109:fn empty_requirements_create_pipelines_through_both_entry_points() {
d63f8cae:crates/contract/tests/backend_metal_render_pipeline.rs:135:fn a_render_pipeline_is_rejected_by_dispatch() {
d63f8cae:crates/contract/tests/backend_metal_render_pipeline.rs:153:fn creation_after_a_simulated_loss_is_device_lost_before_the_input_checks() {
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/6〜3/6 | 描画のパイプラインの作成 | #5837・#5838・#5839 |
| 4/6・5/6 | device の要る試験 | #5840・#5841 |
| 6/6 | 完了の条件の確かめ | #5842 |
