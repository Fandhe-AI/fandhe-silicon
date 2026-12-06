# Metal の背後実装の作成・提供しない操作のエラーの写し方（TASK-278）の所在と本リポの現状

TASK-278 の作業のうち、Metal の背後実装が対応しない言語のパイプライン入力と提供しない操作に返す値の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-278。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 入力の分類 | `crates/contract/src/backend_metal.rs` の `classify_pipeline_input` | `git grep -n "fn classify_pipeline_input" -- crates/contract/src/backend_metal.rs` |
| 描画の入力の検査 | 同じファイルの `check_render_inputs` と、`RenderStage` の `map_error` | `git grep -n "fn check_render_inputs\|fn map_error" -- crates/contract/src/backend_metal.rs` |
| 提供しない操作 | 同じファイルの `create_sampler` と、`wait` を拒む `reject_wait` | `git grep -n "fn create_sampler\|fn reject_wait" -- crates/contract/src/backend_metal.rs` |
| 試験 | `crates/contract/tests/backend_metal_error_mapping.rs`。公開の口だけを呼ぶ | 下の「確かめ方」 |

## device の要る試験（1/3）

どの試験も `Profile::Graphics` の device から `compute()`・`graphics()`・`textures()`・`queue()`・`memory()` を取って呼ぶ。本体は別のスレッドで流し、30 秒以内に終わらなければ失敗とする。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `unsupported_languages_are_rejected_by_every_pipeline_entry_through_the_public_device` | `SpirV`・`CudaC`・`Ptx`・`Dxil` の入力で `create_pipeline`・`create_pipeline_checked`・`create_render_pipeline`・`create_render_pipeline_with_depth` | `ArtifactRejected { kind: "unsupported-input" }` で、`reason` は `pipeline input <名前> is not accepted by the Metal backend; accepted inputs are Msl, MslSpecialized, MslWithOptions and MslSpecializedWithOptions`。描画では頂点の入力なら `vertex stage: `、フラグメントの入力なら `fragment stage: ` が頭に付き、両方が対応しない言語なら頂点の段の値。`failure_class()` は `Initialization`。拒否の後に流した `create_pipeline` の handle の `__backend_id()` は、拒否の無い別の device の同じ呼び出しの値と等しい |
| `wgsl_and_the_operations_the_metal_device_does_not_provide_return_unsupported_with_their_names` | `Wgsl` の入力で `create_pipeline`・`create_pipeline_checked`・`create_render_pipeline`・`create_render_pipeline_with_depth`、`TextureOps::create_sampler`、空でない `wait` つきの `submit`・`submit_many` | `Unsupported { backend: Metal }` で、`op` は順に `create_pipeline`・`create_render_pipeline`・`create_render_pipeline_with_depth`・`create_sampler`・`submit(wait)`・`submit_many(wait)`。`failure_class()` は `Capability`。拒否の後の `wait` の無い `submit` は成功し、`SubmitToken` の `sequence` は 1 |
| `download_async_is_provided_and_returns_the_bytes_instead_of_unsupported` | `upload` の後の `download_async` | callback が 1 回呼ばれ、`Ok` で書いた 16 バイトを受ける |

`download_async` は feature によらず提供され、読み出した値をそのまま callback に渡す。`download_blocking` は feature `native-blocking-wait` の裏にある。

| 項目 | 値 |
| ---- | -- |
| ファイル | `crates/contract/tests/backend_metal_error_mapping.rs` |
| `required-features` | `backend-metal`・`graphics` |
| cfg | `target_os = "macos"` |
| ignore の理由 | `touches the Metal device; run only in a dedicated device session` |

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --test backend_metal_error_mapping
```

macOS 以外では 0 件。macOS で device の無い環境では 3 件が `ignored` と数えられ、device のある環境では `-- --ignored` を付けて流す。

## 段

| 段 | Issue | 内容 |
| -- | ----- | ---- |
| 1/3 | `#4084` | 対応しない入力と提供しない操作の値を公開の口から照らす device の要る試験 |
