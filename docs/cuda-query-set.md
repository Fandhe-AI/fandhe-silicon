# CUDA の背後実装の問合せの組（TASK-623）の所在と本リポの現状

TASK-623 の作業のうち、CUDA の背後実装の `QuerySetOps` の作成・破棄・刻みの周期と、時刻の基準の event の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-623。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 組の表と照らし | `crates/contract/src/backend_cuda/query.rs` の `QuerySetTable`・`create_in_table`・`take_query_set` | 同ファイル |
| 周期 | 同ファイルの `timestamp_period_with` | 同ファイル |
| 基準の event | 同ファイルの `record_base_event`。`CudaDevice` の欄 `base_event` が持つ | 同ファイル |
| 書き込みの記録の照らし | 同ファイルの `check_timestamp_record` | 同ファイル |
| 投入の時の組の照らし | 同ファイルの `check_recorded_query_sets`。`backend_cuda.rs` の `plan` が呼ぶ | 同ファイル |
| 枠への書き込み | 同ファイルの `commit_timestamps`。`backend_cuda.rs` の `issue_event` が呼ぶ | 同ファイル |
| device の口 | `crates/contract/src/backend_cuda.rs` の `impl Device for CudaDevice` の `query_sets()` が `Some` を返す | 同ファイル |
| 解決の記録の照らし | 同ファイルの `check_resolve_record` | 同ファイル |
| 投入の時の解決先の照らし | 同ファイルの `check_submission_resolves`。`backend_cuda.rs` の `submit`・`submit_many` が呼ぶ | 同ファイル |
| 値の組み立て | 同ファイルの `capture_events`・`resolve_values`・`value_runs`・`event_elapsed`（FFI を呼ぶ） | 同ファイル |
| 完了の観測と書き込み | `backend_cuda.rs` の `observe_completions`・`settle_host_writes`・`write_resolves` | 同ファイル |
| 試験 | `backend_cuda::query::tests`・`backend_cuda::resolve_settle_tests` | 下の「確かめ方」 |

## 作成・破棄・周期

`create_query_set` は次の順に照らす。拒否の後は、表も識別子も変えない。

| 順 | 条件 | 返す値 |
| -- | ---- | ------ |
| 1 | ロストの後 | `DeviceLost` |
| 2 | 個数が 1〜4096 の外 | `InvalidArgument` |
| 3 | 種類が `Timestamp` でない | `Unsupported`（`op` は `create_query_set`） |
| 4 | 識別子が尽きた | `AllocationFailed` |
| - | 上のどれにも当たらない | 表へ登録して handle を返す |

- 識別子は 1 から払い出し、再利用しない
- `destroy` は別の device の handle・表に無い handle・世代の違う handle を無視する。ロストの後も表から外す
- `timestamp_period` は 1.0 を返す。ロストの後は `DeviceLost`
- 基準の event は device の作成で作成・記録・同期の順に行う。失敗は `BackendFailure`（`op` は `record_event`）

## 書き込みの記録と投入（2/6）

`write_timestamp` は記録先の列の末尾に記録を足し、件数を 1 つ増やす。stream へ積むのは投入（`submit`・`submit_many`）の時。
拒否の後は、記録先も表も変えない。

| 順 | 条件 | 返す値 |
| -- | ---- | ------ |
| 1 | 記録先がこの device で開いていない | `InvalidArgument` |
| 2 | ロストの後 | `DeviceLost` |
| 3 | handle が別の device のもの | `DeviceMismatch` |
| 4 | 表に無い（破棄済みを含む） | `InvalidArgument` |
| 5 | 世代が違う | `InvalidArgument` |
| 6 | 種類や個数が表と合わない | `InvalidArgument` |
| 7 | 種類が `Timestamp` でない・添字が個数以上 | `InvalidArgument` |

- 投入の時、記録した組が表に無い・世代が違うときは、何も積まずに `InvalidArgument` を返す
- 投入は記録の順に、時刻を測れる新しい event を stream に記録して枠へ入れる。同じ添字への 2 回目は枠を新しい event に置き換える
- 積む途中の失敗は `BackendFailure`（`op` は `record_event`）。通し番号を使わず、枠は変えない
- 組を破棄すると、枠が持つ `Arc` も外れる。枠が唯一の所有者なら event は破棄で解放され、別の所有者が複製した `Arc` を保持している間だけ生き続ける
- 組の表の錠は、バッファの表と投入済みの表の錠の後に取る葉で、持ったまま別の錠を取らない

## 解決の記録・値の書き込み・確かめていない解決先の拒否（3/6）

`resolve_query_set` は記録先の列の末尾に記録を足し、件数を 1 つ増やす。stream には何も積まない。拒否の後は、記録先も台帳も変えない。

| 順 | 条件 | 返す値 |
| -- | ---- | ------ |
| 1 | 記録先がこの device で開いていない | `InvalidArgument` |
| 2 | ロストの後 | `DeviceLost` |
| 3 | 組の handle が別の device のもの | `DeviceMismatch` |
| 4 | 組が表に無い・世代違い・種類や個数が表と合わない | `InvalidArgument` |
| 5 | 解決先が別の device のもの | `DeviceMismatch` |
| 6 | 解決先の世代違い・表に無い・大きさが合わない | `InvalidArgument` |
| 7 | 解決先の用途に `QUERY_RESOLVE` が無い | `InvalidArgument`（`resolve_query_set: ` を前置） |
| 8 | 範囲・整列・長さ（`validate_query_resolve`） | `InvalidArgument` |
| 9 | `query_count` が 0 | 何も記録せず `Ok` |
| 10 | 解決先が、確かめていない解決先 | `InvalidArgument` |

- 投入の積み込みは、範囲の各添字の枠の event を投入に持たせる。同じ投入の中で先に積んだ書き込みがあれば、それを優先する。書かれていない添字は持たない
- 値は、投入の完了を最初に観測した呼び出し（`poll`・`poll_ex`・`wait_blocking`・`on_complete` の配送・`submit` などの回収）の中で、専用の stream へ非同期に積む。値は基準の event からの経過のナノ秒（`u64`、リトルエンディアン）で、`dst_offset + 添字 × 8` から添字の順に書く。連続する添字は 1 回の転送にまとめる。転送の終わりは event で問い合わせ、終わるまでは `Pending`（`wait_blocking` は転送が終わるまで待つ）を返し、完了を返すのは転送が終わった後だけ。積んだ写しと解決先のバッファは、転送の終わりを確かめるまで解放せず、確かめられなければ手放す（device の `Drop` で書き終えていない投入は `Lost`。明示の破棄では、ほかの待っている完了の callback と同じ値）
- 書かれていない添字と、経過が負・非有限の添字は書かず、失敗にしない。解放を遅らせている解決先には書かない
- 完了しなかった投入（失敗・ロスト）では書かない。書き込みの失敗はその投入を失敗として扱い（以後の完了の問合せは `Lost`、`wait_blocking` は `BackendFailure`）、確かめた状態にしない
- 経過の読み出し（`event_elapsed`）は同期しない。完了を確かめた後にだけ呼ぶ
- 錠は、バッファの表 → 投入済みの表 → 組の表の順に取る。完了を観測する呼び出しは、解決を含まない投入でも、先にバッファの表の錠を取る

確かめていない解決先:

- 解決を含む投入の解決先は、投入に成功した時点で確かめていない解決先になる。確かめた状態になるのは、その投入の印について `poll`・`poll_ex` が `Complete` を返したときと、`wait_blocking` が `Ok` を返したときだけ
- 回収だけで完了を見たとき（`poll_device`・`wait_device` を含む）、後の投入の印で確かめたとき、`on_complete` の配送だけのとき、`Complete` 以外・`Ok` 以外のときは、確かめた状態にならない。バッファを解放して別のバッファを使う
- 確かめていない解決先を使う記録（束縛・コピーの両側・クリア・別の解決の解決先）を含む投入は、`submit`・`submit_many` のどちらでも、何も積まず `InvalidArgument` を返す。通し番号は使わない
- 同じ投入の中で解決より後に、同じ解決先を使う記録があっても拒む。解決より前の使用と、同じ投入の中の別の解決は拒まない。`submit_many` は渡した記録先の順につないだ 1 つの投入として照らす
- 確かめていない解決先への `upload`・`download_blocking`・`download_async` は、下位の API を呼ばずに `InvalidArgument` を返し、状態を変えない
- `free` は台帳の項目を消す

## `gpu_timing`（4/6）

`CommandQueue::gpu_timing` は、投入全体の GPU 側の開始・終了の時刻（秒）を返す。

| 部品 | 場所 | 役割 |
| ---- | ---- | ---- |
| `SubmissionSpan` | `backend_cuda.rs` | 投入ごとの開始・終了の event の組。完了の判定は終了の event で行う |
| `bracket_launch` | `backend_cuda.rs` | 開始の event → 積み込み → 終了の event の順に呼ぶ。開始の失敗では積み込みも終了も呼ばず、積み込みの失敗では終了を呼ばない |
| `Submissions::timing_of` | `backend_cuda.rs` | 表を変えず、回収もせずに 4 値を決める |
| `Submissions::record_timing`・`complete_wait` | `backend_cuda.rs` | 時刻の表への書き込み。上限は 1,024 件で、超えたら通し番号の最も小さいものから捨てる |
| `span_seconds` | `backend_cuda.rs` | 経過のミリ秒を秒に直す。負・非有限の値と、終了が開始より前の組は残さない |
| `gpu_timing_of` | `backend_cuda.rs` | ロスト済みと別 device・世代違いの印を `Unavailable` にし、ほかは `timing_of` |

- 開始の event は、投入の積み込みの前に 1 つ記録する。終了の event は、積み込みの後に 1 つ記録する。どちらも時刻つきで同じ stream に積む。`submit_many` も、つないだ 1 つの投入として開始・終了を 1 つずつ持つ
- 時刻を残すのは、`wait_blocking(token, None)` が `Ok` を返したときだけ。回収で表から外れる前に開始・終了の組を控えておくので、その呼び出しの中で回収した投入にも時刻を残す。期限つきの待ち・`poll`・`poll_ex`・回収・`on_complete` は残さない
- 秒は、基準の event からの経過。背後実装どうしの絶対値は比べない
- 経過の読み出しが失敗したときと、値が外れたときは時刻を残さない（待ちの結果は変えない）

| 返し | 条件 |
| ---- | ---- |
| `Available` | 表に時刻がある（回収の後も残る） |
| `Pending` | 投入済みで未完了、または解決の書き込みが残る |
| `Reclaimed` | 完了して回収された、時刻を残さずに完了した、または表から捨てられた投入 |
| `Unavailable` | 失敗した投入、待ちが失敗した投入、ロスト済み、別 device・世代違いの印、払い出していない番号（0 を含む） |

## 確かめ方

device に触らない試験で、次のコマンドで流す。

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::query
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,fault-injection --lib backend_cuda::resolve_settle_tests
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait --lib backend_cuda::gpu_timing_tests
```

`wait_blocking(token, None)` は、冒頭の回収で投入が表から外れる前に時刻を読む組を控える。解放を保留したバッファと完了済みの投入が同時にあっても、その呼び出しが `Ok` なら `gpu_timing` は時刻を返す。device の要る試験は次のコマンドで流す。

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait --test backend_cuda_release_backlog gpu_timing -- --ignored
```

## device の要る試験（5/6）

`crates/contract/tests/backend_cuda_query_set.rs`。公開の口だけを呼ぶ。どの試験も `#[ignore = "requires a CUDA device"]` 付きで、通常の `cargo test` では流れない。`ComputeOnly` の device で照らす。

| 試験 | 照らす動き |
| ---- | ---------- |
| `query_sets_is_some_and_the_period_is_one` | `query_sets()` が `Some`、周期が 1.0 |
| `create_reports_type_and_count_and_rejects_other_kinds_and_counts` | 種類・個数を返す。`Occlusion`・`PipelineStatistics` は `Unsupported`、個数 0・4097 は `InvalidArgument` |
| `two_timestamps_resolve_to_positive_ascending_values` | 2 つの添字を解決し、待った後の値が 0 より大きく後が前以上。書かれていない添字の領域は変わらない |
| `device_wide_calls_leave_the_destination_unconfirmed` | `poll_device`・`wait_device` が完了を返しても解決先は拒まれ、その投入の印の `poll`・`poll_ex`・`wait_blocking` の後は通る |
| `an_unconfirmed_destination_is_rejected_until_poll_completes` | 確かめる前は解決先を使う投入・`upload`・`download_blocking` が `InvalidArgument`、`poll` が `Complete` の後は通る |
| `simulated_loss_rejects_create_write_and_timing` | 模擬のロストの後の作成・書き込み・周期が `DeviceLost`、前の印の `gpu_timing` が `Unavailable` |
| `gpu_timing_follows_how_the_submission_was_waited` | 門で止めている間は `Pending`、`None` の待ちの後は `Available`、期限つきの待ちだけなら `Reclaimed` |
| `gpu_timing_and_resolved_values_both_span_real_work` | `gpu_timing` の差と解決した 2 値の差が正。値は標準出力へ出す |
| `the_oldest_of_1025_timed_submissions_is_reclaimed` | 1,025 件の後に最も古い投入が `Reclaimed`、最後が `Available` |
| `destroying_a_set_used_by_a_pending_submission_keeps_the_values` | 未完了の投入が使う組を `destroy` しても、解決の値が読める |

流し方（`--ignored` を付けたときだけ device に触る）:

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait --test backend_cuda_query_set -- --ignored
```

## 完了の条件の確かめ（6/6）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-623。ポインタのみ）。

確かめの時点のコミットは `6dd3161ff28fb30183f734d81f7d4dfa7d93ef1a`。5/6 の squash `e45c7ceb` はその祖先にある。各段の squash は 1/6 `5dc1b818`・2/6 `f38e148d`・3/6 `e9acac3e`・4/6 `059ad03f`・5/6 `e45c7ceb`。

| # | 確かめる項目 | 方法 | 見るところ |
| - | ------------ | ---- | ---------- |
| 1 | device に触らない試験 | 上の「確かめ方」の 3 コマンド | `backend_cuda::query`・`backend_cuda::resolve_settle_tests`・`backend_cuda::gpu_timing_tests` が `test result: ok.` で `0 failed` |
| 2 | device の要る試験の宣言 | `cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait --test backend_cuda_query_set`（`--ignored` を付けない） | 9 本すべてが `ignored, requires a CUDA device` と数えられ、`0 failed`。device に触らない。`Cargo.toml` の `[[test]]` の `required-features` は `backend-cuda`・`fault-injection`・`native-blocking-wait` |
| 3 | CI | 時点のコミットの push の `ci.yml` の run `48050744296` | 結論が `success`、`headSha` が時点のコミットと一致。verify のジョブのログで次を引くと上の 3 module の `ok` と `requires a CUDA device` の行が出る |

```sh
gh run view 48050744296 --json conclusion,headSha
gh run view 48050744296 --log | grep -e 'backend_cuda::query::tests' -e 'backend_cuda::resolve_settle_tests' -e 'backend_cuda::gpu_timing_tests' -e 'requires a CUDA device'
```

出力の読み方:

- 通ったかは `test result: ok.` と `0 failed` で読む。`ignored` は流していないことを示し、通ったことを示さない
- `backend_cuda_query_set` は `--ignored` を付けない限り全本が `ignored` で、通常の `cargo test` と CI はこの試験の本体を流さない
- `gpu_timing_and_resolved_values_both_span_real_work` の値は、`--show-output` を付けて流したときだけ標準出力に出る

device の要る試験は「device の要る試験（5/6）」のコマンドで流す。値も見るときは `-- --ignored --show-output` を付ける。
