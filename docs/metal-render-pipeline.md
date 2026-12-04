# Metal の背後実装の描画のパイプラインの作成（TASK-842）の所在と本リポの現状

Metal の背後実装は、feature `graphics` の下で、`Profile::Graphics` で作った device の `Device::graphics()` から描画のパイプラインを作る 2 つ（`create_render_pipeline`・`create_render_pipeline_with_depth`）を返す。その所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-842。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 入力の照らし | `crates/contract/src/backend_metal.rs` の `check_render_inputs`（`imp` の外。compute と同じ `classify_pipeline_input`・`compile_plan`・`check_unique_slots`・`prepare_constants` を呼ぶ） | 同ファイル |
| エラーの写し | 同ファイルの `RenderStage`（`imp` の外。`map_error`・`wrong_function_kind`） | 同ファイル |
| 作成の手順 | `imp` の中の `MetalDevice` の `new_render_pipeline`・`render_function`。関数は compute と同じ `compile_function` で作る | 同ファイル |
| 表 | `imp` の中の `Pipelines` の `render`（項目は `RenderPipelineEntry`）。番号の源 `next_id` は compute の表と 1 つ | 同ファイル |
| 作成の 2 つ | `imp` の中の `impl GraphicsOps for MetalDevice` の `create_render_pipeline`・`create_render_pipeline_with_depth` | 同ファイル |
| 試験の module | `backend_metal::render_pipeline_input_tests`（`#[cfg(all(test, feature = "graphics"))]`。device に触らない） | 下の「確かめ方」 |
| feature | `crates/contract/Cargo.toml` の `graphics`（`objc2-metal` の `MTLRenderPipeline` を `?` 付きで有効にする） | `crates/contract/Cargo.toml` |
| SAFETY の分類 | `crates/contract/tests/backend_metal_no_recording.rs` の `backend_metal_color_attachment_safety_comment_keeps_its_rationale` | 同ファイル |
| `unsafe` の個数 | `crates/contract/tests/backend_metal_unsafe_count.rs` の `EXPECTED` | 同ファイル |

## 描画のパイプラインの作成（1/6〜3/6）

- `create_render_pipeline(vs, fs, layout)` は、次の順に照らしてから作る:
    1. ロストの後は、入力を照らす前に、呼んだ時点の `generation()` を載せた `DeviceLost`。
    2. 頂点の入力、フラグメントの入力の順に種類を照らす。受けるのは `Msl`・`MslSpecialized`・`MslWithOptions`・`MslSpecializedWithOptions` の 4 つで、2 つの段のどの組（16 組）も通る。`SpirV`・`CudaC`・`Ptx`・`Dxil` は `ArtifactRejected { kind: "unsupported-input", .. }` で、理由に段の名前・受け取った variant・受ける variant を載せる。`Wgsl` は `Unsupported { op: <呼ばれた操作の名前>, backend: Metal }`。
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
- `draw`・`draw_ex`・描画パスの状態を設定する操作・`submit_render`・`copy_target_to_buffer` は `Unsupported` を返すので、作ったパイプラインを走らせる口は無い。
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
| `other_languages_are_rejected_with_the_stage_and_the_variant` | `SpirV`・`CudaC`・`Ptx`・`Dxil` を頂点・フラグメントに渡した 8 通りが `unsupported-input` で、理由に段の名前・variant・受ける 4 つがある |
| `wgsl_is_unsupported_with_the_called_operation` | `Wgsl` を頂点・フラグメントに渡すと、呼ばれた操作の名前を載せた `Unsupported` |
| `duplicate_slots_and_bad_constants_are_invalid_arguments` | `slots` の重複と、function constant の番号の重複・範囲外が `InvalidArgument` |
| `the_input_language_is_checked_before_slots_and_constants` | 入力の種類、`slots`、定数の順に照らす |
| `the_vertex_stage_error_is_returned_when_both_stages_are_bad` | 両方の段の入力の種類が悪いとき、両方の段の function constant が悪いときに、頂点の段のエラーを返す |
| `errors_of_the_shared_parts_take_the_operation_and_the_stage` | compute と分け合う部品のエラーの `op` が呼ばれた操作の名前に替わり、文の頭に段の名前が付く。`DeviceLost` は変わらない |
| `a_function_of_another_kind_is_an_msl_rejection` | 段と種類の合わない関数のエラーの値 |

上の試験が受けるのは、2〜4 の照らしとエラーの写し。Metal の device での作成・表への登録・ロストの後の返し・`dispatch_ex` の拒否を受ける試験は、この段には無い（「段」の 4/6・5/6）。

macOS の型検査と unsafe の守り:

```bash
cargo clippy --target aarch64-apple-darwin -p fandhe-silicon-contract --all-targets --features backend-metal,graphics -- -D warnings
cargo test -p fandhe-silicon-contract --all-features --test backend_metal_unsafe_count --test backend_metal_no_recording
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/6〜3/6 | 描画のパイプラインの作成 | #5837・#5838・#5839 |
| 4/6・5/6 | device の要る試験 | #5840・#5841 |
| 6/6 | 完了の条件の確かめ | #5842 |
