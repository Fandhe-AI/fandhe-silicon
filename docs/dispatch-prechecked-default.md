# 照らしを 1 回にまとめる 2 つの操作の既定の本体と転送

引数の宣言を 1 回照らして組を返す `check_bindings` と、その組で dispatch を記録する `dispatch_prechecked` の、既定の本体・包む型の転送・試験・確かめ方。
対応は TASK-569（private spec 側の記録に従う。ポインタのみ）。

## 所在

| 項目 | 値 |
| ---- | -- |
| 定義 | `crates/core/src/execution/submit.rs` の `CommandQueue::check_bindings`・`CommandQueue::dispatch_prechecked` |
| 公開のパス | `fandhe_silicon_core::execution::CommandQueue` |
| feature の条件 | なし |
| 受け渡す組 | `CheckedBindings`（[checked-bindings](checked-bindings.md)） |

どちらも既定の本体を持ち、`CommandQueue` を実装する型が書き足す必要は無い。`dyn CommandQueue` 越しに呼べる。

## 既定の本体

| 操作 | 動き |
| ---- | ---- |
| `check_bindings(pipeline, bindings, consts, declared)` | 束縛ごとの容量にハンドルの `size()` を、上限に `max_buffer_bytes()` を使って照らし、通れば組を返す。`Err` は同じ引数の `dispatch_checked` の照らしの `Err` と値まで同じ。`dispatch_ex` は呼ばない |
| `dispatch_prechecked(encoder, checked, dispatch_dims, threads_per_threadgroup, threadgroup_memory)` | 組の `pipeline()`・`bindings()`・`constants()` と残りの引数をそのまま `dispatch_ex` に渡して 1 回呼び、結果を値のまま返す |

- `dispatch_prechecked` の既定の本体は、宣言も、組を作った時点の device の識別子・上限・容量も照らさない。`dispatch_ex` が行う照らしはそのまま働く
- 同じ組を、dispatch の大きさを変えて何回でも渡せる
- `dispatch_checked` の既定の本体（[dispatch-checked-default](dispatch-checked-default.md)）は変わらない

## 包む型の転送

| 包む型 | `check_bindings` | `dispatch_prechecked` |
| ------ | ---------------- | --------------------- |
| device を包む型（`crates/core/src/scoped_device.rs`） | 中の同じ操作を 1 回呼び、組をそのまま返す。`Err` の複製を範囲へ入れる | 中の同じ操作を 1 回呼ぶ。`Err` の複製を範囲へ入れる |
| 検証の層（[validation-layer](validation-layer.md)） | 束縛の用途を照らしてから、中の同じ操作を 1 回呼ぶ | 組の束縛の用途を照らしてから、中の同じ操作を 1 回呼ぶ |
| 試験用の呼び出しの控え（[metal-dispatch-bindings](metal-dispatch-bindings.md)） | 控えずに中へ渡す | 中へ渡し、組の束縛・定数を 1 件控える |

呼び出しの記録（[device-descriptor](device-descriptor.md)）の行の欄は次のとおり。`slot`・`buffer`・`offset` は束縛の数だけ繰り返す。

| 操作の名前 | 欄 |
| ---------- | -- |
| `queue.check_bindings` | `pipeline`・`slot`・`buffer`・`offset`・`constants`・`declared` |
| `queue.dispatch_prechecked` | `queue.dispatch_ex` と同じ |

## 試験

| 試験 | 確かめること |
| ---- | ------------ |
| `dispatch_checked_default` の `check_bindings_rejects_over_capacity_and_over_limit` | 大きさ 16 のハンドルに 400 バイトの宣言が `C4:`、上限 4000 に 4001 バイトの宣言が `C8:`。収まる宣言と上限ちょうどは通る。`dispatch_ex` は 0 回 |
| 同 `check_bindings_returns_the_same_error_as_dispatch_checked` | 違反が 1 つの入力と重なる入力の 80 通りで、`dispatch_checked` と結果が値まで同じ。`C4:`〜`C8:` と `Ok` のどれも出る |
| 同 `check_bindings_keeps_the_values_used_by_the_check` | 組が持つ借用と、作った時点の値 |
| 同 `dispatch_prechecked_passes_the_set_to_dispatch_ex_each_time` | 同じ組を 2 回渡したときの `dispatch_ex` の引数 |
| 同 `dispatch_prechecked_checks_nothing_and_returns_the_dispatch_ex_result` | 上限の違う queue で作った組も `dispatch_ex` へ渡り、`dispatch_ex` の結果が値のまま返る |
| `scoped_device_forward` の `a_checked_set_passes_through_the_wrapper_unchanged` | 中の device が作った組と、渡した大きさが変わらない |
| `validation_layer_forward` の `a_checked_set_passes_through_the_layer_unchanged` | 同上 |
| `validation_layer_checks` の `dispatch_checks_every_binding_in_order` | 用途の食い違いで、2 つの操作とも中を呼ばない |
| `device_trace_ops` の `a_checked_set_is_written_when_it_is_made_and_when_it_is_used` | 記録の 2 行の全文 |

包む型がどの method も転送することは、`scoped_device_forward`・`validation_layer_forward` の `every_declared_method_is_forwarded` と、`dispatch_call_probe` の `the_probe_forwards_every_method_of_the_traits` が確かめる。

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --all-features --test dispatch_checked_default --test scoped_device_forward --test device_trace_ops --test validation_layer_forward --test validation_layer_checks
cargo test -p fandhe-silicon-core --doc execution::submit
cargo test -p fandhe-silicon-contract --all-features --lib -- dispatch_call_probe
```

## 完了の条件の確かめ（TASK-569 の補い 2/2）

1/2（squash は `e539a43f10185791c7fb2bcd3bffd268a298ea23`、PR `#22979`）を含むコミット `f90b9e42a45b9b55ba30d4cbbc47297207018109` で実行した結果。

### コマンドと結果

| コマンド | 終了コード | passed / failed / ignored |
| -------- | ---------- | ------------------------- |
| 「確かめ方」の 1 つ目（`device_trace_ops`） | 0 | 10 / 0 / 0 |
| 同（`dispatch_checked_default`） | 0 | 17 / 0 / 0 |
| 同（`scoped_device_forward`） | 0 | 12 / 0 / 0 |
| 同（`validation_layer_checks`） | 0 | 24 / 0 / 0 |
| 同（`validation_layer_forward`） | 0 | 13 / 0 / 0 |
| 「確かめ方」の 2 つ目（`test result:` の 1 行目） | 0 | 5 / 0 / 0 |
| 同（2 行目） | 0 | 12 / 0 / 0 |
| 「確かめ方」の 3 つ目 | 0 | 9 / 0 / 0 |
| `cargo test -p fandhe-silicon-contract --no-default-features --features test-support --doc memory_free_doctest`（1 行目） | 0 | 1 / 0 / 0 |
| 同（2 行目。`BufferHandle` の `compile_fail` の試験） | 0 | 3 / 0 / 0 |

「確かめ方」の 1 つ目の出力にある行。

```text
test check_bindings_rejects_over_capacity_and_over_limit ... ok
```

### CI の run

1/2 の squash を祖先に持つ main の push の CI。

| run | headSha | 結論 |
| --- | ------- | ---- |
| `51517320635` | `e9013286a6479f6380db1de3069242f869e0c613` | success |
