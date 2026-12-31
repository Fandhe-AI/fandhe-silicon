# 加速構造の記述と検査の所在（TASK-2085）

BLAS と TLAS の作成の記述、BLAS の構築の記述、TLAS のインスタンスを、device に触れずに照らす型と関数。
handle・`Tlas`・圧縮の準備の型は [ray-tracing-types.md](ray-tracing-types.md)、スタブは [ray-tracing-stub.md](ray-tracing-stub.md) にある。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| フラグ・方式・索引の形式 | `crates/core/src/ray_tracing/flags.rs` |
| 作成の記述と検査 | `crates/core/src/ray_tracing/create.rs` |
| 構築の記述と検査 | `crates/core/src/ray_tracing/build.rs` |
| インスタンスとその検査 | `crates/core/src/ray_tracing.rs` |
| 公開のパス | `fandhe_silicon_core::ray_tracing` の直下 |
| feature の条件 | 条件なし |

## 型の動き

| 型 | 内容 |
| -- | ---- |
| `AccelerationStructureFlags` | `ALLOW_UPDATE`・`ALLOW_COMPACTION`・`PREFER_FAST_TRACE`・`PREFER_FAST_BUILD`・`LOW_MEMORY`・`USE_TRANSFORM`・`ALLOW_RAY_HIT_VERTEX_RETURN` の集合 |
| `AccelerationStructureGeometryFlags` | `OPAQUE`・`NO_DUPLICATE_ANY_HIT_INVOCATION` の集合 |
| `AccelerationStructureUpdateMode` | `Build`・`PreferUpdate`。`#[non_exhaustive]` |
| `AccelerationStructureIndexFormat` | `Uint16`・`Uint32`。`byte_size` は 2・4。`#[non_exhaustive]` |
| `BlasTriangleSize`・`BlasIndexSize`・`BlasAabbSize` | ジオメトリ 1 つの大きさ |
| `BlasGeometrySizes` | 三角形か AABB の大きさの並び。`#[non_exhaustive]` |
| `CreateBlasDescriptor`・`CreateTlasDescriptor` | ラベル・フラグ・更新の方式。TLAS はインスタンスの最大数も持つ |
| `BlasCountLimits` | ジオメトリの数とプリミティブの数の上限 |
| `BlasTriangleGeometry`・`BlasIndexBuffer`・`BlasTransformBuffer`・`BlasAabbGeometry` | 構築に渡す大きさ・バッファ・位置・間隔 |
| `BlasGeometries` | 三角形か AABB の入力の並び。`#[non_exhaustive]` |
| `BlasBuildEntry`・`CreatedBlas` | 構築の 1 項目と、BLAS の作成のときの記録（フラグと大きさ） |
| `TlasInstance` | BLAS の識別と、公開の欄 `transform`・`custom_data`・`mask` |

- 2 つのフラグの型は `empty`・`is_empty`・`contains` と `|`・`|=` を持つ。中の値を読む口と、値から作る口は無い。
- 検査の関数は状態を持たず、入力を書き換えない。エラーの文は定数で、値と handle を含まない。

## 検査

以下の「拒む」は、断りがなければ `ContractError::InvalidArgument`。外れが複数あるとき、どれを返すかは約束しない。

### 作成

| 関数 | 拒む入力 |
| ---- | -------- |
| `check_create_blas` | `PREFER_FAST_TRACE` と `PREFER_FAST_BUILD` の併用、`ALLOW_UPDATE` の無い `PreferUpdate` |
| `check_create_blas` | 空の並び、頂点・索引・AABB の数が 0 |
| `check_create_blas` | 三角形の索引の数（索引が無ければ頂点の数）が 3 の倍数でない |
| `check_create_blas` | `ALLOW_RAY_HIT_VERTEX_RETURN` があり、三角形の頂点の形式が `Float32x3` でない |
| `check_create_blas` | ジオメトリの数か、プリミティブの数の和が `BlasCountLimits` を超える（和があふれる場合も拒む） |
| `check_create_tlas` | `USE_TRANSFORM` か `ALLOW_COMPACTION`、速さの 2 つの併用、`ALLOW_UPDATE` の無い `PreferUpdate` |
| `check_create_tlas` | `max_instances` が引数の上限を超える（0 は通る） |
| `check_update_allowed` | `ALLOW_UPDATE` が無い |
| `check_vertex_return_capability` | `ALLOW_RAY_HIT_VERTEX_RETURN` があり、能力が足りない（`CapabilityInsufficient`）。フラグが無ければ問い合わせない |

`check_vertex_return_capability` は、作成の記述の検査の後に呼ぶ。

### 構築（`check_blas_builds`）

作成のときの記録と、バッファの長さ・用途は、呼ぶ側の 2 つの関数から受ける。その `Err` はそのまま返す。1 項目でも外れたら全体を拒む。

| 対象 | 拒む入力 |
| ---- | -------- |
| 作成との一致 | 三角形と AABB の種類の違い、ジオメトリの数の違い、頂点の形式・ジオメトリのフラグ・索引の有無と形式の違い、作成より大きい数 |
| 数 | 0、三角形の索引の数（索引が無ければ頂点の数）が 3 の倍数でない |
| 索引 | 大きさの索引の有無と `index` の有無が揃わない |
| 変換（三角形） | `transform` の有無が作成の `USE_TRANSFORM` と揃わない |
| 用途 | 頂点・索引・変換・AABB のバッファに `BLAS_INPUT` が無い |
| 頂点の間隔 | 形式の `byte_size` より小さい、`component_byte_size` の倍数でない |
| AABB の間隔 | 24 より小さい、8 の倍数でない |
| 範囲 | 頂点・索引・AABB の範囲（最初の位置と数に間隔を掛けた値）がバッファを超える・あふれる |
| 変換の位置 | 16 の倍数でない、位置から 48 バイトがバッファを超える・あふれる |
| `u32` | 索引・AABB・変換の先頭のバイト位置が `u32` に入らない |

### インスタンス（`check_tlas_instances`）

空の槽は飛ばす。指す BLAS の作成のフラグは、呼ぶ側の関数から受け、その `Err` はそのまま返す。

- `custom_data` が 24 ビットに収まらなければ拒む。
- `transform` に有限でない値があれば拒む。
- TLAS に `ALLOW_RAY_HIT_VERTEX_RETURN` があり、指す BLAS に無ければ拒む。

## 検査が照らさない物

- 索引のバッファの中身。
- 確保のバイト数。数の上限は引数の値と比べる。
- `BufferHandle` が持つ長さと用途。引数の関数が返す値を使う。
- インスタンスの `mask`。
- 構築の記録。`Ok(())` を受けてから呼ぶ側が行う。

## 試験

| ファイル（`crates/core/` の下） | 内容 |
| ------------------------------- | ---- |
| `tests/ray_tracing_flags.rs` | 定数の区別・全部の組の `contains` と `\|`・`\|=`・更新の方式・索引の形式のバイト長 |
| `tests/ray_tracing_create_checks.rs` | 作成の検査の表、更新を許すかの照らし、能力の照らし |
| `tests/ray_tracing_build_checks.rs` | 構築の検査の表、引数の関数の `Err`、handle の長さと用途を使わないこと |
| `tests/ray_tracing_instance_checks.rs` | インスタンスの検査 |
| `tests/ray_tracing_tlas_instances.rs` | インスタンスの欄と `set_blas`、`Tlas` の槽の操作 |
| `tests/ray_tracing_stub_descriptors.rs` | 検査をスタブの作成と構築につないだ断りと状態の不変（feature `fault-injection`） |
| `tests/common/ray_tracing_create_rows.rs`・`tests/common/ray_tracing_build_rows.rs` | 上の 2 つの表と、スタブの試験が共有する入力の表 |
| `src/ray_tracing/create.rs`（単体試験） | プリミティブの数の和のあふれ |
| `src/ray_tracing/` と `src/ray_tracing.rs`（doctest） | 使用例と、構造体式・網羅の `match` の拒否 |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --test ray_tracing_flags --test ray_tracing_create_checks --test ray_tracing_build_checks --test ray_tracing_instance_checks --test ray_tracing_tlas_instances
cargo test -p fandhe-silicon-core --features fault-injection --test ray_tracing_stub_descriptors
cargo test -p fandhe-silicon-core --lib ray_tracing
cargo test -p fandhe-silicon-core --doc ray_tracing
make check
make verify
make public-api-check
make public-api-webgpu-check
```

## 完了の条件の確かめ（TASK-2085 の 6/6）

private spec 側の記録に従う（ポインタのみ）。
時点のコミット: `a708684d244f664823d226975d2b13a51f9f7e63`。手元の確かめは、このコミットの作業木に本段の文書と `crates/core/src/lib.rs` の doc コメントの差分を当てて、Linux で流した。

| 段 | PR | squash |
| -- | -- | ------ |
| 1/6 | #23610 | `8e9cd15a` |
| 2/6 | #23627 | `cab8493b` |
| 3/6 | #23632 | `84a6e6ac` |
| 4/6 | #23634 | `2d994181` |
| 5/6 | #23645 | `a708684d` |

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 段の squash が時点のコミットにある | 出力 (1) | 終了コードはどれも 0 |
| (2) | 型と検査の試験 | 出力 (2) | 結合試験 70 本、`ray_tracing` で絞った単体試験 2 本と doctest 34 本。どれも 0 failed・0 ignored |
| (3) | スタブのほかの試験 | 出力 (3) | 45 本。どれも 0 failed・0 ignored |
| (4) | 公開面 | 出力 (4) | `wgpu_type_refs_total=0`・`wgpu_other_refs_total=0`・`webgpu_names_total=0` |
| (5) | 依存と CI の設定 | 5 つの squash の親との差と、`make deps-check`（出力 (5)） | 差は `crates/core/Cargo.toml` の `[[test]]` の宣言 1 件だけで、依存の行と CI の設定の差は無い。終了コード 0 |
| (6) | unsafe | 5 つの squash の親との `crates` の差の `unsafe` を含む行と、`crates/core/src/lib.rs` の属性（出力 (6)） | 増減は無い。`forbid(unsafe_code)` がある |
| (7) | 全体の検査 | 出力 (7) | 終了コードはどれも 0 |

検査と試験の対応（結合試験は `crates/core/tests/`）:

| 対象 | 試験 |
| ---- | ---- |
| フラグ・方式・索引の形式 | `tests/ray_tracing_flags.rs` の 12 本 |
| `check_create_blas` | `blas_flags_and_update_mode`・`blas_geometry_shapes`・`blas_vertex_return_needs_float32x3`・`blas_count_limits`・`blas_large_counts_do_not_panic` |
| `check_create_tlas` | `tlas_descriptor_rows` |
| `check_update_allowed` | `update_needs_the_allow_update_flag` |
| `check_vertex_return_capability` | `vertex_return_capability_is_not_queried_without_the_flag`・`vertex_return_capability_queries_only_its_key`・`vertex_return_capability_reports_a_shortage` |
| 構築: 作成との一致・数・索引・変換の有無 | `base_rows_pass`・`triangle_counts_follow_the_creation`・`triangle_attributes_follow_the_creation`・`transform_presence_follows_the_creation_flag`・`aabbs_follow_the_creation`・`kind_and_geometry_count_follow_the_creation` |
| 構築: 用途・間隔・範囲・位置 | `every_input_buffer_requires_the_blas_input_usage`・`vertex_range_stays_in_the_buffer`・`vertex_stride_covers_the_format_and_its_components`・`index_range_stays_in_the_buffer_and_in_u32`・`transform_is_aligned_in_the_buffer_and_in_u32`・`aabb_range_and_stride_are_checked` |
| 構築: 全体の拒否・`Err` の受け渡し・handle の値 | `one_bad_geometry_or_entry_refuses_the_whole_build`・`lookup_errors_come_back_unchanged`・`handle_claims_are_not_read` |
| `check_tlas_instances` | `custom_data_must_fit_in_24_bits`・`every_transform_element_must_be_finite`・`vertex_return_of_the_tlas_requires_it_of_the_blas`・`empty_slots_are_skipped_without_looking_up_a_blas`・`a_later_instance_is_checked_after_an_empty_slot`・`an_error_of_the_blas_lookup_is_returned_as_is`・`any_mask_is_accepted` |
| `TlasInstance` の欄と `set_blas` | `a_new_instance_keeps_the_given_values`・`replacing_the_blas_keeps_the_other_fields` |
| プリミティブの数の和のあふれ | `primitive_sum_that_overflows_is_none`（単体試験） |
| スタブの作成 | `refused_blas_descriptors_leave_the_stub_unchanged`・`refused_tlas_descriptors_leave_the_stub_unchanged`・`a_bad_descriptor_is_reported_before_a_missing_capability`・`a_blas_without_the_compaction_flag_cannot_be_prepared` |
| スタブの構築 | `refused_builds_keep_the_preparation`・`the_argument_check_runs_once_outside_the_lock`・`the_argument_check_is_not_called_before_the_entry_checks_pass`・`a_blas_freed_during_the_argument_check_is_unknown`・`a_loss_during_the_argument_check_refuses_the_build`・`a_refused_submission_keeps_the_wait_and_drives_the_others` |
| スタブで作った値 | `a_slot_at_the_largest_count_does_not_exist`・`instances_of_stub_blases_are_checked` |

出力 (1):

```text
$ for c in 8e9cd15a cab8493b 84a6e6ac 2d994181 a708684d; do git merge-base --is-ancestor $c a708684d; echo "$c exit=$?"; done
8e9cd15a exit=0
cab8493b exit=0
84a6e6ac exit=0
2d994181 exit=0
a708684d exit=0
```

出力 (2)（`running` と `test result:` の行。`finished in` から後は省く）:

```text
$ cargo test -p fandhe-silicon-core --test ray_tracing_flags --test ray_tracing_create_checks --test ray_tracing_build_checks --test ray_tracing_instance_checks --test ray_tracing_tlas_instances
running 15 tests
test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
running 10 tests
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
running 12 tests
test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
running 7 tests
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
running 14 tests
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-core --features fault-injection --test ray_tracing_stub_descriptors
running 12 tests
test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-core --lib ray_tracing
running 2 tests
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 594 filtered out
$ cargo test -p fandhe-silicon-core --doc ray_tracing
running 19 tests
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 383 filtered out
running 15 tests
test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 191 filtered out
```

出力 (3):

```text
$ cargo test -p fandhe-silicon-core --features fault-injection --test ray_tracing_stub --test ray_tracing_stub_compaction
running 13 tests
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
running 25 tests
test result: ok. 25 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
$ cargo test -p fandhe-silicon-core --features fault-injection --lib fault::ray_tracing
running 7 tests
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 608 filtered out
```

出力 (4)（`record:` と `ok:` の行）:

```text
$ make public-api-check
record: commit=a708684d244f664823d226975d2b13a51f9f7e63-dirty documents=10 public_items_total=42930 wgpu_type_refs_total=0 wgpu_other_refs_total=0
ok: 10 public API document(s) checked, no wgpu-family references
$ make public-api-webgpu-check
record: commit=a708684d244f664823d226975d2b13a51f9f7e63-dirty documents=2 public_items_total=11482 public_functions_total=1916 blocking_wait_names_total=0 pipeline_create_functions_total=9 pipeline_input_checked=1 pipeline_input_violations_total=0 interop_documents=2 ext_interop_checked=1 external_interop_items_total=0 semaphore_handle_defined=1 submit_wait_params_total=4 interop_violations_total=0 webgpu_names_total=0 submit_token_checked=1 submit_token_ops_total=25 submit_token_violations_total=0
ok: 2 public API document(s) checked, no blocking-wait names, pipeline input ok, ext-interop ok, submit token ops ok
```

出力 (5):

```text
$ for c in 8e9cd15a cab8493b 84a6e6ac 2d994181 a708684d; do echo "== $c"; git diff -U0 $c^ $c -- Cargo.lock deps-approved.toml Cargo.toml '*/Cargo.toml' .github | grep '^[+-]'; done
== 8e9cd15a
== cab8493b
== 84a6e6ac
== 2d994181
== a708684d
--- a/crates/core/Cargo.toml
+++ b/crates/core/Cargo.toml
+[[test]]
+name = "ray_tracing_stub_descriptors"
+required-features = ["fault-injection"]
+
$ make deps-check > /dev/null 2>&1; echo "exit=$?"
exit=0
```

出力 (6):

```text
$ for c in 8e9cd15a cab8493b 84a6e6ac 2d994181 a708684d; do echo "$c +$(git diff -U0 $c^ $c -- crates | grep '^+' | grep -v -e '^+++ ' -e 'forbid(unsafe_code)' | grep -c unsafe) -$(git diff -U0 $c^ $c -- crates | grep '^-' | grep -v -e '^--- ' -e 'forbid(unsafe_code)' | grep -c unsafe)"; done
8e9cd15a +0 -0
cab8493b +0 -0
84a6e6ac +0 -0
2d994181 +0 -0
a708684d +0 -0
$ git grep -n 'forbid(unsafe_code)' -- crates/core/src/lib.rs
crates/core/src/lib.rs:74:#![forbid(unsafe_code)]
```

出力 (7)（各コマンドの終了コード）:

```text
make check exit=0
make verify exit=0
make public-api-check exit=0
make public-api-webgpu-check exit=0
```
