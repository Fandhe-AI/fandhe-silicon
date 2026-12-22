# Vulkan の dispatch の記録と投入の計画（TASK-791）

Vulkan の背後実装の `dispatch_ex` の照らし、投入の計画、記述子セットの管理について、本リポの現状の事実を置く頁。
private spec 側の記録に従う（ポインタのみ）。

`dispatch_ex` は、照らしを全部通っても `Unsupported` を返し、記録先を変えない。GPU に compute の仕事は積まない。

## 所在

- `crates/contract/src/backend_vulkan/dispatch.rs`。引数の照らし、記録の型 `DispatchRecord`、束縛の書き込みの計画
- `crates/contract/src/backend_vulkan/compute.rs`。カーネルの事実の表、パイプラインの表の読み取り、記述子セットの管理
- `crates/contract/src/backend_vulkan.rs`。`dispatch_ex`、件から命令の列への計画、件数と上限

## `dispatch_ex` の照らす順と返す値

上の行から順に照らし、当たった行の値を返す。どの行でも記録先もパイプラインの表も変えない。
2 行目より下へ進むのは、生成の門 `PIPELINE_CREATION_ENABLED` が開くビルド（契約の crate の単体試験のビルド）だけ。

| 順 | 照らすもの | 返す値 |
| -- | ---------- | ------ |
| 1 | device のロストの後 | `DeviceLost { generation }` |
| 2 | 生成の門が閉じたビルド | `Unsupported { op: "dispatch_ex", backend: Vulkan }` |
| 3 | 記録先が開いていない | `InvalidArgument` |
| 4 | 別の device のパイプライン | `DeviceMismatch` |
| 5 | 表に無いパイプライン | `InvalidArgument("dispatch_ex: unknown pipeline")` |
| 6 | 束縛ごとのハンドル（渡された順。device、世代、表、大きさ） | `DeviceMismatch` か `InvalidArgument` |
| 7 | 束縛ごとの用途（`STORAGE`） | `InvalidArgument` |
| 8 | `dispatch_dims` が 0 を含むか、軸ごとの上限を超える | `InvalidArgument` |
| 9 | slot の重なり・配置に無い・渡されない、定数の空・長さ・合計 128 バイトの超過 | `InvalidArgument` |
| 10 | `offset` が長さ以上か、`minStorageBufferOffsetAlignment` の倍数でない | `InvalidArgument` |
| 11 | カーネルの番号の束縛、定数のバイト数、`LocalSize`、共有メモリの合計 | `InvalidArgument` |
| 12 | 記述子セットの上限 | `CapacityExceeded { op: "dispatch_ex", backend: Vulkan, capacity: 4 }` |
| 13 | 上の全部を通る | `Unsupported { op: "dispatch_ex", backend: Vulkan }` |

12 行目は、開いている全部の記録先にあるそのパイプラインの dispatch の件数と、終わっていない投入が使うセットの数の合計を見る。
合計が 4 以上のときだけ、投入済みの表を 1 回回収して数え直す。回収でロストを観測したら、錠を放してから device をロストへ移し、
`DeviceLost` を返す。

カーネルの事実の表は、門が通すカーネルごとに、語の列・入口名・storage buffer の番号・定数のバイト数・`LocalSize`・
共有メモリのバイト数を持つ。行は 1 つで、番号なし・定数 0 バイト・`LocalSize` `[1, 1, 1]`・共有メモリ 0 バイト。

## 投入の計画

| 段 | dispatch の扱い |
| -- | --------------- |
| 解放済みの照らし | 全記録先の記録を並びの順に見て、最初に当たった記録の文にする。dispatch の束縛は `a bound buffer was freed before submit (binding slot <slot>)` |
| 範囲の照らし直し | `offset` が表の長さより小さいことを照らす |
| 確かめていない解決先 | 束縛のバッファを、使う側として数える |
| 件から命令の列 | 転送どうしのバリアと dispatch の 2 命令。パイプラインとセットが決まっていない件は `BackendFailure` |

dispatch の記録を含む投入は、入口で、何も積まずに `Unsupported { op: "submit" }` を返す。
command buffer への記録の関数は、dispatch の命令では何も呼ばない。

束縛の書き込みの計画は、slot の昇順の列で、書く長さは確保の長さから `offset` を引いた残り。残りが無ければ `InvalidArgument`。

## 記述子セットの管理

パイプラインの表の 1 件が、確保したセットと、各セットを最後に使った投入の通し番号を持つ。

- 使っていないか、使った投入が終わったセットのうち、同じ投入の中で取っていないものを先に使う
- 無ければ 4 つまで確保し、それも無ければ空きなし
- 書き込みは、セットを取った後に 1 回。束縛が 0 件なら呼ばない
- 確保の失敗では表を変えず、結果コードを返す
- 通し番号は、投入が通った後に付ける
- セットの個別の解放と pool のリセットは行わない

確保と書き込みは trait の裏に置き、実装は試験の記録するだけの値だけ。

## 試験

どれも device に触らない。

| 場所 | 試験 | 確かめること |
| ---- | ---- | ------------ |
| `backend_vulkan.rs` の `mod dispatch_plan_tests` | `a_freed_buffer_is_reported_by_the_first_record_that_uses_it` | 解放済みの文と順 |
| 同上 | `dispatch_offsets_are_rechecked_and_the_target_is_left_unset` | `offset` の照らし直し |
| 同上 | `dispatch_jobs_get_a_transfer_barrier_and_need_a_target` | 命令の並びと、決まっていない件の拒否 |
| 同上 | `dispatch_bindings_count_as_uses_of_an_unconfirmed_destination` | 確かめていない解決先の照らし |
| 同上 | `set_limit_counts_every_open_encoder_and_reclaims_only_when_full` | 件数、上限、回収の回数 |
| `compute.rs` の `mod tests` | `admitted_kernel_table_holds_the_fixed_facts` | カーネルの事実の表の値 |
| 同上 | `a_registered_pipeline_keeps_its_slots_and_facts` | 表の 1 件が持つ slot と事実 |
| 同上 | `descriptor_sets_are_allocated_up_to_four_and_reused_after_completion` | セットの確保と使い回し |
| 同上 | `a_failed_allocation_leaves_the_sets_unchanged` | 確保の失敗の後の状態 |
| 同上 | `an_empty_binding_list_is_not_written` | 束縛 0 件 |
| `dispatch.rs` の `mod tests` | `binding_writes_cover_the_rest_of_each_buffer_in_slot_order` | 書き込みの長さと順 |

`dispatch_ex` の照らしの順を device で通す試験は無い。各照らしの関数は `dispatch.rs` の `mod tests` が確かめる。

## コマンド

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection --lib backend_vulkan
cargo test -p fandhe-silicon-contract --test backend_vulkan_pipeline_gate
```
