# パイプラインの中身の差し替えの試験と確かめ方（TASK-1771・TASK-1772・TASK-1773・TASK-1774）

差し替えの口の所在・背後実装の返し・差し替えの順・成果物の台帳は [pipeline-replace.md](pipeline-replace.md)。

## 代役の試験

`crates/core/tests/pipeline_replace/main.rs` の代役は、`StubDevice` を包んで台帳を 1 つの錠の中に置く。
投入は試験が `Control::complete` を呼ぶまで `Pending` で、そのときに引けた成果物の値が残る。

| 試験 | assert する値 |
| ---- | ------------- |
| `a_dispatch_after_the_replacement_runs_the_new_input` | `replace_pipeline`・`replace_pipeline_checked` の後に走った値と、別に作ったパイプラインの値 |
| `a_replacement_does_not_change_the_handle` | `__backend_id`・`__backend_device_id`・`__backend_requirements` の値 |
| `a_submission_in_flight_finishes_with_the_old_artifact` | 走った値と、`poll_ex` の前後の数・破棄の控え |
| `a_dispatch_recorded_before_the_replacement_runs_the_old_artifact` | `submit` の前に置き換えたときの、走った値と数 |
| `one_encoder_runs_each_dispatch_with_the_artifact_of_its_time` | 2 つの dispatch が走った値の並び |
| `each_generation_waits_only_for_its_own_submission` | 3 通りの完了の並びで、1 件ごとの数と破棄した値 |
| `a_discarded_encoder_lets_go_without_a_submission` | 記録先の `Drop` の直後と、次の `replace_pipeline` の後の数 |
| `an_unused_artifact_is_released_inside_the_replacement` | 投入の無い 3 回の置き換えの、数と破棄の件数 |
| `a_submission_without_a_confirmed_completion_keeps_the_old_artifact` | `Unknown`・`RuntimeError`・`Lost` の投入の後に別の投入が完了したときの、数と破棄の控え |
| `a_submission_that_fails_midway_keeps_the_old_artifact_until_the_device_is_dropped` | 台帳の `submit` の後に失敗した投入の、次の置き換え・回収・後の投入の完了の後の数と破棄の控え |
| `a_lost_device_keeps_the_artifacts_of_its_submissions` | ロストの後の数と、device の `Drop` の後の破棄の件数 |
| `a_failed_replacement_returns_the_creation_error_and_changes_nothing` | 2 種類の拒まれる入力の `Err` と `create_pipeline` の `Err`、その後に走った値 |
| `the_diagnostics_of_a_rejected_input_are_read_with_the_same_input_and_layout` | `compile_diagnostics` が返す `Error` の件数 |
| `a_checked_replacement_is_checked_against_the_layout_of_the_creation` | 件数の合わない宣言の `Err` と `create_pipeline_checked` の `Err` |
| `a_forged_or_foreign_handle_is_refused_and_changes_nothing` | `InvalidArgument`・`DeviceMismatch`・`DeviceLost` の分かれ方 |
| `a_device_lost_while_building_keeps_the_table` | `DeviceLost` と、破棄の件数 |
| `every_released_artifact_is_dropped_under_the_ledger_lock` | 成果物の `Drop` の中で `try_lock` が取れないこと（`replace_pipeline`・`poll_ex`・`submit` の中の取り出しと `drain`） |
| `replacements_on_another_thread_never_take_an_artifact_in_use` | 別のスレッドが置き換え続ける間に、記録・投入・完了を繰り返して走った値（wasm32 では外す） |

## ほかの試験

| 試験 | 中身 |
| ---- | ---- |
| `crates/core/src/execution/pipeline_artifacts.rs` の単体試験 | 台帳の呼び出しの組み合わせと、決まった乱数の列で並べた操作 |
| `crates/core/tests/pipeline_replace_default.rs` | 既定の本体と鍵の名前 |
| `crates/core/tests/scoped_device_forward.rs`・`scoped_device_strict.rs`・`device_trace_ops.rs`・`validation_layer_forward.rs` | 包む型の動き |
| `crates/contract/tests/pipeline_replace_without_support.rs` | 生成の門が閉じた Vulkan の、公開の口から見た断り（device が要るので `#[ignore]`） |
| `crates/contract/tests/backend_metal_pipeline_replace.rs` | Metal の、公開の口から見た作成と差し替え（投入はしない。device が要るので `#[ignore]`） |
| `crates/contract/src/backend_metal/imp/pipeline_replace_device_tests.rs` | 差し替えた中身を Metal で投入した結果（device が要るので `#[ignore]`）。次の節の表 |
| `crates/contract/src/pipeline_artifacts.rs` の単体試験 | 記録・付け替え・回収と、完了と確かめた投入の分だけが外れること。通し番号と結んでいない投入の分が残ること、番号を使い回さないこと、番号が尽きた後の `Err`、渡した成果物の全部が 1 回ずつ返ること |
| `crates/contract/src/backend_metal.rs` の `the_same_pipeline_is_set_again_for_another_artifact` | 番号の違う記録が続いたときの、パイプラインを設定する位置 |
| 同 `only_a_completed_submission_lets_go_of_its_artifacts` | `Submissions` が `RuntimeError` と答えた 2 件の後の数 |
| 同 `an_encoder_that_is_not_submitted_is_handed_to_the_next_collection_once` | `close` と番人が控えた識別子 |
| 同 `a_bundled_kernel_is_not_replaceable` | `check_replaceable` の 2 つの値 |
| 同 `a_submission_takes_over_its_artifacts_before_the_commit`・`a_collection_settles_under_both_locks_and_releases_under_one`・`a_replacement_builds_without_a_lock_and_swaps_without_a_callback` | 付け替えと確定の順・錠の順・通知の前に錠を放すこと・検証の指定の枝（ソースの字句） |
| 同 `dropping_the_device_empties_the_ledger_after_waiting` | `Drop` が待った後に台帳を空にすること（ソースの字句） |
| `crates/contract/src/backend_vulkan/compute.rs` の `mod replacement` | 偽の資源で、1 つの投入に前後の成果物が混ざったときのセット、成果物ごとの上限、破棄の順と回数、投入の答えごとに残る物、表が受け取らなかった物の破棄、正しくない SPIR-V を門が断った時の下位の呼び出しの回数と表 |
| `crates/contract/src/backend_vulkan/pipeline_replace.rs` の `mod tests` | 鍵の答え、`held` の番号と失敗した番号の答え、記録先の控え |
| 同 `mod device_tests` | 書き込む 2 つのカーネルの間の両方の向きの差し替えの出力、差し替えをまたいで同じ記録先に積んだ dispatch の出力、3 世代の外れる順と出力、断りの後の元の中身の出力。門で止めた投入・付け替えの前後の失敗・`held` の投入・捨てた記録先・ロストの後の数（device が要るので `#[ignore]`） |
| `crates/contract/tests/backend_vulkan_pipeline_gate.rs` | 生成の門を作成と差し替えが共に通ること、付け替えと結び付けの位置、錠の順、`Drop` の待つ条件（ソースの字句） |
| `crates/contract/src/backend_cuda/pipeline_table.rs` の `mod id_tests` | 識別子の払い出しと、鍵の違う記録の断り（feature が無いビルドでも流れる） |
| 同 `mod tests` | 偽のモジュールで、投入の終わり方ごとに残る物、記録の照らし直し、読み手の写しがある間は落とさないこと、`unload_idle` の呼ぶ順と、ロスト・context を結べない時に落とさないこと |
| 同 `mod tests` の `an_earlier_record_stays_in_the_context` | 前の操作が残した失敗の記録が、外した後も、context を結べずに終わった後も context に残ること。報告の列に積むのは結べなかった失敗だけ |
| 同 `a_sticky_record_loses_the_device_and_is_not_put_back` | sticky error の記録は、前の記録でも外した時に残った物でも、ロストへ移して戻さず、報告もしないこと |
| 同 `a_failed_unload_is_reported_apart_from_the_earlier_record` | 外した時に残った失敗を 1 回だけ報告して context に残さず、前の記録があればそれだけを戻すこと |
| 同 `a_closed_encoder_lets_go_only_of_what_was_not_handed_over` | 投入せずに閉じた記録先の分は、閉じたと控えた後の回収で手放し、付け替えた後に控えても投入の分は外れないこと |
| 同 `a_refused_replacement_returns_the_contents` | 表に無い識別子の差し替えは、渡した中身をそのまま返し、表も数も変えないこと |
| 同 `dropping_the_table_drops_every_module_once` | 表を落とすと、いまの中身・使用中の古い中身・外す前のモジュールが 1 回ずつ落ちること |
| `crates/contract/src/backend_cuda/pipeline_replace.rs` の `mod tests` | `artifact_state` の答え、`check_replaceable` の 2 つの値、記録先の控え |
| 同 `mod tests` の `only_a_record_that_does_not_lose_the_device_is_kept` | `record_to_keep` が、sticky error でない失敗の記録だけを返すこと |
| `crates/contract/src/backend_cuda/pipeline_replace_device_tests.rs` | CUDA C・PTX・WGSL の間の差し替えの後の出力、差し替えをまたいだ記録の出力、門で止めた投入・3 世代・捨てた記録先の数とモジュールを外す時、引き継いだ共有メモリの宣言（device が要るので `#[ignore]`。中身の出力がどの組でも違うことを見る 1 本だけは device が要らない） |
| `crates/contract/src/backend_cuda/pipeline_replace_failure_device_tests.rs` | 断りの値と、その後の元の中身の出力、ヘッダの探索先、投入と待ちの失敗・ロストの後の数、失敗の記録と報告、別のスレッドの投入・情報の読みとの並行（device が要るので `#[ignore]`） |
| `crates/contract/src/backend_cuda.rs` の `the_replace_key_answers_s2_for_every_capture_and_probe` | 鍵の答え |
| `crates/contract/tests/backend_cuda_work_order_source.rs` | 付け替えと結び付けの位置、差し替えの照らす順と置いた後の返し、回収と差し替えの錠の順、記録と起動が同じ鍵で引くこと、`Drop` が回収を呼ばないこと（ソースの字句） |

## Metal の device の試験

`crates/contract/src/backend_metal/imp/pipeline_replace_device_tests.rs` にある。組むのは、macOS の単体試験のビルドで、
`hot-reload`・`fault-injection`・`native-blocking-wait`・`test-support` がそろうときだけ。`validation` の 2 本には `shader-validation` も要る。

カーネルは各語を 10 倍して決まった数を足すので、続けて走った中身の順が出力の桁に並ぶ。数は `pending_pipeline_release_count` の値。

| 試験 | assert する値 |
| ---- | ------------- |
| `a_replacement_gives_the_output_of_a_pipeline_made_from_the_new_source` | 新しいソースから作ったパイプラインとの出力の一致（`u32` は全部の語、`f32` は `parity` の `compare_f32` と `T1`）。handle の番号・device・要求の列と、前に終わった出力 |
| `a_dispatch_recorded_before_the_replacement_runs_the_old_contents` | 記録の後に差し替えて投入した出力と、別の投入の完了の前後の数 |
| `one_encoder_runs_each_dispatch_with_the_contents_of_its_time` | 1 つの記録先の 3 件が走った順 |
| `unfinished_submissions_keep_every_replaced_generation` | 確定を遅らせた 3 件の投入の、数と出力 |
| `a_submission_stopped_on_the_gpu_finishes_with_the_old_contents` | 門で止めた投入と、その間に別の queue で終わった投入の出力。数は、読んだ後も門の投入が `Pending` の回だけで照らし、その回があったかを標準出力に出す |
| `repeated_replacements_never_change_a_submitted_dispatch` | 1 つのスレッドの繰り返しの、投入ごとの出力と数 |
| `a_dropped_encoder_lets_go_at_the_next_collection`・`a_refused_submission_lets_go_at_the_next_collection` | 投入されなかった記録先の、次の `poll` の前後の数 |
| `a_failed_submission_keeps_the_contents_it_used` | `simulate_runtime_error` で失敗にした投入の後の、差し替えと別の投入の完了を挟んだ数 |
| `a_lost_device_refuses_the_replacement_and_still_collects` | `simulate_device_lost` の後の `DeviceLost` と、投入が終わる前後の数 |
| `a_rejected_source_keeps_the_old_contents` | 作成と同じ `Err` と、その後の出力 |
| `a_replacement_without_the_required_constants_keeps_the_old_contents` | 必須の function constant の全部か一部を渡さない差し替えの `Err` と、そのたびの数と出力。全部を渡した差し替えの後の出力 |
| `chained_submissions_on_two_queues_run_the_contents_of_their_time` | 追加の queue と `after` で連ねた 3 件が走った順 |
| `a_completion_callback_can_replace_the_contents` | `on_complete` の中で呼んだ差し替えの返しと、前後の出力 |
| `a_wgsl_input_replaces_the_contents_and_its_argument_checks` | WGSL と MSL を行き来した 3 件の出力と、`@workgroup_size` と違うスレッド数の記録の返し |
| `the_command_buffers_of_both_queues_retain_their_references` | 2 つの queue の command buffer の `retainedReferences()`。値は 1 行で標準出力にも出す |
| `validation::a_replacement_keeps_the_shader_validation_of_the_creation` | 検証を有効にして作ったパイプラインの、差し替えの後の投入が返す `ValidationFailed`。検証の変数を付けた子プロセス（`validation::child`）で流す |

実行時に受ける GEMM の差し替えは、`crates/contract/src/metal_g9_device_tests.rs` の `device::replace` にある。
macOS で `hot-reload`・`native-blocking-wait`・`test-support` がそろうときだけ組む。ソースの受け取り方は [metal-compile-options](metal-compile-options.md) の `G9` の節と同じで、環境変数が無ければ落ちる。

| 試験 | assert する値 |
| ---- | ------------- |
| `a_gemm_f32_without_its_constants_is_not_replaced`・`a_gemm_f16_without_its_constants_is_not_replaced` | 定数なしの `Msl`・`MslWithOptions` の差し替えの `Err` の種類と、数。差し替えの前・断りの後・定数つきの差し替えの後の 3 回の出力と CPU の参照との比べ（`run_cell`） |

## 確かめ方

```bash
cargo test -p fandhe-silicon-core --all-features --test pipeline_replace --test pipeline_replace_default
cargo test -p fandhe-silicon-core --all-features --lib -- pipeline_artifacts
cargo test -p fandhe-silicon-core --all-features --doc -- replace_pipeline
cargo test -p fandhe-silicon-contract --all-features --lib -- replace artifact
```

device の要る試験は、macOS で次のように流す。

```bash
cargo test -p fandhe-silicon-contract --all-features --lib -- --ignored --nocapture --test-threads=1 pipeline_replace_device_tests
cargo test -p fandhe-silicon-contract --all-features --test backend_metal_pipeline_replace -- --ignored --test-threads=1
FANDHE_SILICON_KERNEL_MANIFEST=<一覧の絶対パス> FANDHE_SILICON_KERNEL_DIR=<ソースのディレクトリ> \
  cargo test -p fandhe-silicon-contract --all-features --lib -- --ignored --nocapture --test-threads=1 metal_g9_device_tests::device::replace
```
