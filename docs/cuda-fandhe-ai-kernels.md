# CUDA の文字列リテラルのカーネルの取り出しと実行（TASK-527）の所在と本リポの現状

TASK-527 の作業のうち、外から渡すディレクトリの Rust のソースから raw 文字列リテラルを取り出して一覧と照らし、NVRTC・`Ptx`・`CudaCWithOptions` の口に通す試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-527。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 所在 |
| ---- | ---- |
| ファイル | `crates/contract/src/cuda_kernel_literals_pure_tests.rs`（契約の crate の単体試験のビルドの中の module） |
| `lib.rs` の cfg | `test`・`test-support`・`not(target_arch = "wasm32")` |
| device に触らない試験 | 内側の `pure_tests` |
| device の要る試験 | 内側の `device`。cfg は上に加えて `backend-cuda`・`native-blocking-wait` |
| 使う既存の部品 | `crates/contract/src/cuda_ptx_device_tests.rs` の `NVRTC_OPTIONS` |
| 同上 | `crates/contract/src/cuda_coopmat_device_tests.rs` の `INCLUDE_DIR_ENV`・`include_dir_from_value` |
| 同上 | `crates/contract/src/dispatch_flow.rs` の `run_gemm_add_relu`・`StageKernel`・`StageLaunch` |
| 同上 | `crates/contract/src/dispatch_flow_cases.rs` の `addend`・`flow_reference`・`flow_verdict` |
| 同上 | `fandhe_silicon_core::parity::gemm_inputs` の `generate_f32`・`GemmGateRow`、`fandhe_silicon_core::hash::sha256_bytes` |

## 外から渡す入力

環境変数（名前だけを書く）:

| 環境変数 | 中身 | 検査 |
| -------- | ---- | ---- |
| `FANDHE_SILICON_LITERAL_LIST` | 一覧のファイルの絶対パス | 無い・空・相対のときは、device を作る前に `literal input: list missing`・`empty`・`not-absolute` の panic |
| `FANDHE_SILICON_LITERAL_DIR` | 読み取り元のディレクトリの絶対パス | 同じ形で `literal input: dir …` |
| `FANDHE_CUDA_INCLUDE_DIR`（任意） | 再試行の探索先 | 無い・空なら再試行しない。UTF-8 でない・相対なら `include dir: Invalid`、ディレクトリでなければ `include dir: NotADirectory` で失敗する。この値は組み立ての数え上げの試験では使わない |

一覧のファイル・sha256 の値・リビジョンは、リポジトリに置かない。

一覧のファイルの形（`parse_literal_list`・`read_literal_list`）:

- UTF-8 で、1 行に半角の空白 1 つで区切った 4 欄: `<相対パス> <名前> <sha256 の小文字 16 進 64 桁> <入口名>`。入口名の無い行は `-`
- 改行は LF。最後の LF は任意
- 上限: ファイルは `LIST_MAX_BYTES`（64 KiB）、行の数は `LIST_MAX_LINES`（1024）
- 相対パス: `/` 区切りで、空・`.`・`..` の成分を持たない。バックスラッシュ・`:`・制御文字・空白を含まない。256 バイト以下
- 名前は識別子の形で 128 バイト以下。入口名は識別子の形で 64 バイト以下。`_` 単独は不可
- 同じ（パス, 名前）の行が重なれば失敗
- 一覧のファイルは、シンボリックリンクでない通常のファイルでなければならない

失敗の文言は `ListError` の `Display` の固定の英語と行の番号だけで、パス・名前・値を含まない（例: `literal list line <n>: bad digest`）。種類は `unreadable`・`is not a regular file`・`too large`・`has no entries`・`too many lines`・`not utf-8`・`wrong field count`・`bad path`・`bad name`・`bad digest`・`bad entry`・`duplicate entry`。

## 取り出しと照らし

取り出し（`extract_raw_str_literals`）:

- `const`・`static` で宣言した `&str` の右辺が raw 文字列リテラルのとき、名前と中身（区切りの内側のバイト）を出現の順に返す
- 前に可視性・属性があってよい
- raw でない・`&str` でない・区切りと `;` が揃わない宣言は返さない
- コメント・普通の文字列・文字リテラルの中は走査しない。panic しない

読み込み（`read_source_file`）:

- 一覧に現れるパスを `<ディレクトリ>/<パス>` で、成分ごとにシンボリックリンクを拒みながら通常のファイルとして読む。上限は 1 MiB（`SOURCE_MAX_BYTES`）
- 失敗の種類は `Unreadable`・`UnsafePath`・`NotRegular`・`TooLarge`

照らし（`verify_literals`）は、ファイルごとに取り出した（名前, sha256）が、そのファイルの一覧の行と完全に一致しなければ失敗する。sha256 は `sha256_bytes`。失敗の文言（`MatchError` の `Display`。先頭は `literal list line <n>: `）:

| 種類 | 文言 |
| ---- | ---- |
| 一覧にあって取り出せない | `not extracted` |
| 取り出せて一覧にない | `extracted but not listed` |
| 値が違う | `digest mismatch` |
| 同じ名前が 2 回取り出された | `duplicate extracted name` |
| ファイルを読めない | `source file <種類>` |

群の分け（`literal_group`）:

- 名前が `_BODY`・`_PREFIX` で終わるか、`TP_SK_FIXUP_KERNEL` に等しければ別の群（`Other`）。名前の規則を先に当てる
- 残りのうち入口名を持つものは主の群（`Main`）
- 入口名が `-` のものは sha256 の照らしだけ（`HashOnly`）で、NVRTC にかけない

## 試験

device の要る試験は `#[ignore = "requires a CUDA device"]` で、本体を別のスレッドで流し、`LIMIT`（1800 秒）で打ち切る。

| 試験 | 動き |
| ---- | ---- |
| `main_group_literals_create_ptx_pipelines` | 主の群を 1 件ずつ処理する。`cudarc::nvrtc::compile_ptx_with_opts` に `NVRTC_OPTIONS` の `--gpu-architecture=` の 1 要素だけを渡し、外れて探索先があるときだけ探索先を足して 1 回再試行する。得た PTX を `PipelineInput::Ptx` で `create_pipeline` に渡し、1 件 1 行の結果を出す。主の群の全件が `ok` でなければ失敗し、失敗の文言は件数と通し番号だけ |
| `other_group_literals_go_through_cuda_c_with_options` | 別の群を `PipelineInput::CudaCWithOptions` で作る。1 回目は探索先なし、外れて探索先があるときだけ `with_include_paths` で 1 回作り直す（`attempt_other`）。作成が通るか通らないかは失敗にしない。行の欄が矛盾すれば失敗する |
| `naive_gemm_add_relu_literals_match_the_cpu_reference`・`tiled_gemm_add_relu_literals_match_the_cpu_reference` | 入口名 `gemm_naive_f32`・`gemm_tiled_f32`・`ew_add_f32`・`ew_relu_f32` でリテラルを引く（`select_kernels`。0 件・2 件以上は失敗）。GEMM 1 本と加算・Relu を PTX にして、`GemmGateRow::Odd37x41x53`・`Sq512` の 2 形状で `run_gemm_add_relu` を流し、`flow_verdict` が `Match` でなければ失敗する |
| `assembly_built_literals_are_not_run_and_marks_are_counted` | 組み立てに依るカーネルは流さない。device は開かず、印と名前の出現数の行を出す |

起動の形（`gemm_naive_launch`・`gemm_tiled_launch`・`elementwise_launch`）:

| カーネル | block | grid | 束縛と定数 |
| -------- | ----- | ---- | ---------- |
| GEMM（naive） | 16×16×1 | `(ceil(n/16), ceil(m/16), 1)` | 束縛は slot 0〜2。定数は slot 3・4・5 に `m`・`n`・`k` を 4 バイトの `i32` で |
| GEMM（tiled） | 16×16×1 | `(ceil(n/64), ceil(m/64), 1)` | 同上 |
| 加算 | 256 | `(ceil(numel/256), 1, 1)` | 束縛の直後の slot（3）に要素数 |
| Relu | 256 | `(ceil(numel/256), 1, 1)` | 束縛の直後の slot（2）に要素数 |

`i32` に収まらない値は `SizeOverflow`、grid が空なら `ZeroGrid`。

device に触らない試験（`pure_tests`）の群:

| 群 | 試験の例 |
| -- | -------- |
| 取り出し | `extracts_zero_one_and_two_hash_forms`・`rejects_non_raw_and_other_types`・`does_not_scan_comments_or_strings` |
| 環境変数の値 | `env_value_checks`・`env_pair_tells_which_variable_failed` |
| 一覧の検査 | `list_rejects_bad_digests`・`list_rejects_duplicates_at_second_line`・`list_size_and_line_limits` |
| 照らしと読み込み | `verify_accepts_exact_match_in_list_order`・`verify_rejects_a_single_changed_digest`・`source_symlinks_are_rejected` |
| 群の分け | `groups_follow_name_rules_first` |
| 出力の行の往復 | `literal_line_round_trips_for_consistent_combinations`・`other_line_round_trips_for_consistent_combinations`・`group_counts_count_and_round_trip` |
| 起動の形 | `naive_gemm_launch_shape`・`tiled_gemm_launch_shape`・`elementwise_launch_shape`・`launch_rejects_overflow_and_empty_grids` |
| 入口名での引き | `find_by_entry_uses_the_entry_only`・`select_kernels_reports_the_missing_position` |
| 印と名前の出現数 | `marks_count_the_three_kinds`・`name_refs_need_word_boundaries` |
| 組み立ての行 | `assembly_lines_round_trip`・`assembly_lines_reject_malformed_input` |

`device` の中の `#[ignore]` の無い試験:

| 試験 | 内容 |
| ---- | ---- |
| `first_options_hold_only_the_architecture` | 1 回目のオプションがアーキテクチャの 1 要素だけ |
| `search_dir_follows_the_value` | 探索先の値に応じた結果 |
| `compile_rejects_bad_bytes_before_calling_nvrtc` | NUL・UTF-8 でない入力が NVRTC を呼ぶ前に種類で返る |

## 出力の行

どの行にも名前・パス・ソース・ログを含めない。

| 行 | 書式 |
| -- | ---- |
| 主の群 | `literal <通し番号> group=main first=<種類> retry=<none\|unavailable\|種類> pipeline=<種類>` |
| 別の群 | `literal <通し番号> group=other first=<種類> retry=<none\|unavailable\|種類> pipeline=<種類>` |
| 群ごとの件数 | `literal-groups main=<n> other=<n> hash-only=<n>`（数えた値だけ） |
| 組み立て | `assembly-kernels run=no reason=not-mechanically-reproducible` |
| 同上 | `assembly-file <番号> format=<n> concat=<n> render=<n>` |
| 同上 | `assembly-ref <通し番号> refs=<n>` |

各欄の意味:

- 通し番号は、一覧の行の順での 1 始まりの位置
- 主の群の `first`・`retry` の種類（`CompileOutcome`）は `ok`・`compile-error`・`not-utf8`・`nul-byte`・`other`
- `pipeline` の種類（`PipelineOutcome`）は `ok`・`not-attempted`・`artifact-rejected:module`・`artifact-rejected:function`・`artifact-rejected:cuda-c`・`artifact-rejected:other`・`unsupported`・`invalid-argument`・`backend-failure`・`device-lost`・`device-unavailable`・`other`。別の群の `first`・`retry` もこの語で書く
- 欄の矛盾する組み合わせは、行の解析（`parse_literal_line`・`parse_other_line`）と `is_consistent` で拒む
- `assembly-file` の番号は、一覧に初めて現れたパスの順。数える印（`count_assembly_marks`）は `format!`・`concat!`・識別子が `render_` で始まる関数の呼び出し（`fn` の定義は数えない）で、コメント・文字列・raw 文字列の中は数えない
- `assembly-ref` は別の群の名前の出現数（`count_name_refs`）。全ソースの単語の境界での一致から、定義の 1 回を引いた数

実行の出力の行（`output flow=a shape=<形状>-<naive|tiled> stage=<段> …`）の書式は [cuda-cudac-flow.md](cuda-cudac-flow.md) に置く。`Ptx` の入力の流しは [cuda-ptx-run.md](cuda-ptx-run.md)、オプション付きの入力は [cuda-cudac-options.md](cuda-cudac-options.md) に置く。

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features test-support --lib cuda_kernel_literals_pure_tests
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib cuda_kernel_literals_pure_tests
```

1 つ目は device に触らない試験だけ、2 つ目は `device` の `#[ignore]` の無い試験も含む。

device の要る試験は、3 つの環境変数を絶対パスで渡し、次の形で流す。

```sh
FANDHE_SILICON_LITERAL_LIST=<一覧のファイルの絶対パス> \
FANDHE_SILICON_LITERAL_DIR=<読み取り元のディレクトリの絶対パス> \
FANDHE_CUDA_INCLUDE_DIR=<探索先の絶対パス> \
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib cuda_kernel_literals_pure_tests -- --ignored --nocapture
```

## 段

| 段 | Issue | 内容 |
| -- | ----- | ---- |
| 1/8 | #14092 | 文字列リテラルを取り出す規則 |
| 2/8 | #14093 | 外から渡す一覧と取り出し結果を照らす部品 |
| 3/8 | #14094 | `Ptx` の入力でパイプラインを作る試験 |
| 4/8 | #14095 | 別の群をオプション付きの口で作る試験 |
| 5/8 | #14096 | 4 本のカーネルの投入と CPU の参照との比べ |
| 6/8 | #14097 | 組み立ての印の数え上げと出力の行 |
| 7/8 | #14098 | 本頁 |
| 8/8 | #14099 | 完了の条件の確かめ |
