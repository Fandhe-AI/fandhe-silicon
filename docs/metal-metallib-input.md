# Metal の metallib のバイト列から compute パイプラインを作る入力（TASK-1680）

コンパイル済みの Metal のライブラリ（`metallib`）のバイト列を受ける `PipelineInput::Metallib` の、所在・動き・試験を置く。
private spec 側の記録に従う（ポインタのみ。TASK-1680）。

## 所在

| 所在 | 内容 |
| ---- | ---- |
| `crates/core/src/execution.rs` の `PipelineInput::Metallib { bytes, entry_point }` | ファイルの中身と入口の関数名を借用で持つ。function constant の値は渡せない |
| `crates/core/src/graphics/render_pipeline_desc.rs` の `ShaderModuleSource::Metallib { bytes }` | 描画の記述子の、同じ種類の段のソース |
| `crates/core/src/pipeline_input_kind.rs` の `PipelineInputKind::Metallib` | 入力の種類。受け付ける種類の表は [pipeline-input-kinds](pipeline-input-kinds.md) |
| `crates/contract/src/backend_metal.rs` の `classify_compute_input` | compute の作る操作の入力の分類（device に触らない） |
| `crates/contract/src/backend_metal/imp/metallib_input.rs` | 読み込みと関数の取り出し（macOS だけ） |
| `crates/contract/src/metal_cache_scratch.rs` の `with_temporary_file` | バイト列を一時ファイルで渡す部品（unix で試験が流れる） |

## 口ごとの扱い

| 口 | 扱い |
| -- | ---- |
| Metal の `create_pipeline`・`create_pipeline_checked`・`create_pipeline_reported`・`create_pipeline_with_requirements`、feature `shader-validation` の検証つきの作成、feature `hot-reload` の `replace_pipeline`・`replace_pipeline_checked` | 受ける |
| Metal の `compile_diagnostics` | 診断を作るソースが無いので `Unsupported { op: "compile_diagnostics", backend: Metal }` |
| Metal の `pipeline_cache_key` | `None` |
| Metal・Vulkan の描画のパイプラインの作成 | `ArtifactRejected { kind: "unsupported-input" }`。頭に段の名前が付く |
| Vulkan・CUDA・GL の compute パイプラインの作成 | 下位の API を呼ぶ前に `ArtifactRejected { kind: "unsupported-input" }` |
| 旗 `STRICT_WEBGPU_COMPLIANCE` を持たせた `ScopedDevice` | WGSL でない入力なので、中へ渡す前に断る |

## Metal の動き

1. ロスト・入力の種類・`layout.slots` の重複（`create_pipeline_checked` は宣言の件数と次元数も）を照らす
2. バイト列を一時ファイルに書き、URL で読み込み、読み込みが戻った直後に一時ファイルを消す
3. 入口の関数を取り出す。compute の関数でなければ断る
4. 必須の function constant を宣言する関数を断る。省略可能な宣言だけの関数は、空の値で特殊化する
5. パイプライン状態を作る。`create_pipeline_checked` は reflection を宣言と照らす
6. 表に置く。どの失敗でも表は変わらない

中身の妥当性は Metal の読み込みに任せ、ソースからは作り直さない。
3・4 は feature `artifact-inspection` の `create_pipeline_checked_from_metallib`（[metal-artifact-hooks](metal-artifact-hooks.md)）と同じ部品を通る。

| 失敗 | 返す値 |
| ---- | ------ |
| 一時ファイルを作れない・書けない・読み込みが成功したのに消せない | `BackendFailure { op: "create_pipeline", backend: Metal, detail }` |
| 読み込みの拒否 | `ArtifactRejected { kind: "metallib" }`。`reason` は `metallib loading failed: ` の後に Metal の説明文 |
| 入口の名前が無い | `ArtifactRejected { kind: "metallib" }`。``entry point `<名前>` was not found in the metallib`` |
| compute の関数でない | `ArtifactRejected { kind: "metallib" }`。``entry point `<名前>` is not a kernel function`` |
| 必須の function constant がある | `ArtifactRejected { kind: "metallib" }`。文は [metal-function-constant-check](metal-function-constant-check.md) |
| 特殊化の失敗 | `ArtifactRejected { kind: "metallib" }`。`metallib function specialization failed: ` で始まる |
| パイプライン状態の作成の失敗 | `ArtifactRejected { kind: "compute-pipeline" }` |
| reflection が宣言と違う | `InvalidArgument`（`C2:` で始まる） |

## 一時ファイル

- 置き場は [pipeline-cache-object](pipeline-cache-object.md) の一時の置き場と同じ作りで、呼び出しごとに権限 `0700` のディレクトリを新しく作る
- ファイルの名前は `library.metallib`。権限 `0600` で、既にある名前（シンボリックリンクを含む）には書かない
- 読み込みの成功・失敗・panic のどれでも、呼び出しの中で消す。プロセスが途中で止められたときは残る
- 説明文に一時ファイルのパスがあれば、ファイルの名前だけに置き換える。置き換えた後にも置き場の名前が残る説明文は載せず、失敗の領域の名前と番号にする

## 試験

| 試験 | 照らすこと | device |
| ---- | ---------- | ------ |
| `crates/contract/src/metal_cache_scratch.rs` の `tests` | 権限、既にある名前、成功・失敗・panic の後の削除、失敗の文にパスが出ないこと、説明文の置き換え | 触らない |
| `backend_metal.rs` の `compute_accepts_the_listed_kinds_and_names_them_when_it_rejects` | 12 種の分類が受け付けの表と合い、断る理由が受ける種類を並べる | 触らない |
| `metal_metallib_input_device_tests` の `pure_tests` | 子のプロセスが途中で終わっても、その件が「終わり方」の行になり、残りが流れること。壊した中身の一覧と判定 | 触らない |
| 同 `device::broken_and_foreign_bytes_come_back_as_values` | 壊した 47 の中身、ソースの文、binary archive、動的ライブラリ、無い入口、頂点・フラグメント・`[[visible]]` の入口を、2 つの作成の口に子のプロセスで渡す | 要る |
| 同 `device::a_native_dynamic_library_comes_back_as_a_value` | GPU の機械語にした動的ライブラリ | 要る |
| 同 `device::a_missing_temporary_directory_is_a_backend_failure` | 一時の場所が無いときの `BackendFailure` と、その文にパスが出ないこと | 要る |
| 同 `device::the_bytes_and_the_path_give_the_same_result` | バイト列の口とファイルのパスの口の値が等しい（17 ケースの宣言・`C2`・`C3`・無い入口・必須の定数・頂点の入口） | 要る |
| 同 `device::every_creation_entry_runs_the_bytes_after_their_file_is_removed` | 元のファイルを消した後のバイト列から作ったパイプラインの書いた値、`layout.slots` の重複、キャッシュの取り出し、差し替え、診断とキーの口 | 要る |
| `metal_options_parity_device_tests` の `metallib_bytes_run_the_17_cases_with_zero_error` | GEMM・Relu・Top-k の 17 ケースが CPU の参照と一致し、誤差が 0 | 要る |

壊した中身と動的ライブラリの 2 本は、1 件ごとに `metallib-input case=<口>/<入口>/<中身> result=<結果>` の行を出し、最後に件数と、途中で終わった子の件数の行を出す。
途中で終わった件の結果は `ended` で始まり、シグナルの番号・終了コード・時間切れのどれかが付く。全部の件を流し、後片付けをしてから失敗にする。
壊した中身から作れたパイプラインは投入しない。

device の要る試験は `#[ignore]` 付きで、CI では流れない。Xcode の Metal のツールチェーン（`xcrun` の `metal`・`metallib`。動的ライブラリの機械語の試験は `metal-tt`・`metal-config` も）が要る。

```sh
cargo test -p fandhe-silicon-contract --all-features --lib metal_cache_scratch
cargo test -p fandhe-silicon-contract --all-features --lib metal_metallib_input_device_tests
cargo test -p fandhe-silicon-contract --all-features --lib -- --ignored --test-threads=1 metal_metallib_input_device_tests::device metallib_bytes_run_the_17_cases
```
