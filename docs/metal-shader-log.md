# Metal のシェーダーのログ（TASK-1567）

Metal の背後実装の、シェーダーのログの写しと受け皿の表の所在・動き・試験を置く。
受け取りの指定は [shader-log-request](shader-log-request.md)、診断の口とメッセージの型は [diagnostic-message](diagnostic-message.md)。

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

`crates/contract/src/backend_metal/shader_log.rs` の `tests` の 12 本。

| 試験 | 確かめること |
| ---- | ------------ |
| `every_level_maps_to_a_kind_and_never_to_fatal` | レベルの 6 つの番号と範囲の外の番号の種類と重大度 |
| `buffer_sizes_below_the_metal_minimum_are_invalid` | 大きさの下限の前後 |
| `long_bodies_are_read_only_up_to_the_limit`・`unpaired_surrogates_are_replaced` | 本文の上限の前後と 1〜4 バイトの文字、対にならないサロゲート、改行と日本語 |
| `the_logging_key_differs_only_in_the_options` | キーの違う欄 |
| `each_sink_receives_only_its_own_messages` | 別の device の口へ混ざらない |
| `a_stale_key_is_dropped_without_reading_the_body`・`a_sink_released_while_the_body_is_read_receives_nothing` | 手放した後と、手放しとすれ違った呼び出しを捨てる |
| `a_full_table_refuses_until_a_sink_is_released`・`an_exhausted_generation_retires_the_slot` | 枠の数の上限と、世代の使い切り |
| `the_registered_function_runs_and_drops_outside_the_slot` | 積むときに利用者の関数を呼ばず、破棄は枠の錠の外 |
| `messages_beyond_the_retention_limit_are_counted` | 4 つのスレッドから積み、上限を超えた分が重大度ごとの件数に出る |

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::shader_log
```
