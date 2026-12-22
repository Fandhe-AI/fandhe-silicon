# Metal の dispatch の記録と投入の経路（TASK-67）

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-67。ポインタのみ）。private spec 側の記録に従う（ポインタのみ）。

元の頁は [metal-dispatch-record](metal-dispatch-record.md)。

## バッファの表の錠を取る回数（TASK-67 の 1/5）

`dispatch_ex` と `dispatch_checked` は、束縛ごとに同じ錠を取り直さない。`dispatch_ex` は、全部の束縛のハンドルを device の識別子、表、世代の順に照らしてから、用途を照らす。

| 所 | 事実 |
| -- | ---- |
| `lock_buffers` | バッファの表の錠を取る。試験のビルドだけ、取った回数を `buffers_lock_calls` に数える |
| `with_buffer` | 呼び出し側が錠を取った表を受け、device の識別子、表、世代の順に照らす。錠は取らない |
| `dispatch_ex` | パイプラインの表の錠を放した後に 1 回取り、全部の束縛のハンドルと長さ、続けて全部の束縛の用途を照らして放す |
| `dispatch_checked` | 引数の宣言の照らしの間に 1 回取り、`dispatch_ex` を呼ぶ前に放す |
| `Pipelines` の `map` | `BindingLayout` を `Arc` で持ち、`dispatch_ex` は `slots` を写さずに読む |

所在は `grep -n 'fn lock_buffers\|fn with_buffer<\|fn dispatch_ex(\|fn dispatch_checked(' crates/contract/src/backend_metal.rs` で確かめる。

束縛が n 件（n は 1 以上）のときの、1 回の呼び出しで取る回数（コードから読める値）。

| 入口 | 束縛ごとに取る形 | この形 |
| ---- | ---------------- | ------ |
| `dispatch_ex` | 2n | 1 |
| `dispatch_checked`（宣言の照らしが通るとき） | 3n | 2 |

`imp::device_tests::dispatch` の試験（`#[ignore]` 付き。device の要る試験は流していない）。

| 試験 | 入力と期待 |
| ---- | ---------- |
| `each_record_takes_the_buffer_table_lock_a_fixed_number_of_times` | 束縛 1 件と 3 件。回数の差は `dispatch_ex` が 1、`dispatch_checked` が 2 |
| `a_later_unknown_handle_is_reported_before_an_earlier_usage_shortage` | 1 件目の用途が足りず、3 件目が表に無い。3 件目のハンドルの文が返り、記録は増えない |

別の device の束縛が用途の照らしより先に断られることは、`crates/contract/tests/backend_metal_usage_binding.rs` の `binding_handle_checks_come_before_the_usage_check` が確かめる。

行頭の `#[ignore` の件数（`crates/contract/src/backend_metal.rs`）は 347 → 349。数えたコマンド: `grep -cE '^\s*#\[ignore' crates/contract/src/backend_metal.rs`

## 引数の照らしの使い捨ての列（TASK-67 の 2/5）

`check_dispatch_args` は、束縛と定数の番号の集合と、共有メモリの index の集合を `u32` のビットで持つ。配置の番号が `MAX_DISPATCH_SLOT` を超えるときは `has_slot` が「渡されていない」と扱う。
`ArgList` は、32 件（`INLINE_ARGS`）まではヒープを使わず、超えたら中身の全部を `Vec` に移す列。件数の上限は無い。
所在は `grep -n 'struct ArgList\|fn has_slot\|fn check_dispatch_args(' crates/contract/src/backend_metal.rs` で確かめる。

| 使う所 | 列 |
| ------ | -- |
| `dispatch_ex` | `binding_args`・`constant_args`・`threadgroup_args` |
| `dispatch_checked` | `operand_bindings`・`operand_consts` |
| `check_declared_operands` | `lens` |

`dispatch_arg_list_tests` の試験（device に触らない。拒否は文の全文で照らす）。

| 試験 | 入力 |
| ---- | ---- |
| `thirty_one_bindings_covering_every_slot_pass` | 束縛 31 件（番号 0〜30） |
| `constant_slot_thirty_passes_and_thirty_one_is_rejected` | 定数の番号 30 と 31 |
| `a_repeated_slot_thirty_is_rejected` | 束縛どうし・定数どうしの番号 30 の重なり |
| `a_layout_slot_above_the_maximum_is_reported_as_not_provided` | 配置の番号 31・32・63・64・`u32::MAX` |
| `thirty_three_bindings_are_checked_in_order` | 束縛 33 件（番号の上限、番号の重なり） |
| `a_repeated_threadgroup_memory_index_thirty_is_rejected` | 共有メモリの index 30 の重なり |
| `arg_list_keeps_the_items_and_uses_the_heap_only_above_32` | 0・1・32・33・70 件 |
| `declared_operands_look_up_each_position_once_at_32_and_33_bindings` | 束縛 32 件と 33 件の宣言の照らし |
| `declared_operands_return_the_error_of_the_33rd_lookup` | 33 件目の容量の取得だけが失敗 |

束縛の番号 30・31 と束縛・定数の重なりは `slot_limit_duplicates_and_layout_mismatch_are_rejected`、共有メモリの index 30・31 と 0 の重なりは `threadgroup_memory_index_alignment_duplicates_and_total_are_checked` が確かめる。

確かめるコマンド: `cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::`

## 投入で記録を写さない（TASK-67 の 3/5）

`commit_records` は、記録を区切りへ 1 回だけ分け、`touched_resolve_keys` と `commit_records_inner` へ借用で渡す。
投入 1 回（待ち直しが無いとき）の、記録の全部の写しの回数は 2 → 0。`DispatchRecord`・`TransferRecord`・`EncoderRecord`・`RecordSegment` は `Clone` を持たないので、写すコードはコンパイルできない。

- `commit_records_inner` が記録の中身を取り出すのは、前の投入の解決が残っているか（`has_unsettled_resolves`）の判定の後。待ち直すときの記録は手つかず
- `commit_records` は、1 回の試みごとに `objc2::rc::autoreleasepool` で包む

所在は `grep -n 'fn commit_records\|fn touched_resolve_keys\|autoreleasepool' crates/contract/src/backend_metal.rs` で確かめる。

`imp::device_tests::dispatch` の試験（`#[ignore]` 付き。device の要る試験は流していない）。`commit_records_inner` を 2 回呼んで確かめる。タイムスタンプの組が非対応の device では何もせずに戻る。

| 試験 | 入力と期待 |
| ---- | ---------- |
| `a_retried_submission_encodes_every_record_once` | 前の投入の解決が残る間の 1 回目は待ち直しになり、通し番号と記録は変わらない。解決を済ませた後の 2 回目は記録が空になり、通し番号が 1 進む。束縛したバッファの各要素は元の値 + 2、コピー先は元の値 + 1 |

行頭の `#[ignore` の件数（`crates/contract/src/backend_metal.rs`）は 349 → 350。数えたコマンド: `grep -cE '^\s*#\[ignore' crates/contract/src/backend_metal.rs`

## 番号で引く表のハッシュ（TASK-67 の 4/5）

非公開の `IdHasher` を使う `IdMap<V>` は `Buffers`・`Pipelines` の `map` と `OpenEncoders` の `ids` だけ（`grep -nE 'IdHasher|IdMap' crates/contract/src/backend_metal.rs`）。

表を順に回す・まとめて捨てる所。並びに依る処理は無い。

- `discard_all`・最後の `Arc` の破棄（`ids`）: 記録は `Drop` を持たない
- `MetalDevice` の破棄（2 つの `map`）: 参照を手放すだけ
- 試験 `mismatched_slots_still_create_and_the_layout_copy_is_stored` の `values().next()`: 項目は 1 件

`id_map_tests` の試験（device に触らない。確かめるコマンドは 2/5 の節と同じ）。

- `different_ids_find_their_own_entries`: 0・1・2・`u32::MAX` の前後・`u64::MAX`、無い番号
- `a_removed_id_is_not_found_and_the_others_remain`: `remove` と `remove_issued`（世代違いを含む）
- `a_hundred_thousand_consecutive_ids_are_all_found`: 連続 100,000 件
- `the_byte_input_takes_any_length`: 長さ 0・1・7・8・9・64

行頭の `#[ignore` の件数は 350 のまま。

## 完了の条件の確かめ（TASK-67 の 5/5）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-67。ポインタのみ）。

時点のコミット: `64b00862`（実行環境は GPU なしの Linux x86_64）

| 段 | Issue | PR | squash |
| -- | ----- | -- | ------ |
| 1/5 | #3420 | #22797 | `4932e0a7` |
| 2/5 | #3421 | #22844 | `921b6464` |
| 3/5 | #3422 | #22857 | `dad626e0` |
| 4/5 | #3423 | #22876 | `64b00862` |
| 5/5 | #3424 | 本頁 | - |

変わる数（束縛が n 件、n は 1 以上）。所在は `crates/contract/src/backend_metal.rs` で、錠の回数はコードから読める値。

| 数えるもの | 前 → 後 | 所在と確かめ方 |
| ---------- | ------- | -------------- |
| `dispatch_ex` 1 回のバッファの表の錠 | 2n → 1 | `dispatch_ex` の本体の `lock_buffers()` は 1 か所。`with_buffer` は錠を取らない。`sed -n '/^        fn dispatch_ex(/,/^        }$/p' <ファイル> \| grep -c 'lock_buffers()'` が 1 |
| `dispatch_checked` 1 回のバッファの表の錠（宣言の照らしが通るとき） | 3n → 2 | 本体の 1 か所と、錠を放した後に呼ぶ `dispatch_ex` の 1 回。上と同じ形で `fn dispatch_checked(` を数えて 1 |
| 投入 1 回（待ち直しが無いとき）の、記録の全部の写し | 2 → 0 | `commit_records` は `touched_resolve_keys` と `commit_records_inner` へ借用で渡す。`DispatchRecord`・`TransferRecord`・`EncoderRecord`・`RecordSegment` の derive に `Clone` が無い（`grep -B1 -E '^(struct\|enum) (DispatchRecord\|TransferRecord\|EncoderRecord\|RecordSegment)\b' <ファイル>`） |
| `dispatch_ex` 1 回の `slots` の写し | 1 → 0 | `dispatch_ex` の `Arc::clone(layout)` |
| 引数の照らしの使い捨ての列（32 件まで） | 照らしごと → 0 | `check_dispatch_args` は `u32` のビットで持ち、本体に `HashSet` が無い。`dispatch_ex`・`dispatch_checked`・`check_declared_operands` は `ArgList`（`grep -nE 'ArgList::(new\|from_items)' <ファイル>`） |

錠の回数を照らす試験 `each_record_takes_the_buffer_table_lock_a_fixed_number_of_times` は `#[ignore]` 付きの device の試験で、流していない。

| # | 確かめ | コマンド | 結果 |
| - | ------ | -------- | ---- |
| 1 | device に触らない試験 | `cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::` | 455 passed; 0 failed、終了コード 0。内訳に `dispatch_arg_list_tests` 9 本・`id_map_tests` 4 本・`precheck_tests` 132 本・`dispatch_checked_tests` 21 本・`dispatch_check_tests` 4 本 |
| 2 | unsafe の個数と記録の操作の範囲 | `cargo test -p fandhe-silicon-contract --features backend-metal --test backend_metal_unsafe_count --test backend_metal_no_recording` | 1 passed と 24 passed、終了コード 0。期待の値はブロック 28・`unsafe fn` 3 |
| 3 | 段ごとの unsafe の増減 | squash ごとに `git show -U0 --format= <sha> -- crates` の追加・削除の行の `unsafe` を数える | 4 つとも 0 行 |
| 4 | 段ごとの変更ファイル | squash ごとに `git show --stat --format= <sha>` | 4 つとも `backend_metal.rs` と `metal-dispatch-record.md` の 2 ファイル |
| 5 | 依存 | `make deps-check` | 終了コード 0 |
| 6 | aarch64-apple-darwin の clippy | `make darwin-clippy` | 終了コード 0 |
| 7 | device の要る試験の宣言 | `grep -cE '^\s*#\[ignore' crates/contract/src/backend_metal.rs` | 350。流していない |
| 8 | CI | `gh run view 51138921893 --json conclusion,headSha,event,status`（4/5 のマージの後の main の push の run） | conclusion `success`、headSha `64b008629b4382b6d9ca722c502a57c95ec76d1f` |

(1) の出力（`running` と `test result:` の行。件数の部分まで）。

```text
running 455 tests
test result: ok. 455 passed; 0 failed; 0 ignored; 0 measured; 18 filtered out
```

(2) の出力（同じ形）。

```text
running 24 tests
test result: ok. 24 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```
