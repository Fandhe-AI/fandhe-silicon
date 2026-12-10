# CUDA の背後実装の入口名の事前検査（TASK-530）の所在と本リポの現状

CUDA の背後実装の `ComputeOps::create_pipeline` 系が、モジュールの読み込みの後・関数の取り出しの前に行う入口名の事前検査の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-530。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 判定の部品 | `crates/contract/src/backend_cuda/ptx_entries.rs` の `entry_names`・`lookup_entry`・`EntryLookup` | `git grep -n "fn entry_names\|fn lookup_entry\|enum EntryLookup" -- crates/contract/src/backend_cuda/ptx_entries.rs` |
| 事前検査 | `crates/contract/src/backend_cuda.rs` の `ptx_text`・`reject_undeclared_entry`・`load_entry_in_order`。呼ぶ所は `create_pipeline_requiring` | `git grep -n "fn ptx_text\|fn reject_undeclared_entry\|fn load_entry_in_order" -- crates/contract/src/backend_cuda.rs` |
| 試験 | `ptx_entries::tests`・`entry_precheck_tests`（device に触らない）・`entry_precheck_device_tests`（device の要る試験） | 下の「確かめ方」 |

## 判定の規則

`lookup_entry(text, name)` は PTX のテキストから入口名の集合を取り出し、`name` との完全一致で結果を返す。

- コメント（`//` と `/* */`）と文字列の中身を除いてから判定する。
- `.version` と `.target` の宣言がどちらも要る。どちらかが無いと判定できない。
- 各 `.entry` の後に識別子があり、その直後が空白・`(`・`{`・`;` のどれかであること。修飾子（`.visible`・`.weak`）と改行は問わない。
- 結果は `Present`・`Absent`・`Undetermined` の 3 つ。閉じないコメント・閉じない文字列・空の入力・名前を持たない `.entry` は `Undetermined`。
- 比べは完全一致で、前方一致にしない。

| 入力 | 結果 | 試験 |
| ---- | ---- | ---- |
| 修飾子つきの入口 | `Present` | `plain_and_weak_entries_are_present`・`visible_entry_is_present` |
| 名前の前後の改行 | `Present` | `newlines_around_the_name_are_read` |
| 前方だけが一致する名前 | `Absent` | `match_is_exact_not_prefix`・`longer_directive_is_not_an_entry` |
| コメントの中の宣言 | 数えない | `entries_inside_comments_are_ignored` |
| `.version` か `.target` が無い | `Undetermined` | `missing_version_or_target_is_undetermined` |
| 閉じないコメント・文字列 | `Undetermined` | `unterminated_block_comment_is_undetermined`・`unterminated_string_is_undetermined` |
| 空の入力 | `Undetermined` | `empty_input_is_undetermined` |

判定するテキスト（`ptx_text`）は、NVRTC の出力なら最初の NUL までを UTF-8 としたもの、`Ptx` の入力ならそのテキストである。テキストにできないときは判定しない。

## 拒否の値

`load_entry_in_order` は、モジュールの読み込みが成功した後、関数の取り出しの前に `reject_undeclared_entry` を呼ぶ。

- `Absent` のときだけ `ArtifactRejected { kind: "function", reason: "entry point \"<name>\" is not declared in the PTX" }` を返す。パイプラインの表に足さず、関数の取り出しを呼ばない。
- `Present`・`Undetermined`・テキストが無いときは、従来どおり下位の API を呼ぶ。
- 読み込めない PTX は、事前検査の前に `ArtifactRejected { kind: "module" }` が返る。

## 試験

device に触らない試験（`entry_precheck_tests`）。

| 試験 | 照らす値 |
| ---- | -------- |
| `absent_entry_is_rejected_before_load_function` | `function` と理由の全文。呼びは読み込みだけ |
| `declared_entry_reaches_load_function_and_then_the_check` | 読み込み・取り出し・宣言の照らしの順 |
| `undetermined_or_missing_text_falls_through_to_load_function` | 判定できない入力は取り出しまで進む |
| `module_failure_is_returned_before_the_entry_check` | 読み込みの失敗が先に返る |
| `declared_check_runs_only_after_load_function` | 宣言の照らしは取り出しの後 |
| `function_failure_skips_the_check` | 取り出しの失敗で宣言の照らしを呼ばない |
| `ptx_text_reads_source_text_and_gives_none_for_binary` | テキストにできない入力は `None` |

device の要る試験（`backend_cuda.rs` の `entry_precheck_device_tests`。feature `backend-cuda`。`#[ignore = "requires a CUDA device"]`）は `failing_inputs_return_the_value_of_the_stage_that_rejects_them` の 1 本で、1 つの device に次の順で流し、表の件数が増えないことと回数の累計を照らす。

| 入力 | kind | 理由 | NVRTC の累計 | 下位の呼び出しの累計 |
| ---- | ---- | ---- | ------------ | -------------------- |
| コンパイルできない `CudaC` | `cuda-c` | `nvrtcCompileProgram: ` で始まる | 1 | 0 |
| 宣言に無い入口名の `CudaC` | `function` | 入口名を含む全文 | 2 | 2 |
| 宣言に無い入口名の `Ptx` | `function` | 同じ全文 | 2 | 4 |
| PTX でないテキストの `Ptx` | `module` | `cuModuleLoadData: ` で始まる | 2 | 6 |
| 本文に解釈できない命令を持つ `Ptx`（入口名は無い） | `module` | `cuModuleLoadData: ` で始まり、入口名の拒否の文を含まない | 2 | 8 |
| `.version` の行が無い `Ptx`（入口名は無い） | `module` | 同上 | 2 | 10 |
| 宣言のある入口名の `Ptx` | 生成できる | - | 2 | 13 |

最後の 2 つの `module` の入力は、事前検査が読み込みに先回りせず、拒否の値を出さないことを示す。事前検査を通り抜ける動きと順は `entry_precheck_tests::undetermined_or_missing_text_falls_through_to_load_function` が照らす。

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::ptx_entries
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::entry_precheck_tests
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::entry_precheck_device_tests
cargo clippy -p fandhe-silicon-contract --all-targets --features backend-cuda -- -D warnings
```

件数は、1 つ目が 16 件の passed、2 つ目が 7 件の passed、3 つ目が 1 件の ignored。device の要る試験を流すには CUDA の device のある環境で `-- --ignored` を付ける。

## 完了の条件の確かめ（4/4）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-530。ポインタのみ）。

時点のコミット: `71957d4a`。`docs/spec` の gitlink は `6a4fd29baf9b8beb4baac5799b0f5e1ba9b050b0`。

各段の squash は、子の Issue を閉じた PR の mergeCommit で取った。

| 段 | Issue | PR | squash |
| -- | ----- | -- | ------ |
| 1/4 | #14104 | #22049 | `f161133a` |
| 2/4 | #14105 | #22053 | `3daa3919` |
| 3/4 | #14106 | #22055 | `63d81c11` |

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の名前（1/4） | `git grep -n` で `ptx_entries::tests` の試験を名前で引く | 出力 (1) |
| (2) | 試験の名前（2/4） | `git grep -n` で `entry_precheck_tests` の試験を名前で引く | 出力 (2) |
| (3) | 試験の名前と `#[ignore]` の理由（3/4 と、2/4 で期待を変えた既存の 1 本） | `git show` の出力から属性の行と関数の行を並べる | 出力 (3) |
| (4) | 各段で足した関数 | 各 squash の差から足した `fn` の行を出す | 出力 (4) |
| (5) | 依存の差 | 各 squash の差のファイル名、manifest・lock・承認の記録・`deny.toml` の差、`make deps-check` | 出力 (5) |
| (6) | unsafe の差 | 各 squash の差の `unsafe` を含む行を数える | 出力 (6) |
| (7) | CI | 3 つの squash を祖先に持つ main の push の run | 出力 (7) |

(5) の `make deps-check` は作業木で流した。

出力 (1):

```text
$ git grep -n -e "fn visible_entry_is_present(" -e "fn plain_and_weak_entries_are_present(" ... 71957d4a -- crates/contract/src/backend_cuda/ptx_entries.rs
71957d4a:crates/contract/src/backend_cuda/ptx_entries.rs:188:    fn visible_entry_is_present
71957d4a:crates/contract/src/backend_cuda/ptx_entries.rs:195:    fn plain_and_weak_entries_are_present
71957d4a:crates/contract/src/backend_cuda/ptx_entries.rs:203:    fn newlines_around_the_name_are_read
71957d4a:crates/contract/src/backend_cuda/ptx_entries.rs:210:    fn entries_inside_comments_are_ignored
71957d4a:crates/contract/src/backend_cuda/ptx_entries.rs:219:    fn match_is_exact_not_prefix
71957d4a:crates/contract/src/backend_cuda/ptx_entries.rs:228:    fn no_entry_declaration_gives_an_empty_set
71957d4a:crates/contract/src/backend_cuda/ptx_entries.rs:236:    fn missing_version_or_target_is_undetermined
71957d4a:crates/contract/src/backend_cuda/ptx_entries.rs:248:    fn entry_without_a_name_is_undetermined
71957d4a:crates/contract/src/backend_cuda/ptx_entries.rs:256:    fn unterminated_block_comment_is_undetermined
71957d4a:crates/contract/src/backend_cuda/ptx_entries.rs:263:    fn unterminated_string_is_undetermined
71957d4a:crates/contract/src/backend_cuda/ptx_entries.rs:270:    fn longer_directive_is_not_an_entry
71957d4a:crates/contract/src/backend_cuda/ptx_entries.rs:279:    fn name_followed_by_a_foreign_character_is_undetermined
71957d4a:crates/contract/src/backend_cuda/ptx_entries.rs:286:    fn string_contents_are_not_read
71957d4a:crates/contract/src/backend_cuda/ptx_entries.rs:294:    fn multiple_entries_and_symbol_characters_are_collected
71957d4a:crates/contract/src/backend_cuda/ptx_entries.rs:306:    fn empty_input_is_undetermined
71957d4a:crates/contract/src/backend_cuda/ptx_entries.rs:313:    fn non_ascii_text_does_not_panic
```

出力 (2):

```text
$ git grep -n -e "fn absent_entry_is_rejected_before_load_function(" -e "fn declared_entry_reaches_load_function_and_then_the_check(" ... 71957d4a -- crates/contract/src/backend_cuda.rs
71957d4a:crates/contract/src/backend_cuda.rs:15381:    fn absent_entry_is_rejected_before_load_function
71957d4a:crates/contract/src/backend_cuda.rs:15394:    fn declared_entry_reaches_load_function_and_then_the_check
71957d4a:crates/contract/src/backend_cuda.rs:15401:    fn undetermined_or_missing_text_falls_through_to_load_function
71957d4a:crates/contract/src/backend_cuda.rs:15412:    fn module_failure_is_returned_before_the_entry_check
71957d4a:crates/contract/src/backend_cuda.rs:15422:    fn declared_check_runs_only_after_load_function
71957d4a:crates/contract/src/backend_cuda.rs:15438:    fn function_failure_skips_the_check
71957d4a:crates/contract/src/backend_cuda.rs:15445:    fn ptx_text_reads_source_text_and_gives_none_for_binary
```

出力 (3) の 1 本目 `artifact_failures_name_the_failed_call_and_add_no_pipeline` は、2/4 が期待を変えた既存の試験である（同じ段で `docs/cuda-error-mapping.md` の該当の行も変えた）。2 本目が 3/4 の試験である。

出力 (3):

```text
$ git show 71957d4a:crates/contract/src/backend_cuda.rs | grep -n -B1 -e 'fn failing_inputs_return_the_value_of_the_stage_that_rejects_them(' -e 'fn artifact_failures_name_the_failed_call_and_add_no_pipeline('
15264-    #[ignore = "requires a CUDA device"]
15265:    fn artifact_failures_name_the_failed_call_and_add_no_pipeline() {
--
15554-    #[ignore = "requires a CUDA device"]
15555:    fn failing_inputs_return_the_value_of_the_stage_that_rejects_them() {
```

出力 (4):

```text
$ git diff -U0 f161133a^..f161133a -- crates | grep -E '^\+[[:space:]]*fn [a-z_0-9]+\('
+fn is_ident_tail
+fn is_token_char
+fn strip
+fn directives
+fn read_ident
+    fn ptx
+    fn names
+    fn visible_entry_is_present
+    fn plain_and_weak_entries_are_present
+    fn newlines_around_the_name_are_read
+    fn entries_inside_comments_are_ignored
+    fn match_is_exact_not_prefix
+    fn no_entry_declaration_gives_an_empty_set
+    fn missing_version_or_target_is_undetermined
+    fn entry_without_a_name_is_undetermined
+    fn unterminated_block_comment_is_undetermined
+    fn unterminated_string_is_undetermined
+    fn longer_directive_is_not_an_entry
+    fn name_followed_by_a_foreign_character_is_undetermined
+    fn string_contents_are_not_read
+    fn multiple_entries_and_symbol_characters_are_collected
+    fn empty_input_is_undetermined
+    fn non_ascii_text_does_not_panic
$ git diff -U0 3daa3919^..3daa3919 -- crates | grep -E '^\+[[:space:]]*fn [a-z_0-9]+\('
+fn ptx_text
+fn reject_undeclared_entry
+    fn failure
+    fn run
+    fn absent_entry_is_rejected_before_load_function
+    fn declared_entry_reaches_load_function_and_then_the_check
+    fn undetermined_or_missing_text_falls_through_to_load_function
+    fn module_failure_is_returned_before_the_entry_check
+    fn declared_check_runs_only_after_load_function
+    fn function_failure_skips_the_check
+    fn ptx_text_reads_source_text_and_gives_none_for_binary
$ git diff -U0 63d81c11^..63d81c11 -- crates | grep -E '^\+[[:space:]]*fn [a-z_0-9]+\('
+    fn within
+    fn device
+    fn table_len
+    fn nvrtc_calls
+    fn driver_calls
+    fn own_header
+    fn ptx
+    fn rejection
+    fn failing_inputs_return_the_value_of_the_stage_that_rejects_them
```

（各行は `(` より前だけを載せた。）

出力 (5):

```text
$ git diff --name-only f161133a^..f161133a
crates/contract/src/backend_cuda.rs
crates/contract/src/backend_cuda/ptx_entries.rs
crates/contract/tests/backend_cuda_unsafe_count.rs
crates/contract/tests/common_unsafe_count_samples.rs
$ git diff --name-only 3daa3919^..3daa3919
crates/contract/src/backend_cuda.rs
docs/cuda-error-mapping.md
$ git diff --name-only 63d81c11^..63d81c11
CLAUDE.md
README.md
crates/contract/src/backend_cuda.rs
docs/cuda-entry-precheck.md
$ （3 つの squash それぞれに）git diff --stat <squash>^..<squash> -- Cargo.toml Cargo.lock deps-approved.toml deny.toml 'crates/*/Cargo.toml'
（3 つとも出力なし）
$ make deps-check 2>&1 | tail -1
[deps-check.sh] ok: all dependency requirements are pinned to =x.y.z and match deps-approved.toml
```

出力 (6):

```text
$ git diff -U0 <squash>^..<squash> | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe || true
（f161133a・3daa3919・63d81c11 のどれも）
0
```

出力 (7):

```text
$ gh run view 48516759859 --json conclusion,headSha,jobs --jq '{conclusion,headSha,jobs:[.jobs[]|select(.name|test("verify|deny"))|{name,conclusion}]}'
{"conclusion":"success","headSha":"63d81c11e651edb6fa164dbbc519cff7f6e693c3","jobs":[{"conclusion":"success","name":"make deny (cargo-deny)"},{"conclusion":"success","name":"make verify (fmt + clippy + test)"},{"conclusion":"success","name":"make verify + build-profiles (macos-latest)"}]}
$ git merge-base --is-ancestor 63d81c11 71957d4a && echo yes
yes
$ gh run view 48516759859 --job 149048752594 --log | grep -oE 'test [a-z_:0-9]*(ptx_entries|entry_precheck)[a-z_:0-9]* \.\.\. (ok|ignored, requires a CUDA device)' | sort -u
test backend_cuda::entry_precheck_device_tests::failing_inputs_return_the_value_of_the_stage_that_rejects_them ... ignored, requires a CUDA device
test backend_cuda::entry_precheck_tests::absent_entry_is_rejected_before_load_function ... ok
test backend_cuda::entry_precheck_tests::declared_check_runs_only_after_load_function ... ok
test backend_cuda::entry_precheck_tests::declared_entry_reaches_load_function_and_then_the_check ... ok
test backend_cuda::entry_precheck_tests::function_failure_skips_the_check ... ok
test backend_cuda::entry_precheck_tests::module_failure_is_returned_before_the_entry_check ... ok
test backend_cuda::entry_precheck_tests::ptx_text_reads_source_text_and_gives_none_for_binary ... ok
test backend_cuda::entry_precheck_tests::undetermined_or_missing_text_falls_through_to_load_function ... ok
test backend_cuda::ptx_entries::tests::empty_input_is_undetermined ... ok
test backend_cuda::ptx_entries::tests::entries_inside_comments_are_ignored ... ok
test backend_cuda::ptx_entries::tests::entry_without_a_name_is_undetermined ... ok
test backend_cuda::ptx_entries::tests::longer_directive_is_not_an_entry ... ok
test backend_cuda::ptx_entries::tests::match_is_exact_not_prefix ... ok
test backend_cuda::ptx_entries::tests::missing_version_or_target_is_undetermined ... ok
test backend_cuda::ptx_entries::tests::multiple_entries_and_symbol_characters_are_collected ... ok
test backend_cuda::ptx_entries::tests::name_followed_by_a_foreign_character_is_undetermined ... ok
test backend_cuda::ptx_entries::tests::newlines_around_the_name_are_read ... ok
test backend_cuda::ptx_entries::tests::no_entry_declaration_gives_an_empty_set ... ok
test backend_cuda::ptx_entries::tests::non_ascii_text_does_not_panic ... ok
test backend_cuda::ptx_entries::tests::plain_and_weak_entries_are_present ... ok
test backend_cuda::ptx_entries::tests::string_contents_are_not_read ... ok
test backend_cuda::ptx_entries::tests::unterminated_block_comment_is_undetermined ... ok
test backend_cuda::ptx_entries::tests::unterminated_string_is_undetermined ... ok
test backend_cuda::ptx_entries::tests::visible_entry_is_present ... ok
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/4 | PTX の入口名の取り出しと存在の判定の部品 | #14104 |
| 2/4 | 関数の取り出しの前の拒否と既存の試験・頁の更新 | #14105 |
| 3/4 | 失敗の入力ごとの値の device の要る試験と本頁 | #14106 |
| 4/4 | 完了の条件の確かめ | #14108 |
