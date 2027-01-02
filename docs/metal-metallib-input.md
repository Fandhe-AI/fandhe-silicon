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
| Metal の `create_pipeline_reported` にキャッシュの入れ物と一緒に渡す | `Unsupported { op: "create_pipeline_reported", backend: Metal }`。入れ物なしの指定は受ける |
| Metal・Vulkan の描画のパイプラインの作成 | `ArtifactRejected { kind: "unsupported-input" }`。頭に段の名前が付く |
| Vulkan・CUDA・GL の compute パイプラインの作成 | 下位の API を呼ぶ前に `ArtifactRejected { kind: "unsupported-input" }` |
| 旗 `STRICT_WEBGPU_COMPLIANCE` を持たせた `ScopedDevice` | WGSL でない入力なので、中へ渡す前に断る |

## Metal の動き

キャッシュの入れ物と `Metallib` の組は断る。読み込み元のファイルから取り出した関数を binary archive に足すと、取り出すキャッシュのデータに読み込み元のパスが入ることがあるため。照らす順は、ロスト、使える線、別の device の入れ物（[pipeline-cache-object](pipeline-cache-object.md#metal)）の後で、一時ファイルを書く前・Metal の API を呼ぶ前。表と入れ物は変わらない。

1. ロスト・入力の種類・`layout.slots` の重複（`create_pipeline_checked` は宣言の件数と次元数も）を照らす
2. バイト列を一時ファイルに書き、URL で読み込み、読み込みが戻った直後に一時ファイルを消す
3. 入口の関数を取り出す。compute の関数でなければ断る
4. 必須の function constant を宣言する関数を断る。省略可能な宣言だけの関数は、空の値で特殊化する
5. パイプライン状態を作る。`create_pipeline_checked` は reflection を宣言と照らす
6. 表に置く。読み込み・入口の名前・関数の種類・必須の定数・宣言の照らしのどれで断っても、表は変わらない

読み込みの前に中身の形を照らし（[下の節](#読み込みの前の検査)）、通った中身の妥当性は Metal の読み込みに任せる。ソースからは作り直さない。
バイト列は信頼できる `metallib` だけを渡す。3・4 は feature `artifact-inspection` の `create_pipeline_checked_from_metallib`（[metal-artifact-hooks](metal-artifact-hooks.md)）と同じ部品を通る。

| 失敗 | 返す値 |
| ---- | ------ |
| 一時ファイルを作れない・書けない・読み込みが成功したのに消せない | `BackendFailure { op: "create_pipeline", backend: Metal, detail }` |
| 読み込みの前の検査の拒否 | `ArtifactRejected { kind: "metallib" }`。`reason` は `metallib format check failed: ` の後に、照らした項目の文 |
| 読み込みの拒否 | `ArtifactRejected { kind: "metallib" }`。`reason` は `metallib loading failed: ` の後に Metal の説明文 |
| 入口の名前が無い | `ArtifactRejected { kind: "metallib" }`。``entry point `<名前>` was not found in the metallib`` |
| compute の関数でない | `ArtifactRejected { kind: "metallib" }`。``entry point `<名前>` is not a kernel function`` |
| 必須の function constant がある | `ArtifactRejected { kind: "metallib" }`。文は [metal-function-constant-check](metal-function-constant-check.md) |
| パイプライン状態の作成の失敗 | `ArtifactRejected { kind: "compute-pipeline" }` |
| reflection が宣言と違う | `InvalidArgument`（`C2:` で始まる） |

## 読み込みの前の検査

`crates/contract/src/metallib_check.rs` の `check_metallib`。Metal にも device にもファイルにも触らず、どの OS でも試験が流れる。
`metallib` の形式に公式の文書は無く、非公式の解析と観察に基づく。下の表の形を断る（正しい `metallib` でも、ここで扱わない形なら断る）。表に無い欄は照らさない。
通った中身が安全だとは保証しない。ファイルのパスを受ける口には掛からない。

| 照らすもの | 断る形 |
| ---------- | ------ |
| 先頭 | 固定の部分（88 バイト）より短い、`MTLB` で始まらない |
| ファイルの種類 | 実行のライブラリでない（動的ライブラリなど） |
| 全体の大きさ | 欄の値がバイト列の長さと違う |
| 4 つの区画 | 位置と大きさの和があふれる、ファイルからはみ出る。一覧・public metadata・private metadata・bitcode の順でない、重なる |
| 関数の一覧 | 件数ぶんの群れが、それぞれ `ENDT` で終わって一覧をちょうど埋めない、群れの大きさの欄がその長さ（欄自身の 4 バイトを含む）と違う。一覧の後に、public metadata の手前で `ENDT` で終わるタグの列が無い |
| 関数 | `NAME`・`TYPE`・`HASH`・`MDSZ`・`OFFT` が無いか、この 5 つのどれかが 2 つある。この 5 つと、8 バイトの `VERS`・`RFLT` のほかのタグがある。`NAME` が 1 バイト以下か、終端の NUL が無い。`TYPE` が通す値（vertex・fragment・kernel・visible・intersection）でない。`OFFT` の値や `MDSZ` が対応する区画の外を指す。public metadata のタグの列が `ENDT` で終わらない |
| 関数の bitcode | `OFFT` の 3 つ目と `MDSZ` が指す範囲が、大きさ 0、区画の外、あふれる。範囲の SHA-256 が `HASH`（32 バイト）と違う。全部の関数が指す大きさの合計が区画を越える |

- `HASH` の計算は、合わせて bitcode の区画を 1 回走査するぶんを越えない。public metadata のタグの列は、複数の関数が同じ所を指しても 1 回だけ読むので、読むタグの数は入力の大きさに比例する。入力の写しは作らない（public metadata の大きさぶんの印の表だけを持つ）。
- 照らさないもの: public・private の塊の大きさの欄、private metadata の中身、`VERS` と `RFLT` の値と個数、`NAME` の文字、一覧の後と public metadata のタグの名前と中身、`OFFT` が指す private metadata の塊の形、bitcode の中身（`HASH` との一致だけを見る）、表に挙げた欄のほかの先頭の欄、区画と区画の間の余り、どの関数も指さない bitcode。
- mesh と object の関数を持つ `metallib` は断る。この 2 つの種類を使うパイプラインを作る口が無い。

## 一時ファイル

- 置き場は [pipeline-cache-object](pipeline-cache-object.md) の一時の置き場と同じ作りで、呼び出しごとに権限 `0700` のディレクトリを新しく作る
- ファイルの名前は `library.metallib`。権限 `0600` で、既にある名前（シンボリックリンクを含む）には書かない
- 置き場の親は `std::env::temp_dir()` が返す場所（unix では、`TMPDIR` があればその値）。親の権限と持ち主は確かめないので、ほかの利用者が書ける場所を指さない
- 読み込みの成功・失敗・panic のどれでも、呼び出しの中で消す。プロセスが途中で止められたときは残る。読み込みと削除の両方が失敗したときは、読み込みの失敗を返し、削除の失敗は返さない
- 空のバイト列は、読み込みの前の検査が断る。大きさの上限は設けない（入力と同じ量を一時の場所に書き、書けなければ `BackendFailure`）
- 読み込みの説明文に一時ファイルのパスがあれば、ファイルの名前だけに置き換える。置き換えた後にも置き場の名前が残る説明文は載せず、失敗の領域の名前と番号にする
- 関数を取り出した後（特殊化・パイプライン状態の作成）の説明文に置き場の名前があれば、失敗の領域の名前と番号にする。無ければ説明文のまま

## 試験

| 試験 | 照らすこと | device |
| ---- | ---------- | ------ |
| `crates/contract/src/metal_cache_scratch.rs` の `tests` | 権限、既にある名前、成功・失敗・panic の後の削除、失敗の文にパスが出ないこと、説明文の置き換え | 触らない |
| `backend_metal.rs` の `pipeline_creation_failures_hide_the_scratch_name` | 関数を取り出した後の 6 か所の失敗が、置き場の名前を隠す説明文を使う（字句） | 触らない |
| `backend_metal.rs` の `compute_accepts_the_listed_kinds_and_names_them_when_it_rejects` | 12 種の分類が受け付けの表と合い、断る理由が受ける種類を並べる | 触らない |
| `backend_metal.rs` の `a_cache_refuses_only_metallib_bytes_and_before_the_creation` | キャッシュとの組の照らしがほかの種類を通して `Metallib` を断り、知らない種類の腕も断ること。入れ物の照らしの後・作成の前に呼ぶ（腕と順は字句） | 触らない |
| `metal_metallib_input_device_tests` の `pure_tests` | 子のプロセスが途中で終わっても、その件が「終わり方」の行になり、残りが流れること。1 つの子に渡す件の上限。壊した中身の一覧と判定 | 触らない |
| 同 `device::broken_and_foreign_bytes_come_back_as_values` | 壊した 47 の中身、ソースの文、binary archive、動的ライブラリ、無い入口、頂点・フラグメント・`[[visible]]` の入口を、2 つの作成の口に子のプロセスで渡す | 要る |
| 同 `device::a_native_dynamic_library_comes_back_as_a_value` | GPU の機械語にした動的ライブラリ | 要る |
| 同 `device::a_missing_temporary_directory_is_a_backend_failure` | 一時の場所が無いときの `BackendFailure` と、その文にパスが出ないこと | 要る |
| 同 `device::the_validated_entries_take_the_bytes`（feature `shader-validation`） | 検証つきの 2 つの作成の口を、`MTL_SHADER_VALIDATION=1` を付けた子のプロセスで流す。正しい中身はでき、`metallib` でない中身は `metallib` の拒否 | 要る |
| 同 `device::the_bytes_and_the_path_give_the_same_result` | バイト列の口とファイルのパスの口の値が等しい（17 ケースの宣言・`C2`・`C3`・無い入口・必須の定数・頂点の入口） | 要る |
| 同 `device::every_creation_entry_runs_the_bytes_after_their_file_is_removed` | 元のファイルを消した後のバイト列から作ったパイプラインの書いた値、`layout.slots` の重複、2 つの差し替えの口（頂点の関数は断り、前の中身のまま）、診断とキーの口 | 要る |
| 同 `device::a_cache_with_metallib_bytes_is_refused_before_any_file` | キャッシュとの組の拒否が、一時の場所が無くても同じ値で、在る一時の場所に何も残さないこと | 要る |
| 同 `device::the_cache_data_of_a_source_pipeline_holds_no_scratch_name_or_home_path` | MSL から作って足したキャッシュの取り出しが成功し、データに一時の置き場の名前・ホームのパス・一時の場所のパスが無いこと | 要る |
| `backend_metal::imp::device_tests::metallib_bytes` の `rejected_bytes_leave_the_tables_unchanged` | 読み込み・入口・関数の種類・必須の定数・宣言の照らしの拒否の後に、パイプラインの 3 つの表の件数が変わらない | 要る |
| 同 `only_the_entries_created_through_the_cache_are_in_the_archive` | MSL の入力で、キャッシュを渡して作った入口は archive だけから作れ、渡さずに作った入口は作れない | 要る |
| 同 `a_refused_cache_with_metallib_bytes_changes_neither_tables_nor_archive` | キャッシュと `Metallib` の組の拒否の後に、3 つの表の件数が変わらず、入れ物に足されていないこと。対照として、足した MSL の関数は入れ物だけから作れる | 要る |
| 同 `a_metallib_function_added_to_an_archive_leaves_the_scratch_name_in_the_data` | 断る理由。`metallib` から取り出した関数を archive に直接足して取り出すと、データに一時の置き場とファイルの名前が入る | 要る |
| `metal_options_parity_device_tests` の `metallib_bytes_run_the_17_cases_with_zero_error` | GEMM・Relu・Top-k の 17 ケースが CPU の参照と一致し、誤差が 0 | 要る |

壊した中身と動的ライブラリの 2 本は、1 件ごとに `metallib-input case=<口>/<入口>/<中身> result=<結果>` の行を出し、最後に件数と、途中で終わった子の件数の行を出す。
途中で終わった件の結果は `ended` で始まり、シグナルの番号・終了コード・時間切れのどれかが付く。1 つの子に渡すのは 16 件までで、時間の上限は子ごとに数える。全部の件を流し、後片付けをしてから失敗にする。
壊した中身から作れたパイプラインは投入しない。

device の要る試験は `#[ignore]` 付きで、CI では流れない。Xcode の Metal のツールチェーン（`xcrun` の `metal`・`metallib`。動的ライブラリの機械語の試験は `metal-tt`・`metal-config` も）が要る。

```sh
cargo test -p fandhe-silicon-contract --all-features --lib metal_cache_scratch
cargo test -p fandhe-silicon-contract --all-features --lib metal_metallib_input_device_tests
cargo test -p fandhe-silicon-contract --all-features --lib -- --ignored --test-threads=1 metal_metallib_input_device_tests::device metallib_bytes
```
