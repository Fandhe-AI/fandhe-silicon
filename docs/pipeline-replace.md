# パイプラインの中身の差し替え（TASK-1771・TASK-1772・TASK-1773・TASK-1774）

作成済みのパイプラインの中身を、新しい入力から作る成果物に差し替える口の、所在・返し・台帳・試験・確かめ方を置く。
feature `hot-reload`（テスト・診断専用。既定は無効）のビルドにある。

## 所在・口

| もの | 所在 |
| ---- | ---- |
| 口 `ComputeOps::replace_pipeline`・`replace_pipeline_checked`・`pending_pipeline_release_count` | `crates/core/src/execution/compute.rs` |
| 鍵 `cap:PIPELINE_REPLACE` | `crates/core/src/pipeline_replace_key.rs` |
| 成果物の台帳 `PipelineArtifactLedger` と番号 `ArtifactNumber` | `crates/core/src/execution/pipeline_artifacts.rs` |
| Metal の差し替え | `crates/contract/src/backend_metal/imp/pipeline_replace.rs` |
| Vulkan の差し替え | `crates/contract/src/backend_vulkan/pipeline_replace.rs` |
| 記録と投入が使う成果物の数え（下位の API の型を持たない部品。使うのは Metal・Vulkan・CUDA） | `crates/contract/src/pipeline_artifacts.rs` |
| CUDA の差し替え・表と古い中身の回収 | `crates/contract/src/backend_cuda/pipeline_replace.rs`・`pipeline_table.rs` |
| 試験用の代役の device | `crates/core/tests/pipeline_replace/device.rs` |

- 口の既定の本体は、引数を読まず、作成の口も呼ばずに `UnsupportedExtensionDefault { op }`。数の既定は `None`
- 差し替えは handle を書き換えの借用（`&mut`）で受ける。`check_bindings` が返した組を後で使う間は、差し替えに渡せない（コンパイルエラー）
- feature が無いと口も鍵も台帳も無い。contract の同名の feature は core の feature へ転送する（定義の扱いは [contract-feature-check](contract-feature-check.md)）

## 背後実装の返し

| もの | Metal・CUDA・生成の門が開いた Vulkan | 生成の門が閉じた Vulkan |
| ---- | ------------------------------------ | ------------------------ |
| `replace_pipeline`・`replace_pipeline_checked` | 下の節の順に照らし、通れば中身を替えて `Ok(())` | 引数を読む前に、ロストなら `DeviceLost`、そうでなければ `Unsupported { op, backend }` |
| `pending_pipeline_release_count` | 置き換えられ、まだ破棄していない成果物の数 | `None` |
| 鍵 `cap:PIPELINE_REPLACE` の問合せ | `S2`（`CUSTOM_PORT_AVAILABLE`） | `Unsupported`（`NotSupported`） |

Vulkan の生成の門は `create_pipeline` と同じ `PIPELINE_CREATION_ENABLED`（[vulkan-create-pipeline](vulkan-create-pipeline.md)）。
開くのは契約の crate の単体試験のビルドだけで、ほかのビルドの差し替えは右の列になる。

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
- この状態は、投入ごとの command buffer の終わり方から決まる。device のロストの後に `poll` が返す `Lost` とは別で、ロストの後でも、`Complete` になった投入には `finish` を呼ぶ
- `close` を呼ぶのは、投入せずに落ちた記録先と、投入の口が取り出した記録先。次の回収で呼ぶ
- 投入の門（`DISPATCH_EXECUTION_ENABLED`）は、この feature でも変わらない。製品のビルドでは、dispatch を含む `submit` が `Unsupported` になる

## Vulkan の差し替え

照らす順は次のとおり。断ったときは表も handle も変えず、作った物があれば破棄する。

| 順 | 照らすもの | 断りの値 |
| -- | ---------- | -------- |
| 1 | device のロスト | `DeviceLost` |
| 2 | 生成の門 | `Unsupported { op, backend }` |
| 3 | 別の device の handle | `DeviceMismatch` |
| 4 | compute の表に無い番号 | `InvalidArgument` |
| 5 | 宣言（`replace_pipeline_checked` だけ） | `InvalidArgument` |
| 6 | handle が持つ能力の要求 | `CapabilityInsufficient` |
| 7 | `create_pipeline` と同じ入力の照らしと門（同じ `admit_pipeline` を通る）・下位の作成 | 作成と同じ値 |
| 8 | もう一度、device のロストと世代 | `DeviceLost` |
| 9 | 台帳の番号の残り | `BackendFailure` |

- 配置は、いまの中身の `slots` を使う
- 正しくない SPIR-V は、順 7 の生成の門が断る。値は作成と同じ `Unsupported` で、下位の API を呼ばない。次の dispatch は、断る前の中身の出力を書く
- dispatch は、記録した時の中身で走る。差し替えをまたいで同じ記録先に積んだ dispatch も同じ
- 古い中身は世代ごとに外れる。後の世代の投入が先に完了しても、前の世代の中身は、それを使う記録先と投入が無くなるまで残る
- 下位の作成の間は、どの表の錠も持たない
- compute の中身は台帳だけが持つ。記録・記述子セットの控え・上限の数え・出どころの照らしは、差し替えのたびに変わる成果物の番号（`RunKey`）で引く。描画のパイプラインの表は変わらない
- 記述子セットの上限（4）は、成果物ごとに数える
- 回収は `release_artifacts`。投入の口（`retire_finished`）・`release_finished`・差し替えの最後に、投入済みの表とパイプラインの表の錠を持って呼ぶ
- 投入が終わったと答えるのは、投入済みの表にも待避（`held`）にも無く、失敗として回収した番号でもないときだけ（`Submissions::artifact_state`）

投入の道ごとの、台帳の状態は次のとおり。付け替えは `vkCreateFence` の後、`vkQueueSubmit` の前に 1 回だけ行う。

| 投入の道 | 通し番号 | 台帳 | 古い成果物を破棄する時 |
| -------- | -------- | ---- | ---------------------- |
| 付け替えより前の失敗（解放済みのバッファ・セットの不足・command buffer や fence の作成の失敗など） | 使わない | 付け替えない。取り出した記録先を閉じる | 次の回収 |
| 付け替えの失敗（台帳の番号が尽きた） | 使わない | 変えない。取り出した記録先を閉じる | 次の回収 |
| 付け替えの後の、番号を払い出さない失敗（`vkQueueSubmit` を呼ぶ前の失敗と、そのメモリ不足の 2 つの失敗） | 使わない | 通し番号と結ばない。投入の資源はその場で解放する | device の `Drop` |
| `vkQueueSubmit` のほかの失敗 | 使い切る | 結ぶ。資源が `held` にある間は使用中 | その投入自身の fence の完了を確かめた後の回収。確かめられなければ device の `Drop` |
| 成功し、fence が完了 | 使う | 結ぶ | 完了を確かめた後の回収 |
| 成功し、fence の状態の取得が `VK_ERROR_DEVICE_LOST` | 使う | 結ぶ。終わったと数えない | device の `Drop` |
| `wait_blocking` の待ちの失敗 | 使う | 結んだまま。資源が `held` にある間は使用中 | その投入自身の fence の完了を確かめた後の回収。確かめられなければ device の `Drop` |

投入済みの表が空でも、台帳に完了の分からない投入が残っていれば、device の `Drop` は queue の仕事を待ってから全部の成果物を破棄する。
待てなければ、台帳ごと破棄せずに手放す。

## CUDA の差し替え

照らす順は次のとおり。この順で断ったときは表も handle も変えず、作った中身があれば落とす（ロストで断ったときも同じ。作った中身は 1 度も起動していない）。
順と、中身を置いた後の返しは、`crates/contract/tests/backend_cuda_work_order_source.rs` がソースの字句で照らす。

| 順 | 照らすもの | 断りの値 |
| -- | ---------- | -------- |
| 1 | device のロスト | `DeviceLost` |
| 2 | 別の device の handle | `DeviceMismatch` |
| 3 | 表に無い番号・基盤が同梱するカーネル | `InvalidArgument` |
| 4 | 宣言（`replace_pipeline_checked` だけ） | `InvalidArgument` |
| 5 | `create_pipeline`（`_checked` は `create_pipeline_checked`）と同じ入力の照らし・コンパイル・モジュールの読み込み（同じ `build_pipeline_entry` を通る）。handle が持つ能力の要求も、ここで照らす | 作成と同じ値。driver の版で断る `Unsupported` の `op` は `replace_pipeline_checked(C2)` |
| 6 | もう一度、device のロストと世代 | `DeviceLost` |
| 7 | 台帳の番号の残り | `BackendFailure` |

- 中身を置いた後の回収か、戻る前に呼ぶ完了の callback の間に device がロストしたときも `DeviceLost` を返す。このときは中身が替わっている
- 配置と、共有メモリの上限の宣言は、いまの中身の物を使う
- 作る間は、どの表の錠も持たない
- 記録は、照らした事実（配置・WGSL の事実・上限・能力の要求）と、走らせる中身の鍵（`RunKey`）を 1 回の読みで写す。起動・出どころの照らし・属性の上限の問い合わせは、その鍵で引く
- 記録の照らしの間に中身が替わっていれば、`dispatch_ex` は記録を足さずに `BackendFailure` を返す
- 差し替えた中身の能力の要求が handle の列と違えば、記録の時に両方を当てる
- 投入の門（`DISPATCH_EXECUTION_ENABLED`）は、この feature でも変わらない。製品のビルドでは、dispatch を含む `submit` が `Unsupported` になる

古い中身の回収は `release_artifacts`。`release_finished` の始めと、差し替えが中身を置いた後に、バッファの表・投入済みの表・パイプラインの表の錠を持って呼ぶ。
置き換えた古い中身は、ロストの後はここでは外さず、device の `Drop` まで残す。
使う記録先と投入の無くなった中身を台帳から外し、モジュールの持ち分を列 `unloading` に移してから、次の順で落とす（`unload_idle`）。

1. 列が空か、device がロストしていれば終わる。列はそのまま残る
2. 前の操作が context に残した失敗の記録を取り出して控える。残っていると context を結べない。sticky error ならロストへ移し、戻さずに終わる
3. context を今のスレッドに結ぶ。結べなければ、その失敗を報告の列に積んで 6 へ進み、次の回収でやり直す
4. 読み手が写しを持たないモジュールを落とす（cudarc の drop が `cuModuleUnload` を呼ぶ）。写しの残る物は列に戻す
5. 落とした後に残る失敗の記録を取り出し、報告の列に積む（`op` は `cuModuleUnload`）。sticky error ならロストへ移し、積まない
6. 控えた記録を context に戻す。次に context を使う操作が受け取る

報告の列は `ErrorRouter::report_queue`。provider が返す device が操作から戻る前に配り、範囲か、捕捉されなかったエラーの口に届く（[error-scope-device](error-scope-device.md)）。回収を呼んだ操作の戻り値は変えない。
記録は context に 1 つで、ほかのスレッドの操作と共有する。控えている間に並行する操作が残した失敗は、外した時の失敗として報告されることがある。並行する操作が外した時の失敗を受け取ることも、戻した記録と並行する操作の記録の片方だけが残ることもある。

投入が終わったと答えるのは、払い出した番号で、実行中でも、解決の書き込みを待っているのでも、失敗として回収した番号でもないときだけ（`Submissions::artifact_state`）。

投入の道ごとの、台帳の状態は次のとおり。付け替えは `issue_event` の中で、最初の命令を積む前に 1 回だけ行う。

| 投入の道 | 通し番号 | 台帳 | 古い中身を外す時 |
| -------- | -------- | ---- | ---------------- |
| 付け替えより前の失敗（解放済みのバッファ・投入の門・仮引数の食い違いなど） | 使わない | 付け替えない。取り出した記録先を閉じる | 次の回収 |
| 付け替えの失敗（台帳の番号が尽きた） | 使わない | 変えない。取り出した記録先を閉じる | 次の回収 |
| 付け替えの後の、番号を払い出さない失敗（命令を積む途中・終了の event の記録） | 使わない | 通し番号と結ばない | device の `Drop` |
| 成功し、終了の event が完了 | 使う | 結ぶ | 完了を確かめた後の回収 |
| 成功し、event の問合せか、解決の書き込みが失敗 | 使う | 結ぶ。終わったと数えない | device の `Drop` |
| `wait_blocking` の待ちの失敗 | 使う | 結んだまま | その投入の終了の event の完了を確かめた後の回収。確かめられなければ device の `Drop` |

device の `Drop` は、stream の同期を確かめた後に、外していない古い中身も含めて表を丸ごと落とす。ロストの後でも、同期を確かめられれば落とす。確かめられなければ、落とさずに手放す（[cuda-device-drop](cuda-device-drop.md)）。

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
| `crates/contract/src/backend_cuda/pipeline_replace.rs` の `mod tests` | `artifact_state` の答え、`check_replaceable` の 2 つの値、記録先の控え |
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
