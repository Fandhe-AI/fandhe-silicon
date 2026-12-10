# 外部メモリと完了の合図を別の device へ渡して描く 4 段の試験（TASK-991）の所在と本リポの現状

TASK-991 の作業の所在と、本リポの現状の事実を置く。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-991。ポインタのみ）。

## 所在

| 項目 | 事実 |
| ---- | ---- |
| 試験のファイル | `crates/core/tests/interop_cuda_to_vulkan_flow.rs` |
| 4 段の関数のファイル | `crates/core/tests/interop_cuda_to_vulkan_flow/flow.rs`。試験のファイルが `mod flow` で読み込み、走査のために `include_str!` でも読む。引数は `&dyn Device` と `&dyn ExternalInterop` だけ |
| `[[test]]` | `crates/core/Cargo.toml` の `interop_cuda_to_vulkan_flow`。`required-features = ["ext-interop", "graphics", "test-support"]` |
| 記録つきの実装 | `RecordingInterop`・`RecordingDevice` は試験の中だけにあり、公開 API ではない |
| device | 試験用の device（`StubDeviceProvider`）だけを使う。計算側は `BackendKind::Cuda`・`Profile::ComputeOnly`、描画側は `BackendKind::Vulkan`・`Profile::Graphics`。device に触れず、`#[ignore]` なし、どの OS でも流れる |
| 製品のコード | 変えていない。外部依存・unsafe の追加なし |

## 4 段の試験（1/4）

`share_and_draw_frame` が流す 4 段と、呼ぶ契約の操作。

| 段 | 呼ぶ操作 |
| -- | -------- |
| 1 | `producer.memory().allocate(VERTEX_BYTES, compute_usage())`（`STORAGE \| EXPORTABLE`、48 バイト） |
| 2 | `export_memory` → `import_memory(external, VERTEX_BYTES, import_usage())`（`VERTEX`） |
| 3 | `producer.queue()` の `create_encoder()` を `submit(.., &[])` へ → `export_semaphore` → `import_semaphore` |
| 4 | `draw_with` の中で `graphics()`（`None` は `InvalidArgument`）→ `create_offscreen_target(16, 16, Rgba8Unorm)` → `create_render_pipeline`（空の WGSL）→ `create_render_encoder` → `draw` → `submit_render(enc, &[wait])` |

段 1〜3 の失敗はそのまま返し、次の段の操作を呼ばない。`draw` と `submit_render` の結果は `DrawOutcome` に載せて返す。`FrameOutcome` は `vertices`・`imported`・`compute_token`・`draw` を持つ。

| 試験 | 入力 | 照らす値 |
| ---- | ---- | -------- |
| `the_four_stages_call_the_contract_operations_in_order` | 失敗なしで 4 段を流す | ログが `export_memory → import_memory → export_semaphore → import_semaphore`。書き出し側と取り込み側が交互 |
| `the_imported_values_are_the_exported_values` | 同上 | 書き出しの番号 100 → 取り込みへ 100・48・`VERTEX`。101 → 101 → 201 |
| `the_imported_semaphore_reaches_submit_render_as_a_wait` | 同上 | `submit_render` の `wait` は `[201]`。`draw` は `Unsupported { op: "draw" }`、投入は `Unsupported { op: "submit_render(wait)" }`。空の `wait` なら `Ok` で、`poll` は `Complete` |
| `an_import_failure_stops_before_the_semaphore_stage` | `import_memory` を失敗させる | ログは 2 件で止まり、`submit_render` は 0 回 |
| `a_semaphore_export_failure_does_not_import_or_submit` | `export_semaphore` を失敗させる | ログは 3 件で止まり、`import_semaphore` と `submit_render` は 0 回 |

## 例外 API の走査（2/4）

`flow.rs` を `include_str!` で、`public-name-check.conf` を相対パス `../../../public-name-check.conf` の `include_str!` で読み、2 つの件数を数える。実物は両方 0。

| 件数 | 数え方 |
| ---- | ------ |
| 一覧にない呼び出し（`unlisted_call_count`） | コメントと文字列・文字リテラルを空白に置き換え、`.名前(` と `.名前::<` の名前（空白・コメントを挟む形と `r#` の名前を含む）を集める。一覧にない名前の数に、コード中の非 ASCII の塊の数を足す |
| 背後実装の語の行（`backend_term_line_count`） | 当たる行の数。コメント・文字列も含める。固定の 5 語句（`fandhe_silicon_contract`・`backend_cuda`・`backend_vulkan`・`backend_metal`・`BackendKind`）の部分一致、conf の `[words]` の単語単位（大小文字を無視）、`[names]` の正規化した部分一致、`[calls]` の小文字にした行への部分一致のどれかに当たる行 |

呼んでよい名前（`CONTRACT_CALLS`）は 16 個: `export_memory`・`import_memory`・`export_semaphore`・`import_semaphore`・`allocate`・`create_encoder`・`submit`・`create_offscreen_target`・`create_render_pipeline`・`create_render_encoder`・`draw`・`submit_render`・`memory`・`queue`・`graphics`・`ok_or_else`。実物の呼び出しの名前の集合がこの一覧と等しいことも照らす。

| 試験 | 内容 |
| ---- | ---- |
| `the_flow_source_calls_only_the_listed_contract_operations` | 実物の件数 1 が 0、名前の集合が一覧と等しい |
| `the_flow_source_has_no_backend_names_or_listed_words` | 実物の件数 2 が 0 |

陽性対照（足すと件数がちょうど 1 になる）:

| 試験 | 足す字句 |
| ---- | -------- |
| `an_added_unlisted_call_counts_once` | 一覧にない呼び出し |
| `an_added_backend_kind_counts_once` | `BackendKind` を含む行 |
| `an_added_conf_word_counts_once` | conf の語を含む行 |
| `an_added_conf_call_counts_once` | conf の呼び出しの語を含む行 |

走査の字句の扱い:

| 試験 | 照らす内容 |
| ---- | ---------- |
| `an_added_non_ascii_call_counts_once` | 非 ASCII の名前の呼び出しは 1 と数える |
| `non_ascii_in_code_fails_closed_but_not_in_comments_or_strings` | コード中の非 ASCII は数え、コメント・文字列の中は数えない |
| `prefixed_raw_strings_are_blanked_and_following_calls_counted` | 接頭辞つきの生文字列を空白にし、その後の呼び出しは数える |
| `escaped_char_literals_do_not_hide_or_open_strings` | エスケープした文字リテラルが呼び出しを隠さず、文字列も開かない |
| `calls_inside_comments_and_strings_are_not_counted` | コメント・文字列の中の呼び出しは数えない |
| `an_added_call_after_dot_whitespace_or_comment_counts_once` | `.` の後ろに空白・コメントを挟む呼び出しも 1 と数える |

## 確かめ方

```bash
cargo test -p fandhe-silicon-core --features ext-interop,graphics,test-support --test interop_cuda_to_vulkan_flow
cargo clippy -p fandhe-silicon-core --all-targets --features ext-interop,graphics,test-support -- -D warnings
```

期待は `17 passed; 0 failed; 0 ignored`（流した結果と一致）。
