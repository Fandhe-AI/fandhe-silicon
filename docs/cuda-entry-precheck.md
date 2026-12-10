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

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/4 | PTX の入口名の取り出しと存在の判定の部品 | #14104 |
| 2/4 | 関数の取り出しの前の拒否と既存の試験・頁の更新 | #14105 |
| 3/4 | 失敗の入力ごとの値の device の要る試験と本頁 | #14106 |
