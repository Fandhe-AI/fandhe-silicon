# Metal の背後実装の問合せの組の作成・破棄・周期（TASK-609）の所在と本リポの現状

Metal の背後実装は、`Device::query_sets()` から問合せの組の操作（`QuerySetOps`）を返す。その所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-609。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 純粋な部品 | `crates/contract/src/backend_metal.rs` の `QuerySetProbe`・`QuerySetSupport`・`capture_query_support`・`query_period`・`SampleBufferFailure`・`QuerySetTable`・`create_query_set_with`（`imp` の外）。書き込みの部品は `TimestampRecord`・`check_timestamp_record`・`check_recorded_query_sets`・`touched_query_set_ids`・`TimestampSamplePass`・`encode_timestamp_sample`。解決の部品は `ResolveSpan`・`plan_resolve_spans`・`CpuResolveStep`・`plan_cpu_resolve`・`span_dst_offset`・`decode_ticks`・`encode_ticks`・`settle_slot`・`prune_slots`・`WrittenIndices`・`TransferRecord::Resolve`・`ResolveRange`・`check_query_set_handle`・`check_resolve_record`・`check_recorded_resolve_sets`・`check_submission_resolves`・`check_no_write_after_resolve`・`waitable_unsettled_buffers`・`pending_deps_to_wait`・`DepTarget`・`resolve_dependency_sequences`・`ResolveTouch` | 同ファイル |
| 下位への問い | `imp` の中の `MetalQueryProbe` | 同ファイル |
| 欄 | `imp` の中の `MetalDevice` の `query_support`・`timestamp_counter_set`・`query_sets`。確かめていない解決先の台帳は `Buffers::resolves`（バッファの表の錠の下） | 同ファイル |
| 標本の入れ物の作成 | `imp` の中の `MetalDevice::new_counter_sample_buffer` | 同ファイル |
| 操作 | `imp` の中の `impl QuerySetOps for MetalDevice` | 同ファイル |
| 標本の取り先 | `imp` の中の `MetalSamplePass`（開始の添字を標本の添字にした compute pass の sample buffer attachment を持つ compute encoder を開いて、何も書かない最小の dispatch〔1 スレッドグループ・1 スレッド。カーネルは device ごとに 1 回だけ作って使い回す〕を 1 つ積んで閉じる） | 同ファイル |
| 試験の module | `backend_metal::query_set_tests`・`backend_metal::timestamp_record_tests`・`backend_metal::resolve_record_tests`（`#[cfg(test)]`。device に触らない） | 下の「確かめ方」 |
| 範囲の守り | `crates/contract/tests/backend_metal_no_recording.rs` | 同ファイル |
| `unsafe` の個数 | `crates/contract/tests/backend_metal_unsafe_count.rs` の `EXPECTED` | 同ファイル |

## 動き

- `query_sets()` は、feature・プロファイルによらず `Some` を返す。
- 使えるかは、`MetalDevice::new` が 1 回だけ捕捉する。段の境界での標本の取得に対応し、名前が `timestamp` の counter set があるときに使える。標本の口（`counterSets` と `supportsCounterSampling:`）は `respondsToSelector` で有無を確かめ、どちらかが無ければ 2 つとも呼ばずに使えない device にする。`supportsFamily:` が無ければ Apple の GPU でないと扱う。能力の表と `MetalCapabilitySnapshot` は変えない。
- `create_query_set(desc)` は、次の順に照らしてから下位を呼ぶ:
    1. ロストの後は `DeviceLost`。
    2. 個数は `validate_query_set_count`。0 と 4096 超は `InvalidArgument`。
    3. 名前（`label`）の途中に NUL があれば `InvalidArgument`。文は欄の呼び名と NUL の位置だけで、名前の中身を載せない。空の名前は受け、長さの上限は無い。
    4. 種類が `Timestamp` でなければ `Unsupported { op: "create_query_set", backend: Metal }`。
    5. 使えない device は同じ `Unsupported`。
- 名前を下位へ渡さない印（`MetalDevice` の `discard_labels`）が立つ device でも、名前は同じに照らし、標本の入れ物には付けない。`MetalDeviceProvider::request` が作る device では立たない。
- 標本の入れ物は、timestamp の counter set・個数・shared の storage・記述子の label で作る。作れなかったときは `BackendFailure { op: "create_query_set", backend: Metal, detail }` を返し、`detail` は固定の英語の文と失敗の種類の名前だけを持つ。表に項目は残らない。
- 識別子は 1 から払い出し、再利用しない。尽きたときは `AllocationFailed { requested_bytes }`（個数 × 8）を返し、作った入れ物は落とす。
- handle の世代は呼び出しの時点の device の世代で、種類と個数は作ったときの値をそのまま持つ。
- `destroy(query_set)` は、この device の識別子と世代が合う組だけを表から外す。別の device の handle・表に無い識別子・世代違いは何もしない。使った投入が終わっていない組は、手放しを遅らせ、回収の点（`release_finished`）で手放す。device の `Drop` は、表に残る組を欄の解放で落とす。
- `timestamp_period()` は、ロストの後は `DeviceLost`。使えない device と、Apple の GPU でない device は `Unsupported { op: "timestamp_period", backend: Metal }`（0 は返さない）。Apple の GPU（`supportsFamily` の `Apple1` 以上）は 1.0（ナノ秒 / 刻み。解決した値の単位はナノ秒）を返す。値は捕捉のときに 1 回だけ決め、時刻の対による校正はしない。
- `write_timestamp(encoder, set, index)` は、次の順に照らしてから記録先の列の末尾に積む:
    1. 記録先がこの device で開いていない（別の device・未知の識別子・0）は `InvalidArgument`。
    2. ロストの後は `DeviceLost`。
    3. handle が別の device のものは `DeviceMismatch`。表に無い（破棄済みを含む）・種類や個数が表と合わないは `InvalidArgument`、世代違いも `InvalidArgument`。
    4. 種類が `Timestamp` でない・添字が表の個数以上は `InvalidArgument`。
    5. 使えない device は `Unsupported { op: "write_timestamp", backend: Metal }`。
- 拒否は記録先と表を変えない。同じ添字への 2 回目も拒まず、記録は 2 件になる。
- 投入（`commit_records`）は、記録の順に積む。書き込み 1 件ごとに、前のコマンドの encoder を閉じてから、標本の取り先（開始の添字がその書き込みの添字、終わりは取らない）を持つ compute encoder を開き、最小の dispatch を 1 つ積んで閉じる。投入の時にも識別子と世代で組が今も表にあることを照らし、外れれば `InvalidArgument` で command buffer も通し番号も作らない。
- 投入が使った組は、その投入の通し番号を確定の前に項目へ足し、`destroy` の手放しを投入が終わるまで遅らせる。錠の順はバッファの表、組の表、パイプラインの表、投入済みの表。
- 製品のビルドではタイムスタンプの書き込みか解決の記録を含む投入は `Unsupported { op: "submit" }` で、投入の本体は単体試験のビルドの中の差し替えで確かめる。
- `resolve_query_set(encoder, set, first_query, query_count, dst, dst_offset)` は、次の順に照らしてから記録先の列の末尾に積む:
    1. 記録先・ロスト・組の handle は `write_timestamp` と同じ順と返し。
    2. 解決先のバッファが別の device のものは `DeviceMismatch`。表に無い・世代違い・大きさ違いは `InvalidArgument`。
    3. 解決先の用途に `QUERY_RESOLVE` が無ければ `InvalidArgument`（文は `resolve_query_set: ` で始まる）。
    4. 範囲・整列・長さは `validate_query_resolve`。`query_count` が 0 なら、何も積まずに `Ok`。
    5. 確かめていない解決先なら `InvalidArgument`。
- 解決は GPU に積まない。投入ごとに「CPU で解決する予定」（標本の入れ物・区間・解決先のバッファと位置）を持ち、その投入の完了が確かめられた点で、CPU が標本の入れ物を `resolveCounterRange:` で読んで解決先へ書く。解決先は、その投入が使うバッファとして `free` の手放しの遅らせと `upload`・`download_*` の拒否の対象になる。値は刻みの数のまま。解決先のほかの範囲は変えない。
- 範囲 `first_query..first_query + query_count` は、標本を取った添字の連続した区間と取っていない添字の連続した区間に分ける（`plan_resolve_spans`）。区間の解決先の位置は、`dst_offset` に範囲の先頭からの添字の差 × 8 を足した値（`plan_cpu_resolve`。あふれは `None`）で、整列は要らない。取った区間は読んだ値を、取っていない区間は 0 を、完了の後に区間の位置へ置く（同じ書き込みの経路。値は little-endian の 8 バイトずつ）。取った添字は、確定した投入で標本を取った添字を組の表の項目に持ち、解決を積む時点では、その集合と、同じ投入の中で解決より前に積んだ書き込みの添字の和で決める。投入が失敗して確定しなかったときは、その投入の書き込みは集合に入らない。
- 書く点は、完了と分類する点そのもの。投入済みの列の分類（回収・`poll`・`poll_ex`・`wait_blocking`・`on_complete` の駆動・`gpu_timing`・バッファの使用中の判定）は、完了と見えた列の解決の予定を 1 回だけ済ませてから `Complete` を返す。同じ列を同時に分類する別のスレッドは、書き終わるまで待つ。書けなかったとき（読めない・長さが標本の個数 × 8 と合わない）は、その列を失敗として扱い（`poll` は `Lost`、`wait_blocking` は失敗）、黙って 0 にはしない。失敗した投入では書かない。失敗にする仕込み（`fault-injection`）を取った投入は登録せず、ロストで世代が変わった投入は完了と見えても書かずに外す。device の破棄は、待ちの callback が完了を受ける前に、完了した投入の解決を済ませる。
- 同じ投入の中で解決の後に続く GPU の命令からは、解決した値は見えない（値は完了の後に書くため）。後の投入が解決先を使うには、先に投入の完了を確かめる必要があり、確かめていない解決先は上のとおり拒む。
- 標本の入れ物は投入をまたいで共有するので、新しい command buffer を確定する前に、同じ標本の入れ物を使う前の投入のまだ書いていない解決だけ、錠を取る前に完了を待って書かせる（確定の前の直列化。別の入れ物だけを使う投入は待たない）。錠の中で未書き込みが見つかった投入は、何も確定せず錠を放して待ち直す。解決は全区間を読めてから書き、読みに失敗したら何も書かず失敗の投入になる。確定していない（試験で保留した）command buffer は待たず、錠の中の未書き込みの確認（再試行の判定）にも数えない（`waitable_unsettled_buffers` を両方が使う）。
- 解決を含む投入の完了の観測は、その投入の command buffer の完了に加えて、確定の時点で次を使っていた先に確定した投入が GPU で全部終わるまで、解決を行わず `Pending` のままにする（`Complete` は返さない。`poll`・`poll_ex`・`wait_blocking`・`gpu_timing`・`on_complete` の駆動・回収が同じ分類を通る）。待つ先は、解決先のバッファを使っていた投入と、解決する組を使っていた投入（`resolve_dependency_sequences` が、使っている投入の組から、終わっていない番号だけを選ぶ。解決を含む自分の番号と関係しない投入は入らない）。同じ queue の command buffer の完了の順は当てにしない。`wait_blocking(None)` は列の完了の後に、この依存のうち待てるものの完了も待つ（`pending_deps_to_wait`）。
- 書き終わっていない解決の解決先を GPU で使う後の投入と、その組へ書く後の投入は、確定の前に、その解決が済むまで待たせる（`settle_unsettled_resolves` は標本の入れ物と解決先の両方で競合を判定する `ResolveTouch` を受ける。錠を握ったまま待たず、錠の中の `has_unsettled_resolves` が残りを見つけたら何も確定せず錠を放して待ち直す）。確定していない（試験で保留した、`NotEnqueued`）command buffer は、項目自身も依存も完了が来ないので待たず、再試行の判定にも数えない。その項目は書かずに保留のまま残り、デッドロックも無限の再試行も起こさない（`waitable_unsettled_buffers`・`settle_slot` の試験で確かめる）。
- 解決先は CPU から書ける storage（shared）でなければならない。`allocate` は shared だけで作り、取り込みも shared を照らすので、書けない storage の解決先は記録の時点に `InvalidArgument`（文は `resolve_query_set: ` で始まる）で拒む。
- 投入の口のどれでも（`submit`・`submit_ex`・`submit_many` など）、投入の時に `check_submission_resolves` が記録の順に照らす。確かめていない解決先を使う記録（束縛・コピーの両側・クリア・別の解決の解決先）と、同じ投入の中で解決より後にその解決先を使う記録は `InvalidArgument` で、command buffer も通し番号も作らず、台帳を変えない。`submit_many` は渡した記録先をつないだ 1 つの投入として照らす。解決より前の使用と、同じ投入の中の別の解決は拒まない。
- 同じ投入（`submit_many` の記録先をまたぐものを含む）の中で、ある組のある添字の範囲の解決より後に、同じ組のその範囲の添字へタイムスタンプを書く記録があれば、投入の時に `check_no_write_after_resolve` が `InvalidArgument` で拒む。解決は完了の後に CPU が標本を読むので、後の書き込みの値が先の解決に入るのを防ぐ。拒むときは command buffer も通し番号も作らず、台帳・解決の予定・書いた添字の追跡を変えない。解決より前の書き込み・別の組・解決の範囲に入らない添字は拒まない。
- 解決を含む投入は、通った後で解決先を確かめていない状態にする（commit の前）。確かめた状態になるのは、その投入のトークンそのものについて `poll`・`poll_ex` が `Complete` を、または `wait_blocking` が `Ok` を、呼び出し側へ返したときだけ。基盤の回収・`poll_device`・`wait_device`・別の投入のトークン・`RuntimeError`・`Unknown`・`Ok` 以外の待ちの結果では確かめた状態にならない。
- 確かめていない解決先への `upload`・`download_blocking`・`download_async` は、`with_host_buffer` が、device・表・世代の後、用途・使用中・範囲の照らしより前に `InvalidArgument` で返す。下位は呼ばず、状態は変えない。`free` は台帳の項目を消す。

## 作らない形

- `Occlusion`・`PipelineStatistics` の組。
- compute の標本の取得。
- Apple の GPU でない device の周期。

## 確かめ方

device の要らない試験（Linux でも流れる）:

```bash
cargo test -p fandhe-silicon-contract --features backend-metal --lib query_set_tests
```

この試験は通る。書き込みの部品は次で通る:

```bash
cargo test -p fandhe-silicon-contract --features backend-metal --lib timestamp_record_tests
```

解決の記録の部品は次で通る:

```bash
cargo test -p fandhe-silicon-contract --features backend-metal --lib resolve_record_tests
```

解決の区間の分け方（`plan_resolve_spans`）・区間ごとの解決先の位置（`plan_cpu_resolve`）・値の並べ方（`decode_ticks`・`encode_ticks`）・完了で 1 回だけ書く状態（`settle_slot`）と標本を取った添字の集合は、上の `query_set_tests` の試験で確かめる（device に触らない）。

macOS の型検査と守りの試験:

```bash
cargo clippy --target aarch64-apple-darwin -p fandhe-silicon-contract --all-targets --features backend-metal -- -D warnings
cargo test -p fandhe-silicon-contract --all-features --test backend_metal_unsafe_count --test backend_metal_no_recording
```

## device の要る試験（5/6）

どの試験も `#[ignore = "requires a Metal device"]` 付きで、通常の `cargo test` では流れない。device に触らない部分は `#[ignore]` なしで通る。

| 置き場 | 内容 |
| ------ | ---- |
| `crates/contract/src/metal_query_set_device_tests.rs` | 単体試験のビルドの中。macOS で `native-blocking-wait` を有効にしたときだけコンパイルされる。投入の門が開くので、投入して解決先の値を読む |
| `crates/contract/tests/backend_metal_query_set.rs` | 製品のビルドから見える口。投入の門は閉じている。macOS だけ |

単体試験のビルドの試験:

| 試験 | 照らす動き |
| ---- | ---------- |
| `query_sets_is_some_for_both_profiles` | 両プロファイルで `query_sets()` が `Some` |
| `timestamp_period_is_positive_finite_and_stable` | 周期が正の有限値で 2 回とも同じ。周期を返さない device では 2 回とも `Unsupported` |
| `create_reports_type_and_count_and_rejects_others` | 種類・個数を返す。`Occlusion`・`PipelineStatistics` は `Unsupported`、個数 0・4097 は `InvalidArgument` |
| `labels_are_accepted_and_a_nul_is_rejected` | 名前なし・空・複数バイトの文字の名前で作れ、途中に NUL のある名前は `InvalidArgument` |
| `counter_sampling_support_is_reported` | 標本の取り先の境界ごとの対応を 1 行で出す診断（device を取れることだけを照らす） |
| `counter_sets_are_reported` | 計数器の組と統計の組の計数器の有無を、真偽と数だけの 1 行で出す診断（TASK-1881。device を取れることだけを照らす。行の組み立ては device の要らない `backend_metal::counter_sets_report` の試験） |
| `two_timestamps_resolve_to_nonzero_ascending_ticks` | 2 つの添字に書いて解決し、待った後の値が 0 でなく後が前以上。書かれていない添字を含む範囲でも完了する |
| `unconfirmed_resolve_destination_is_rejected_until_confirmed` | 確かめる前は解決先を使う投入・`upload`・`download_blocking` が `InvalidArgument`、確かめた後は通る |
| `device_wide_calls_leave_the_destination_unconfirmed` | `poll_device`・`wait_device` が完了を返しても解決先は拒まれ、その投入の印の `poll`・`poll_ex`・`wait_blocking` の後は通る |
| `lost_device_rejects_create_and_write` | 模擬のロストの後の作成・書き込みが `DeviceLost`（`fault-injection`） |
| `destroying_a_set_used_by_a_pending_submission_still_completes` | 未完了の投入が使う組を `destroy` しても投入が完了する（`fault-injection`） |
| `resolved_ticks_and_gpu_timing_have_consistent_structure` | 解決した刻みと `gpu_timing` の構造を照らし、2 つの秒の値を標準出力に出す。周期が返るときは、刻みの差 × 周期が `gpu_timing` の区間を超えないことを照らす（下限は置かない）。aarch64 では周期が 1.0 であることも照らす |
| `written_span_at_an_unaligned_position_goes_through_staging` | 書いた添字 1・2 の区間の解決先が 8（整列しない位置）でも、待った後にその区間だけ 0 でない昇順の値、書いていない添字は 0（名前は一時バッファを経由した時の名残） |
| `staging_of_a_dropped_encoder_is_released` | 投入せずに捨てた記録先の解決が、何も残さない（名前は一時バッファの時の名残） |
| `resolved_values_are_visible_to_a_later_submission` | 解決した値が、完了を確かめた後の投入（解決先から別のバッファへのコピー）から見える。コピーの先の添字 0・1 は 0 でない昇順、添字 2・3 は 0 |
| `timestamp_resolve_diagnosis_prefilled_destination`・`timestamp_resolve_diagnosis_sampled_range_only`・`timestamp_cpu_resolve_diagnosis`・`timestamp_writing_kernel_diagnosis` | 値を出すだけの診断。値では落ちない |

統合の試験は、口が `Some`・作成・破棄・種類・個数・周期、書き込みと解決を含む投入の `Unsupported { op: "submit" }` と状態が変わらないこと、ロストの後の拒否を照らす。

流し方（`--ignored` を付けたときだけ device に触る）:

```bash
cargo test -p fandhe-silicon-contract --all-features --lib metal_query_set_device_tests -- --ignored
cargo test -p fandhe-silicon-contract --all-features --lib counter_sets_are_reported -- --ignored --nocapture
cargo test -p fandhe-silicon-contract --all-features --test backend_metal_query_set -- --ignored
```

## 完了の条件の確かめ（6/6）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-609。ポインタのみ）。

### 時点のコミットと CI の run

| 項目 | 値 |
| ---- | -- |
| 時点のコミット | `2c8080817e0c303fe6f602dfac72018def09e2dc`（5/6 の `2cb0ce5f` を祖先に持つ） |
| main の push の CI の run | `47647981937` |

```bash
git merge-base --is-ancestor 2cb0ce5f 2c808081
gh run view 47647981937 --json conclusion,headSha
```

1 行目は終了コード 0、2 行目は `conclusion` が `success`、`headSha` が上の時点のコミットになる。行番号は固定せず、名前で引く。

### device の要らない確かめ

上の「確かめ方」の 3 つの試験の module（`query_set_tests`・`timestamp_record_tests`・`resolve_record_tests`）と、守りの試験を流す。共通の crate 側の試験は次で流す。

```bash
cargo test -p fandhe-silicon-core --features test-support,native-blocking-wait
```

どれも `N passed; 0 failed` の形で通る。

### device の要る試験の名前

```bash
git grep -n -E "fn (query_sets_is_some_for_both_profiles|timestamp_period_is_positive_finite_and_stable|create_reports_type_and_count_and_rejects_others|two_timestamps_resolve_to_nonzero_ascending_ticks|unconfirmed_resolve_destination_is_rejected_until_confirmed|lost_device_rejects_create_and_write|destroying_a_set_used_by_a_pending_submission_still_completes|resolved_ticks_and_gpu_timing_have_consistent_structure)\(" 2c808081 -- crates/contract/src/metal_query_set_device_tests.rs
git grep -n -E "fn (the_entry_path_and_shared_checks_compile_without_a_device|create_destroy_type_count_and_period_work|submit_with_write_and_resolve_is_unsupported_and_leaves_state|simulated_loss_rejects_create_write_and_period)\(" 2c808081 -- crates/contract/tests/backend_metal_query_set.rs
```

1 行目は 8 行、2 行目は 4 行が出る。

### `#[ignore]` の数

```bash
git grep -c -E "^\s*#\[ignore" 2c808081 -- crates/contract/src/metal_query_set_device_tests.rs crates/contract/tests/backend_metal_query_set.rs
```

単体試験のファイルは 8、統合の試験のファイルは 3 と数える。

- macOS の `--all-features` の通常の `cargo test` では、単体試験の module は 8 件とも `ignored, requires a Metal device`。そのうち `lost_device_rejects_create_and_write` と `destroying_a_set_used_by_a_pending_submission_still_completes` は feature `fault-injection` のときだけコンパイルされる。
- 統合の試験は `1 passed; 0 failed; 3 ignored` の形になる。通る 1 本は `the_entry_path_and_shared_checks_compile_without_a_device`。
- 単体試験のファイルは macOS で `native-blocking-wait` を有効にしたときだけ、統合の試験のファイルは macOS だけでコンパイルされる。macOS 以外のビルドでは、`cargo test` の出力に出る件数がどちらも 0 件になる（上の `git grep -c` は cfg に関わらずファイルの中の行を数えるので、8 と 3 のまま）。

### 流し方

上の「device の要る試験（5/6）」の末尾の 2 行のコマンド（`-- --ignored` 付き）と同じ。

### `unsafe`・依存の差

```bash
git diff --stat 22d3328e 2cb0ce5f -- ':(glob)crates/contract/tests/backend_metal_*_count.rs' Cargo.lock deps-approved.toml
git diff --name-only 2cb0ce5f^ 2cb0ce5f
```

1 行目は出力が空なら、個数の試験のファイル・`Cargo.lock`・`deps-approved.toml` に差が無い。2 行目は 5/6 が変えたファイルの一覧。
