# コンパイルの診断の型と診断の一覧を返す操作の口（TASK-504）の所在と本リポの現状

TASK-504 の作業の所在と、本リポの現状の事実を置く。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-504。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

feature の条件なしで公開する。外部依存は無い。

| 名前 | 種類 | 場所 |
| ---- | ---- | ---- |
| `DiagnosticSeverity` | 列挙（`Error`・`Warning`・`Info`） | `crates/core/src/compile_diagnostic.rs`（`fandhe_silicon_core::compile_diagnostic`） |
| `DiagnosticLocation` | 構造体 | 同上 |
| `CompileDiagnostic` | 構造体 | 同上 |
| `offset_of_line_column` | 関数 | 同上 |
| `ComputeOps::compile_diagnostics` | 既定の本体を持つメソッド | `crates/core/src/execution/compute.rs`（`fandhe_silicon_core::execution::ComputeOps`） |

## 型

- 3 つの型は `#[non_exhaustive]`。`DiagnosticSeverity` と `DiagnosticLocation` は `Debug`・`Clone`・`Copy`・`PartialEq`・`Eq`・`Hash`。`CompileDiagnostic` は `Debug`・`Clone`・`PartialEq`・`Eq`
- `DiagnosticLocation` は `line`・`column`・`offset`・`length`（どれも `u32`、`pub`）を持ち、`new` で作る。行と列は 1 始まり、offset は 0 始まり。列・offset・長さは UTF-8 のバイトで数える。長さ 0 は「長さが分からない、または点」
- `CompileDiagnostic` は `severity`・`message: String`・`location: Option<DiagnosticLocation>`（どれも `pub`）を持つ。`new` は位置なしで作り、`with_location` で位置を付ける
- 外の crate から構造体式では作れない（`compile_fail,E0639` の doctest）

## `offset_of_line_column`

`(source, line, column)` から offset を `Option<u32>` で返す。

- 行は `\n` で分け、行末の `\r` はその行の一部として数える。空のソースは行 1 を持ち、末尾が `\n` のソースは空の最終行を持つ
- 列が行の長さ + 1 のときは行末の位置を返す
- 行 0・列 0、行が無い、列が行の外、文字の途中、`u32` に収まらないときは `None`
- 計算は `checked_*` と `u32::try_from` で行い、panic しない

## 操作の口と既定の本体

`compile_diagnostics(&self, PipelineInput<'_>, &BindingLayout) -> Result<Vec<CompileDiagnostic>, ContractError>`。

- 既定の本体は入力を読まず、`ContractError::UnsupportedExtensionDefault { op: "compile_diagnostics" }` を返す
- 上書きした実装の `Ok`・`Err` の値は、そのまま呼び出し側に戻る
- パイプラインは作らず、handle を残さない

## 対応するテスト

| テスト | 確かめること |
| ------ | ------------ |
| `default_body_rejects_without_reading_input` | 複数の入力と layout で既定の値が戻り、`create_pipeline` が 0 回 |
| `override_passes_input_and_returns_values_unchanged` | 入力・layout の受け取りと、`Ok`（位置あり・なし・空）・`Err` がそのまま戻る |
| `callable_through_dyn` | `&dyn ComputeOps` 越しの既定の本体と上書き |
| `type_shapes` | 比較・複製・`Debug`・フィールドの読み出し |
| `offset_boundaries` | `offset_of_line_column` の境界 |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --test compile_diagnostics
cargo test -p fandhe-silicon-core --doc
```

## Metal の背後実装（`compile_diagnostics` の上書き）

| 所在 | 内容 |
| ---- | ---- |
| `crates/contract/src/backend_metal.rs` の `compile_diagnostics_parts` | `classify_for_diagnostics`・`check_entry_point_without_nul`・`diagnostics_from_description`・`rename_unsupported_op`（計画・オプションが返す `Unsupported` の操作名を `compile_diagnostics` に書き換える）（device に触らず、どの OS でも試験が流れる） |
| 同ファイルの `ComputeOps for MetalDevice` | `compile_diagnostics` の上書き |

### 照らす順と戻り

順は、ロスト、入力の分類、入口名の NUL、slot の重複、コンパイル。パイプラインは作らず、表にも触らない。

device に触らない部品の試験で確かめている戻りは次の表のとおり。

| 入力・状況 | 戻り |
| ---------- | ---- |
| `Wgsl`・知らない variant | `Unsupported { op: "compile_diagnostics", backend: Metal }` |
| `SpirV`・`CudaC`・`Ptx`・`Dxil` | `ArtifactRejected { kind: "unsupported-input" }`（`create_pipeline` と同じ値） |
| 入口名が NUL を含む | `InvalidArgument` |

device で流す `#[ignore]` 付きの試験は、下の「device の要る試験（3/4）」の節。

### 説明文の解析

- 行の形は `<file>:<line>:<col>: <kind>: <message>`。形でない行（見出し・ソースの抜粋・`^` の行・空行）は捨てる
- 種別は `fatal error`・`error` が `Error`、`warning` が `Warning`、`note` が `Info`。メッセージは加工しない
- 位置は `offset_of_line_column` が `Some` のときだけ付け、`length` は 0。行・列が `u32` に収まらないとき、ソースの範囲の外のときは位置なし。ファイル名が `program_source` 以外（ヘッダ・仮想ファイル）の行と、ソースが行番号・ファイル名の付け替えの指令を含みうるときの全行も位置なし。含みうるかは保守的に判定する: 行の継続（`\` と改行）とブロックコメントを外した本文で、`#` または `%:` の後（空白を挟んでよい）に `line` か数字が続く箇所があれば含みうると見なす（`#line`・GNU 形式の `# 1 "file"`・コメントや継続を挟んだ形・ダイグラフを含む）。閉じないブロックコメントがあるときも同じ。文字列や `//` コメントの中の一致も含みうると見なす
- `Error` が 1 件も無いときは、説明文全体（trim 済み）を載せた位置なしの `Error` を先頭に足す。説明文が空なら固定の英語の文を使う
- 行末の `\r` は 1 つ外す

### 対応するテスト

試験は `compile_diagnostics_parts_tests`。解析は `error_line_becomes_one_error_with_location`・`error_and_note_lines_map_to_error_and_info`・`warning_only_gets_a_leading_error_with_the_whole_description`・`fatal_error_maps_to_error`・`column_one_past_the_line_end_points_to_the_line_end`・`location_outside_the_source_is_dropped`・`numbers_beyond_u32_keep_the_diagnostic_without_location`・`description_without_shaped_lines_becomes_one_error`・`empty_description_uses_the_fixed_message`・`crlf_lines_are_parsed`・`lines_not_matching_the_shape_are_ignored`・`multibyte_column_counts_bytes`・`header_lines_get_no_location`・`line_directive_in_source_drops_locations`・`possible_line_directive_forms_drop_locations`・`ordinary_directives_keep_locations`・`rename_unsupported_op_only_rewrites_create_pipeline`。入力の分類は `msl_inputs_are_accepted_for_diagnostics`・`wgsl_is_unsupported_for_compile_diagnostics`・`other_languages_keep_the_create_pipeline_rejection`、入口名は `entry_point_with_nul_is_invalid_argument`。

### 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-metal --lib compile_diagnostics_parts_tests
make darwin-clippy
```

## device の要る試験（3/4）

| 所在 | 内容 |
| ---- | ---- |
| `crates/contract/tests/backend_metal_compile_diagnostics.rs` | 公開の `Device` の `compute()` 越しに `compile_diagnostics` を呼ぶ試験。`required-features = backend-metal, fault-injection`。macOS 以外では 0 件 |

| 試験 | 確かめること |
| ---- | ------------ |
| `uncompilable_msl_returns_error_diagnostics` | 文法の誤り・未宣言の識別子の MSL は `Ok` で、一覧が空でなく `Error` を含み、メッセージが空でない |
| `valid_msl_returns_an_empty_list` | 正しい MSL は `Ok` の空の一覧 |
| `entry_point_with_nul_is_invalid_argument` | 入口名に NUL を含むと `InvalidArgument` |
| `unsupported_inputs_are_rejected_without_a_list` | `SpirV` は `ArtifactRejected { kind: "unsupported-input" }`、`Wgsl` は `Unsupported` |
| `duplicate_slots_are_invalid_argument` | slot の重複した配置は `InvalidArgument` |
| `lost_device_returns_device_lost` | ロストの後は正しい MSL でも壊れた MSL でも `DeviceLost`（`generation` は device と等しい） |
| `diagnostics_leave_no_handle_behind` | 診断を呼んだ後に作るパイプラインの handle の番号が、診断を呼んでいない device と等しい |
| `outcome_name_maps_each_result_shape`・`diagnostic_line_handles_location_and_multibyte_messages` | 結果を名前にする部品と出力の行の部品（device に触らない） |

出力は `case=<名前> outcome=<名前>` と、診断ごとの 1 行
`diagnostic=<番号> severity=<Error|Warning|Info> location=<行:列:offset:長さ|none> message=<最初の行の頭 80 字>`。

```sh
cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection --test backend_metal_compile_diagnostics
cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection --test backend_metal_compile_diagnostics -- --ignored
```

## 完了の条件の確かめ（TASK-504）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-504。ポインタのみ）。

時点のコミット: `f43f41b6`。1/4〜3/4 の squash は `c775cd6e`・`c55608b8`・`c5dfd458`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | Metal の純粋な部品の試験の名前 | `cargo test -p fandhe-silicon-contract --features backend-metal --lib compile_diagnostics_parts_tests -- --list` | 下の (1)、終了コード 0 |
| 2 | Metal の純粋な部品の試験の実行 | 同じコマンドから `-- --list` を外したもの | 下の (2)、終了コード 0 |
| 3 | core の試験の名前と実行 | `cargo test -p fandhe-silicon-core --test compile_diagnostics -- --list`、`--list` なしの実行 | 下の (3)・(4)、終了コード 0 |
| 4 | core の doctest | `cargo test -p fandhe-silicon-core --doc compile_diagnostics` | 下の (5)、終了コード 0 |
| 5 | device の要る試験が `#[ignore]` で数えられること | 試験のファイルの `#[ignore = "touches the Metal device; run only in a dedicated device session"]` の行と関数の名前（コードを読んで確かめる）、CI の macOS のジョブの log | 下の (6)・(7) |
| 6 | `compile_function`・`create_pipeline` の拒否の値が変わっていないこと | 1/4〜3/4 の squash ごとに `git diff -U0 <squash>^ <squash>` の削除行を `crates/contract/src/backend_metal.rs` と `crates/core/tests`・`crates/contract/tests` で数える（コードを読んで確かめる） | 3 つとも両方 0 行 |
| 7 | unsafe の個数の試験が変わらないこと | `cargo test -p fandhe-silicon-contract --all-features --test backend_metal_unsafe_count`、squash ごとの `crates` の差の `unsafe` を含む追加・削除行 | 下の (8)、終了コード 0。差の行は 3 つとも 0 行 |
| 8 | 依存の差が無いこと | squash ごとの `git diff --name-only <squash>^ <squash> -- Cargo.lock deps-approved.toml Cargo.toml 'crates/*/Cargo.toml'`、時点のコミットの `make deps-check` | `c5dfd458` だけが `crates/contract/Cargo.toml` を出す（差は `[[test]] name = "backend_metal_compile_diagnostics"` と `required-features = ["backend-metal", "fault-injection"]` の 1 節）。ほかの 2 つは空。`make deps-check` は終了コード 0 |
| 9 | CI | `c5dfd458` を祖先に持つ main の push の CI の run | 下の (9) |

(1)

```text
backend_metal::compile_diagnostics_parts_tests::column_one_past_the_line_end_points_to_the_line_end: test
backend_metal::compile_diagnostics_parts_tests::crlf_lines_are_parsed: test
backend_metal::compile_diagnostics_parts_tests::description_without_shaped_lines_becomes_one_error: test
backend_metal::compile_diagnostics_parts_tests::empty_description_uses_the_fixed_message: test
backend_metal::compile_diagnostics_parts_tests::entry_point_with_nul_is_invalid_argument: test
backend_metal::compile_diagnostics_parts_tests::error_and_note_lines_map_to_error_and_info: test
backend_metal::compile_diagnostics_parts_tests::error_line_becomes_one_error_with_location: test
backend_metal::compile_diagnostics_parts_tests::fatal_error_maps_to_error: test
backend_metal::compile_diagnostics_parts_tests::header_lines_get_no_location: test
backend_metal::compile_diagnostics_parts_tests::line_directive_in_source_drops_locations: test
backend_metal::compile_diagnostics_parts_tests::lines_not_matching_the_shape_are_ignored: test
backend_metal::compile_diagnostics_parts_tests::location_outside_the_source_is_dropped: test
backend_metal::compile_diagnostics_parts_tests::msl_inputs_are_accepted_for_diagnostics: test
backend_metal::compile_diagnostics_parts_tests::multibyte_column_counts_bytes: test
backend_metal::compile_diagnostics_parts_tests::numbers_beyond_u32_keep_the_diagnostic_without_location: test
backend_metal::compile_diagnostics_parts_tests::ordinary_directives_keep_locations: test
backend_metal::compile_diagnostics_parts_tests::other_languages_keep_the_create_pipeline_rejection: test
backend_metal::compile_diagnostics_parts_tests::possible_line_directive_forms_drop_locations: test
backend_metal::compile_diagnostics_parts_tests::rename_unsupported_op_only_rewrites_create_pipeline: test
backend_metal::compile_diagnostics_parts_tests::warning_only_gets_a_leading_error_with_the_whole_description: test
backend_metal::compile_diagnostics_parts_tests::wgsl_is_unsupported_for_compile_diagnostics: test

21 tests, 0 benchmarks
```

(2)

```text
test result: ok. 21 passed; 0 failed; 0 ignored; 0 measured; 357 filtered out
```

(3)

```text
callable_through_dyn: test
default_body_rejects_without_reading_input: test
offset_boundaries: test
override_passes_input_and_returns_values_unchanged: test
type_shapes: test

5 tests, 0 benchmarks
```

(4)

```text
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

(5)

```text
test crates/core/src/execution/compute.rs - execution::compute::ComputeOps::compile_diagnostics (line 407) ... ok
```

(6) `crates/contract/tests/backend_metal_compile_diagnostics.rs` の `#![cfg(target_os = "macos")]` の下で、`#[ignore = "touches the Metal device; run only in a dedicated device session"]` が付く関数の名前（macOS 以外の `--list` は 0 件）:

```text
uncompilable_msl_returns_error_diagnostics
valid_msl_returns_an_empty_list
entry_point_with_nul_is_invalid_argument
unsupported_inputs_are_rejected_without_a_list
duplicate_slots_are_invalid_argument
lost_device_returns_device_lost
diagnostics_leave_no_handle_behind
```

(7) 下の (9) の run の macOS のジョブ（`make verify + build-profiles (macos-latest)`、job 147962146619）の `make verify` の log の、この試験のファイルの行（device の要る試験は流していない）:

```text
test diagnostics_leave_no_handle_behind ... ignored, touches the Metal device; run only in a dedicated device session
test duplicate_slots_are_invalid_argument ... ignored, touches the Metal device; run only in a dedicated device session
test entry_point_with_nul_is_invalid_argument ... ignored, touches the Metal device; run only in a dedicated device session
test lost_device_returns_device_lost ... ignored, touches the Metal device; run only in a dedicated device session
test uncompilable_msl_returns_error_diagnostics ... ignored, touches the Metal device; run only in a dedicated device session
test unsupported_inputs_are_rejected_without_a_list ... ignored, touches the Metal device; run only in a dedicated device session
test valid_msl_returns_an_empty_list ... ignored, touches the Metal device; run only in a dedicated device session
test diagnostic_line_handles_location_and_multibyte_messages ... ok
test outcome_name_maps_each_result_shape ... ok
```

(8)

```text
test backend_metal_unsafe_count_matches_expected ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

(9) `gh run view 48200752239 --json conclusion,headSha`、`git merge-base --is-ancestor c5dfd458 63adc1154507eec8ecd45a5a666bdb4b0679d334`（終了コード 0）:

```text
run: 48200752239（ci.yml・main への push）
headSha: 63adc1154507eec8ecd45a5a666bdb4b0679d334
conclusion: success
macOS のジョブ（make verify + build-profiles (macos-latest)・hook script tests (macos-latest)）: success
```

## CUDA の NVRTC のログの解析（TASK-541 の 1/4）

NVRTC のコンパイルのログ（文字列）から診断の一覧を作る純粋な関数の所在と規則。device にも NVRTC にも触れない。

| 項目 | 場所 |
| ---- | ---- |
| 関数 | `crates/contract/src/backend_cuda/nvrtc_diagnostics.rs` の `diagnostics_from_log`（feature `backend-cuda` の下） |

規則（各項目を `nvrtc_diagnostics::tests` の試験が確かめる）:

- ログを `\n` で行に分け、行末の `\r` を 1 つ外す。
- 診断にする行は、`<名前>(<行>): <種別>: …`、空白を含まない 1 語の前置きの形（例 `nvrtc: error: …`）、種別で始まる形。要約・空行・ソースの抜粋・`^` の行は捨てる。
- 種別は `error`・`catastrophic error` が `Error`、`warning` が `Warning`、`remark`・`note` が `Info`。種別の後ろの ` #<数字>`・` #<数字>-D` は外して照らす。
- メッセージは前後の空白を除いた原文の 1 行。位置は付けない（`location` は `None`）。順はログの順。
- `Error` が 1 件も無いときは、ログ全体の前後の空白を除いた文字列（空なら `NVRTC reported a compilation failure without a log`）を載せた `Error` を先頭に足す。

対応する試験: `single_error_line_becomes_one_error`・`error_and_warning_keep_the_log_order`・`catastrophic_error_maps_to_error`・`numbered_error_maps_to_error`・`numbered_warning_with_d_suffix_maps_to_warning`・`remark_and_note_map_to_info`・`prefix_word_without_name_is_parsed`・`summary_and_other_lines_are_dropped`・`crlf_lines_are_parsed`・`warning_only_log_gets_a_leading_error_with_the_whole_log`・`summary_only_log_becomes_one_error`・`empty_log_uses_the_fixed_message`・`multibyte_line_keeps_the_message`・`leading_and_trailing_spaces_are_trimmed`。

確かめ方:

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::nvrtc_diagnostics
cargo test -p fandhe-silicon-contract --test common_unsafe_count_samples --test backend_cuda_unsafe_count
```

## CUDA の背後実装（`compile_diagnostics` の上書き）（TASK-541 の 2/4）

CUDA C は NVRTC、`Wgsl` は共通の検証で診断の一覧を返す。パイプライン・module・関数・handle は作らない。

| 項目 | 場所 |
| ---- | ---- |
| 上書き | `crates/contract/src/backend_cuda.rs` の `impl ComputeOps for CudaDevice` の `compile_diagnostics` |
| device に触れない本体 | 同 `diagnostics_for_input`（NVRTC の呼び出し口を引数で受ける） |
| NVRTC のログの口 | 同 `run_nvrtc_log`・`nvrtc_log_outcome`・`CudaDevice::compile_log_with_nvrtc` |

照らす順（`Wgsl` 以外）: ロスト、入力の分類、ソースと入口名の NUL（`InvalidArgument`・ソースが先）、`slots` の重複（`InvalidArgument`）、`CudaCWithOptions` の列の組み立て（置き場所の拒否は `create_pipeline` と同じ値）、NVRTC の版の照らし、NVRTC の呼び出し 1 回。拒否なら NVRTC を呼ばない。
`Wgsl` の順: ロスト、入口名の NUL、slot の重複、検証。

入力ごとの戻り:

| 入力 | 戻り |
| ---- | ---- |
| `CudaC`・`CudaCWithOptions`、NVRTC が成功 | `Ok` の空の一覧 |
| 同、`CompileError::CompileError` で `nvrtc` のコードが入力に原因のあるもの（コンパイルの失敗・不正なプログラム・不正なオプション・不正な入力） | `Ok(diagnostics_from_log(ログ))` |
| 同、ほかの NVRTC の失敗（`CompileError::CompileError` でメモリ不足・内部エラーなどのコードのものを含む） | `create_pipeline` と同じ値の `Err` |
| `Ptx` | `Unsupported { op: "compile_diagnostics" }` |
| `Wgsl` | 検証の診断（NVRTC なし）。受けない束縛は `Unsupported`、NUL・slot の重複は `InvalidArgument` |
| `Msl` 系・`SpirV`・`Dxil` | `ArtifactRejected { kind: "unsupported-input" }` |
| NVRTC のライブラリが無い | `Unsupported { op: "compile_diagnostics" }` |

対応する試験（`backend_cuda::compile_diagnostics_tests`）: `cuda_c_calls_the_compiler_once_without_a_list`・`options_input_calls_the_compiler_once_with_the_assembled_list`・`a_log_becomes_the_parsed_diagnostics`・`a_compiler_failure_is_returned_after_one_call`・`ptx_is_unsupported_without_a_call`・`wgsl_is_validated_in_order`・`other_languages_are_rejected_without_a_call`・`nul_bytes_are_rejected_source_first_without_a_call`・`duplicate_slots_are_rejected_after_nul_without_a_call`・`bad_include_paths_are_rejected_without_a_call`・`log_outcome_maps_each_nvrtc_result`・`only_the_create_pipeline_unsupported_is_renamed`。

確かめ方:

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::compile_diagnostics_tests
cargo clippy -p fandhe-silicon-contract --all-targets --features backend-cuda -- -D warnings
```

## CUDA の device の要る試験（TASK-541 の 3/4）

| 所在 | 内容 |
| ---- | ---- |
| `crates/contract/tests/backend_cuda_compile_diagnostics.rs` | 公開の `Device` の `compute()` 越しに `compile_diagnostics` を呼ぶ試験。`required-features = backend-cuda, fault-injection` |

| 試験 | 確かめること |
| ---- | ------------ |
| `uncompilable_cuda_c_returns_error_diagnostics` | 文法の誤り・未宣言の識別子の CUDA C は `Ok` の空でない一覧で、`Error` を含み、メッセージがある |
| `missing_header_returns_error_diagnostics` | 探索先なしの `CudaC` で無いヘッダを include すると `Ok` で `Error` を含む |
| `valid_cuda_c_returns_an_empty_list` | 正しい CUDA C は `Ok` の空の一覧 |
| `header_with_include_path_returns_an_empty_list` | 環境変数 `FANDHE_CUDA_INCLUDE_DIR` を `CudaCWithOptions` の探索先にすると、ヘッダを読む CUDA C は `Ok` の空の一覧（未設定なら panic） |
| `nul_bytes_are_invalid_argument` | 入口名・ソースに NUL を含むと `InvalidArgument` |
| `unsupported_inputs_are_rejected_without_a_list` | `Ptx` は `Unsupported { op: "compile_diagnostics" }`、`SpirV` は `ArtifactRejected { kind: "unsupported-input" }` |
| `empty_wgsl_returns_one_error` | 空の `Wgsl` は `Ok` の `Error` 1 件 |
| `duplicate_slots_are_invalid_argument` | slot の重複は `InvalidArgument` |
| `lost_device_returns_device_lost` | ロスト後は、正誤どちらの CUDA C も、入口名に NUL を含む `Wgsl` も `DeviceLost`（`generation` は device と等しい） |
| `diagnostics_leave_no_handle_behind` | 診断後に作るパイプラインの handle の番号が、診断しない device と等しい |
| `outcome_name_maps_each_result_shape`・`diagnostic_line_handles_location_and_multibyte_messages` | 結果の名前と出力の行の部品（device に触れない） |

出力は `case=<名前> outcome=<名前>` と診断ごとの 1 行
`diagnostic=<番号> severity=<Error|Warning|Info> location=<行:列:offset:長さ|none> message=<最初の行の頭 80 字>`。

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --test backend_cuda_compile_diagnostics
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --test backend_cuda_compile_diagnostics -- --ignored
```

## 完了の条件の確かめ（TASK-541 の 4/4）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-541。ポインタのみ）。

時点のコミット: `c3b010e0`。

| 段 | Issue | PR | squash |
| -- | ----- | -- | ------ |
| 1/4 | #14123 | #22122 | `08cc0212` |
| 2/4 | #14124 | #22125 | `6cbabdd8` |
| 3/4 | #14125 | #22129 | `d8285cb1` |

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | NVRTC のログの解析の部品の試験 | `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::nvrtc_diagnostics` | 下の (1)、終了コード 0 |
| 2 | 上書きの device に触れない試験 | `cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::compile_diagnostics_tests` | 下の (2)、終了コード 0 |
| 3 | device の要る試験が `#[ignore]` で数えられること | `cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection --test backend_cuda_compile_diagnostics`（`--ignored` は付けない） | 下の (3)、終了コード 0 |
| 4 | 依存の差が無いこと | squash ごとの `git diff --name-only <squash>^ <squash> -- Cargo.lock deps-approved.toml deny.toml Cargo.toml 'crates/*/Cargo.toml'`、時点のコミットの `make deps-check` | `d8285cb1` だけが `crates/contract/Cargo.toml` を出す（差は `[[test]] name = "backend_cuda_compile_diagnostics"` と `required-features = ["backend-cuda", "fault-injection"]` の 1 節）。ほかの 2 つは空。`make deps-check` は終了コード 0 |
| 5 | unsafe の個数の試験が変わらないこと | `cargo test -p fandhe-silicon-contract --test common_unsafe_count_samples --test backend_cuda_unsafe_count`、squash ごとの `git diff -U0 <squash>^ <squash> -- crates` の `unsafe` を含む追加・削除行 | 終了コード 0。`crates` の差の行は 3 つとも 0 行（差の全体では `08cc0212` が 1 行で、頁のコマンド行にある試験名の `backend_cuda_unsafe_count` の分） |
| 6 | CI | 3 つの squash を祖先に持つ main の push の CI の run | 下の (4) |

(1)

```text
test backend_cuda::nvrtc_diagnostics::tests::catastrophic_error_maps_to_error ... ok
test backend_cuda::nvrtc_diagnostics::tests::crlf_lines_are_parsed ... ok
test backend_cuda::nvrtc_diagnostics::tests::empty_log_uses_the_fixed_message ... ok
test backend_cuda::nvrtc_diagnostics::tests::error_and_warning_keep_the_log_order ... ok
test backend_cuda::nvrtc_diagnostics::tests::leading_and_trailing_spaces_are_trimmed ... ok
test backend_cuda::nvrtc_diagnostics::tests::multibyte_line_keeps_the_message ... ok
test backend_cuda::nvrtc_diagnostics::tests::numbered_error_maps_to_error ... ok
test backend_cuda::nvrtc_diagnostics::tests::numbered_warning_with_d_suffix_maps_to_warning ... ok
test backend_cuda::nvrtc_diagnostics::tests::prefix_word_without_name_is_parsed ... ok
test backend_cuda::nvrtc_diagnostics::tests::remark_and_note_map_to_info ... ok
test backend_cuda::nvrtc_diagnostics::tests::single_error_line_becomes_one_error ... ok
test backend_cuda::nvrtc_diagnostics::tests::summary_and_other_lines_are_dropped ... ok
test backend_cuda::nvrtc_diagnostics::tests::summary_only_log_becomes_one_error ... ok
test backend_cuda::nvrtc_diagnostics::tests::warning_only_log_gets_a_leading_error_with_the_whole_log ... ok
```

(2)

```text
test backend_cuda::compile_diagnostics_tests::a_compiler_failure_is_returned_after_one_call ... ok
test backend_cuda::compile_diagnostics_tests::a_log_becomes_the_parsed_diagnostics ... ok
test backend_cuda::compile_diagnostics_tests::bad_include_paths_are_rejected_without_a_call ... ok
test backend_cuda::compile_diagnostics_tests::cuda_c_calls_the_compiler_once_without_a_list ... ok
test backend_cuda::compile_diagnostics_tests::duplicate_slots_are_rejected_after_nul_without_a_call ... ok
test backend_cuda::compile_diagnostics_tests::log_outcome_maps_each_nvrtc_result ... ok
test backend_cuda::compile_diagnostics_tests::nul_bytes_are_rejected_source_first_without_a_call ... ok
test backend_cuda::compile_diagnostics_tests::only_the_create_pipeline_unsupported_is_renamed ... ok
test backend_cuda::compile_diagnostics_tests::options_input_calls_the_compiler_once_with_the_assembled_list ... ok
test backend_cuda::compile_diagnostics_tests::other_languages_are_rejected_without_a_call ... ok
test backend_cuda::compile_diagnostics_tests::ptx_and_wgsl_are_unsupported_without_a_call ... ok
```

(3)

```text
test diagnostic_line_handles_location_and_multibyte_messages ... ok
test outcome_name_maps_each_result_shape ... ok
test diagnostics_leave_no_handle_behind ... ignored, requires a CUDA device
test duplicate_slots_are_invalid_argument ... ignored, requires a CUDA device
test header_with_include_path_returns_an_empty_list ... ignored, requires a CUDA device
test lost_device_returns_device_lost ... ignored, requires a CUDA device
test missing_header_returns_error_diagnostics ... ignored, requires a CUDA device
test nul_bytes_are_invalid_argument ... ignored, requires a CUDA device
test uncompilable_cuda_c_returns_error_diagnostics ... ignored, requires a CUDA device
test unsupported_inputs_are_rejected_without_a_list ... ignored, requires a CUDA device
test valid_cuda_c_returns_an_empty_list ... ignored, requires a CUDA device
```

(4) `gh run view 49191167903 --json conclusion,headSha,event,jobs`、`git merge-base --is-ancestor <squash> c3b010e0667bb21fb9a2a1acb1d0f6e735693920`（3 つとも終了コード 0）、`git merge-base --is-ancestor c3b010e0667bb21fb9a2a1acb1d0f6e735693920 c3b010e0`（終了コード 0）:

```text
run: 49191167903（ci.yml・main への push）
headSha: c3b010e0667bb21fb9a2a1acb1d0f6e735693920
conclusion: success
make verify (fmt + clippy + test)・make verify + build-profiles (macos-latest)・make deny (cargo-deny)・hook script tests (macos-latest)・ci-complete: success
```
