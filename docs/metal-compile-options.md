# Metal の `create_pipeline` のコンパイルのオプション（TASK-774）の所在と本リポの現状

TASK-774 の作業のうち、Metal の背後実装の `create_pipeline` がコンパイルのオプション付きの入力を受け付ける部分の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-774。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装 | `crates/contract/src/backend_metal.rs` の 1 ファイル | `crates/contract/src/backend_metal.rs` |
| 入力から設定を読む関数 | 非公開の `compile_plan`（device に触らない純粋関数）と `CompilePlan` | `grep -n 'fn compile_plan' crates/contract/src/backend_metal.rs` |
| オプションを作る関数 | `imp` の中の非公開の `compile_options` | `grep -n 'fn compile_options' crates/contract/src/backend_metal.rs` |
| 入口 | `create_pipeline`。`Device::compute()` から届く（TASK-2956・TASK-773 のポインタ。device の取得は TASK-158 のポインタ） | `crates/contract/src/backend_metal.rs` |
| cfg | feature `backend-metal`。`imp` は macOS だけ | `crates/contract/src/lib.rs` |

## オプション付きの入力の生成（1/3）

`create_pipeline` が受け付ける入力と、ライブラリのコンパイルに渡すオプション:

| 入力 | 数学モード | 関数の精度 | 言語版 | 渡すオプション |
| ---- | ---------- | ---------- | ------ | -------------- |
| `Msl` | 設定しない | 設定しない | 設定しない | 既定（`None`） |
| `MslSpecialized` | 設定しない | 設定しない | 設定しない | 既定（`None`） |
| `MslWithOptions`（`Safe`） | `Safe` を設定 | 設定しない | 設定しない | 新しいオプション |
| `MslWithOptions`（`Fast`） | 設定しない | 設定しない | 設定しない | 既定（`None`） |
| `MslSpecializedWithOptions`（`Safe`・`Precise`） | `Safe` を設定 | `Precise` を設定 | 設定しない | 新しいオプション |
| `MslSpecializedWithOptions`（`Safe`・`Fast`） | `Safe` を設定 | 設定しない | 設定しない | 新しいオプション |
| `MslSpecializedWithOptions`（`Fast`・`Precise`） | 設定しない | `Precise` を設定 | 設定しない | 新しいオプション |
| `MslSpecializedWithOptions`（`Fast`・`Fast`） | 設定しない | 設定しない | 設定しない | 既定（`None`） |
| `Wgsl` | - | - | - | `Unsupported` |

- `MslWithOptions` は特殊化しない関数、`MslSpecializedWithOptions` は function constant が空でも特殊化の API で関数を作る
- 照らす順: 入力の分類、`compile_plan`、`layout.slots` の重複、function constant の検査、`compile_options`、ライブラリのコンパイル、入口の名前、関数の種類、以降は `Msl`・`MslSpecialized` と同じ
- 設定の関数を持たない環境では、Metal の設定の API を呼ぶ前に `Unsupported { op: "create_pipeline", backend: Metal }`（既定のオプションで黙って作らない）
- 受け付けない言語の成果物の理由の文は、compute の作る操作が `accepted inputs are Msl, MslSpecialized, MslWithOptions, MslSpecializedWithOptions and Metallib`、描画の入口が `accepted inputs are Msl, MslSpecialized, MslWithOptions and MslSpecializedWithOptions`

| 試験 | 内容 | 確かめ方 |
| ---- | ---- | -------- |
| `classify_accepts_option_variants_like_their_plain_forms` | 2 つの入力の取り出しと特殊化の印 | `cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::precheck_tests` |
| `compile_plan_sets_only_safe_math_and_precise_functions` | 入力 × 値ごとの計画の表 | 同上 |
| `classify_marks_wgsl_unsupported`・`classify_rejects_other_languages_and_names_the_variant`・`compute_accepts_the_listed_kinds_and_names_them_when_it_rejects` | `Wgsl` の `Unsupported` と理由の文 | 同上 |
| `compile_options_tests`（2 本） | 計画がオプションに書かれ、言語版が変わらないこと。device に触らない。macOS だけ | macOS で `cargo test -p fandhe-silicon-contract --features backend-metal --lib compile_options_tests` |

## device の要る生成の試験（2/3）

`create_pipeline` にオプション付きの入力を渡す試験を、device に触る試験として `#[ignore]` 付きで足している。通常の `cargo test` では流れない。dispatch・投入・出力の読み出しは行わず、生成の成否と表の件数だけを見る。

| 試験 | 入力 | 期待 |
| ---- | ---- | ---- |
| `msl_with_options_safe_and_fast_are_created` | 同じソースの `MslWithOptions`（`Safe`・`Fast`） | どちらも `Ok`。device の識別子が入り、`__backend_id()` が違い、表に 2 件 |
| `msl_specialized_with_options_is_created_for_every_mode_and_function_choice` | `MslSpecializedWithOptions`（数学モード 2 値 × 関数の精度 2 値、定数 2 個） | 4 つとも `Ok`、表に 4 件 |
| `invalid_msl_with_options_is_artifact_rejected` | 文法の誤りと存在しない入口名（`Safe`・`Fast`） | `ArtifactRejected { kind: "msl" }`、表は空 |
| `option_inputs_without_a_required_constant_are_artifact_rejected` | 必須の定数を持つソースに、定数が空の `MslSpecializedWithOptions` と `MslWithOptions` | `ArtifactRejected { kind: "msl" }` |
| `option_inputs_reject_duplicate_slots_and_bad_constants_before_compiling` | 重複した slot、重複した定数の番号、範囲外（65536）の番号 | `InvalidArgument`、表は空 |
| `option_inputs_reach_create_pipeline_through_the_public_device`（`tests/backend_metal_device.rs`） | 公開の `Device` の `compute()` から `MslWithOptions`（`Safe`・`Fast`）と `MslSpecializedWithOptions`（`Safe`・`Precise`、定数 1 個） | すべて `Ok` |

device の試験の枠で流すときのコマンドの形:

```text
cargo test -p fandhe-silicon-contract --features backend-metal --lib -- --ignored <試験の名前>
cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait --test backend_metal_device -- --ignored option_inputs_reach_create_pipeline_through_the_public_device
```

## 完了の条件の確かめ（3/3）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-774。ポインタのみ）。

時点のコミット: `a9c5f47`

| # | 確かめ | コマンド | 結果 |
| - | ------ | -------- | ---- |
| 1 | 分類と計画の純粋な試験 | `cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::precheck_tests` | 84 passed; 0 failed、終了コード 0 |
| 2 | 入力の分類が 4 つを受け付けること | `grep -n 'PipelineInput::MslWithOptions\|PipelineInput::MslSpecializedWithOptions\|PipelineInput::Wgsl' crates/contract/src/backend_metal.rs` | 本体の 5 行。下の (2) の出力 |
| 3 | オプションの渡し方 | `grep -n 'newLibraryWithSource_options_error\|setMathMode\|setMathFloatingPointFunctions\|setLanguageVersion' crates/contract/src/backend_metal.rs` | `setLanguageVersion` は 0 件。ほかの行は下の (3) の出力 |
| 4 | macOS の読み戻しの試験 | `gh run view 42442092097 --log --job 128613273404 \| grep compile_options_tests`（2/3 のマージの後の main の push の run の `make verify + build-profiles (macos-latest)`） | 2 本とも `ok` |
| 5 | device の要る試験の宣言 | `#[ignore = "touches the Metal device` の次の行の `fn` を、試験の名前で絞る（`crates/contract/src/backend_metal.rs` と `crates/contract/tests/backend_metal_device.rs`） | lib 5 本・`backend_metal_device.rs` 1 本。`--ignored` は流していない |
| 6 | unsafe・依存 | `cargo test -p fandhe-silicon-contract --features backend-metal --test backend_metal_unsafe_count`、`git diff --stat b95bb5b 688d771 -- Cargo.toml Cargo.lock deps-approved.toml crates/contract/Cargo.toml crates/contract/tests/backend_metal_unsafe_count.rs`、`make deps-check` | 1 passed; 0 failed、差分は 0 行、終了コード 0 |
| 7 | CI | `gh run view 42442092097 --json conclusion,headSha,jobs`（2/3 のマージの後の main の push の run） | conclusion `success`、headSha `688d771b56fa07301ef27d846c21ef0766bb6e21`。`make verify (fmt + clippy + test)`・`make verify + build-profiles (macos-latest)`・`make deny (cargo-deny)` が `success` |

(1) の出力（`running` と `test result:` の行と、名前に `classify`・`compile_plan` を含む試験の行）。

```text
running 84 tests
test backend_metal::precheck_tests::a_panicking_classify_does_not_lose_registrations ... ok
test backend_metal::precheck_tests::classify_accepts_msl_and_msl_specialized ... ok
test backend_metal::precheck_tests::classify_accepts_option_variants_like_their_plain_forms ... ok
test backend_metal::precheck_tests::classify_distinguishes_empty_msl_specialized_from_msl ... ok
test backend_metal::precheck_tests::classify_marks_wgsl_unsupported ... ok
test backend_metal::precheck_tests::classify_rejects_other_languages_and_names_the_variant ... ok
test backend_metal::precheck_tests::compile_plan_sets_only_safe_math_and_precise_functions ... ok
test result: ok. 84 passed; 0 failed; 0 ignored; 0 measured; 13 filtered out; finished in 0.01s
```

(2) の出力（試験の行を除く）。

```text
123:        PipelineInput::MslWithOptions {
128:        PipelineInput::MslSpecializedWithOptions {
134:        PipelineInput::Wgsl { .. } => Err(unsupported()),
173:        PipelineInput::MslWithOptions { math_mode, .. } => Ok(CompilePlan {
177:        PipelineInput::MslSpecializedWithOptions {
```

(3) の出力。

```text
1308:            if !options.respondsToSelector(sel!(setMathMode:)) {
1311:            options.setMathMode(MTLMathMode::Safe);
1314:            if !options.respondsToSelector(sel!(setMathFloatingPointFunctions:)) {
1317:            options.setMathFloatingPointFunctions(MTLMathFloatingPointFunctions::Precise);
2388:                .newLibraryWithSource_options_error(&NSString::from_str(source), options.as_deref())
2602:                sel!(setMathMode:),
2603:                sel!(setMathFloatingPointFunctions:),
```

(4) の出力（ログの接頭辞を除く）。

```text
test backend_metal::imp::compile_options_tests::default_plan_gives_no_options ... ok
test backend_metal::imp::compile_options_tests::plan_is_written_to_the_options_and_language_version_is_left_alone ... ok
```

(5) の出力（`backend_metal.rs`、`backend_metal_device.rs` の順。行番号は `fn` の行）。

```text
3304-        fn msl_with_options_safe_and_fast_are_created() {
3323-        fn msl_specialized_with_options_is_created_for_every_mode_and_function_choice() {
3356-        fn invalid_msl_with_options_is_artifact_rejected() {
3386-        fn option_inputs_without_a_required_constant_are_artifact_rejected() {
3426-        fn option_inputs_reject_duplicate_slots_and_bad_constants_before_compiling() {
--- crates/contract/tests/backend_metal_device.rs
1271-fn option_inputs_reach_create_pipeline_through_the_public_device() {
```

(6) の出力。

```text
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | オプション付きの入力の生成 | #5627 |
| 2/3 | device の要る生成の試験 | #5628 |
| 3/3 | 完了の条件の確かめ | #5629 |

## 今の値の補い（base da4f3d1）

記録時点の表と既存の節は書き換えない。

- `create_pipeline` の入力の分類からコンパイル・特殊化までは、`imp` の中の `compile_function` にある。確かめ方: `grep -n 'fn compile_function' crates/contract/src/backend_metal.rs`
- 「完了の条件の確かめ（3/3）」の (2)・(3) の `grep` のコマンドは、今の base でもそのまま流せる。出力の行数は (2) が 30 行、(3) が 7 行。
- パイプラインの reflection の取り出しの所在と試験は [metal-pipeline-reflection](metal-pipeline-reflection.md) に置く。

## 投入と CPU の参照との比べ

オプション付きの入力で作ったパイプラインを実際に投入し、出力を CPU の参照と比べる device の要る試験の所在と振る舞いを置く。記録の正は private spec 側にある（TASK-774。ポインタのみ）。上の 2/3 の「dispatch・投入・出力の読み出しは行わず」は、生成の試験の範囲の説明で、この節の試験が別に投入する。

### 8×8×8 の GEMM

| 項目 | 事実 |
| ---- | ---- |
| ファイル | `crates/contract/src/backend_metal.rs`（device に触る試験は `imp` の `device_tests::dispatch`、device に触らない部品は末尾の `gemm8_check`） |
| device の要る試験 | `msl_with_options_gemm_dispatch_matches_reference_for_safe_and_reports_fast`（`#[ignore]` 付き 1 本）と、既定のオプションの `Msl` の `default_msl_gemm_dispatch_reports_error_against_reference`（`#[ignore]` 付き 1 本。どちらも `device_tests::dispatch`。TASK-487） |
| 流れ | 生成の試験と同じ `GEMM_8X8X8` を `Safe`・`Fast` の `MslWithOptions` で作り、`dispatch_ex`（threadgroup 数 `[1,1,1]`・スレッド数 `[8,8,1]`）で 1 回ずつ投入し、完了を待って出力を読む。既定のオプションの `Msl` でも同じ形で 1 回投入する |
| 判定 | `Safe` は CPU の参照との最大絶対誤差が 1e-3 未満のときだけ合格。`Fast` と既定の `Msl` は誤差を標準出力に出すだけで、判定に使わない |
| 出す行 | `gemm8 math_mode=<Safe・Fast・Default のどれか> max_abs_error=<値>` |
| CPU の参照 | カーネルと同じ `k` の昇順の `fma`。長さが違う・非有限の要素がある出力は誤差を無限大にして合格にしない |
| device に触らない試験 | `gemm8_check::tests` の 6 本（入力・参照・誤差・判定の閾値・行の形・既定の行の形） |

### 腕 `G9` の門の 10 セル

| 項目 | 事実 |
| ---- | ---- |
| ファイル | `crates/contract/src/metal_g9_device_tests.rs`（`cfg` は `test`・`backend-metal`・`test-support`。`lib.rs` の `mod metal_g9_device_tests;`） |
| 入力の組み立て | `MslSpecializedWithOptions`。数学モード `Safe`・関数の精度 `Precise`・function constant 18 個（番号 0〜17 の昇順） |
| ソース | 実行時に一覧（`FANDHE_SILICON_KERNEL_MANIFEST`）とソースのディレクトリ（`FANDHE_SILICON_KERNEL_DIR`）から受け、device を作る前に一覧の sha256 で照らす。入口は f32 が `gemm_simdgroup_tiled`、binary16 の入出力で累積が f32 のものが `gemm_simdgroup_tiled_f16`。2 つの入口は一覧で `specialized` の行に 1 回ずつ現れ、同じファイルの同じ sha256 を指すこと |
| 投入 | `dispatch_ex` を 1 回。束縛は A・B・出力の 3 つ、`wait_blocking(token, None)` で待つ。f32 は slot 0〜6（定数は slot 3〜6）、binary16 は slot 0〜3（定数は slot 3 だけ）。threadgroup のメモリは index 0 |
| 入力・参照・判定 | 門の枠 `parity::gemm_gate::run_cell`（セルごとに T-1 で参照と比べる）。行は 5 つ、dtype は f32 と binary16 の入力の 2 つで 10 セル |
| 起動の値 | 行ごとのスレッド数・threadgroup 数・threadgroup のメモリ長・tile の形を、この crate の試験の側の表に持つ。非整列の行は 8 の倍数へ詰めた大きさで投入し、出力は元の大きさへ切り出す |
| device の要る試験 | `metal_g9_device_tests::device` の `g9_<行>_<dtype>_matches_reference` が 10 本（`#[ignore]` 付き。`device` module は macOS で `native-blocking-wait` のとき） |
| device に触らない試験 | `metal_g9_device_tests::pure_tests` の 16 本 |

セルごとに、門の枠の結果の行に続けて次の欄を 1 行で標準出力に出す。後の比べに使うので、欄の名前と順を変えない。

```text
g9 cell=<セル> compared=… exceeded=… non_finite=… bit_mismatches=… max_abs_diff=… sha256=<出力> validation=<on|off> msl_sha256=<MSL> math_mode=Safe float_functions=Precise constants=<番号=型:値 を 18 個> threadgroup_memory=<バイト数> threads=<数> groups=<幅>x<高さ> dispatches=1
```

- `sha256` は出力を元の大きさに切り出した後の、行優先のバイト列（f32 は 4 バイト、binary16 は 2 バイトのリトルエンディアン）の値で、枠が計算する。
- 検証レイヤーの欄は、`MTL_DEBUG_LAYER=1` と `MTL_SHADER_VALIDATION=1` がどちらも立っているときだけ `on`。
- 4096 の行は CPU の参照を作る時間が長い。各試験の本体の上限は 3600 秒で、debug のビルドで足りなければ `--release` を付ける。

### 流し方（device の要る回）

```text
cargo test -p fandhe-silicon-contract --features backend-metal --lib -- --ignored --nocapture msl_with_options_gemm_dispatch_matches_reference_for_safe_and_reports_fast
cargo test -p fandhe-silicon-contract --features backend-metal --lib -- --ignored --nocapture default_msl_gemm_dispatch_reports_error_against_reference
FANDHE_SILICON_KERNEL_MANIFEST=<一覧の絶対パス> FANDHE_SILICON_KERNEL_DIR=<ソースのディレクトリ> cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait,test-support --lib -- --ignored --nocapture --test-threads=1 metal_g9_device_tests::device
```

`#[ignore]` の行は 8×8×8 の GEMM が 2 本、`G9` が 10 本で、合わせて 12 本増える。

### 確かめ方

```console
$ cargo test -p fandhe-silicon-contract --features backend-metal,test-support --lib metal_g9_device_tests
$ cargo test -p fandhe-silicon-contract --features backend-metal --lib gemm8_check
```

どちらも device に触らない。前者は `16 passed; 0 failed`、後者は `6 passed; 0 failed`。

## 完了の条件の確かめ（TASK-487 の 2/2）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-487。ポインタのみ）。

時点のコミット: `ccb4f49b`（コマンドを流したコミット。CI の run の SHA とは別）。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 既定の `Msl` の試験の所在 | `git grep -n "fn default_msl_gemm_dispatch_reports_error_against_reference"` | `crates/contract/src/backend_metal.rs` の 1 行（下の出力） |
| 2 | `Safe`・`Fast` の試験の所在 | `git grep -n "fn msl_with_options_gemm_dispatch_matches_reference_for_safe_and_reports_fast"` | 同じファイルの 1 行（下の出力） |
| 3 | 既定の `Msl` の試験に `#[ignore]` が付いている（`--ignored` は付けていない） | `git grep -n -B3 "fn default_msl_gemm_dispatch" -- crates/contract/src/backend_metal.rs` | `fn` の直前に `#[test]` と `#[ignore = "…"]` |
| 4 | unsafe と依存の差 | 1/2 の squash（`065ce48f`、PR #21974）に `git diff --stat 065ce48f^..065ce48f -- crates/contract/tests/backend_metal_unsafe_count.rs Cargo.lock deps-approved.toml` | 差は空 |
| 5 | main の push の CI | `gh run view 48389680715 --json conclusion,headSha` と `git merge-base --is-ancestor 065ce48f 1e4a146d` | conclusion `success`、headSha `1e4a146df34e78c34aca53d77d2712658fcfc342`。`065ce48f` は headSha の祖先 |

```text
$ git grep -n "fn default_msl_gemm_dispatch_reports_error_against_reference"
crates/contract/src/backend_metal.rs:23721:            fn default_msl_gemm_dispatch_reports_error_against_reference() {
$ git grep -n "fn msl_with_options_gemm_dispatch_matches_reference_for_safe_and_reports_fast"
crates/contract/src/backend_metal.rs:23692:            fn msl_with_options_gemm_dispatch_matches_reference_for_safe_and_reports_fast() {
$ git grep -n -B3 "fn default_msl_gemm_dispatch" -- crates/contract/src/backend_metal.rs
crates/contract/src/backend_metal.rs-23718-            /// CPU の参照との最大絶対誤差を標準出力に 1 行出す。誤差は判定に使わない。
crates/contract/src/backend_metal.rs-23719-            #[test]
crates/contract/src/backend_metal.rs-23720-            #[ignore = "touches the Metal device; run only in a dedicated device session"]
crates/contract/src/backend_metal.rs:23721:            fn default_msl_gemm_dispatch_reports_error_against_reference() {
```

## 今の値の補い（base 379cf402）

記録時点の表と既存の節は書き換えない。以下は base `379cf402` に対するこの変更の後の今の値（TASK-1627）。

| 表の行 | 前の値 → 今の値 | 照らす試験 |
| ------ | --------------- | ---------- |
| 「オプション付きの入力の生成（1/3）」の `Wgsl` の行 | `create_pipeline` の値は `Unsupported` → 変換した MSL を、数学モードが `Safe` の `MslWithOptions` として同じ経路に通す（[wgsl-msl](wgsl-msl.md)）。`WgslWithOptions` は `Unsupported`。`classify_pipeline_input` に渡したときの値と、理由の文は同じ | `outside_unit_tests_only_the_plain_wgsl_input_is_translated` |
