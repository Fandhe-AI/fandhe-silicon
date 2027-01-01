# パイプラインの中身の差し替え（TASK-1771・TASK-1772・TASK-1773・TASK-1774）

作成済みのパイプラインの中身を、新しい入力から作る成果物に差し替える口の、所在・返し・台帳を置く。試験と確かめ方は [pipeline-replace-tests.md](pipeline-replace-tests.md)。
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
