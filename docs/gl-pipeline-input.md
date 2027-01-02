# GL の背後実装が受けるパイプラインの入力の種類（TASK-2656）

`backend-gl` の、作る操作に渡る入力の種類を照らすところ。仕様の要点と理由は private spec 側の記録に従う（ポインタのみ）。

## 所在と動き

`crates/contract/src/backend_gl/pipeline_input.rs` にある（TASK-2656 のポインタ）。`#![forbid(unsafe_code)]` で、GL を呼ばず、物を作らない。GL の公開の作る操作は、まだこの子を呼ばない。呼ぶのは下の計算のシェーダーの変換と、計算のパイプラインを作る内側の関数。

| 事実 | 確かめ方（試験） |
| ---- | ---------------- |
| `Wgsl` は、ソースと入口の名前を借りたまま返す | `wgsl_is_accepted_as_borrowed_text` |
| MSL の 4 種類・`SpirV`・`Dxil`・`Metallib`・CUDA C の 2 種類・`Ptx` は、種類の名前を載せた `ArtifactRejected`（`kind` は `unsupported-input`） | `artifacts_of_other_kinds_are_rejected_by_name` |
| `WgslWithOptions` は、呼んだ操作の名前を載せた `Unsupported`。知らない種類も同じ扱いで、こちらは試験が無い | `wgsl_with_runtime_check_options_is_unsupported_under_the_calling_operation` |

## 計算のシェーダーの変換とコンパイル

`crates/contract/src/backend_gl/device/compute_shaders.rs` にある（TASK-2657 のポインタ）。`#![forbid(unsafe_code)]`。
呼ぶのは下の「計算のパイプラインを作る内側の関数」と試験。この module はプログラムをリンクしない。
`translate_compute` は GL を呼ばず、入力の種類の照らし、WGSL の検証、[GLSL への変換](wgsl-glsl.md) の順に進む。`override` に与える定数を受け、束縛するバッファを `TranslatedBuffer` の一覧で返す。
`compile_compute_shader` は変換したソースを計算のシェーダーとしてコンパイルする。`in_compile_turn` が取った順番の中で呼び、返したシェーダーは呼び手が同じ順番の中で消す。

| 事実 | 確かめ方（試験。`backend_gl::device::compute_shaders::tests`） |
| ---- | ---- |
| `#version` と番号は、context の種類と版に従う | `the_translation_follows_the_version_and_kind_of_the_context` |
| 検証の失敗は `kind: "wgsl"`、変換の失敗は `"wgsl-translate"`、ほかの言語の入力は `"unsupported-input"` の `ArtifactRejected` | `a_translation_failure_names_its_kind` |
| 与えた定数は、`@workgroup_size` と本体に反映される | `an_override_value_reaches_the_workgroup_size_and_the_body` |
| 宣言に無い名前の定数は `kind: "wgsl"` の `ArtifactRejected` | `a_constant_with_an_unknown_key_is_rejected` |
| バッファの一覧は、`@binding`・ブロック名・長さの変数名・最小の大きさ・整列を持つ | `the_buffer_table_names_each_field` |
| 計算の段のシェーダーに変換したソースを渡し、成功したら記録を読まずに返す | `a_compiled_shader_is_returned_without_reading_its_log` |
| 返したシェーダーは、同じ順番の中で 1 枚だけでリンクして消せる | `a_compiled_shader_is_linked_alone_and_deleted_in_the_same_turn` |
| ロストした device は、順番を待たずに `DeviceLost` を返し、GL と EGL を呼ばない | `a_lost_device_answers_without_waiting_for_the_turn` |
| 前から溜まっていたエラーは、コンパイルの失敗にしない | `an_earlier_error_is_kept_and_not_charged_to_the_compile` |
| 失敗は `kind: "glsl"` の `ArtifactRejected` で、段の名前と記録を載せ、シェーダーを消す。device は使い続けられる | `a_compile_failure_carries_the_log_and_deletes_the_shader` |
| 記録は上限と最初の NUL で切り、UTF-8 でないバイトは置き換える。空になれば `(no log)` にする | `a_broken_log_from_the_driver_is_cut_replaced_or_named_absent` |
| コンパイルの後に GL のエラーがあれば、ソースの拒否にしない。context のロストは device のロストにする | `an_error_after_compiling_is_not_reported_as_a_rejected_source` |
| シェーダーの名前が 0 ならコンパイルしない。エラーが読めないか、続けられないエラーなら device のロストにし、ロストの後は GL を呼ばない | `a_shader_that_is_not_created_is_not_compiled` |
| 名前が 0 でも、続けられるエラー（`GL_INVALID_ENUM` など）なら `BackendFailure` で、ロストにしない | `a_shader_not_created_for_a_continuable_error_leaves_the_device_usable` |

記録は `glGetShaderInfoLog` で読み、`MESSAGE_BODY_LIMIT` バイトまでにする（`backend_gl::gl::tests` の `the_driver_info_log_is_read_up_to_the_reported_length`・`a_log_is_bounded_and_keeps_to_character_boundaries`）。

試験は、検証が読む計算の上限を答える能力を `translate_compute` に渡す。
試験は模擬の口と関数だけを使い、本物の GL ではコンパイルしていない。

## 計算のパイプラインを作る内側の関数

`crates/contract/src/backend_gl/device/compute_pipelines.rs` にある（TASK-2664 のポインタ）。`#![forbid(unsafe_code)]`。
`create_compute_pipeline` は、能力の照らし、変換、コンパイル、リンク、組ごとの共有（TASK-2661 のポインタ）の順に進み、`PipelineHandle` を返す。引く `compute_pipeline` と、外す `release_compute_pipeline` がある。
storage block の番号は、配置の slot から `storage_numbers` が決める（[gl-binding-slots](gl-binding-slots.md)）。GLES ではソースに書き、デスクトップではプログラムを作るときに、リンクの後で block ごとに設定する（TASK-2659 のポインタ）。
プログラムを得た後、バッファごとに長さの uniform の位置を取り、番号と一緒にパイプラインに持つ。
作る・外すを呼ぶのは試験だけで、GL の device は `ComputeOps` を実装しない。能力と計算の上限は引数で受ける。

| 事実 | 確かめ方（試験。`backend_gl::device::compute_pipelines::tests`） |
| ---- | ---- |
| コンパイル、リンク、シェーダーの削除、長さの位置の取得の順に呼び、表に 1 件入れる | `a_pipeline_is_compiled_linked_and_kept_in_the_table` |
| 同じ組はプログラムを共有してハンドルは別になり、最後に外したときだけプログラムを消す | `the_same_request_shares_one_program_until_the_last_release` |
| 定数の値・入口・slot の並びのどれかが違えば、別のプログラムになる | `a_request_that_differs_gets_its_own_program` |
| 計算の対応が `Unsupported` か `S0` の能力と、GL の device 自身を渡すと、GL を呼ばずに `Unsupported` | `a_device_without_compute_is_refused_without_a_gl_call` |
| 版が 300 の GLSL、ほかの言語の入力、壊れた WGSL、`var<workgroup>`、上限を超える `@workgroup_size`、上限に答えない能力は、GL を呼ばずに失敗 | `an_input_that_cannot_be_translated_is_refused_without_a_gl_call` |
| コンパイルの失敗は `kind: "glsl"` で、プログラムを作らず、シェーダーを消し、同じ組を作り直せる | `a_compile_failure_leaves_nothing_behind` |
| リンクの失敗は `kind: "compute-pipeline"` で記録を上限まで載せ（空なら `(no log)`）、シェーダーとプログラムを消し、同じ組を作り直せる | `a_link_failure_carries_the_log_and_leaves_nothing_behind` |
| リンクの後に GL のエラーがあれば、成否にかかわらずソースの拒否にしない。context のロストは device のロストにする | `an_error_after_linking_is_not_reported_as_a_rejected_source` |
| プログラムの名前が 0 でも、シェーダーを消す | `a_program_that_is_not_created_still_deletes_the_shader` |
| 前から溜まっていたエラーは、作る失敗にしない | `an_earlier_error_is_kept_and_not_charged_to_the_creation` |
| 別の device のハンドルは `DeviceMismatch`、外した後のハンドルは `InvalidArgument` | `a_handle_that_is_not_in_the_table_is_refused` |
| 識別子が尽きたら、GL を呼ばずに `BackendFailure` | `an_exhausted_id_space_fails_without_a_gl_call` |
| ロストした device は、順番を待たずに `DeviceLost` | `a_lost_device_answers_without_waiting_for_the_turn` |
| 複数のスレッドから同じ組を作ってもプログラムは 1 つで、device を落とすと 1 回だけ消す | `concurrent_creations_share_one_program_and_drop_deletes_it_once` |
| デスクトップでは、`@binding` の昇順の番号を block ごとに設定する | `a_desktop_context_sets_the_block_numbers_in_slot_order` |
| GLES では番号をソースに書き、block の問合せも設定も呼ばない | `a_gles_context_writes_the_numbers_in_the_source_and_does_not_set_them` |
| 使われていない block は飛ばす | `a_block_the_program_does_not_use_is_skipped` |
| GL が -1 を返した長さの位置は `None`、0 は `Some(0)` | `a_length_that_is_not_used_has_no_location` |
| 番号の設定の後に GL のエラーがあれば、プログラムを消し、表に入れない。context のロストは device のロストにする | `an_error_after_setting_the_numbers_leaves_nothing_behind` |
| 共有したプログラムには、番号を設定し直さない | `a_shared_program_does_not_set_the_numbers_again` |
| 番号を引く・設定する関数の無い context では、無い関数の名前を載せた `BackendFailure` にし、プログラムを残さない | `a_context_without_the_block_functions_fails_and_keeps_no_program` |
| 位置の取得の後に GL のエラーがあれば失敗にする。新しく作ったプログラムは消す | `an_error_after_reading_a_location_deletes_a_new_program` |
| 位置の取得の後の失敗は、共有中のプログラムの使う数を戻し、先のパイプラインを残す | `an_error_after_reading_a_location_returns_the_use_of_a_shared_program` |
| GL に渡せない名前と、番号の無い `@binding` は `BackendFailure` | `a_name_or_a_number_that_cannot_be_used_is_refused` |

試験は模擬の GL を使い、本物の GL ではコンパイルもリンクもしていない。

## 直接の dispatch を記録して実行する内側の関数

`crates/contract/src/backend_gl/device/compute_dispatch.rs` にある（TASK-2665 のポインタ）。
`record_compute_dispatch` を呼ぶのは試験だけで、公開の `dispatch_ex` は `Unsupported` のまま。`glBindBufferRange` に渡す前の範囲と整列の照らしは `compute_ranges.rs`、実行は投入の中の `run_dispatch`。

| 事実 | 確かめ方（試験。`backend_gl::device::compute_dispatch::tests`） |
| ---- | ---- |
| `GL_SHADER_STORAGE_BARRIER_BIT` の barrier、プログラム、番号ごとの束縛と長さ、エラーの読み、dispatch、プログラムを外す、の順に呼び、束縛した全部のバッファの barrier が続く。使わない slot は束縛しない | `a_dispatch_binds_dispatches_and_places_a_barrier_in_order` |
| 使ったこと、dispatch、barrier の順に記録し、512 バイトのバッファを offset 256 と 0 で束縛した長さは 256 と 512 | `a_dispatch_records_the_uses_then_the_dispatch_then_the_barriers` |
| 次の dispatch とコピーの前に barrier が入り、後の投入で読み戻せる | `a_barrier_comes_before_the_next_dispatch_copy_and_readback` |
| 整列の合わない位置と、最小の大きさに満たない範囲は、何も記録しない | `a_small_or_misaligned_range_records_nothing` |
| 次元のどれかが 0 で時刻の書き込みの指定が無ければ、照らした後、GL を呼ばず何も記録しない | `a_zero_dimension_is_checked_and_records_nothing` |
| 別の device の物、解放したバッファ、storage でない用途、GL の buffer の無いバッファ、slot の過不足、`threads` の違い、`memory`、`constants` は断る | `each_record_check_refuses_without_a_command` |
| プログラム・束縛・長さの設定の後にエラーがあれば dispatch せず、投入の失敗にする | `a_failed_binding_or_length_stops_the_dispatch_and_fails_the_submission` |
| そのエラーがメモリ不足なら、投入は `DeviceLost` で、後の dispatch も呼ばない | `a_fatal_error_while_binding_loses_the_device_without_a_dispatch` |
| 前から溜まっていたエラーがあっても dispatch し、投入の失敗にする | `an_earlier_error_does_not_stop_the_dispatch` |
| `u32::MAX` の次元もそのまま GL に渡し、dispatch の後の GL のエラーは投入の失敗に載る | `a_count_over_the_limit_is_passed_to_gl_and_its_error_fails_the_submission` |
| 投入の前に解放したバッファは投入を断り、解放したパイプラインは dispatch せず投入の失敗にする | `a_buffer_released_before_the_submission_refuses_it`・`a_pipeline_released_before_the_submission_is_not_dispatched` |
| 投入の後に解放したバッファは、完了まで消さない | `a_buffer_released_after_the_submission_is_kept_until_it_completes` |
| storage のバッファは対応付けできず、台帳が対応付け中なら投入を断る | `a_storage_buffer_is_never_mapped_and_a_mapping_in_the_ledger_refuses_the_submission` |
| `dispatch_ex` は断る | `the_public_dispatch_is_still_refused` |
| 時刻の書き込みは、開始を dispatch の前、終了を barrier の後に記録して送る。片方だけの指定もできる | `timestamps_are_written_before_the_dispatch_and_after_the_barriers` |
| 時刻でない組、添字が無い・同じ・個数以上、解放した組は `InvalidArgument`、ほかの device の組は `DeviceMismatch`。GL を呼ばず何も記録しない | `refused_timestamp_writes_record_nothing` |
| 次元のどれかが 0 で時刻の書き込みの指定があれば、時刻の書き込みだけを記録して送る | `a_zero_dimension_writes_only_the_timestamps` |
| 名前を付けた記録先の debug の組は、時刻の書き込みと dispatch を囲む | `a_debug_group_of_the_label_surrounds_the_timestamps_and_the_dispatch` |
| 範囲が block の最小の大きさと同じ束縛でも dispatch する | `a_range_of_exactly_the_minimum_size_is_dispatched` |
| `glQueryCounter` の無い context では、時刻を書く dispatch の投入は `Unsupported` | `a_timed_dispatch_is_refused_at_the_submission_without_query_counter` |
| 実行は束縛の前に、範囲がパイプラインの宣言と 1 対 1 で、最小の大きさ以上、今のバッファの長さの内であることを照らし、外れれば束縛も dispatch もせず投入の失敗にする | `ranges_that_do_not_fit_the_pipeline_or_the_buffers_are_not_dispatched` |
| パイプラインを作った context でない印では、GL を呼ばない | `a_mark_of_another_context_calls_no_gl_function` |

barrier の旗は `declared_buffer_uses` の値から決まる（`backend_gl::transition::tests` の `declared_usages_become_the_bits_of_every_later_use`）。
試験は模擬の GL を使い、本物の GL では dispatch していない。

## 間接の dispatch を記録して実行する内側の関数

記録は `compute_dispatch.rs` の `record_compute_dispatch_indirect`、引数のバッファの照らしと数を照らすシェーダーは `crates/contract/src/backend_gl/device/indirect_dispatch.rs` にある（TASK-2665 のポインタ）。呼ぶのは試験だけで、公開の `dispatch_indirect_ex` は `UnsupportedExtensionDefault` のまま。

- 投入の中で、組み込みの計算のシェーダーが 3 つの数を基盤の 12 バイトのバッファへ写し、どれかが次元ごとの上限（`GL_MAX_COMPUTE_WORK_GROUP_COUNT`）を超えたら 3 つとも 0 にする。`glDispatchComputeIndirect` はそのバッファからだけ読む（呼び出しの条件は `gl.rs` の `dispatch_compute_indirect` の `# Safety`）
- 照らしのプログラムは、最初の間接の記録で、記録の照らしがすべて通った後に作り、device が落ちるときに消す。作れなければ何も記録せず、次の記録で作り直す
- 基盤のバッファは dispatch ごとに作り、同じ投入の中で消す
- 直接も間接も、利用者の物に触る最初の dispatch（間接では照らし）の前に `GL_SHADER_STORAGE_BARRIER_BIT` を送り、前の shader の書きや API の読みと、後の storage のアクセスに順を付ける
- 引数のバッファは利用者の storage にも束縛できるので、利用者の dispatch の前に `GL_SHADER_STORAGE_BARRIER_BIT` も送り、照らしの読みの後に storage への代入が来る順にする

| 事実 | 確かめ方（試験。`backend_gl::device::compute_dispatch::tests::indirect`） |
| --- | --- |
| 照らしのシェーダーを走らせてから利用者のプログラムを束縛し、`GL_COMMAND_BARRIER_BIT` と `GL_SHADER_STORAGE_BARRIER_BIT` の後に基盤のバッファから dispatch して消す。引数の範囲は 256 の整列に切り下げて束縛する | `an_indirect_dispatch_checks_the_counts_then_dispatches_from_the_copy` |
| 使ったこと（引数のバッファを含む）、dispatch、束縛の barrier の順に記録する | `an_indirect_dispatch_records_the_uses_the_dispatch_and_the_barriers_of_the_bindings` |
| 1 回の投入の 2 つの間接の dispatch は、照らしのプログラムを 1 つ使い、基盤のバッファを別に持つ | `two_indirect_dispatches_use_one_check_program_and_separate_copies` |
| 引数のバッファが CPU 側のメモリなら `Unsupported`、別の device は `DeviceMismatch`、解放済み・用途に `INDIRECT` が無い・開始位置が 4 の倍数でないか 12 バイトが収まらないときは `InvalidArgument`。何も記録せず、GL を呼ばない | `each_indirect_record_check_refuses_without_a_command_or_a_gl_call` |
| 間接の実行の能力が無ければ `Unsupported` | `an_indirect_dispatch_needs_the_indirect_execution_capability` |
| 照らしのプログラムのコンパイル・リンク・uniform の位置・上限の引き出しの失敗は、何も記録せず、作った物を消す | `a_failure_to_create_the_check_program_records_nothing_and_is_retried` |
| 基盤のバッファの確保・照らしの束縛・照らしの dispatch・barrier の後のエラーは、利用者の dispatch を呼ばず、基盤のバッファを消して、投入の失敗にする。名前を作れなければ device はロスト | `a_gl_error_on_the_way_skips_the_dispatch_and_deletes_the_copy`・`a_copy_that_cannot_be_created_loses_the_device_without_a_dispatch` |
| 照らしの束縛のエラーは、照らしのプログラムとバッファの表の錠を放してから控える。続けられないものなら、そこで device をロストにする | `an_error_of_the_check_is_handled_after_its_locks_are_released` |
| 順番を取った後に照らしのプログラムが在れば、作らない。作った context と違う印では使わない | `filling_the_check_program_again_creates_nothing`・`the_check_program_is_not_used_on_another_context` |
| 引数のバッファを利用者の storage にも束縛した形でも、2 つの旗の barrier を送ってから間接の dispatch をする | `an_args_buffer_bound_as_storage_gets_both_barrier_bits_before_the_indirect_dispatch` |
| 最初の dispatch の前の barrier の後にエラーがあれば、直接も間接も dispatch しない | `an_error_of_the_barrier_before_the_first_dispatch_stops_every_dispatch` |
| コピーと、コピーした物を書く直接の dispatch の間、および dispatch と引数を読む照らしの間に barrier が入る | `a_barrier_comes_between_a_copy_and_a_dispatch_that_writes_the_copied_buffer`・`a_barrier_comes_between_a_dispatch_and_the_check_that_reads_the_arguments` |
| device が落ちるとき、照らしのプログラムを消す | `dropping_the_device_deletes_the_check_program` |
| 照らしのシェーダーは、GLES とデスクトップで版の行だけが違う | `the_check_shader_differs_only_in_the_version_lines_between_the_context_kinds` |
| 公開の `dispatch_indirect_ex` は断る | `the_public_indirect_dispatch_is_still_refused` |

上限を超える数で何も走らないことは、シェーダーが走らない模擬の GL では確かめられない。本物の EGL と GL を開く `backend_gl::device::indirect_dispatch::tests::counts_over_the_limit_run_nothing_on_a_real_context`（`#[ignore]`）で確かめる。この試験は CI では流さない。

## 計算の分の確かめ（TASK-2657 の 8/8）

private spec 側の記録に従う（ポインタのみ）。
対象は計算の段で、GLSL への変換は計算の入口点だけを受ける。描画の段のシェーダーの変換とコンパイルは無い。
時点のコミット: `1a0f3b8bea54d73cc875dca50be8a845bf896927`。手元の確かめは、このコミットの作業木で、Linux で流した。
試験は、生成した文字列と模擬の GL を見る。

| 段 | PR | squash |
| -- | -- | ------ |
| 2/8 | #23467 | `d730750d` |
| 3/8 | #23478 | `6aca9e30` |
| 4/8 | #23551 | `1a0f3b8b` |
| 5/8 | #23488 | `4a7a1fd4` |
| 6/8 | #23492 | `39122126` |

1/8・7/8 の PR は無い。コンパイルの失敗と記録の試験は 4/8 に入れた。

下の表の「変換」は `crates/core/src/wgsl/glsl_tests.rs`、「GL」は `crates/contract/src/backend_gl/` の試験。

| 確かめる項目 | 試験 |
| ------------ | ---- |
| 受ける版ごとに `#version` の行（ES は `es` と `precision` の行）が変わり、`main` の本文は同じ。下限より下の版は固定の句で断る。GL の側は context の種類と版を渡す | 変換の `every_accepted_version_writes_its_own_head_over_the_same_body`・`a_version_below_the_floor_is_refused_before_the_numbers`、GL の `the_translation_follows_the_version_and_kind_of_the_context` |
| 試験の入力の実行時の添字の読み書きが、条件の中にある（出力の文字列を試験の照らしで読む） | 変換の `every_run_time_index_is_guarded`・`run_time_accesses_in_control_flow_are_guarded` |
| 出力から読んだ境目で計算すると、触る終わりは、試験の表の長さと、固定の大きさの場所の最小の大きさを超えない | 変換の `run_time_lengths_stay_inside_the_bound_range`・`fixed_places_stay_inside_the_minimum_size` |
| 出力の条件・個数・間隔を書き換えると、試験の照らしが拒むか、計算した終わりが範囲を超える | 変換の `the_guard_check_rejects_a_missing_condition`・`the_guard_check_rejects_one_of_two_successive_conditions`・`the_edge_check_sees_a_wrong_count` |
| 試験の入力の繰り返しに、2 語の数えの上限の形が入る。形を崩した出力は、試験の照らしが拒む | 変換の `every_loop_is_bounded_by_two_words`・`the_loop_check_rejects_a_broken_bound` |
| 試験の挙げる版・番号・宣言・入力・文・式・型・代入の先は、固定の英語の句で断る | 変換の `versions_numbers_and_words_are_refused_with_fixed_phrases`・`unsupported_module_variables_are_refused`・`unsupported_inputs_statements_expressions_types_and_targets_are_refused` |
| 試験の入力の出力に、試験が挙げる、ほかの言語の語と入力の名前が無い | 変換の `no_word_of_the_other_languages_or_of_the_input_is_written` |
| コンパイルの失敗は、段の名前とドライバーの記録を持つ `ArtifactRejected` | GL の `a_compile_failure_carries_the_log_and_deletes_the_shader` |
| 記録は、長さが負・上限を超える場合、UTF-8 でないバイト、NUL があっても、上限の中の文字列になる | GL の `a_broken_log_from_the_driver_is_cut_replaced_or_named_absent`・`a_log_is_bounded_and_keeps_to_character_boundaries`・`the_driver_info_log_is_read_up_to_the_reported_length` |

出力 (1):

```text
$ cargo test -p fandhe-silicon-core --features wgsl --lib wgsl::glsl 2>&1 | grep '^test result'
test result: ok. 41 passed; 0 failed; 0 ignored; 0 measured; 1311 filtered out; finished in 0.21s
```

出力 (2):

```text
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib -- compute_shaders:: the_driver_info_log_is_read a_log_is_bounded each_field_holds 2>&1 | grep '^test result'
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 838 filtered out; finished in 0.01s
```

確かめていないこと:

- 変換の出力は、本物の GL ではまだコンパイルしていない。リンクもしていない（計算のシェーダーをプログラムにするコードは無い）
- パイプラインを作る操作につないだ動き。`translate_compute`・`compile_compute_shader` を呼ぶのは試験だけ
- 束縛した範囲が宣言の最小の大きさに満たないとき・位置の整列が合わないときに断ること。変換は大きさと整列を返すが、`backend_gl` にこの値を読むコードは無い
- GL の device 自身の能力を渡した変換。device は計算の上限の値の問合せを上書きしていない。試験は、上限を答える能力を渡す

## 完了の条件の確かめ（TASK-2656 の 4/4）

private spec 側の記録に従う（ポインタのみ）。
時点のコミット: `d46de9fba6e6439ddf485e9e46709d109a60e424`。手元の確かめは、このコミットの作業木で、Linux で流した。

| 段 | PR | squash |
| -- | -- | ------ |
| 2/4 | #23432 | `bef41842` |

1/4・3/4 の PR は無い。3/4 の試験は 2/4 に入れた。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 段の squash が時点のコミットにある | 出力 (1) | 終了コードは 0 |
| (2) | 試験 | 出力 (2) の 3 つの feature の組 | どれも 0 failed |
| (3) | この頁の表の試験 | 「所在と動き」の表の試験の名前を、出力 (2) の 1 つ目の出力と照らす | 3 個がすべて出力にあり、ok |
| (4) | 依存と CI の設定 | squash の親との差と、時点のコミットの `make deps-check`（出力 (3)） | 差は無く、終了コード 0 |
| (5) | unsafe | squash の親との差の `unsafe` を含む行（出力 (4)） | 足した行も消した行も 0 |
| (6) | 呼ぶ所と、利用者のビルドから届かないこと | 出力 (5) と、出力 (2) の `build_backends::tests::gl_is_never_enabled` | 子の外で呼ぶ所は無い（`git grep` の終了コード 1）。試験は ok |
| (7) | CI | 時点のコミットの main の push の run（出力 (6)） | success |

出力 (1):

```text
$ for c in bef41842; do git merge-base --is-ancestor $c d46de9fb; echo "$c exit=$?"; done
bef41842 exit=0
```

出力 (2)（`running` と `test result:` の行。`finished in` から後は省く）:

```text
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib --test backend_gl_unsafe_count --test common_unsafe_count_samples
running 589 tests
test result: ok. 589 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
running 16 tests
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl,graphics,native-blocking-wait,sync-request,test-support --lib
running 687 tests
test result: ok. 687 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl,api-validation --lib
running 591 tests
test result: ok. 591 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

出力 (3):

```text
$ for c in bef41842; do echo "== $c"; git diff --stat $c^ $c -- Cargo.lock deps-approved.toml Cargo.toml '*/Cargo.toml' .github; done
== bef41842
$ make deps-check > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (4):

```text
$ for c in bef41842; do echo "$c +$(git diff -U0 $c^ $c -- crates | grep '^+' | grep -v -e '^+++ ' -e 'forbid(unsafe_code)' | grep -c unsafe) -$(git diff -U0 $c^ $c -- crates | grep '^-' | grep -v -e '^--- ' -e 'forbid(unsafe_code)' | grep -c unsafe)"; done
bef41842 +0 -0
```

出力 (5):

```text
$ git grep -n 'accept_pipeline_input(' d46de9fb -- crates ':!crates/contract/src/backend_gl/pipeline_input.rs'; echo "exit=$?"
exit=1
```

出力 (6):

```text
$ gh run view 52453952473 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
d46de9fba6e6439ddf485e9e46709d109a60e424
make verify (fmt + clippy + test): success
make deny (cargo-deny): success
make verify + build-profiles (macos-latest): success
```

MetalLib と HLSL に当たる種類は `PipelineInput` に無いので、試験も無い。本物の GL の context での結果は、この頁に無い。

## 関連

- [gl-backend-skeleton](gl-backend-skeleton.md)
