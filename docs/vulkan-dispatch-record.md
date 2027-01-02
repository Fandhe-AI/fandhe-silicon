# Vulkan の dispatch の記録と投入の計画（TASK-791）

Vulkan の背後実装の `dispatch_ex` の照らし、投入の計画、記述子セットの管理について、本リポの現状の事実を置く頁。
private spec 側の記録に従う（ポインタのみ）。

生成の門が開くビルド（契約の crate の単体試験のビルド）では、`dispatch_ex` は照らしを通った dispatch を記録先に積み、
`submit`・`submit_many` が、コピーなどと同じ command buffer に記録して投入する。
ほかのビルドの `dispatch_ex` は `Unsupported` を返し、記録先を変えない。

## 所在

- `crates/contract/src/backend_vulkan/dispatch.rs`。引数の照らし、記録の型 `DispatchRecord`、束縛の書き込みの計画
- `crates/contract/src/backend_vulkan/compute.rs`。カーネルの事実の表、パイプラインの表、記述子セットの管理と確保・書き込み
- `crates/contract/src/backend_vulkan.rs`。`dispatch_ex`、件から命令の列への計画、件数と上限、command buffer への記録

## `dispatch_ex` の照らす順と返す値

上の行から順に照らし、当たった行の値を返す。拒否の行（1〜12 行目）は、記録先もパイプラインの表も変えない。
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
| 11 | カーネルの番号の束縛、定数のバイト数、`LocalSize`、共有メモリの合計。`write_axes` が `Unchecked` でないカーネルは、続けて `dispatch_dims` の残りの軸と、軸ごとの invocation の総数と、`storage_slots` のバッファの重なり。`required_bytes` があるカーネルは、束縛の長さ。`access` があるカーネルは、重なりの代わりに、最後に触る範囲（[vulkan-dispatch-ranges](vulkan-dispatch-ranges.md)） | `InvalidArgument` |
| 12 | 記述子セットの上限 | `CapacityExceeded { op: "dispatch_ex", backend: Vulkan, capacity: 4 }` |
| 13 | 上の全部を通る | 記録先の末尾に dispatch を積んで `Ok(())` |

12 行目は、開いている全部の記録先にあるそのパイプラインの dispatch の件数と、終わっていない投入が使うセットの数の合計を見る。
合計が 4 以上のときだけ、投入済みの表を 1 回回収して数え直す。回収でロストを観測したら、錠を放してから device をロストへ移し、
`DeviceLost` を返す。
12 行目の照らしと記録は、投入済みの表の同じ錠の中で行う。記録の前にロストの印が立っていれば、積まずに `DeviceLost` を返す。

カーネルの事実の表は、門が通すカーネルごとに、語の列・入口名・storage buffer の番号・定数のバイト数・`LocalSize`・
共有メモリのバイト数、書き込む場所の軸 `write_axes`、要る長さの関数 `required_bytes`、触る範囲 `access` を持つ。製品の表の行は次の 3 つで、どれも `access` は無い。

| 語の列 | storage buffer の番号 | 定数のバイト数 | `LocalSize` | 共有メモリのバイト数 | `write_axes` |
| ------ | --------------------- | -------------- | ----------- | -------------------- | -------------- |
| `ADMITTED_WORDS` | なし | 0 | `[1, 1, 1]` | 0 | `Unchecked` |
| `SCALE_ADD_WORDS` | 0・1 | 8 | `[4, 1, 1]` | 0 | `X` |
| `INCREMENT_WORDS` | 0・1 | 0 | `[1, 1, 1]` | 0 | `X` |

この 3 行の `required_bytes` は無い。カーネルが束縛の長さを自分で照らすか、束縛を使わない。
契約の crate の単体試験のビルドは、`test_kernels.rs` の次の 6 行も持つ（TASK-507。[vulkan-create-pipeline](vulkan-create-pipeline.md)）。
この 6 行は `required_bytes` を持つ。要る長さは定数（部分 Top-k は組の数も）から求め、単位はバイト。
`GEMM_WORDS`・`TOPK_WORDS`・`RELU_WORDS` はカーネルの中で長さを照らさない。ほかの 3 つはカーネルの中でも照らす。

| 語の列 | 定数（`u32` の順） | `write_axes` | 番号ごとの要る長さ |
| ------ | ------------------ | ------------ | ------------------ |
| `GEMM_WORDS` | `m`・`k`・`n` | `XAndY`（x が列、y が行） | 0: `m·k·4`、1: `k·n·4`、2: `m·n·4` |
| `TOPK_WORDS` | `n`・`k` | `X` | 0: `n·4`、1・2: `min(n, k)·4` |
| `RELU_WORDS` | `len` | `X` | 0・1: `len·4` |
| `EW_ADD_WORDS` | `numel` | `X` | 0・1・2: `numel·4` |
| `BATCH_SCORES_WORDS` | `n_docs`・`dim`・`n_queries` | `XAndY`（x が文書、y がクエリ） | 0: `n_queries·dim·4`、1: `n_docs·dim·4`、2: `n_queries·n_docs·4` |
| `BATCH_TOPK_WORDS` | `n_docs`・`k` | `X` | `g` は `dispatch_dims` の x。0: `g·n_docs·4`、1・2: `g·256·min(k, 16)·4` |

`BATCH_TOPK_WORDS` の行は、`n_docs` が `u32::MAX - 255` より大きいと要る長さを求められないとして断る（カーネルが文書の番号を
256 ずつ進める繰り返しが、`u32` で折り返さないようにする）。

`write_axes` が `X` の行で追加で返る `InvalidArgument` の文は次の 3 つ。上から順に照らす。

- `dispatch_ex: dispatch_dims y and z must be 1 for this kernel`。`dispatch_dims` が `[x, 1, 1]` の形でないとき
- `dispatch_ex: dispatch_dims x times the kernel local size x must fit in u32 for this kernel`。`dispatch_dims` の x と
  `LocalSize` の x の積が `u32` に収まらないとき
- `dispatch_ex: kernel storage buffer slots <a> and <b> share a buffer`。`storage_slots` の `a` と `b`（`a` が小さい側）の
  `buffer_id` と `generation` がそろって一致するとき。`offset` の値は見ない。`storage_slots` に無い slot は比べない

`XAndY` の行は、残りの軸が z だけで、文は `dispatch_ex: dispatch_dims z must be 1 for this kernel`。積は x、y の順に
照らし、y の文は x の文の軸の名前を `y` にしたもの。

`required_bytes` のある行は、上の照らしの後に、`storage_slots` の順で番号ごとに照らす。

- `dispatch_ex: required length of binding slot <a> cannot be computed`。定数が足りないか、要素の数の積が `u32` に
  収まらないとき
- `dispatch_ex: binding slot <a> is shorter than the <bytes> bytes the kernel uses`。束縛の `offset` より後ろの長さが
  要る長さより小さいとき。要る長さが 0 なら通る

## 投入の計画

| 段 | dispatch の扱い |
| -- | --------------- |
| 解放済みの照らし | 全記録先の記録を並びの順に見て、最初に当たった記録の文にする。dispatch の束縛は `a bound buffer was freed before submit (binding slot <slot>)` |
| 範囲の照らし直し | `offset` が表の長さより小さいことを照らす |
| 確かめていない解決先 | 束縛のバッファを、使う側として数える |
| 投入先の用意 | 全件の束縛の書き込みの列を作ってから、件ごとに記述子セットを取って書く |
| 件から命令の列 | 転送どうしのバリアと dispatch の 2 命令。パイプラインとセットが決まっていない件は `BackendFailure` |
| 投入の後 | 束縛のバッファと取ったセットに、投入の通し番号を付ける |

束縛の書き込みの計画は、slot の昇順の列で、書く長さは確保の長さから `offset` を引いた残り（`access` のあるカーネルは範囲の終わり）。残りが無ければ `InvalidArgument`。

パイプラインの表の錠は、dispatch の記録がある投入だけが取り、セットを取る前から番号を付けるまで握る。feature `hot-reload` のビルドでは、記録の中身によらず、どの投入も始めの回収で 1 度取る。
錠の順は、バッファの表、投入済みの表、パイプラインの表。

### command buffer への記録

dispatch 1 件は、次の順で記録する。

1. `vkCmdBindPipeline`（compute）
2. `vkCmdBindDescriptorSets`（set 0、動的な offset なし）
3. `vkCmdPushConstants`（compute の段、offset 0。定数が 0 件なら呼ばない）
4. `vkCmdDispatch`

### バリア

各件の前と、列の最後に置く全体のメモリバリア。dispatch の無い投入も同じ値。問合せの命令の前のバリアはこの表の外。

| 位置 | 元の段と access | 先の段と access |
| ---- | --------------- | --------------- |
| コピー・クリア・dispatch の前 | `TRANSFER`・`COMPUTE_SHADER` の `TRANSFER_WRITE`・`SHADER_WRITE` | `TRANSFER`・`COMPUTE_SHADER` の `TRANSFER_READ`・`TRANSFER_WRITE`・`SHADER_READ`・`SHADER_WRITE` |
| 列の最後 | 同上 | `HOST` の `HOST_READ`・`HOST_WRITE` |

### 失敗の値

どれも何も投入せず、番号を消費しない。確保したセットは、使っていないものとして表に残る。下位の投入の失敗の後のセットは、結果コードで分かれる（[vulkan-command-submit](vulkan-command-submit.md) の「今の値の補い（base eae6f9e4b）」）。

| 事情 | 返す値 |
| ---- | ------ |
| 表に無いパイプライン | `InvalidArgument("dispatch_ex: unknown pipeline")` |
| 使えるセットが無い | `CapacityExceeded { op: "dispatch_ex", backend: Vulkan, capacity: 4 }` |
| セットの確保の失敗 | `VK_ERROR_DEVICE_LOST` は `DeviceLost`、ほかは `BackendFailure { op: "allocate_descriptor_sets", .. }` |

## 記述子セットの管理

パイプラインの表の 1 件が、確保したセットと、各セットを最後に使った投入の通し番号を持つ。
feature `hot-reload` のビルドでは、この頁の「パイプラインごと」の数えと控えは、差し替えのたびに変わる成果物ごとになる（[pipeline-replace](pipeline-replace.md)）。

- 使っていないか、使った投入が終わったセットのうち、同じ投入の中で取っていないものを先に使う
- 同じ投入の中で取ったセットは、パイプラインの識別子ごとに控える
- 無ければ 4 つまで確保し、それも無ければ空きなし
- 書き込みは、セットを取った後に 1 回の `vkUpdateDescriptorSets`。束縛が 0 件なら呼ばない
- 確保の失敗では表を変えず、結果コードを返す
- 通し番号は、投入の番号を払い出した後に付ける。`vkQueueSubmit` がメモリ不足のほかの失敗を返した投入も含む（[vulkan-command-submit](vulkan-command-submit.md)）
- セットの個別の解放と pool のリセットは行わない

確保と書き込みは trait の裏に置く。実物は `compute.rs` にあり、試験は記録するだけの値を使う。

## 試験

次の表の試験は、どれも device に触らない。

| 場所 | 試験 | 確かめること |
| ---- | ---- | ------------ |
| `backend_vulkan.rs` の `mod dispatch_plan_tests` | `a_freed_buffer_is_reported_by_the_first_record_that_uses_it` | 解放済みの文と順 |
| 同上 | `dispatch_offsets_are_rechecked_and_the_target_is_left_unset` | `offset` の照らし直し |
| 同上 | `dispatch_jobs_get_a_transfer_barrier_and_need_a_target` | 命令の並びと、決まっていない件の拒否 |
| 同上 | `dispatch_bindings_count_as_uses_of_an_unconfirmed_destination` | 確かめていない解決先の照らし |
| 同上 | `set_limit_counts_every_open_encoder_and_reclaims_only_when_full` | 件数、上限、回収の回数 |
| `compute.rs` の `mod tests` | `admitted_kernel_table_holds_the_fixed_facts` | カーネルの事実の表の値 |
| 同上 | `gate_admits_only_the_fixed_words_and_entry_point` | 門の開閉と、語の列・入口名の違い |
| 同上 | `gate_returns_the_matching_row_when_slots_cover_it` | 番号がそろう `slots` で、一致した行が返る |
| 同上 | `gate_rejects_any_difference_from_every_row` | 全部の行で、門の閉鎖・語と入口名の違いが通らない |
| 同上 | `gate_requires_every_slot_the_kernel_uses` | 行の番号が `slots` に欠けると通らない |
| 同上 | `the_rows_without_a_version_requirement_pass_at_version_1_0_and_their_own_local_size` | 要る版の無い行が、版 1.0 と自分の `LocalSize` ちょうどの上限で通る |
| 同上 | `admitted_constants_fit_the_push_constant_range` | 定数のバイト数が 4 の倍数で 128 以下 |
| 同上 | `a_registered_pipeline_keeps_its_slots_and_facts` | 表の 1 件が持つ slot と事実 |
| 同上 | `descriptor_sets_are_allocated_up_to_four_and_reused_after_completion` | セットの確保と使い回し |
| 同上 | `a_failed_allocation_leaves_the_sets_unchanged` | 確保の失敗の後の状態 |
| 同上 | `an_empty_binding_list_is_not_written` | 束縛 0 件 |
| 同上 | `a_dispatch_target_pairs_the_pipeline_with_the_taken_set` | 投入先の組 |
| 同上 | `equal_set_values_of_two_pipelines_do_not_hide_each_other` | 控えがパイプラインごとに分かれる |
| 同上 | `a_dispatch_target_needs_a_known_pipeline_and_a_free_set` | 表に無い識別子と空きなし |
| 同上 | `a_failed_allocation_for_a_target_marks_nothing` | 確保の失敗の後の状態 |
| 同上 | `a_submitted_set_is_not_taken_until_its_submission_finishes` | 終わるまで渡さない |
| `backend_vulkan.rs` の `mod copy_clear_tests` | `barrier_masks_order_transfer_writes_before_transfers_and_host_reads` | バリアの段と access の値 |
| `dispatch.rs` の `mod tests` | `binding_writes_cover_the_rest_of_each_buffer_in_slot_order` | 書き込みの長さと順 |
| 同上 | `x_only_kernels_reject_dispatch_dims_y_and_z_other_than_one` | y・z の拒否と、`write_axes` が `Unchecked` の事実では通ること |
| 同上 | `x_only_kernels_reject_an_x_invocation_total_that_does_not_fit_in_u32` | 積が収まる最大の x の受け入れと超える x の拒否、`write_axes` が `Unchecked` の事実では通ること |
| 同上 | `x_only_kernels_reject_one_buffer_on_two_kernel_slots` | 同じバッファの拒否と、別のバッファ・使わない番号の受け入れ |
| 同上 | `earlier_kernel_facts_are_reported_before_the_x_only_checks` | 11 行目の中の順 |
| 同上 | `two_axis_kernels_require_z_of_one_both_products_and_distinct_buffers` | `XAndY` の z の拒否、x・y の積、バッファの重なり |
| 同上 | `required_bytes_are_compared_with_the_length_after_the_offset` | ちょうどの受け入れと、不足・`offset` の分の不足の拒否 |
| 同上 | `a_required_length_that_cannot_be_computed_is_rejected` | 求められないときの拒否と、関数の無い事実では長さを見ないこと |
| 同上 | `other_kernel_facts_are_reported_before_the_required_bytes` | 長さの照らしが後に来る |
| `compute.rs` の `mod tests` | `every_admitted_row_has_a_named_length_guard` | 門の表の全部の行が、名前の表のとおり、束縛を使わないか、`OpArrayLength` を持つか、`required_bytes` を持つ。行を足すと表に足すまで失敗する |
| `test_kernels.rs` の `mod tests` | `each_binding_needs_its_exact_length_after_the_offset` | 6 行の番号ごとの、ちょうど・1 要素の不足・`offset` の分の不足 |
| 同上 | `an_element_count_that_does_not_fit_in_u32_is_rejected` | 積が `u32` を超える定数の拒否 |
| 同上 | `the_required_length_is_unknown_without_its_constants_or_for_another_slot` | 定数の不足と、行に無い番号 |
| 同上 | `one_buffer_on_two_slots_is_rejected` | 番号の組の全部で、同じバッファの拒否 |
| 同上 | `gemm_takes_a_y_count_but_not_a_z_count` | 行列の積の行の y と z |
| 同上 | `the_batch_topk_lengths_grow_with_the_group_count` | 部分 Top-k の要る長さが組の数で増える |

各照らしの関数は `dispatch.rs` の `mod tests` が確かめる。

### device の要る試験

`compute.rs` の `mod dispatch_device_tests` に置き、`dispatch_ex` から投入と読み戻しまでを通す。
module は `cfg(test)` と feature `native-blocking-wait`・`fault-injection` がそろうビルドにある。
どれも `#[ignore = "requires a Vulkan device"]` が付く。

| 試験 | 確かめること |
| ---- | ------------ |
| `dispatch_writes_scaled_values_only_for_the_dispatched_groups` | `dst[i] = src[i] * mul + add` が、グループの数の分の要素だけに書かれる |
| `bound_offsets_shift_both_buffers_and_keep_the_bytes_before_them` | 元と先の `offset` の分だけ読み書きの位置がずれ、書いた範囲のほかは変わらない |
| `constants_are_joined_by_slot_whatever_the_argument_order` | 定数の引数の順を入れ替えても結果が同じ |
| `dispatches_in_one_submission_run_in_recording_order` | 1 回の投入の中の dispatch が記録の順に働く |
| `copies_and_dispatches_see_each_others_writes` | コピーと dispatch の書き込みが、同じ投入の中と次の投入で読める |
| `a_buffer_freed_before_submit_rejects_the_whole_submission` | 解放済みの元・先で投入が拒まれ、同じ記録先のほかの記録も実行されない |
| `the_fifth_recorded_dispatch_waits_for_a_free_descriptor_set` | 5 件目の記録が `CapacityExceeded` で、完了の後は記録が通る |
| `rejected_dispatches_leave_the_recorded_list_unchanged` | 拒否される引数で記録の件数が増えない |
| `the_short_dispatch_matches_dispatch_ex` | `dispatch` と `dispatch_ex` の結果が等しい |
| `buffers_freed_while_a_dispatch_is_running_are_kept_until_it_finishes` | 終わっていない投入が使うバッファの解放が保留され、結果が保たれる |

## コマンド

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection --lib backend_vulkan
cargo test -p fandhe-silicon-contract --test backend_vulkan_pipeline_gate
```

device の要る試験は、次のコマンドの末尾に `-- --ignored` を付けたときだけ走る。

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,native-blocking-wait --lib backend_vulkan::compute::dispatch_device_tests
```

## 完了の条件の確かめ（6/6）

| 段 | PR | 短い SHA |
| -- | -- | -------- |
| 1/6 | #22798 | `5f693469` |
| 2/6 | #22846 | `d5eee79a` |
| 3/6 | #22864 | `9e817e63` |
| 4/6 | #22872 | `e7cb31a7` |
| 5/6 | #22897 | `31229eda` |

### 試験の本数

全部の名前は下の `--list` のコマンドで出る。

| ファイルと module | device の要否 | 本数 | 数えたコマンド |
| ----------------- | ------------- | ---- | -------------- |
| `crates/contract/src/backend_vulkan/dispatch.rs` の `mod tests` | 要らない | 12 | A |
| `crates/contract/src/backend_vulkan.rs` の `mod dispatch_plan_tests` | 要らない | 5 | B |
| `crates/contract/src/backend_vulkan/compute.rs` の `mod tests` | 要らない | 38 | C |
| `crates/contract/src/backend_vulkan/compute.rs` の `mod dispatch_device_tests` | 要る | 10 | D |
| `crates/contract/tests/backend_vulkan_pipeline_gate.rs` | 要らない | 4 | E |

```sh
# A
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection --lib backend_vulkan::dispatch::tests -- --list
# B
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection --lib backend_vulkan::dispatch_plan_tests -- --list
# C
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection --lib backend_vulkan::compute::tests -- --list
# D
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,native-blocking-wait --lib backend_vulkan::compute::dispatch_device_tests -- --list --ignored
# E（`--features backend-vulkan` を足しても同じ本数）
cargo test -p fandhe-silicon-contract --test backend_vulkan_pipeline_gate -- --list
```

### `#[ignore]`・unsafe・依存の増減

| 段 | `#[ignore` の属性の行の増加 | `crates/contract/src` の unsafe の変更行 | `*.toml`・`*.lock` の差 |
| -- | --------------------------- | ---------------------------------------- | ----------------------- |
| 1/6 | 0 | 0 | 0 行 |
| 2/6 | 0 | 0 | 0 行 |
| 3/6 | 0 | 6 | 0 行 |
| 4/6 | 0 | 0 | 0 行 |
| 5/6 | 10 | 0 | 0 行 |

各 `<SHA>` に次のコマンドを流した。

```sh
git diff -U0 <SHA>^ <SHA> | grep -cE '^\+\s*#\[ignore'
git diff -U0 <SHA>^ <SHA> -- crates/contract/src | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -cE 'unsafe *(\{|fn|impl|extern)'
git diff <SHA>^ <SHA> -- '*.toml' '*.lock' | wc -l
```

`crates/contract/tests/backend_vulkan_unsafe_count.rs` の表の値は、`backend_vulkan.rs` が `block` 53、
`backend_vulkan/compute.rs` が `block` 12、`backend_vulkan/dispatch.rs` が 0。

### 生成の門

次のコマンドの結果は 1 件（`compute.rs`）。

```sh
git grep -n 'PIPELINE_CREATION_ENABLED: bool = cfg!(test)' fd09a0cd -- crates/contract/src
```

### CI

main の push の `ci.yml` の、headSha が `31229eda` の run `51220344584` の結論は `cancelled`。
PR #22897 の `ci.yml` の run `51217846519` の結論は `success`。この run の headSha は
`6a6cf234d80bc1eff422e649fd8d97334afb0fa0`（PR の先頭のコミット）で、squash の `31229eda` とは別のコミット。
`verify-macos` と macos の hook の試験のジョブは `skipped`。

```sh
gh run view 51220344584 --json conclusion,headSha
gh run view 51217846519 --json conclusion,headSha,jobs
```

## パイプラインの出どころの印（TASK-2969 の 1/9）

背後実装の中の enum `PipelineOrigin` が、パイプラインの中身の出どころを表す。種類は `Caller`（公開の作る口に渡された入力）の 1 つ。
`create_pipeline` が `Caller` を付け、device の表の 1 件 `PipelineObjects` の欄 `origin` に置く。

製品のビルドでは、`issue_recorded` の先頭（投入の計画より前）で、投入の dispatch の記録が使うパイプラインの出どころを、
走らせてよい出どころの一覧 `PRODUCT_RUNNABLE_ORIGINS`（空）に照らす。一覧に無い出どころと、出どころを引けないパイプラインは
`Unsupported { op: "submit", backend: Vulkan }` で、1 件でも外れれば投入の全体を断る。
このため製品のビルドでは、dispatch の記録のある投入は拒まれる。`dispatch_ex` が返す値は変わらない。
単体試験のビルドでは、この照らしを行わない。

| 試験の置き場 | 名前 |
| ------------ | ---- |
| `compute.rs` の `mod tests` | `a_registered_pipeline_keeps_its_origin`・`the_product_origin_list_is_empty_and_refuses_every_pipeline`・`one_pipeline_without_a_listed_origin_refuses_all` |
| `compute.rs` の `mod pipeline_device_tests`（Vulkan の device が要る） | `pipelines_record_where_they_came_from` |
| `crates/contract/tests/backend_vulkan_pipeline_gate.rs` | `no_pipeline_origin_runs_in_product_builds` |

## 開いた記録先どうしで 1 つのパイプラインを使う試験（TASK-444）

`compute.rs` の `mod dispatch_device_tests` に置く。1 つのスレッドから、2 つ以上の記録先を開いたまま、同じパイプラインの dispatch を積む。
結果は、CPU で求めた `u32` の値と完全に一致することを照らす。どちらも `#[ignore = "requires a Vulkan device"]` が付く。
上の「試験」の表と「試験の本数」の表は書き換えない。

| 試験 | 確かめること |
| ---- | ------------ |
| `open_encoders_sharing_one_pipeline_match_the_cpu_values` | 2 つの記録先に 2 件ずつ交互に積む。開いた順の投入・逆順の投入・`submit_many` のどれでも、記録先ごとの途中と最後のバッファが一致する。カーネルは `SCALE_ADD_WORDS` と `INCREMENT_WORDS` の 2 つ |
| `dropping_an_open_encoder_frees_its_share_of_the_descriptor_sets` | 4 つの記録先に 1 件ずつ積むと 5 つ目の記録先の記録は `CapacityExceeded`。1 つを投入せずに破棄すると記録が通り、破棄した記録先の出力は変わらず、ほかの出力は一致する |

device に触らない試験では、次の点が確かめられる。

| 点 | 試験 |
| -- | ---- |
| 記録が記録先ごとに分かれ、投入に渡した順に返る | `backend_vulkan.rs` の `records_go_to_an_open_encoder_and_come_back_with_the_claim` |
| 上限の件数が、開いている全部の記録先を数え、破棄で減る | 同じファイルの `set_limit_counts_every_open_encoder_and_reclaims_only_when_full` |
| 同じ投入の中と、終わっていない投入の間で、同じセットを渡さない | `compute.rs` の `descriptor_sets_are_allocated_up_to_four_and_reused_after_completion`・`a_submitted_set_is_not_taken_until_its_submission_finishes` |
| 使い回すセットにも、取るたびに束縛を書く | 同じファイルの `a_submitted_set_is_not_taken_until_its_submission_finishes` |

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,native-blocking-wait --lib backend_vulkan::compute::dispatch_device_tests -- --list --ignored
```

このコマンドは 12 本を出す。末尾の `--list` を外すと、Vulkan の device で走る。

## 試験のカーネルの結果の照らし（TASK-507）

`vulkan_spirv_artifacts_device_tests.rs` は、`test_kernels.rs` の行列の積・部分 Top-k・Relu の行を `create_pipeline_checked` で作り、`dispatch_checked` で
投入して、出力を CPU の参照と要素ごとのビットと SHA-256 で照らす。
module は `cfg(test)` と feature `backend-vulkan`・`native-blocking-wait`・`test-support` がそろうビルドにある
（Apple の target では `backend-vulkan-portability` も要る）。device の要る試験は `mod device` にあり、
どれも `#[ignore = "requires a Vulkan device"]` が付く。入力と期待を作る部品の試験は `mod pure_tests` にあり、device に触らない。

| 試験 | 確かめること |
| ---- | ------------ |
| `gemm_spirv_matches_the_cpu_reference_for_37x41x53`・`gemm_spirv_matches_the_cpu_reference_for_512x512x512` | 行列の積が `reference_gemm_f32` と一致し、後ろの要素が変わらない |
| `topk_spirv_matches_the_cpu_reference_and_keeps_unwritten_places` | 同じ値・NaN・±∞・±0 を含む入力で `reference_topk_f32` と一致し、順位の無い位置が初めの値のまま |
| `relu_spirv_matches_the_cpu_reference` | 正の値はそのまま、ほかは 0。±0 の入力の位置は、出力の 0 の符号を問わない |
| `short_bindings_are_refused_before_submission_by_every_dispatch_entry` | storage buffer を 1 つずつ 1 要素短くすると、`dispatch`・`dispatch_ex`・`dispatch_checked` が断り、バッファは変わらない |

この 3 つの行は定数を持つので、定数を渡せない `dispatch` は、長さを見る前に `slot <n> of the binding layout is not provided` で断る。

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan,native-blocking-wait,test-support --lib vulkan_spirv_artifacts_device_tests -- --ignored
```
