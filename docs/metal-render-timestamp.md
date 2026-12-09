# Metal の背後実装の描画パスのタイムスタンプの書き込み（TASK-865）の所在と本リポの現状

Metal の背後実装が、描画パスの途中のタイムスタンプの書き込みを受け付けるときの照らす順を、device にも Metal の API にも触れない純粋な関数として置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

private spec 側の記録に従う（TASK-865。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 照らす関数 | `crates/contract/src/backend_metal.rs` の `check_render_timestamp` | 下の「確かめ方」 |
| 記録先の事実の型 | 同ファイルの `RenderTimestampEncoder`（自 device の識別子・記録先の device の識別子・拒否の値） | 同上 |
| 試験の module | `backend_metal::render_timestamp_tests`（device に触らない） | 同上 |

部品は feature `graphics` の下にあり、`backend-metal` を有効にすればどの OS でも試験が流れる。

## 照らす順

関数は `Result<(), ContractError>` を返し、先に当たった拒否の後の関数（表の引き・組の事実・使用済みの判定）は呼ばない。

| 段 | 内容 | 当たったときの返し |
| -- | ---- | ------------------ |
| 1 | `ensure_not_lost` | その `Err`（`DeviceLost`） |
| 2 | 記録先の device の識別子が自 device と違う | `DeviceMismatch` |
| 3 | 記録先が拒否の値を持つ | その値の複製 |
| 4 | 記録先が表に無い | `InvalidArgument`（文は `write_timestamp: ` で始まり `RenderEncoder` を含む） |
| 5 | 書けない（`bool` で受ける） | `Unsupported { op: "write_timestamp", backend: Metal }` |
| 6 | 組の device が違う | `DeviceMismatch` |
| 7 | 組が表に無い・世代違い・種類か個数が表と違う | `InvalidArgument`（文は `write_timestamp: ` で始まる） |
| 8 | 組の種類が `Timestamp` でない・添字が組の個数以上 | `InvalidArgument`（文は `write_timestamp: ` で始まる） |
| 9 | 同じ記録先で同じ (組, 添字) を既に使った | `InvalidArgument` |
| 10 | 全部通る | `Ok(())` |

段 6・7 は compute の記録の照らしと共有する `check_query_set_handle` の組の部分、段 8 は core の `check_query_use` を使う。

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal,graphics --lib render_timestamp_tests
```

| 試験 | 内容 |
| ---- | ---- |
| `passes_when_every_check_passes` | 全部通る入力で `Ok(())`・各クロージャが 1 回ずつ呼ばれる |
| `index_boundary` | 個数 4 で添字 3 は通り、4 は拒否 |
| `stops_at_lost` | `DeviceLost`・後のクロージャを呼ばない |
| `stops_at_encoder_device_mismatch` | `DeviceMismatch`・後のクロージャを呼ばない |
| `returns_a_copy_of_the_rejected_value` | 拒否の値の複製・後のクロージャを呼ばない |
| `stops_at_encoder_missing_from_table` | 表に無い記録先の `InvalidArgument`・組と使用済みのクロージャを呼ばない |
| `stops_at_not_writable` | `Unsupported`・組と使用済みのクロージャを呼ばない |
| `query_set_device_mismatch` | 組の取り違えの `DeviceMismatch`・使用済みのクロージャを呼ばない |
| `query_set_missing_stale_or_mismatched` | 表に無い・世代違い・種類違い・個数違いの `InvalidArgument` |
| `wrong_query_type` | `Timestamp` でない組の `InvalidArgument` |
| `index_out_of_range` | 範囲外の添字の `InvalidArgument` |
| `rejects_an_already_used_index` | 使用済みの添字の `InvalidArgument` |
| `reports_the_first_cause_when_several_apply` | 複数に当たるとき、上の段の原因が返る |

## `write_timestamp` へのつなぎ（2/2）

`MetalDevice` の `GraphicsOps::write_timestamp` は、事実を組み立てて照らす関数に渡し、拒否はそのまま返す。照らしを通った入力にも `Unsupported { op: "write_timestamp", backend: Metal }` を返す。Metal の API は呼ばず、記録先の使った添字と各表は変えない。

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| つなぎの本体 | `crates/contract/src/backend_metal.rs` の `render_write_timestamp`（記録先は共有参照で受ける） | 下の「確かめ方（2/2）」 |
| 組の事実の組み立て | 同ファイルの `query_set_operand`（ハンドルと表の事実から `QuerySetOperand` を作る） | 同上 |
| 入口 | `imp` の中の `MetalDevice` の `GraphicsOps::write_timestamp` | device の要る試験 |

渡す事実の出どころは次のとおり。

- 自 device の識別子と、記録先の device の識別子・拒否の値
- 記録先の表（記録先の識別子で引けたか）
- `QuerySetSupport::usable()`（書けるか）
- 組の表（組の識別子で引いた世代・種類・個数）
- 使用済みの判定は常に偽

### 確かめ方（2/2）

```sh
cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal,graphics --lib render_write_timestamp_tests
```

| 試験 | 内容 |
| ---- | ---- |
| `operand_fields_follow_the_handle` | 組の事実の欄がハンドルと引数のとおり |
| `passing_input_returns_unsupported_and_registers_nothing` | 通る入力は `Unsupported`・使った添字は空のまま |
| `closures_receive_the_handle_identifiers` | 表を引くクロージャが記録先・組の識別子を受ける |
| `rejections_are_returned_as_they_are` | 各段の拒否の値がそのまま返る・添字の境界 |
| `encoder_stays_usable_after_a_rejection` | 拒否の後も同じ記録先で呼べる |
| `tables_are_not_read_after_an_earlier_rejection` | 先に当たった拒否の後は表を引かない |

device の要る試験は module `render_timestamp_device_tests`（`#[ignore = "requires a Metal device"]` 付き）にあり、ロスト・別の device・解放した組・種類違い・範囲外の添字・通る入力と、拒否の後の `draw_ex` の記録を確かめる。
