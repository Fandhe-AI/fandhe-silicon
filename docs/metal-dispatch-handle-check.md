# Metal の背後実装の dispatch に渡すハンドルの拒否の試験（TASK-434）の所在と本リポの現状

TASK-434 の作業のうち、Metal の背後実装の `dispatch_ex` に、別の device のバッファと `free` の後のハンドルを渡す device の要る試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-434。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 口 | `crates/contract/src/backend_metal.rs` の `impl CommandQueue for MetalDevice` の `dispatch_ex` | `git grep -n -F "fn dispatch_ex(" -- crates/contract/src/backend_metal.rs` |
| バッファのハンドルの照らし | 同じファイルの `with_buffer`。device の識別子、表、世代の順に照らし、device の識別子が違えば `DeviceMismatch`、表に無ければ `InvalidArgument` の `buffer handle is not in this device's table` を返す |
| 解放 | 同じファイルの `impl MemoryOps for MetalDevice` の `free`。払い出したときの世代と一致するハンドルの項目を表から外す | `git grep -n -F "fn free(" -- crates/contract/src/backend_metal.rs` | `git grep -n -F "fn with_buffer<" -- crates/contract/src/backend_metal.rs` |
| 試験 | 同じファイルの `imp::dispatch_check_device_tests` module（macOS だけ。`#[cfg(test)]`。追加の feature は要らない。`#[ignore]` 付き） | 下の「確かめ方」 |

## device の要る試験（1/3）

device に触る試験で、`#[ignore = "touches the Metal device; run only in a dedicated device session"]` を付ける。カーネルは試験が MSL で渡し、1 回の dispatch が 4 バイトの数え先に 4 を足す。

| 試験 | 呼ぶ口 | 入力 | 照らす値 |
| ---- | ------ | ---- | -------- |
| `dispatch_handle_buffer_of_another_device_with_the_same_id_is_rejected_and_untouched` | `dispatch_ex` | 2 つの device で最初に 16 バイトのバッファを確保する（内部 id は同じ）。それぞれに異なる既知の内容を書く。通る `dispatch_ex` を 1 件記録した記録先に、別の device のバッファを束縛した `dispatch_ex` を渡す | 内部 id が等しく device の識別子が違う。拒否は `DeviceMismatch` で、記録は 1 件のまま。投入した後の数え先は 4。どちらのバッファの 16 バイトも書き込んだ内容のまま |

同じ口の近い入力を照らす既存の試験（どれも `crates/contract/src/backend_metal.rs`）:

| 試験 | module | 照らす値 |
| ---- | ------ | -------- |
| `dispatch_entries_reject_a_pipeline_of_another_device_with_the_same_id` | `imp::dispatch_check_device_tests` | 別の device の同じ内部 id のパイプラインは 3 つの口で `DeviceMismatch` で、記録先の前の記録は変わらない |
| `record_time_rejections_leave_the_encoder_records_unchanged` | `imp::device_tests::dispatch`（feature `native-blocking-wait`） | 別の device のバッファは `DeviceMismatch` で、記録先の前の記録は変わらない |
| `the_listed_operations_issue_nothing_after_the_loss` | `imp::lost_invalidation_device_tests`（feature `native-blocking-wait`・`fault-injection`） | 模擬のロストの後は、`dispatch` を含む並べた操作が `DeviceLost` を返す |

## device の要る試験（2/3）

1/3 と同じ module・同じ属性・同じカーネル。ロストの後の `DeviceLost` は、上の表の `the_listed_operations_issue_nothing_after_the_loss` が照らす。

| 試験 | 呼ぶ口 | 入力 | 照らす値 |
| ---- | ------ | ---- | -------- |
| `dispatch_handle_freed_handle_is_rejected_with_the_table_message` | `dispatch_ex` | 16 バイトのバッファを確保して `free` の前にハンドルを `BufferHandle::__backend_new` で写し、`free` する。通る `dispatch_ex` を 1 件記録した記録先に写しを束縛した `dispatch_ex` を渡し、続けて有効なバッファの `dispatch_ex` を渡す | 拒否は `InvalidArgument` で文は `buffer handle is not in this device's table`（全文一致）。拒否の前後で記録は 1 件のまま、有効なバッファの `dispatch_ex` の後は 2 件。投入した後の数え先は 8 |

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::imp::dispatch_check_device_tests::dispatch_handle_
cargo clippy -p fandhe-silicon-contract --all-targets --features backend-metal -- -D warnings
cargo test -p fandhe-silicon-contract --features backend-metal --test backend_metal_unsafe_count
```

macOS では `dispatch_handle_` の絞りで 2 本の試験が `ignored` と数えられる。device のある環境では `-- --ignored` を付けて流す。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | 同じ番号の別 device のバッファを渡す dispatch の拒否と相手のバッファの不変の device の要る試験を ignore 付きで足す | #4779 |
| 2/3 | free したハンドルを渡す dispatch_ex の拒否と文言の device の要る試験を ignore 付きで足す | #4781 |
