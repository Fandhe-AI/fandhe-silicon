# Metal の背後実装の宣言とカーネル引数を突き合わせてからのパイプラインの生成（TASK-435）の所在と本リポの現状

TASK-435 の作業のうち、Metal の `create_pipeline_checked`（MSL の入口）と `create_pipeline_checked_from_metallib`（metallib の入口）が、宣言とカーネルの引数を突き合わせる動きの所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-435。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| MSL の入口 | `ComputeOps for MetalDevice` の `create_pipeline_checked` の上書き | `grep -n "fn create_pipeline_checked(" crates/contract/src/backend_metal.rs` |
| metallib の入口 | `create_pipeline_checked_from_metallib`（`feature = "artifact-inspection"` の口 `ArtifactHooks` の Metal の実装） | `grep -n "fn create_pipeline_checked_from_metallib" crates/contract/src/backend_metal.rs` |
| 実装のファイル | `crates/contract/src/backend_metal.rs` だけ | 同左 |
| 比べる関数 | `check_layout_matches_declared`（宣言の slot と layout の slot）、`check_reflected_operands`（宣言と reflection のバッファ引数）。どちらも device に触らない | `grep -n "^fn check_layout_matches_declared\|^fn check_reflected_operands" crates/contract/src/backend_metal.rs` |
| cfg・feature | 上書きは `target_os = "macos"`・`backend-metal`。metallib の入口は加えて `artifact-inspection` | `crates/contract/src/lib.rs` |
| device に触らない試験 | module `backend_metal::reflected_operand_check_tests`（`cfg(test)`。macOS 以外でも流れる） | `grep -n "mod reflected_operand_check_tests" crates/contract/src/backend_metal.rs` |
| device の要る試験 | module `backend_metal::imp::device_tests::dispatch::metallib` の 4 本（どれも `#[ignore]` 付き） | `grep -n "fn a_dtype_only_mismatch\|fn a_byte_length_only_mismatch\|fn gemm_relu_and_topk_pass_c2\|fn c1_and_c3_are_rejected" crates/contract/src/backend_metal.rs` |

reflection の取り出しは [metal-pipeline-reflection.md](metal-pipeline-reflection.md)、宣言の件数と次元数の検査（C1・C3）は [declared-operand-check.md](declared-operand-check.md) に置く。

## 2 つの入口の順

どの段で失敗しても、拒否ではパイプラインの表を変えない。表に置くのは最後の段だけ。

| 段 | MSL の入口 | metallib の入口 |
| -- | ---------- | --------------- |
| 1 | ロストの確認（`DeviceLost`） | 同左 |
| 2 | 引数の layout の slot の重複の検査 | 宣言の slot の並びから layout を作り、slot の重複を検査 |
| 3 | 宣言の件数と次元数の検査（`validate_declared_operands`。C1・C3） | 同左 |
| 4 | 宣言の slot と layout の slot の一致の検査（`check_layout_matches_declared`） | なし（layout が宣言の写しのため） |
| 5 | コンパイルと関数の取り出し | パスの検査、metallib の読み込み、入口の関数の取り出し |
| 6 | 状態の作成と reflection の取得 | 同左 |
| 7 | 宣言と reflection の比べ（`check_reflected_operands`） | 同左 |
| 8 | 表への登録と handle の返却 | 同左 |

段 3 までは Metal の API を呼ばない。MSL の入口で C1・C3 に当たる入力は、ソースが MSL でなくてもコンパイルに進まず `InvalidArgument` で返る。

## 宣言とカーネル引数の比べ

`check_reflected_operands` は、宣言と reflection のバッファ引数を slot の組で比べる。宣言の並びは結果に影響しない。違反はどれも先頭が `C2:` の `InvalidArgument` で、文言は固定しない。

WGSL から作るとき（TASK-496 の追加 2/2）は、WGSL がバッファとして使う番号の宣言だけを `declared_for_kernel` で選んで比べる。使わない番号の宣言は、件数・次元数・配置との一致までを照らし、カーネルに引数が無くても断らない。単体試験のほかのビルドで WGSL を MSL にする変換の口があるのは `Wgsl` だけで、`WgslWithOptions` は `Unsupported`。試験は `only_the_declarations_of_used_slots_are_compared_with_the_kernel`（device は不要）と `checked_creation_ignores_the_declarations_of_unused_slots`（device が要る。`#[ignore]`）。

| 入力 | 返す値 |
| ---- | ------ |
| 宣言の件数と reflection のバッファ引数の数が違う | 拒否 |
| 宣言の slot が重複している | 拒否 |
| 宣言の slot が reflection に無い | 拒否 |
| reflection の型が `Other` | 拒否 |
| reflection の型が `Float`・`Half`・`UInt`・`Int`・`Bool` のいずれかで、宣言の dtype の期待する型と違う（dtype が表に無い場合も拒否） | 拒否（バイト長が同じでも拒否） |
| reflection の型が `Struct` | 型は比べない |
| バイト長が `Bytes(n)` で、`n` が宣言の要素 1 個分とも宣言の全体とも違う | 拒否 |
| バイト長が `Bytes(n)` で、`n` が要素 1 個分か全体のどちらかに一致 | 通る |
| バイト長が `Unchecked` | バイト長は比べない（型は比べる） |
| 宣言の全体のバイト数があふれる（`required_bytes` が `None`） | 要素 1 個分とだけ比べる |

`check_layout_matches_declared` は、宣言の slot がすべて layout にあり、layout の slot がすべて宣言にあることを見る。違えば先頭が `C2:` の `InvalidArgument`。

## device に触らない試験

入力は slot・型・バイト長を組んだ `PipelineReflection` と宣言で、返す値は `is_ok` か先頭 `C2` の `InvalidArgument` かで確かめる。

| 試験の名前 | 入力 | 確かめる値 |
| ---------- | ---- | ---------- |
| `matching_declaration_passes_with_element_or_whole_size` | `F32` の宣言（shape `[3]`）。バイト長 4 と 12 | どちらも通る |
| `duplicate_declared_slots_are_rejected` | 同じ slot の宣言 2 つ。reflection は 2 引数 | 拒否 |
| `layout_slots_must_cover_declared_slots` | 宣言 slot 0。layout は `[0]` と `[1]` | 前者は通り、後者は拒否 |
| `duplicate_declared_slots_are_rejected_before_compile` | 同じ slot の宣言 2 つ。layout は `[0, 1]` | 拒否 |
| `dtype_only_mismatch_is_rejected` | reflection は `Float`・4 バイト。宣言は `U32` | 拒否 |
| `byte_length_only_mismatch_is_rejected` | reflection は `Float`・8 バイト。宣言は `F32` の `[3]` | 拒否 |
| `unchecked_size_skips_length_but_not_type` | reflection は `Float`・`Unchecked`。宣言は `F32` と `I32`（shape `[7]`） | `F32` は通り、`I32` は拒否 |
| `struct_skips_type_but_not_length` | reflection は slot 3・`Struct`・12 バイト。宣言は `U32` と `F32` の `[3]`、`U32` の `[4]` | `[3]` はどちらの型も通り、`[4]` は拒否 |
| `struct_with_unchecked_size_passes_anything` | reflection は `Struct`・`Unchecked`。宣言は `Bool` の `[99]` | 通る |
| `count_and_slot_mismatches_are_rejected` | reflection は slot 0・1。宣言は slot 0 だけ、3 件、slot 0 と 5 | すべて拒否 |
| `declaration_order_does_not_matter` | reflection は slot 0 が `Float`、slot 1 が `UInt`。宣言は slot 1・0 の順 | 通る |
| `other_type_is_rejected_even_when_declared_matches_size` | reflection は `Other`・4 バイト。宣言は `F32` の `[1]` | 拒否 |
| `overflowing_whole_size_compares_only_the_element_size` | 宣言は `F32` の `[u64::MAX, 2]`。reflection は 4 バイトと 8 バイト | 4 バイトは通り、8 バイトは拒否 |

```bash
cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::reflected_operand_check_tests
```

13 passed になる。

## device の要る試験

入口は `MetalDeviceProvider::request` で作った device の `create_pipeline_checked` と、`artifact_hooks()` から得る `create_pipeline_checked_from_metallib`。宣言の slot の並びは、各カーネル（GEMM は slot 0〜2 が `F32`・slot 3 が `U32`、ReLU は slot 0・1 が `F32`・slot 2 が `U32`、部分 Top-k は slot 0・2 が `F32`・slot 1・3・4 が `U32`）に合わせる。
どれも `#[ignore = "touches the Metal device; run only in a dedicated device session"]` 付きで、既定では流れない。

| 試験の名前 | 入力 | 確かめる値 |
| ---------- | ---- | ---------- |
| `gemm_relu_and_topk_pass_c2_through_both_checked_entries` | GEMM・ReLU・部分 Top-k の、カーネルに合う宣言。MSL と metallib の両方 | 両方の入口で `Ok` の handle が返り、表が 1 ずつ増える |
| `a_dtype_only_mismatch_is_rejected_by_c2_through_both_entries` | ReLU の slot 0 を `U32`、別の組では slot 2 を `I32` と宣言 | 両方の入口で先頭 `C2:` の `InvalidArgument`。表の件数は変わらない |
| `a_byte_length_only_mismatch_is_rejected_by_c2_through_both_entries` | GEMM の slot 3 を `U32` の `[3]`（通る）と `[4]`（バイト長だけが違う） | `[3]` は両方の入口で通り、`[4]` は両方の入口で先頭 `C2:` の `InvalidArgument`。表の件数は変わらない |
| `c1_and_c3_are_rejected_before_compilation_through_the_msl_entry` | MSL でない文字列を `source` に渡す。対照は整った宣言。C1 は宣言が少ない場合と多い場合、C3 は shape と stride の次元数が違う場合 | 対照は `ArtifactRejected`（コンパイルまで進む）。C1・C3 は先頭 `C1:`・`C3:` の `InvalidArgument` で、表の件数は変わらない |

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,artifact-inspection --lib backend_metal::imp::device_tests::dispatch::metallib
```

macOS 以外では `running 0 tests` になる。macOS では `--ignored` を付けない限り 4 本は `ignored` になる。

## 完了の条件の確かめ（5/5）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-435。ポインタのみ）。

時点のコミット: `2c9cb17c`。`docs/spec` の gitlink は `e6a53745ab803d3e0d7f080e21e784122c4cc8e1`。
1/5 から 4/5 のコミットは `2de96eda`・`db9e9169`・`7a8a7629`・`9b168833`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 試験の宣言 | 各コミット `c` で `git show "${c}^:crates/contract/src/backend_metal.rs"` と `git show "${c}:crates/contract/src/backend_metal.rs"` に `grep -c '^[[:space:]]*#\[ignore'` | `2de96eda` は 212 から 212、`db9e9169` は 212 から 213、`7a8a7629` は 213 から 215、`9b168833` は 215 から 216 |
| 2 | device に触らない試験の結果 | 上の `cargo test`。CI は `gh run view 47705662254 --log --job 146259659413`（`make verify (fmt + clippy + test)`）の `reflected_operand_check_tests` の `ok` の行 | 手元は 13 passed。CI の Linux のジョブは 104 行（13 本が 8 回ずつ）。device の 4 本の行は出ない |
| 3 | macOS の型検査 | `cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --no-default-features --features backend-metal -- -D warnings`、同じ引数の `--features backend-metal,artifact-inspection` 版 | どちらも終了コード 0 |
| 4 | CI の macOS のビルド | `gh run view 47705662254 --log --job 146259826907`（`make verify + build-profiles (macos-latest)`）。run は `5ac58233` の main の push で、`git merge-base --is-ancestor 9b168833 5ac58233` は真 | device の 4 本の `ignored` の行は各 3 行（計 12 行）、device に触らない 13 本の `ok` の行は計 104 行（各 8 行） |
| 5 | 依存 0・unsafe 0 | 4 つのコミットそれぞれで `git show --stat --format= <c>`、`git show -U0 --format= <c> -- crates` の追加・削除行の `unsafe` を数える、`make deps-check`、`cargo test -p fandhe-silicon-contract --test backend_metal_unsafe_count` | stat は `crates/contract/src/backend_metal.rs` だけ、`unsafe` を含む行は 4 つとも 0、`make deps-check` は終了コード 0、unsafe の個数の試験は 1 passed |
| 6 | CI | `gh run view 47705662254 --json conclusion,headSha,jobs` | `make verify (fmt + clippy + test)`・`make verify + build-profiles (macos-latest)`・`make deny (cargo-deny)`・`ci-complete` が `success`、run の conclusion `success`、headSha `5ac58233925ff461f22d24c5bce491f76ed57582` |

(1) は 4 つのコミットのどれも `backend_metal.rs` の行の数で、間に入る別の変更を含む範囲の差分は使っていない。

(1) の device の要る試験の名前。

```text
gemm_relu_and_topk_pass_c2_through_both_checked_entries
a_dtype_only_mismatch_is_rejected_by_c2_through_both_entries
a_byte_length_only_mismatch_is_rejected_by_c2_through_both_entries
c1_and_c3_are_rejected_before_compilation_through_the_msl_entry
```

(4) の出力（macOS のジョブの device の要る試験の行。同じ行が 3 回ずつ出る）。

```text
test backend_metal::imp::device_tests::dispatch::metallib::a_byte_length_only_mismatch_is_rejected_by_c2_through_both_entries ... ignored, touches the Metal device; run only in a dedicated device session
test backend_metal::imp::device_tests::dispatch::metallib::a_dtype_only_mismatch_is_rejected_by_c2_through_both_entries ... ignored, touches the Metal device; run only in a dedicated device session
test backend_metal::imp::device_tests::dispatch::metallib::c1_and_c3_are_rejected_before_compilation_through_the_msl_entry ... ignored, touches the Metal device; run only in a dedicated device session
test backend_metal::imp::device_tests::dispatch::metallib::gemm_relu_and_topk_pass_c2_through_both_checked_entries ... ignored, touches the Metal device; run only in a dedicated device session
```

## コンパイルの数えと dtype の対応の全組の試験（TASK-570 の 1/4）

記録の正は private spec 側（TASK-570。ポインタのみ）。

### 所在

| 項目 | 所在 | 確かめ方 |
| ---- | ---- | -------- |
| 数えの欄 | `MetalDevice` の `compile_function_calls`（`#[cfg(test)]`）。`compile_function` が `newLibraryWithSource_options_error` を呼ぶ直前に 1 つ増やす | `grep -n compile_function_calls crates/contract/src/backend_metal.rs` |
| device の要る試験 | `backend_metal::imp::device_tests::compile_count`（`#[ignore]` 付き） | `grep -n "mod compile_count" crates/contract/src/backend_metal.rs` |
| device に触らない試験 | `backend_metal::reflected_dtype_pair_tests` | `grep -n "mod reflected_dtype_pair_tests" crates/contract/src/backend_metal.rs` |

数えは試験のビルドにだけ存在し、製品のビルドと公開面には何も足していない。

### 試験

| 試験 | 入力 | 確かめる値 |
| ---- | ---- | ---------- |
| `c1_and_c3_rejections_never_compile_and_a_matching_declaration_compiles_once` | MSL の入口。宣言が少ない・多い（C1）、次元数が違う（C3）、整った宣言 | 拒否 3 通りでは `C1:`・`C3:` の `InvalidArgument` で、コンパイルの回数と表の件数が変わらない。整った宣言ではどちらも 1 増える |
| `every_dtype_and_reflected_type_pair_passes_only_when_they_correspond` | 宣言の `DType` 5 値と reflection の要素の型 5 値の 25 組を、バイト長が `Bytes` と `Unchecked` の 2 通りで | 対応する組だけが通り、ほかは `C2:` の `InvalidArgument`。`expected_data_type` も同じ対を返す |
| `struct_reflection_passes_every_dtype` | reflection の型が `Struct`、宣言の `DType` 5 値 | バイト長が `Bytes`（要素の大きさ）でも `Unchecked` でも通る |

型の対応は `F32`→`Float`・`F16`→`Half`・`U32`→`UInt`・`I32`→`Int`・`Bool`→`Bool`。`Struct` は型を比べずバイト長だけを比べ、`Unchecked` はバイト長を比べない。

### 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::reflected_dtype_pair_tests
cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::imp::device_tests::compile_count
```

2 本目は macOS 以外では対象が無く、macOS では `--ignored` を付けない限り ignored になる。

## `MslWithOptions` の入力での C2 の試験（TASK-570 の 2/4）

記録の正は private spec 側（TASK-570。ポインタのみ）。

### 所在

| 項目 | 所在 | 確かめ方 |
| ---- | ---- | -------- |
| device の要る試験 | `backend_metal::imp::device_tests::checked_with_options`（`#[ignore]` 付き）。入口は `MetalDevice` の `create_pipeline_checked`、入力は `PipelineInput::MslWithOptions`（`MslMathMode::Safe`） | `grep -n "mod checked_with_options" crates/contract/src/backend_metal.rs` |

### 試験

| 試験 | 入力 | 確かめる値 |
| ---- | ---- | ---------- |
| `msl_with_options_safe_passes_matching_and_rejects_dtype_mismatch_by_c2` | ReLU のカーネルに合う宣言、slot 0 だけ `U32`、slot 2 だけ `I32` と宣言（要素のバイト長は同じ） | 合う宣言は `Ok` で、表の件数とコンパイルの回数が 1 ずつ増える。dtype だけ違う 2 通りは先頭が `C2:` の `InvalidArgument` で、表の件数は変わらない（C2 はコンパイルの後の段なので回数は 1 ずつ増える）。文言は先頭の `C2:` だけを照らす |

### 17 ケースの `Safe` の run との対応

同じ入力の経路で 17 ケースを流す試験が既にあるので、ここでは足さない。

| 経路 | 所在 |
| ---- | ---- |
| `create_pipeline_checked`（`MslWithOptions`・`Safe`） | `crates/contract/src/metal_options_parity_device_tests.rs` の `device::checked::safe_msl_checked_runs_the_17_cases_with_zero_error`（`Route::Checked`。`artifact-inspection` と `native-blocking-wait` の下） |
| `create_pipeline`（`MslWithOptions`・`Safe`） | 同ファイルの `device::safe_msl_runs_the_17_cases_and_matches_the_reference`（`Route::Plain`） |

確かめ方: `grep -n "fn safe_msl_checked_runs_the_17_cases_with_zero_error\|fn safe_msl_runs_the_17_cases_and_matches_the_reference" crates/contract/src/metal_options_parity_device_tests.rs`

### 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::imp::device_tests::checked_with_options
cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --no-default-features --features backend-metal -- -D warnings
```

1 本目は macOS 以外では対象が無く、macOS では `--ignored` を付けない限り ignored になる。

## 完了の条件の確かめ（TASK-570 の 3/4）

記録の正は private spec 側（TASK-570。ポインタのみ）。

確かめた時点の `origin/main` は `12dfc30d`、`docs/spec` の gitlink は `c4ee3ed8`。
1/4 と 2/4 の squash は、PR 番号の mergeCommit から探した（件名の一致では探していない）。

| 対象 | PR | squash |
| ---- | -- | ------ |
| 1/4 | #22014 | `796d6e017cf532fba54d587da0630f3316a4f382` |
| 2/4 | #22020 | `fde92323f1b2a2c9e5dc36d796ea49fa774cff0f` |

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 2 つの squash の祖先の関係 | `gh pr view 22014 --json mergeCommit`・`gh pr view 22020 --json mergeCommit`、`git merge-base --is-ancestor 796d6e01 fde92323` | 真（2/4 の squash は 1/4 の squash を祖先に持つ） |
| 2 | main の push の CI | `gh run list --workflow ci.yml --branch main --event push`、`gh run view 48442139784 --json conclusion,headSha,event,jobs`、`git merge-base --is-ancestor fde92323 b36097cf` | `fde92323` 自身の push の run は `cancelled`（後の push が取り消した）。後の push の run `48442139784` は `success`（headSha `b36097cf70aeebfcdd1315af99c8e9640e525304`、`fde92323` を祖先に持つ）。ジョブは `PR title (Conventional Commits)` だけ `skipped`、ほかは `success` |
| 3 | macOS のジョブの試験の行 | `gh run view 48442139784 --log --job 148800033593` を試験名で grep | device の要る 2 本は `ignored`、device に触らない 2 本は `ok` |
| 4 | device の要る試験は流していない | `--ignored` を付けて流していない | `#[ignore]` 付きのまま |
| 5 | unsafe と依存 | 2 つの squash それぞれの `git show --stat --format= <sha>`、`git show -U0 --format= <sha> -- crates` の追加・削除行の `unsafe`、`Cargo.lock`・`deps-approved.toml`・`Cargo.toml`・`crates/*/Cargo.toml` の差 | `unsafe` の行は無い。依存まわりの差は空 |

(2) の run の要約:

```text
run 48442139784  event push  branch main  conclusion success
headSha b36097cf70aeebfcdd1315af99c8e9640e525304
make check (editorconfig-checker + shellcheck)         success
make verify (fmt + clippy + test)                       success
make deny (cargo-deny)                                  success
make verify + build-profiles (macos-latest)             success
wasm32 build + size + node (ubuntu-24.04-arm)           success
hook script tests (ubuntu-latest)                       success
hook script tests (macos-latest)                        success
PR title (Conventional Commits)                         skipped
ci-complete                                             success
```

(3) の試験の行（重複を除く）:

```text
test backend_metal::imp::device_tests::checked_with_options::msl_with_options_safe_passes_matching_and_rejects_dtype_mismatch_by_c2 ... ignored, touches the Metal device; run only in a dedicated device session
test backend_metal::imp::device_tests::compile_count::c1_and_c3_rejections_never_compile_and_a_matching_declaration_compiles_once ... ignored, touches the Metal device; run only in a dedicated device session
test backend_metal::reflected_dtype_pair_tests::every_dtype_and_reflected_type_pair_passes_only_when_they_correspond ... ok
test backend_metal::reflected_dtype_pair_tests::struct_reflection_passes_every_dtype ... ok
```
