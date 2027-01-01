# パイプラインの中身の差し替え（TASK-1771・TASK-1772）

作成済みのパイプラインの中身を、新しい入力から作る成果物に差し替える口の、所在・返し・台帳・試験・確かめ方を置く。
feature `hot-reload`（テスト・診断専用。既定は無効）のビルドにある。

## 所在・口

| もの | 所在 |
| ---- | ---- |
| 口 `ComputeOps::replace_pipeline`・`replace_pipeline_checked`・`pending_pipeline_release_count` | `crates/core/src/execution/compute.rs` |
| 鍵 `cap:PIPELINE_REPLACE` | `crates/core/src/pipeline_replace_key.rs` |
| 成果物の台帳 `PipelineArtifactLedger` と番号 `ArtifactNumber` | `crates/core/src/execution/pipeline_artifacts.rs` |
| Metal の差し替え | `crates/contract/src/backend_metal/imp/pipeline_replace.rs` |
| 記録と投入が使う成果物の数え（下位の API の型を持たない部品。使うのは Metal） | `crates/contract/src/pipeline_artifacts.rs` |
| Vulkan・CUDA の断り | `crates/contract/src/no_pipeline_replace.rs` |
| 試験用の代役の device | `crates/core/tests/pipeline_replace/device.rs` |

- 口の既定の本体は、引数を読まず、作成の口も呼ばずに `UnsupportedExtensionDefault { op }`。数の既定は `None`
- 差し替えは handle を書き換えの借用（`&mut`）で受ける。`check_bindings` が返した組を後で使う間は、差し替えに渡せない（コンパイルエラー）
- feature が無いと口も鍵も台帳も無い。contract の同名の feature は core の feature へ転送する（定義の扱いは [contract-feature-check](contract-feature-check.md)）

## 背後実装の返し

| もの | Metal | Vulkan・CUDA |
| ---- | ----- | ------------ |
| `replace_pipeline`・`replace_pipeline_checked` | 下の節の順に照らし、通れば中身を替えて `Ok(())` | 引数を読む前に、ロストなら `DeviceLost`、そうでなければ `Unsupported { op, backend }` |
| `pending_pipeline_release_count` | 置き換えられ、まだ破棄していない成果物の数 | `None` |
| 鍵 `cap:PIPELINE_REPLACE` の問合せ | `S2`（`CUSTOM_PORT_AVAILABLE`） | `Unsupported`（`NotSupported`） |

## Metal の差し替え

照らす順は次のとおり。断ったときは表を変えない。

| 順 | 照らすもの | 断りの値 |
| -- | ---------- | -------- |
| 1 | device のロスト | `DeviceLost` |
| 2 | 別の device の handle | `DeviceMismatch` |
| 3 | 表に無い番号・基盤が同梱するカーネル | `InvalidArgument` |
| 4 | handle が持つ能力の要求 | `CapabilityInsufficient` |
| 5 | 検証を指定して作ったパイプラインだけ、検証を指定できる device か（`check_validation_available`） | `Unsupported { op, backend }` |
| 6 | `create_pipeline`（`_checked` は `create_pipeline_checked`）と同じ入力の照らし・コンパイル（同じ関数を通る）。検証を指定して作ったパイプラインは、検証の値の読み戻しも同じ | 作成と同じ値 |
| 7 | もう一度、device のロストと世代 | `DeviceLost` |
| 8 | 台帳の番号の残り（`Pipelines::swap` の最初） | `BackendFailure` |

- 配置と、`create_pipeline_with_validation` の指定は、表にある物を使う
- 宣言を照らすのは `replace_pipeline_checked` だけ。作った口は見ない
- コンパイルの間は、パイプラインの表の錠を持たない
- 投入は、`record_dispatch` が覚えた番号で台帳から中身を引く
- 台帳に渡す投入の番号は、部品の `hand_over` が振る。`issued` が通し番号と結び、回収はその通し番号の状態を尋ねる
- 回収は `release_artifacts`。`release_finished` の最後と、差し替えが表を書き換えた後に呼ぶ
- `finish` を呼ぶのは、状態が `Complete` の投入だけ。ほかの値で終わった投入の中身は、`MetalDevice` の `Drop` まで数に入る
- `close` を呼ぶのは、投入せずに落ちた記録先と、投入の口が取り出した記録先。次の回収で呼ぶ
- 投入の門（`DISPATCH_EXECUTION_ENABLED`）は、この feature でも変わらない。製品のビルドでは、dispatch を含む `submit` が `Unsupported` になる

## 包む型

| 型 | 動き |
| -- | ---- |
| `ScopedDevice` | 引数を変えずに、中の device の同じ口を 1 回呼ぶ |
| `ScopedDevice`（`STRICT_WEBGPU_COMPLIANCE` の旗あり） | 2 つの差し替えは、どの入力でも中へ届かず `Unsupported`。数も中へ届かず `None`（機能 ID は [instance-adapter](instance-adapter.md)） |
| 検証の層（`ValidationLayer`） | 中の口へそのまま渡す |
| 呼び出しの記録 | パイプラインの番号と宣言の件数が載り、ソースとエントリポイント名は載らない |
| 試験用の device（`StubDevice`） | 既定の本体の返し |

## 成果物の台帳

`PipelineArtifactLedger<A>` は、置き換えられた成果物を、使い終えるまで持っておく。device に触れず、錠も持たない。

| 呼び出し | すること |
| -------- | -------- |
| `insert`・`replace` | 成果物を登録する・置き換える。番号は 1 から増え、`u64` に収まらなければ、渡した値をそのまま返して台帳は元のまま |
| `current`・`get`・`get_mut` | いまの番号・番号の成果物を引く。使う側には数えない |
| `record` | 記録先が使う番号を覚える。後で `replace` を呼んでも替わらない |
| `submit` | 記録先の分を投入の分に付け替える。`finish` の来ていない別の投入に同じ記録先があれば、その分も足す |
| `close` | 記録先の分を、次の `take_released` から数えない。投入に付け替えた分には効かない |
| `finish` | 渡した番号の投入の分だけを外す |
| `take_released` | 置き換えられ、使う記録先も投入も残っていない成果物を返す |
| `pending` | `replace` で置き換えられ、`take_released` がまだ返していない成果物の数 |
| `drain` | 使っている投入があっても全部を返し、控えを空にする |

呼び手が守る事は次のとおり。

- 参照の判定・取り出し・破棄を、台帳を守る同じ錠の中で行う。`take_released`・`drain` が返した物は、錠を持ったまま破棄する。成果物の `Drop` で同じ錠を取らない
- dispatch が走らせる成果物は、`record` が返した番号を `get` で引く。`current` で引いた物や、投入のときに識別子から引き直した物を使わない。`record` か `get` が `None` なら起動しない
- `submit` は、背後実装に 1 つ目の命令を渡す前に呼ぶ。`close` よりも前になる。`close` と `take_released` の後の `submit` には、付け替える物が無い
- `submit` の後に投入が失敗しても、渡した命令は走り続けることがある。付け替えを戻さず、`finish` も呼ばない。panic したときも同じ
- `close` は、記録先の命令を 1 つも背後実装に渡していないと分かるときだけ呼ぶ。渡したか分からない記録先では呼ばない。渡す前に `submit` を呼んであれば、記録先の `Drop` から後で呼んでも、付け替えた分は外れない
- `finish` は、投入の全部が完了したと確かめたときだけ呼ぶ。投入の一部が失敗しても、残りが実行中のことがある。投入済みの一覧から外れたことや、完了の番号が進んだことだけでは呼ばない
- `finish` は、その番号の `submit` の後に呼ぶ。前に呼ぶと、その分は `drain` まで残る
- 投入の番号は、1 つの台帳の中で投入ごとに別の値にし、失敗した投入の番号も使い回さない。同じ番号の投入は、1 回の `finish` でまとめて外れる。背後実装の番号が失敗で進まないなら、台帳に渡す番号を別に振る
- `drain` を呼ぶ前と、台帳をそのまま落とす前に、device の待ち行列に積んだ仕事の全部が終わったことを確かめる。番号を返した投入の完了だけでは足りない。確かめられなければ、成果物を破棄しないまま台帳ごと残す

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
| `crates/contract/tests/pipeline_replace_without_support.rs` | Vulkan・CUDA の、公開の口から見た断り（device が要るので `#[ignore]`） |
| `crates/contract/tests/backend_metal_pipeline_replace.rs` | Metal の、公開の口から見た作成と差し替え（投入はしない。device が要るので `#[ignore]`） |
| `crates/contract/src/pipeline_artifacts.rs` の単体試験 | 記録・付け替え・回収と、完了と確かめた投入の分だけが外れること。通し番号と結んでいない投入の分が残ること、番号を使い回さないこと、番号が尽きた後の `Err`、渡した成果物の全部が 1 回ずつ返ること |
| `crates/contract/src/backend_metal.rs` の `the_same_pipeline_is_set_again_for_another_artifact` | 番号の違う記録が続いたときの、パイプラインを設定する位置 |
| 同 `only_a_completed_submission_lets_go_of_its_artifacts` | `Submissions` が `RuntimeError` と答えた 2 件の後の数 |
| 同 `an_encoder_that_is_not_submitted_is_handed_to_the_next_collection_once` | `close` と番人が控えた識別子 |
| 同 `a_bundled_kernel_is_not_replaceable` | `check_replaceable` の 2 つの値 |
| 同 `a_submission_takes_over_its_artifacts_before_the_commit`・`a_collection_settles_under_both_locks_and_releases_under_one`・`a_replacement_builds_without_a_lock_and_swaps_without_a_callback` | 付け替えと確定の順・錠の順・通知の前に錠を放すこと・検証の指定の枝（ソースの字句） |
| 同 `dropping_the_device_empties_the_ledger_after_waiting` | `Drop` が待った後に台帳を空にすること（ソースの字句） |

## 確かめ方

```bash
cargo test -p fandhe-silicon-core --all-features --test pipeline_replace --test pipeline_replace_default
cargo test -p fandhe-silicon-core --all-features --lib -- pipeline_artifacts
cargo test -p fandhe-silicon-core --all-features --doc -- replace_pipeline
cargo test -p fandhe-silicon-contract --all-features --lib -- replace artifact
```
