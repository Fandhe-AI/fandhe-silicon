# 加速構造の型の所在（TASK-684）

## 所在

| 項目 | 内容 |
| ---- | ---- |
| 実装 | `crates/core/src/ray_tracing.rs`・`crates/core/src/ray_tracing/compaction.rs` |
| 公開のパス | `fandhe_silicon_core::ray_tracing::{BlasHandle, AccelerationStructureVertexFormat, Tlas, TlasInstance, BlasCompaction, check_tlas_instances}` |
| feature の条件 | 条件なし |

## 型の動き

- `BlasHandle` は世代・識別子・device の識別子を持つ不透明な handle で、`Clone`・`Copy` を持たない。欄は非公開で、背後実装向けの `__backend_new` は値を検査しない。
- `AccelerationStructureVertexFormat` は 6 値で `#[non_exhaustive]`。外の crate の `match` には `_` の腕が要る。

| 値 | `byte_size` | `component_byte_size` | `is_extended` |
| ---- | ---- | ---- | ---- |
| `Float32x3` | 12 | 4 | `false` |
| `Float32x2` | 8 | 4 | `true` |
| `Float16x2` | 4 | 2 | `true` |
| `Float16x4` | 8 | 2 | `true` |
| `Snorm16x2` | 4 | 2 | `true` |
| `Snorm16x4` | 8 | 2 | `true` |

頂点の形式の拡張の機能の鍵の定数 `FEATURE_EXTENDED_ACCELERATION_STRUCTURE_VERTEX_FORMATS` は `crates/core/src/feature_key.rs` にある。

- `TlasInstance` は BLAS の識別（世代・識別子・device の識別子）の写しと、公開の欄 `transform`（行優先の 3×4、`[f32; 12]`）・`custom_data`（`u32`）・`mask`（`u8`）を持ち、BLAS を所有しない。`Clone`・`PartialEq` を持つ。
  - `new(blas, transform, custom_data, mask)` で作る。`set_blas` は BLAS の識別だけを差し替える。
  - `new` は値を検査しない。照らすのは `check_tlas_instances(flags, instances, blas_flags)`。
- `check_tlas_instances` は TLAS の作成のフラグと槽の並びを受け、空の槽を飛ばす。`blas_flags` は指す BLAS の作成のフラグを返す閉包で、その `Err` はそのまま返る。次のときは `ContractError::InvalidArgument`。`mask` は照らさない。
  - `custom_data` が 24 ビットに収まらない。
  - `transform` に有限でない値がある。
  - `flags` が `ALLOW_RAY_HIT_VERTEX_RETURN` を含み、指す BLAS のフラグが含まない。
- `Tlas` は識別と槽の並びを持ち、`Clone`・`Copy` を持たない。欄は非公開で、背後実装向けの `__backend_new` は空の槽を `max_instances` 個並べる。上限は呼ぶ側が先に照らす。槽の中身は照らさない。
- `__backend_new` は槽を確保できないとき `ContractError::AllocationFailed` を返す。

| 操作 | 返すもの | `lowest_unmodified` |
| ---- | ---- | ---- |
| `get` | 全部の槽 | 変えない |
| `get_mut_slice(range)` | 始まり ≤ 終わり ≤ 槽の数なら `Some`、ほかは `None` | `Some` なら、いまの値と `range.end` の大きい方（空の範囲も同じ） |
| `get_mut_single(index)` | `index` が槽の数より小さければ `Some`、ほかは `None` | `Some` なら、いまの値と `index + 1` の大きい方 |
| `lowest_unmodified` | `u32` の値。最初は 0 で、下がらない | 変えない |

`None` のときは、槽も値も変えない。

- `BlasCompaction<C>` は BLAS 1 つの圧縮の準備の状態を持つ。状態の列挙は非公開で、callback `C` は呼ばずに返す。`Clone`・`Copy` を持たない。`Default` は `new` と同じ。

| 操作 | 動き |
| ---- | ---- |
| `new` / `from_compaction` | 準備していない状態 / 圧縮で作った状態で始める |
| `begin(build, allowed, callback)` | 準備していない状態で、`build` が `Some`、`allowed` が `true` のときだけ準備中にする。ほかは `ContractError::InvalidArgument` と callback を返し、状態を変えない |
| `finish(build, size)` | 準備中で `build` が同じときだけ進み、callback と成否を返す。`size` が 0 でない `Some` なら `true` で `is_ready` が `true` の状態に、ほかは `false` で準備していない状態になる。それ以外は `None` で、何も変えない |
| `cancel` | 準備中なら callback を返し、準備していない状態にする。`is_ready` が `true` の状態は、準備していない状態にして `None`。ほかは変えずに `None` |
| `is_ready` | `finish` が `true` を返した後、`cancel` までの間だけ `true` |
| `compacted_size(build)` | `is_ready` が `true` で、`build` が同じときだけ `Some` |

## 試験

| ファイル | 内容 |
| -------- | ---- |
| `crates/core/src/ray_tracing.rs`（doctest） | handle の往復・構造体式と `clone` と渡した後の使用の拒否・`match` の網羅・関数の値の例・インスタンスと `Tlas` の使用例と拒否の例 |
| `crates/core/tests/ray_tracing_handle_types.rs` | handle の 3 つの値・6 値の全部のバイト長・成分のバイト長・`is_extended` |
| `crates/core/src/ray_tracing.rs`（単体試験） | 槽を確保できないときの `AllocationFailed` |
| `crates/core/tests/ray_tracing_instance_checks.rs` | カスタムデータの端・変換の 12 か所の有限でない値・頂点の返却のフラグの組・空の槽・後ろのインスタンスの外れ・BLAS のフラグを引く閉包の `Err`・マスク |
| `crates/core/tests/ray_tracing_tlas_instances.rs` | インスタンスの識別と欄の値・`set_blas` がほかの欄を変えないこと・`Tlas` の識別・空の槽・4 つの操作の端と槽の数を超える位置と範囲・逆向きの範囲・書いた値の読み出し |
| `crates/core/src/ray_tracing/compaction.rs`（doctest） | 準備の使用例・`clone` の拒否 |
| `crates/core/tests/ray_tracing_compaction.rs` | 4 つの状態の `begin`・断る条件と callback の戻り・大きさが 0 か無い `finish`・違う構築の `finish`・`cancel`・大きさの読み出し・操作の列の全部で callback がちょうど 1 回戻ること |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --test ray_tracing_handle_types
cargo test -p fandhe-silicon-core --test ray_tracing_tlas_instances
cargo test -p fandhe-silicon-core --test ray_tracing_compaction
cargo test -p fandhe-silicon-core --test ray_tracing_instance_checks
cargo test -p fandhe-silicon-core --lib ray_tracing
cargo test -p fandhe-silicon-core --doc ray_tracing
make public-api-check
make public-api-webgpu-check
make doctest-error-code-check
make verify
```

## 完了の条件の確かめ（TASK-684 の 8/8）

private spec 側の記録に従う（ポインタのみ）。
時点のコミット: `42b3dd3d6f1a20630c5b1a7506699df5a55a2a88`。手元の確かめは、このコミットの作業木で、Linux で流した。

| 段 | PR | squash |
| -- | -- | ------ |
| 2/8 | #23456 | `a74a14c1` |
| 3/8 | #23471 | `372cb957` |
| 4/8 | #23477 | `752e85c6` |

1/8・5/8〜7/8 の PR は無い。試験は 2/8〜4/8 に入っている。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 段の squash が時点のコミットにある | 出力 (1) | 終了コードはどれも 0 |
| (2) | 試験 | 出力 (2) | 結合試験 23 本（`ray_tracing_handle_types` 3・`ray_tracing_tlas_instances` 11・`ray_tracing_compaction` 9）、単体試験 1 本、`ray_tracing` で絞った doctest 17 本（実行 8・`compile_fail` 9）。どれも 0 failed |
| (3) | 下の操作と試験の対応の表の試験 | 表の試験の名前を、出力 (2) を流した際の試験ごとの行と照らす | 名前を書いた試験はすべて ok |
| (4) | 公開面 | 出力 (3) | `wgpu_type_refs_total=0`・`wgpu_other_refs_total=0`・`webgpu_names_total=0` |
| (5) | 依存と CI の設定 | 3 つの squash の親との差と、`make deps-check`（出力 (4)） | 差は無く、終了コード 0 |
| (6) | unsafe | 3 つの squash の親との `crates` の差の `unsafe` を含む行と、`crates/core/src/lib.rs` の属性（出力 (5)） | 増減は無い。`forbid(unsafe_code)` がある |
| (7) | 全体の検査 | 出力 (6) | 終了コードはどれも 0 |

操作と試験の対応（結合試験は `crates/core/tests/ray_tracing_*.rs`）:

| 対象 | 試験 |
| ---- | ---- |
| `BlasHandle` | `the_blas_handle_returns_what_the_backend_gave`、doctest（構造体式・`clone`・渡した後の使用の拒否） |
| 頂点の形式 | `vertex_format_sizes_match_the_table`・`only_float32x3_needs_no_extra_capability` |
| `Tlas`・`TlasInstance` の識別 | `the_tlas_returns_what_the_backend_gave`・`an_instance_copies_the_identity_of_its_blas` |
| `get` | `a_new_tlas_has_only_empty_slots`（槽の数 0・1・3 で、返る並びの長さが同じで全部 `None`、並びの槽の数の位置は `None`）・`slots_keep_what_was_written` |
| `get_mut_slice` | `a_range_is_taken_up_to_the_end_and_not_past_it`・`an_empty_range_raises_the_mark_to_its_end`・`a_reversed_range_is_refused_without_a_panic`・`an_empty_tlas_takes_only_the_empty_range`・`every_small_range_matches_the_plain_rule`・`a_position_past_the_end_changes_neither_the_slots_nor_the_mark` |
| `get_mut_single` | `one_slot_is_taken_up_to_the_last_and_not_past_it`・`an_empty_tlas_takes_only_the_empty_range`・`a_position_past_the_end_changes_neither_the_slots_nor_the_mark` |
| `lowest_unmodified` | `the_mark_never_goes_down` と、上の `get_mut_slice`・`get_mut_single` の試験 |
| 槽の確保の失敗 | `slots_that_cannot_be_reserved_are_an_error`（単体試験） |
| `BlasCompaction` | `only_an_unprepared_blas_can_begin`・`beginning_needs_a_build_that_allows_compaction`・`a_refused_begin_gives_the_callback_back`・`a_zero_size_is_not_ready`・`another_build_does_not_finish_the_preparation`・`a_new_build_cancels_and_forgets_the_size`・`the_size_is_given_only_for_the_build_it_was_read_from`・`a_blas_made_by_compaction_never_prepares`・`each_callback_comes_back_exactly_once` |

`a_position_past_the_end_changes_neither_the_slots_nor_the_mark` は出力 (2) の後に足したので、上の試験の本数には入っていない。

出力 (1):

```text
$ for c in a74a14c1 372cb957 752e85c6; do git merge-base --is-ancestor $c 42b3dd3d; echo "$c exit=$?"; done
a74a14c1 exit=0
372cb957 exit=0
752e85c6 exit=0
```

出力 (2)（`running` と `test result:` の行。`finished in` から後は省く）:

```text
$ cargo test -p fandhe-silicon-core --test ray_tracing_handle_types --test ray_tracing_tlas_instances --test ray_tracing_compaction
running 9 tests
test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
running 3 tests
test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
running 11 tests
test result: ok. 11 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-core --lib ray_tracing
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 585 filtered out
$ cargo test -p fandhe-silicon-core --doc ray_tracing
running 8 tests
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 372 filtered out
running 9 tests
test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 182 filtered out
```

出力 (3)（`record:` と `ok:` の行）:

```text
$ make public-api-check
record: commit=42b3dd3d6f1a20630c5b1a7506699df5a55a2a88 documents=10 public_items_total=40057 wgpu_type_refs_total=0 wgpu_other_refs_total=0
ok: 10 public API document(s) checked, no wgpu-family references
$ make public-api-webgpu-check
record: commit=42b3dd3d6f1a20630c5b1a7506699df5a55a2a88 documents=2 public_items_total=10617 public_functions_total=1797 blocking_wait_names_total=0 pipeline_create_functions_total=9 pipeline_input_checked=1 pipeline_input_violations_total=0 interop_documents=2 ext_interop_checked=1 external_interop_items_total=0 semaphore_handle_defined=1 submit_wait_params_total=4 interop_violations_total=0 webgpu_names_total=0 submit_token_checked=1 submit_token_ops_total=21 submit_token_violations_total=0
ok: 2 public API document(s) checked, no blocking-wait names, pipeline input ok, ext-interop ok, submit token ops ok
```

出力 (4):

```text
$ for c in a74a14c1 372cb957 752e85c6; do echo "== $c"; git diff --stat $c^ $c -- Cargo.lock deps-approved.toml Cargo.toml '*/Cargo.toml' .github; done
== a74a14c1
== 372cb957
== 752e85c6
$ make deps-check > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (5):

```text
$ for c in a74a14c1 372cb957 752e85c6; do echo "$c +$(git diff -U0 $c^ $c -- crates | grep '^+' | grep -v -e '^+++ ' -e 'forbid(unsafe_code)' | grep -c unsafe) -$(git diff -U0 $c^ $c -- crates | grep '^-' | grep -v -e '^--- ' -e 'forbid(unsafe_code)' | grep -c unsafe)"; done
a74a14c1 +0 -0
372cb957 +0 -0
752e85c6 +0 -0
$ git grep -n 'forbid(unsafe_code)' -- crates/core/src/lib.rs
crates/core/src/lib.rs:70:#![forbid(unsafe_code)]
```

出力 (6)（各コマンドの終了コード）:

```text
make check exit=0
make verify exit=0
make deny exit=0
make wasm-verify exit=0
make build-profiles exit=0
make public-name-check exit=0
make core-deps-check exit=0
make doctest-error-code-check exit=0
make profile-test-count-check exit=0
```
