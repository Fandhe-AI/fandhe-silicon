# Metal の照らしを 1 回にまとめる 2 つの操作の実装と試験

Metal の背後実装が上書きする `check_bindings`（引数の宣言を 1 回照らして組を返す）と `dispatch_prechecked`（その組で dispatch を記録する）の、動き・試験・確かめ方。
対応は TASK-437（private spec 側の記録に従う。ポインタのみ）。

## 所在

どれも `crates/contract/src/backend_metal.rs` にある。

| 項目 | 事実 |
| ---- | ---- |
| 上書き | `impl CommandQueue for MetalDevice` の `check_bindings`・`dispatch_prechecked`。`Device::queue()` から届く |
| 組の照らし | 非公開の `check_prechecked_record`（device に触らない） |
| ハンドルの照合と容量 | `MetalDevice` の `bound_capacity`。`dispatch_checked` も使う |
| 受け渡す組 | `CheckedBindings`（[checked-bindings](checked-bindings.md)） |
| 既定の本体と、device を包む型の転送 | [dispatch-prechecked-default](dispatch-prechecked-default.md) |

## 組の照らし

`dispatch_prechecked` は、`dispatch_ex` を呼ぶ前に、呼び出しのたびに `check_prechecked_record` を呼ぶ。照らす順は次のとおり。

| 順 | 照らすもの | 違うとき |
| -- | ---------- | -------- |
| 1 | 組の device の識別子と、この device の識別子 | `DeviceMismatch` |
| 2 | 組の上限と、いまの上限 | `InvalidArgument` |
| 3 | 束縛の並びの順に、組の容量と、いまの容量 | `InvalidArgument`。容量を引く関数の `Err` は値のまま返る |

引数の宣言は受け取らず、照らさない。

## device に触らない試験

`prechecked_record_tests`（どの OS でも流れる）。

| 試験 | 確かめること |
| ---- | ------------ |
| `a_set_with_the_current_values_passes_on_every_use` | いまの値と同じ組は、2 回とも通り、束縛の並びの順に容量を引く |
| `a_set_of_another_device_is_a_mismatch_before_any_other_check` | 識別子の違いは、上限と容量の違いより先に `DeviceMismatch` |
| `a_set_made_with_another_limit_is_rejected_before_any_lookup` | 上限の 1 バイトの違い。容量は引かない |
| `a_set_made_with_another_capacity_is_rejected_at_the_first_difference` | 容量の 1 バイトの違いと、大きな容量。最初に違う束縛の slot を示す |
| `a_lookup_error_is_returned_as_it_is` | 容量を引く関数の `Err` は値のまま返る |
| `generated_operands_get_the_same_result_from_every_check` | 固定の種から作る 20,000 件で、組を作る口と `check_declared_operands` の結果が `validate_dispatch_operands` と値まで同じ。C4〜C8 と通る入力がどれも 500 件以上 |
| `generated_operands_cover_repeats_offsets_and_alignments` | 生成した入力が、slot の重なり・決めたオフセットと `alignment`・どの検査の違反も含む |

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-metal --lib -- prechecked_record_tests dispatch_checked_tests
```
