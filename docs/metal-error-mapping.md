# Metal の背後実装の作成・提供しない操作のエラーの写し方（TASK-278）の所在と本リポの現状

TASK-278 の作業のうち、Metal の背後実装が対応しない言語のパイプライン入力と提供しない操作に返す値の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-278。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 入力の分類 | `crates/contract/src/backend_metal.rs` の `classify_compute_input`（compute）・`classify_pipeline_input`（描画） | `git grep -n "fn classify_" -- crates/contract/src/backend_metal.rs` |
| 描画の入力の検査 | 同じファイルの `check_render_inputs` と、`RenderStage` の `map_error` | `git grep -n "fn check_render_inputs\|fn map_error" -- crates/contract/src/backend_metal.rs` |
| 提供しない操作 | 同じファイルの `create_view`・`create_external_texture`・`create_sampler` と、`wait` を拒む `reject_wait` | `git grep -n "fn create_view\|fn create_external_texture\|fn create_sampler\|fn reject_wait" -- crates/contract/src/backend_metal.rs` |
| 成果物の種類ごとの失敗の写し | `compile_function`・`impl ArtifactHooks for MetalDevice`・`create_render_pipeline` | `git grep -n "fn compile_function\|impl ArtifactHooks for MetalDevice\|fn create_render_pipeline(" -- crates/contract/src/backend_metal.rs` |
| 試験 | `crates/contract/tests/backend_metal_error_mapping.rs`・`crates/contract/tests/backend_metal_artifact_errors.rs`。公開の口だけを呼ぶ | 下の「確かめ方」 |

## device の要る試験（1/3）

どの試験も `Profile::Graphics` の device から `compute()`・`graphics()`・`textures()`・`queue()`・`memory()` を取って呼ぶ。本体は別のスレッドで流し、30 秒以内に終わらなければ失敗とする。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `unsupported_languages_are_rejected_by_every_pipeline_entry_through_the_public_device` | `SpirV`・`CudaC`・`Ptx`・`Dxil` の入力で `create_pipeline`・`create_pipeline_checked`・`create_render_pipeline`・`create_render_pipeline_with_depth` | `ArtifactRejected { kind: "unsupported-input" }` で、`reason` は `pipeline input <名前> is not accepted by the Metal backend; accepted inputs are Msl, MslSpecialized, MslWithOptions, MslSpecializedWithOptions and Metallib`。描画では受ける variant の列が `Msl, MslSpecialized, MslWithOptions and MslSpecializedWithOptions` で、頂点の入力なら `vertex stage: `、フラグメントの入力なら `fragment stage: ` が頭に付き、両方が対応しない言語なら頂点の段の値。`failure_class()` は `Initialization`。拒否の後に流した `create_pipeline` の handle の `__backend_id()` は、拒否の無い別の device の同じ呼び出しの値と等しい |
| `wgsl_and_the_operations_the_metal_device_does_not_provide_return_unsupported_with_their_names` | `WgslWithOptions` の入力で `create_pipeline`・`create_pipeline_checked`、`Wgsl` の入力で `create_render_pipeline`・`create_render_pipeline_with_depth`、`TextureOps::create_view`（同じ device で作ったテクスチャと省略だけの記述子）・`TextureOps::create_external_texture`・`TextureOps::create_sampler`、空でない `wait` つきの `submit`・`submit_many` | `Unsupported { backend: Metal }` で、`op` は順に `create_pipeline`・`create_render_pipeline`・`create_render_pipeline_with_depth`・`create_view`・`create_external_texture`・`create_sampler`・`submit(wait)`・`submit_many(wait)`。`failure_class()` は `Capability`。拒否の後の `wait` の無い `submit` は成功し、`SubmitToken` の `sequence` は 1 |
| `download_async_is_provided_and_returns_the_bytes_instead_of_unsupported` | `upload` の後の `download_async` | callback が 1 回呼ばれ、`Ok` で書いた 16 バイトを受ける |

`download_async` は feature によらず提供され、読み出した値をそのまま callback に渡す（終わったバッファではその場で、使用中なら投入の終わった後の駆動で 1 回）。`download_blocking` は feature `native-blocking-wait` の裏にある。

| 項目 | 値 |
| ---- | -- |
| ファイル | `crates/contract/tests/backend_metal_error_mapping.rs` |
| `required-features` | `backend-metal`・`graphics` |
| cfg | `target_os = "macos"` |
| ignore の理由 | `touches the Metal device; run only in a dedicated device session` |

## device の要る試験（2/3）

`Profile::Graphics` の device から `compute()`・`graphics()`・`artifact_hooks()` を取って呼ぶ。本体は別のスレッドで流し、30 秒以内に終わらなければ失敗とする。失敗は `ArtifactRejected { kind, reason }` の `kind` と `reason` の頭で照らす。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `an_invalid_msl_and_a_missing_entry_are_rejected_with_the_msl_kind` | 文法の誤った MSL と無い入口名で `create_pipeline`・`create_pipeline_checked`、文法の誤った頂点で `create_render_pipeline` | `kind: "msl"`。文法の誤りは `MSL compilation failed: `、無い入口名は ``entry point `no_such` was not found in the MSL source`` と全文で一致、描画は `vertex stage: ` が頭に付く。拒否の後の `create_pipeline` の handle の `__backend_id()` は、拒否の無い別の device の同じ呼び出しの値と等しい |
| `a_vertex_function_that_needs_a_vertex_descriptor_is_rejected_with_the_render_pipeline_kind` | `[[stage_in]]` の頂点関数で `create_render_pipeline` | `kind: "render-pipeline"`、`reason` は `pipeline state creation failed: ` で始まる。続く正しい対の `__backend_id()` は拒否の無い別の device の値と等しい |
| `a_metallib_that_cannot_be_loaded_is_rejected_with_the_metallib_kind` | 存在しないパスと 16 バイトの通常のファイルで `create_pipeline_checked_from_metallib` | `kind: "metallib"`、`reason` は `metallib loading failed: ` で始まる。続く `create_pipeline` の `__backend_id()` は拒否の無い別の device の値と等しい |
| `a_bad_archive_is_binary_archive_and_a_missing_entry_is_compute_pipeline_kind` | `create_pipeline_from_archive_path`・`compile_and_write_binary_archive` | 読み込めない archive は `kind: "binary-archive"`・`binary archive loading failed: `、書けないパスは `kind: "binary-archive"`・`binary archive serialization failed: `。書いた archive に無い入口を `fail_on_archive_miss = true` で呼ぶと `kind: "compute-pipeline"`・`pipeline state creation failed: `、`false` では成功 |

作業用のファイルは一時フォルダーの下に試験ごとに作り、終わりに消す。

archive を読む `a_bad_archive_is_binary_archive_and_a_missing_entry_is_compute_pipeline_kind` は、環境に `MTL_SHADER_VALIDATION` があれば（値によらず）、device に触る前に固定の文言 `MTL_SHADER_VALIDATION must not be set for this test` で失敗する。検証レイヤーの下では、archive の照合の結果を証拠にしない。ほかの 3 本はこの変数を見ない。

| 項目 | 値 |
| ---- | -- |
| ファイル | `crates/contract/tests/backend_metal_artifact_errors.rs` |
| `required-features` | `backend-metal`・`graphics`・`artifact-inspection` |
| cfg | `target_os = "macos"` |
| ignore の理由 | `touches the Metal device; run only in a dedicated device session` |

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --test backend_metal_error_mapping
```

macOS 以外では 0 件。macOS で device の無い環境では 3 件が `ignored` と数えられ、device のある環境では `-- --ignored` を付けて流す。

```sh
cargo test -p fandhe-silicon-contract --features backend-metal,graphics,artifact-inspection --test backend_metal_artifact_errors
```

macOS 以外では 0 件。macOS で device の無い環境では 4 件が `ignored` と数えられる。

## 段

| 段 | Issue | 内容 |
| -- | ----- | ---- |
| 1/3 | `#4084` | 対応しない入力と提供しない操作の値を公開の口から照らす device の要る試験 |
| 2/3 | `#4088` | 成果物の種類ごとの作成の失敗の値を公開の口から照らす device の要る試験 |

## 完了の条件の確かめ（3/3）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-278。ポインタのみ）。以下は時点のコミットに ref を付けて流したコマンドと出力。

### 時点のコミット

`8ef27124f9bcb70e2b690302d54ac020c253224d`

### 試験の名前

```sh
git grep -n "fn <名前>" 8ef27124 -- <ファイル>
```

```text
8ef27124:crates/contract/tests/backend_metal_error_mapping.rs:171:fn unsupported_languages_are_rejected_by_every_pipeline_entry_through_the_public_device() {
8ef27124:crates/contract/tests/backend_metal_error_mapping.rs:265:fn wgsl_and_the_operations_the_metal_device_does_not_provide_return_unsupported_with_their_names() {
8ef27124:crates/contract/tests/backend_metal_error_mapping.rs:358:fn download_async_is_provided_and_returns_the_bytes_instead_of_unsupported() {
8ef27124:crates/contract/tests/backend_metal_artifact_errors.rs:175:fn an_invalid_msl_and_a_missing_entry_are_rejected_with_the_msl_kind() {
8ef27124:crates/contract/tests/backend_metal_artifact_errors.rs:242:fn a_vertex_function_that_needs_a_vertex_descriptor_is_rejected_with_the_render_pipeline_kind() {
8ef27124:crates/contract/tests/backend_metal_artifact_errors.rs:280:fn a_metallib_that_cannot_be_loaded_is_rejected_with_the_metallib_kind() {
8ef27124:crates/contract/tests/backend_metal_artifact_errors.rs:313:fn a_bad_archive_is_binary_archive_and_a_missing_entry_is_compute_pipeline_kind() {
```

### ignore の数

```sh
git grep -c '#\[ignore' 8ef27124 -- crates/contract/tests/backend_metal_error_mapping.rs crates/contract/tests/backend_metal_artifact_errors.rs
```

```text
8ef27124:crates/contract/tests/backend_metal_artifact_errors.rs:4
8ef27124:crates/contract/tests/backend_metal_error_mapping.rs:3
```

device の無い macOS の CI（main の push の run `47619521687` の `make verify + build-profiles (macos-latest)`）のログでは、2 つの試験のバイナリがそれぞれ次の行で数えられた。

```text
test result: ok. 0 passed; 0 failed; 3 ignored; 0 measured; 0 filtered out
test result: ok. 0 passed; 0 failed; 4 ignored; 0 measured; 0 filtered out
```

### unsafe の個数の試験と依存の記録の差

```sh
git diff --stat 7bb1810d^ 7bb1810d -- crates/contract/tests/backend_metal_unsafe_count.rs Cargo.lock deps-approved.toml
git diff --stat 8ef27124^ 8ef27124 -- crates/contract/tests/backend_metal_unsafe_count.rs Cargo.lock deps-approved.toml
```

どちらも出力は空。各コミットの変更ファイルは次のとおり。

```sh
git diff --name-only 7bb1810d^ 7bb1810d
```

```text
CLAUDE.md
README.md
crates/contract/Cargo.toml
crates/contract/tests/backend_metal_error_mapping.rs
docs/metal-error-mapping.md
```

```sh
git diff --name-only 8ef27124^ 8ef27124
```

```text
CLAUDE.md
README.md
crates/contract/Cargo.toml
crates/contract/tests/backend_metal_artifact_errors.rs
docs/metal-error-mapping.md
```

### CI の run

```sh
gh run view 47619521687 --json conclusion,headSha
```

```json
{"conclusion":"success","headSha":"8ef27124f9bcb70e2b690302d54ac020c253224d"}
```

## 今の値の補い（base 379cf402）

記録時点の表と既存の節は書き換えない。以下は base `379cf402` に対するこの変更の後の今の値（TASK-1627）。

単体試験のほかのビルドの `create_pipeline`・`create_pipeline_checked` は、`PipelineInput::Wgsl` を MSL に変換して MSL の入力と同じ経路に通す。`WgslWithOptions` は `Unsupported { op: "create_pipeline", backend: Metal }`、描画の作る操作の `Wgsl` は呼ばれた操作の名前を載せた `Unsupported` を返す。
