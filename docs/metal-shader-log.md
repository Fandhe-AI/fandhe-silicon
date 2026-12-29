# Metal のシェーダーのログ（TASK-1567）

Metal の背後実装がシェーダーのログ（MSL の `os_log`）を受け取って診断の口へ渡す道の、所在・動き・試験を置く。
受け取りの指定は [shader-log-request](shader-log-request.md)、診断の口とメッセージの型は [diagnostic-message](diagnostic-message.md)。

## 道

| 段 | 所在 | 動き |
| -- | ---- | ---- |
| 要求の照らし | `backend_metal/shader_log.rs` の `log_buffer_of`・`check_shader_log_support` | 立てない要求は何も作らない。`DeviceOwnership::Shared` と組むと `InvalidCombination`、大きさが下限の下なら `InvalidArgument`、`SHADER_LOG` が `S2` でなければ `Unsupported`。どれもキューを作る前 |
| ログの状態 | `backend_metal/imp/shader_log.rs` の `ShaderLog::new` | `MTLLogState` を指定の大きさと `MTLLogLevelDebug` で作り、受ける関数を 1 つ登録する。device ごとに 1 つ |
| キュー | 同じ `new_queue` | ログの状態を `MTLCommandQueueDescriptor` の `logState` に置く。製品のキューは全部この関数で作る |
| コンパイル | `backend_metal.rs` の `CompilePlan` の `logging` | ログを受け取る device の MSL は `enableLogging` を立ててコンパイルする。設定が無い環境では `Unsupported`。キャッシュキーは `logging_cache_key` で分かれる |
| 受ける関数 | `imp/shader_log.rs` の `receive` | 本文を写して受け皿へ積むだけで、panic は外へ出さない |
| 渡す所 | `backend_metal.rs` の `drive_callbacks` と `Drop` | 錠を持たない所で、溜まったログを診断の口へ渡す。`Drop` では投入が全部終わった後に 1 回渡し、以後に届いたログは利用者へ渡さない |

- 口は `Device::diagnostic_messages`・`Device::dropped_logs`。受け取らない device では、どちらも `None`
- `dropped_logs` の `dropped_log_count` は `Unavailable`。バッファが満ちて Metal が捨てた件数は読めず、0 件とも答えない。診断の口の待ち列から溢れた件数は、口の重大度ごとの件数に出る
- ログの状態は device を破棄しても解放しない。1 つのプロセスで作れるのは 16 個（`STATE_LIMIT`）までで、超えた要求は `DeviceUnavailable`。数は減らず、状態を作った後に失敗した要求も 1 個に数える。残る状態には、どれも要求のときの大きさ（64 MiB まで）のバッファを設定してある
- 製品の `request` は受け取りを指定しない。指定は `request_build` の引数 `logs` で渡り、`request` と試験の `request_concrete` は既定（受け取らない）を渡す

## 写し

実装は `crates/contract/src/backend_metal/shader_log.rs`。Objective-C の型を持たず、どの OS でも試験が流れる。

| 写すもの | 動き |
| -------- | ---- |
| レベル（`log_kind_of`） | `Debug` は `Verbose`、`Info`・`Notice` は `Info`、`Error`・`Fault` は `Error`。`Undefined` と知らない番号は `Info`。重大度は種類から決まり、`Fatal` にならない |
| 本文（`units_to_read`・`text_of`） | 先頭から最大 4097 個の UTF-16 の単位だけを読み、`DiagnosticMessage` の上限（4096 バイト）で切る。対にならないサロゲートは U+FFFD にする |
| バッファの大きさ（`buffer_size_of`） | 1024 バイト未満は `InvalidArgument`。上限は `ShaderLogOptions::check` が照らす |
| キャッシュキー（`logging_cache_key`） | ログを有効にしたコンパイルのキーは、同じ入力のログの無いキーと `options_hash` だけが違う |

## 受け皿の表

`SinkTable` は、device ごとの診断の口を固定の数の枠に置く。Metal が呼ぶ関数には、枠の番号と世代（`SinkKey`）だけを持たせる。

- `claim` は空いた枠に置き、空きが無ければ `None`。同時に置ける数は `SINK_LIMIT`（16）
- `accept` は、枠が今の持ち主のものであるときだけ本文を読み、診断の口の待ち列へ積む。利用者の関数は呼ばない
- `release` は世代を 1 つ進めて枠を空ける。前の世代の鍵で届いた呼び出しは、本文を読まずに捨てる。世代を使い切った枠は二度と渡さない
- 待ち列の上限と溢れの件数は [diagnostic-message](diagnostic-message.md) の `enqueue` に従う

## 試験

`crates/contract/src/backend_metal/shader_log.rs` の `tests` の 14 本。

| 試験 | 確かめること |
| ---- | ------------ |
| `every_level_maps_to_a_kind_and_never_to_fatal` | レベルの 6 つの番号と範囲の外の番号の種類と重大度 |
| `the_key_and_the_request_agree_for_every_family_and_version` | 世代と MSL の版の 25 通りと捕捉の失敗で、`SHADER_LOG` の答えと要求の照らしがそろう |
| `only_an_unshared_logging_request_gets_a_buffer` | 立てない指定は何も作らず、共有の指定と小さすぎる大きさは断る |
| `buffer_sizes_below_the_metal_minimum_are_invalid` | 大きさの下限の前後 |
| `long_bodies_are_read_only_up_to_the_limit`・`unpaired_surrogates_are_replaced` | 本文の上限の前後と 1〜4 バイトの文字、対にならないサロゲート、改行と日本語 |
| `the_logging_key_differs_only_in_the_options` | キーの違う欄 |
| `each_sink_receives_only_its_own_messages` | 別の device の口へ混ざらない |
| `a_stale_key_is_dropped_without_reading_the_body`・`a_sink_released_while_the_body_is_read_receives_nothing` | 手放した後と、手放しとすれ違った呼び出しを捨てる |
| `a_full_table_refuses_until_a_sink_is_released`・`an_exhausted_generation_retires_the_slot` | 枠の数の上限と、世代の使い切り |
| `the_registered_function_runs_and_drops_outside_the_slot` | 積むときに利用者の関数を呼ばず、破棄は枠の錠の外 |
| `messages_beyond_the_retention_limit_are_counted` | 4 つのスレッドから積み、上限を超えた分が重大度ごとの件数に出る |

つなぎの字句は、`crates/contract/tests/backend_metal_shader_log_source.rs` の 5 本がどの OS でも照らす（キューの前の断りとキューの作り方・2 つのコンパイルとキャッシュキー・配達の順・device の欄が落ちる順・受ける関数が持つ物）。

device の要る試験は `crates/contract/src/backend_metal/imp/shader_log_device_tests.rs` の 6 本（`#[ignore]` 付き）。

| 試験 | 確かめること |
| ---- | ------------ |
| `every_level_reaches_the_diagnostic_port` | 5 つのレベルで出した本文が、重大度・種類・出どころとともに診断の口へ 1 件ずつ届く。2 回目の投入も同じ |
| `two_devices_receive_only_their_own_logs` | 2 つの device が、自分の投入のログだけを受ける |
| `logs_of_an_added_queue_reach_the_port_of_its_device` | 追加の queue の投入のログが、同じ device の診断の口へ届く。続く既定の queue の投入の分も届く |
| `a_full_buffer_loses_messages_and_later_logs_arrive` | 1024 バイトのバッファへ 65,536 件を出すと、届く件数は 1 件以上で出した件数より少なく、件数の口は `Unavailable`。続く投入の 5 件は届く。件数は `shader-log-full: sent=65536 received=<件数>` の 1 行に出す |
| `a_device_without_logging_has_no_ports_and_runs_the_same_shader` | 立てない device は 2 つの口が `None` で、`os_log` を含む同じシェーダーが終わる |
| `requests_that_cannot_receive_logs_are_refused` | 共有の指定・小さすぎる大きさ・能力の捕捉の失敗を断る |

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::shader_log
cargo test -p fandhe-silicon-contract --test backend_metal_shader_log_source
```

Metal の device のある macOS では、次を足す。

```sh
cargo test -p fandhe-silicon-contract --features backend-metal --lib imp::shader_log_device_tests -- --ignored --nocapture --test-threads=1
```
