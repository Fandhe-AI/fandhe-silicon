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

## 動き

### `check_bindings`

- ロストの後は、ほかの照らしより前に `DeviceLost` を返す
- 引数の宣言を C8・C7・C4・C5・C6 の順に 1 回照らす。容量は束縛のバッファの実際の長さ、上限は `limits()` の `max_buffer_bytes`
- 束縛のハンドルは C4 の段で並びの順に照合する。別の device のものは `DeviceMismatch`、表に無いもの・世代か大きさが表の項目と違うものは `InvalidArgument`
- 拒む入力の `Err` は、同じ引数の `dispatch_checked`（[metal-dispatch-checked](metal-dispatch-checked.md)）と値まで同じ
- 返す組は、照らしに使った容量と上限、パイプラインの device の識別子を持つ
- パイプラインは照らさない。別の device のパイプラインでも組を返す

### `dispatch_prechecked`

呼び出しのたびに、次の順で照らす。拒むときは記録先を変えない。

| 順 | 照らすもの | 違うとき |
| -- | ---------- | -------- |
| 1 | ロスト | `DeviceLost` |
| 2 | 組の device の識別子と、この device の識別子 | `DeviceMismatch` |
| 3 | 組の上限と、`limits()` の `max_buffer_bytes` | `InvalidArgument` |
| 4 | 束縛ごとに、ハンドルの照合と、組の容量とバッファの実際の長さ | ハンドルの照合は `check_bindings` と同じ。容量は `InvalidArgument` |
| 5 | `dispatch_ex` の照らし | `dispatch_ex` の結果 |

- 引数の宣言は受け取らず、照らさない
- 4 までが通ると `dispatch_ex` を 1 回呼び、結果を値のまま返す。記録するものは、同じ引数の `dispatch_ex` と同じ
- `CheckedBindings` の `__backend_check` に実際と違う容量か上限を渡して作った組は、3 か 4 で拒む

### バッファの表の錠

| 操作 | 1 回の呼び出しで取る回数（通る入力） |
| ---- | ------------------------------------ |
| `check_bindings` | 1 |
| `dispatch_prechecked` | 2（組の照らしと `dispatch_ex`） |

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

## device の要る試験（単体）

`backend_metal.rs` の中にあり、どれも `#[ignore = "touches the Metal device; run only in a dedicated device session"]` 付き。最後の 1 本だけは `imp::lost_invalidation_device_tests`（feature `native-blocking-wait`・`fault-injection`）、ほかは `imp::device_tests::dispatch`。

| 試験 | 確かめること |
| ---- | ------------ |
| `check_bindings_rejects_c4_to_c8_with_the_error_of_dispatch_checked` | 容量不足・`alignment`・定数の長さ・宣言に無い slot・重なり・長さ 0・あふれ・上限の超過の 11 通りが、`dispatch_checked` と同じ `Err` |
| `check_bindings_keeps_the_buffer_lengths_and_the_limit` | 組が持つ容量・上限・device の識別子 |
| `a_set_with_a_handle_that_does_not_match_the_table_is_rejected` | 大きさ・世代・識別子が違うハンドル、解放したバッファのハンドルの写し、別の device のハンドル。作る口と使う口の両方 |
| `a_set_made_with_a_wrong_capacity_or_limit_is_rejected_on_every_use` | 実際と違う容量か上限で作った組 6 通りを、2 回とも拒み、記録が増えない |
| `a_set_of_another_devices_pipeline_is_rejected_when_it_is_used` | 別の device のパイプラインの組は作れて、使うと `DeviceMismatch`。別の device で使っても同じ |
| `one_set_runs_repeatedly_with_the_output_of_dispatch_ex` | 1 つの組を大きさを変えて 2 回投入した出力が、`dispatch_ex` の出力と一致する |
| `generated_operands_get_the_same_result_from_every_entry` | 生成した 2,000 件で、`check_bindings`・`dispatch_checked` の拒否が `validate_dispatch_operands` と同じ。通る入力では `dispatch_prechecked` が `dispatch_checked` と同じ結果 |
| `a_checked_set_takes_the_buffer_table_lock_a_fixed_number_of_times` | 上の「バッファの表の錠」の回数。束縛 1 件と 3 件 |
| `a_checked_set_is_refused_after_the_loss` | ロストの後は、2 つの操作とも `DeviceLost` |

## device の要る試験（公開の口）

`crates/contract/tests/backend_metal_device.rs`。`MetalDeviceProvider::request` の返す `Device` の `queue()` から呼ぶ。`#[ignore]` は上と同じ。

| 試験 | 確かめること |
| ---- | ------------ |
| `making_a_set_through_the_public_device_uses_the_buffer_length` | 容量不足と、大きさを変えたハンドルの写しを拒む。通った組の容量と上限。同じ組を 2 回使える |
| `a_forged_set_through_the_public_device_is_rejected_on_every_use` | 実際と違う容量か上限で作った組 3 通りを、2 回とも拒む。上書きが `queue()` から届かないと落ちる |
| `a_foreign_set_through_the_public_device_is_rejected_when_it_is_used` | 別の device のパイプラインの組は作れて、使うと `DeviceMismatch` |

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-metal --lib -- prechecked_record_tests dispatch_checked_tests
```

device のある環境では、次を流す。

```sh
cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait,fault-injection --lib -- --ignored --test-threads=1 check_bindings_ dispatch::a_set_ a_checked_set_ one_set_ generated_operands_
cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait --test backend_metal_device -- --ignored --test-threads=1 set_through_the_public_device
```

## 完了の条件の確かめ（TASK-437 の 4/4）

| 段 | squash | PR |
| -- | ------ | -- |
| 1/4 | `36f7396cfb1b3f22aad353b4caf4510dfb4e7b81` | #22991 |
| 2/4 | `d753d960471d42341d5e0fb0ff83a315a1148fa2` | #22998 |
| 3/4 | `5d31d8cca4c728dd37877d7de84dc1fc0166cd78` | #23003 |

時点のコミットは `5d31d8cca4c728dd37877d7de84dc1fc0166cd78`。このコミットの上で流したコマンドの結果。

| コマンド | 終了コード | passed / failed / ignored |
| -------- | ---------- | ------------------------- |
| 「確かめ方」の 1 つ目（`prechecked_record_tests`・`dispatch_checked_tests`） | 0 | 28 / 0 / 0 |
| `make darwin-clippy` | 0 | - |

行頭の `#[ignore` の件数。

| ファイル | 件数 |
| -------- | ---- |
| `crates/contract/src/backend_metal.rs` | 376 |
| `crates/contract/tests/backend_metal_device.rs` | 63 |

数えたコマンドは次のとおり。

```sh
git grep -cE '^ *#\[ignore' 5d31d8cca4c728dd37877d7de84dc1fc0166cd78 -- crates/contract/src/backend_metal.rs crates/contract/tests/backend_metal_device.rs
```

main の push の CI（`ci.yml`）の run。

| 項目 | 値 |
| ---- | -- |
| run | `51570441706` |
| headSha | `5d31d8cca4c728dd37877d7de84dc1fc0166cd78` |
| 結論 | `success` |
| 3/4 の squash が headSha の祖先か（`git merge-base --is-ancestor`） | 祖先（終了コード 0） |

device の要る試験は流していない。
