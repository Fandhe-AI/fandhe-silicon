# 束縛の宣言・束縛の組・配置・パイプラインの配置の公開の型（TASK-419）の所在と本リポの現状

TASK-419 の作業の所在と、本リポの現状の事実を置く。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。
対応づけは TASK-419 のポインタだけにする。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-419。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 公開に足した名前

すべて `crates/core/src/binding.rs`（`fandhe_silicon_core::binding`。feature の条件なし）。

| 名前 | 種類 |
| ---- | ---- |
| `BindingDeclaration` | 構造体（`#[non_exhaustive]`。`binding`・`visibility`・`ty`・`count` が `pub`。`count` は `Option<NonZeroU32>`。`new`（配列でない）か `array`（配列）で作る） |
| `BindingType` | enum（`#[non_exhaustive]`。変種は `Buffer`・`Sampler`・`Texture`・`StorageTexture`・`AccelerationStructure`・`ExternalTexture` の 6 種で、変種も `#[non_exhaustive]`。`buffer`・`sampler`・`texture`・`storage_texture`・`acceleration_structure`・`external_texture` で作る） |
| `BufferBindingType` | enum（`#[non_exhaustive]`。`Uniform`・`Storage { read_only }`） |
| `ShaderStageSet` | 構造体（内部のビットは非公開。`NONE`・単独の 9 値・`VERTEX_FRAGMENT` の定数、`is_empty`・`contains`・`BitOr`・`BitOrAssign`） |
| `BindGroupLayoutFlags` | 構造体（内部のビットは非公開。`NONE`・`NON_UNIFORM_INDEXING` の定数、`is_empty`・`contains`・`BitOr`・`BitOrAssign`） |
| `BindGroupLayoutDescriptor<'a>` | 構造体（`#[non_exhaustive]`。`label`・`entries`・`flags` が `pub`。`new` で作り、`with_flags` で旗を置き換える） |
| `BindGroupLayout` | 構造体（欄は非公開。`entries()`・`flags()` で読む） |
| `PipelineLayoutDescriptor<'a>` | 構造体（`#[non_exhaustive]`。`label`・`bind_group_layouts`・`immediate_size` が `pub`。`new` で作る） |
| `PipelineLayout` | 構造体（欄は非公開。`bind_group_layouts()`・`immediate_size()` で読む。寿命の引数を持たない） |
| `BindingResource<'a>` | enum（`#[non_exhaustive]`。変種は `Buffer`・`Sampler`・`TextureView` の 3 種で、どれも借用で持つ。照らしは [bind-group-buffer-check](bind-group-buffer-check.md)、TASK-2001） |
| `BufferBinding<'a>` | 構造体（`#[non_exhaustive]`。`buffer`・`offset`・`size` が `pub`。`size` は `Option<NonZeroU64>`。`new` で作る） |
| `BindGroupEntry<'a>` | 構造体（`#[non_exhaustive]`。`binding`・`resource` が `pub`。`new` で作る） |
| `BindGroupDescriptor<'a>` | 構造体（`#[non_exhaustive]`。`label`・`layout`・`entries` が `pub`。`new` で作る。TASK-152） |
| `BindGroup<'a>` | 構造体（欄は非公開。`Clone`・`Copy` なし。`layout()`・`entries()` で読む） |
| `__backend_new`・`__backend_device_id` | `BindGroupLayout`・`PipelineLayout`・`BindGroup` の `#[doc(hidden)]` の口（背後実装向け） |

## 本リポの現状

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 束縛の種類 | `BindingType` の変種は `Buffer`・`Sampler`・`Texture`・`StorageTexture`・`AccelerationStructure`・`ExternalTexture` の 6 種。読み書きの別は `BufferBindingType::Storage { read_only }` の中にある | `crates/core/tests/binding_types.rs`（6 種の組み立て関数の生成・照合・等価性。`binding_types.rs` の `rest_binding_type_constructors_build_matching_variants`）、`docs/binding-type-check.md` |
| 配列の宣言と旗 | `array` で作る宣言は要素の数 `count` を持ち、`new` の宣言は `None`。要素の数 0 は型で表せない。配置は宣言の要素の数と旗をそのまま写す（TASK-1147） | `crates/core/tests/binding_array_declaration.rs`、rustdoc の `compile_fail,E0308`・`E0423` |
| 可視性 | `ShaderStageSet` の単独の定数 9 値は互いに重ならず、`VERTEX_FRAGMENT` は `VERTEX | FRAGMENT` に等しい。ビット列から値は作れない（`bits`・`empty` と照らしの関数は TASK-2000 の節） | `binding_types.rs`、rustdoc の `compile_fail,E0423` |
| 構築の口 | 外の crate は `#[non_exhaustive]` の型を構造体式で作れず、`new`・`BindingDeclaration::array` と、`BindingType` の 6 種の組み立て関数（`buffer`・`sampler`・`texture`・`storage_texture`・`acceleration_structure`・`external_texture`）を使う | rustdoc の `compile_fail,E0639` |
| 網羅の `match` | `BindingType`・`BufferBindingType`・`BindingResource` の `match` は `_` の腕が要る | `crates/core/tests/binding_non_exhaustive.rs`、rustdoc の `compile_fail,E0004` |
| 純粋なデータ | `BindGroupLayout`・`PipelineLayout` は宣言・配置の写しを持ち、作った元の値を落としても読める。`Clone` と `PartialEq` を持つ | `binding_types.rs` |
| 組の借用 | `BindGroup` は配置と資源を借用し、`Clone` を持たない。組が生きている間は資源・配置を手放せない。`create_bind_group` で作った組は、記述子の寿命 `'a` により項目の並びと `label` も手放せない | rustdoc の `compile_fail,E0599`・`E0505`・`E0597`（`binding.rs`・`binding/ops.rs`） |
| 項目の写し | `BindGroup::__backend_new` は項目を複製して持ち、呼び手の配列を借用し続けない | `binding_types.rs` |
| 検査 | `__backend_new` は番号の重なり・`immediate_size`・種類と資源の食い違いなどを検査せず、渡された値をそのまま写す。読み出しも渡された値を返すだけで失敗しない | `binding_types.rs`（渡した値が読めること・重なる番号や 4 の倍数でない `immediate_size` などもそのまま写すこと） |
| 作る操作と下位の API | 値を作る操作の口は `BindingOps`（下の節）。`binding` モジュールに下位の API へ渡す口は無い（`bits`・`empty` と可視性の照らしの関数、それが返す `Result` は TASK-2000 の節） | `crates/core/src/binding.rs`・`binding/ops.rs` |
| 外部依存 | 足していない（`Cargo.lock`・`deps-approved.toml` は変更なし）。`unsafe` は無い | `make deps-check` |

## 対応するテスト

| テスト | 内容 |
| ------ | ---- |
| `crates/core/tests/binding_types.rs` | 宣言の欄と複製、種類の区別と `match`、可視性の重ならない定数と和、2 つの配置の写しと空き、組の配置の借用と項目の写し |
| `crates/core/tests/binding_array_declaration.rs` | 配列の宣言の欄と等価性、旗の集合、記述子と配置の旗、パイプラインの配置への写し、配列の宣言での可視性の照らし（TASK-1147） |
| `crates/core/tests/binding_non_exhaustive.rs` | 5 つの列挙（`BindingType`・`SamplerBindingType`・`TextureSampleType`・`BufferBindingType`・`BindingResource`）が別の crate から `_` の腕つきでだけ `match` できること |
| `binding.rs` の rustdoc（`compile_fail,E0639`） | 宣言・種類の変種・3 つの記述子・`BufferBinding`・`BindGroupEntry` の構造体式が拒まれること。それぞれ通る書き方の陽性対照つき |
| 同（`compile_fail,E0004`・`E0423`） | `_` の腕のない `match`、`ShaderStageSet(1)`・`BindGroupLayoutFlags(1)` が拒まれること |
| 同（`compile_fail,E0451`） | `BindGroupLayout`・`PipelineLayout`・`BindGroup` の構造体式が拒まれること |
| 同（`compile_fail,E0599`・`E0505`・`E0597`） | `BindGroup` の `clone`、組が生きている間の資源・配置の手放しが拒まれること。資源を組の後に手放す書き方の陽性対照つき |

## 確かめ方

```bash
cargo test -p fandhe-silicon-core --test binding_types --test binding_non_exhaustive
cargo test -p fandhe-silicon-core --doc binding
make verify && make check && make deny
make public-api-check && make public-name-check && make public-api-webgpu-check && make wasm-verify
```

## 値を作る操作の口（TASK-152）

`binding::BindingOps`（`crates/core/src/binding/ops.rs`）は `create_bind_group_layout`・`create_pipeline_layout`・`create_bind_group` を持ち、`Device::bindings` が返す。feature の条件はなく、`Device::bindings` の既定は `None`。

- 包む型: `ScopedDevice` は中の口へ渡し、エラーを範囲に記録し、記録には個数と `immediate_size` だけを書く（`label` は書かない）。`ValidationLayer`・`SharedDevice`・`CallProbe` は中の口を返す。
- `StubDevice`: `CpuOnly` は `None`。ほかは `Some` で、記述子を照らさず値を作る。
- `label`: 3 つの記述子が持つ。作る値は持たないので、配置の `==` に影響しない。組の記述子の `label` は組と同じ寿命 `'a` で借りるので、組より長く生きる必要がある。
- 能力の問合せの鍵: `capability::API_DEVICE_CREATE_BIND_GROUP`・`API_DEVICE_CREATE_BIND_GROUP_LAYOUT`・`API_DEVICE_CREATE_PIPELINE_LAYOUT`。
- 試験: `binding_device_default.rs`・`stub_device_bindings.rs`・`scoped_device_forward.rs`・`validation_layer_forward.rs`・`device_trace_ops.rs` の `binding_labels_are_not_written`。

確かめ方は `cargo test -p fandhe-silicon-core --features test-support --test stub_device_bindings --test binding_device_default`。

Metal・Vulkan・CUDA・GL の device は `Some` を返す（本体は `crates/contract/src/binding_ops.rs`。GL だけの違いは [gl-bind-group](gl-bind-group.md)）。

- エラー: ロストは `DeviceLost`、別の device の配置と資源は `DeviceMismatch`。`label` の NUL・番号の重なり・項目の食い違い・範囲・解放済みのバッファ・用途の不足・宣言の種類の誤り（`check_binding_type`）は `InvalidArgument`。段の能力の不足は `Unsupported` か `CapabilityInsufficient`。加速構造・外部テクスチャの束縛の能力の不足は `CapabilityInsufficient`。
- サンプラーと view の資源（`BindingResource::Sampler`・`TextureView`）の項目は、下位の API を呼ばずに `Unsupported`（TASK-2001）。
- 長さと用途は device の表の値で照らす。上限と `offset` の整列は照らさない。0 でない `immediate_size` は `Unsupported`（4 の倍数でなければ `InvalidArgument`）。
- 鍵 3 つは `S2`（Metal・Vulkan は能力の捕捉が無いと `S0`）。
- 試験: `binding_ops.rs` の単体試験、`tests/binding_ops_wiring.rs`。背後実装をまたぐ手順は `tests/common/bindings.rs` にあり、`tests/backend_{metal,vulkan,cuda}_bindings.rs`（`#[ignore]`）と GL の単体試験（`backend_gl::device::bind_groups::tests`。模擬の device）が呼ぶ。

## 値を作る操作の口の確かめ（TASK-152 の 4/4）

下の件数は `cargo test` の出力の件数で、`fc56a0d358c9537cf919cd1e2b7fabb4accb35fc` の `crates`・`Cargo.lock`（3/4 の squash `0defc306eb081fbf4ad073ad2a5ae845e6abc1f1` と同じ内容）で測った。

### 試験の名前と所在

| ファイル | 名前 |
| -------- | ---- |
| `crates/core/tests/stub_device_bindings.rs` | `bindings_is_none_for_cpu_only`・`the_three_operations_return_what_was_described`・`the_descriptors_take_a_label`・`a_label_does_not_change_a_layout`・`bindings_is_callable_through_dyn_device`・`the_capability_keys_are_fixed` |
| `crates/core/tests/binding_device_default.rs` | `bindings_defaults_to_none` |
| `crates/contract/src/binding_ops.rs` の単体試験 | `a_lost_device_is_reported_first`・`layouts_and_resources_of_another_device_are_refused`・`a_repeated_binding_number_is_refused`・`a_contradictory_declaration_is_refused`・`a_binding_type_the_device_does_not_offer_is_refused`・`missing_extra_and_repeated_entries_are_refused`・`a_range_past_the_buffer_is_refused`・`a_released_buffer_is_refused`・`a_buffer_without_the_usage_is_refused`・`a_uniform_declaration_asks_for_the_uniform_usage`・`a_label_with_a_nul_is_refused_without_its_text`・`an_immediate_size_is_refused_unless_it_is_zero`・`a_stage_the_device_does_not_offer_is_refused`・`the_create_keys_have_two_values` |
| `crates/contract/tests/binding_ops_wiring.rs` | `each_backend_returns_its_device_as_the_port`・`the_shared_metal_device_forwards_the_port` |
| `crates/contract/tests/backend_{metal,vulkan,cuda}_bindings.rs` | 各ファイルに `the_device_makes_a_layout_a_pipeline_layout_and_a_group`・`a_freed_buffer_and_a_foreign_layout_are_refused` |

### 試験の件数

表の `core`・`contract` は `cargo test -p fandhe-silicon-core`・`cargo test -p fandhe-silicon-contract` の略。どれも終了コードは 0。

| コマンド | passed | failed | ignored |
| -------- | ------ | ------ | ------- |
| `core --features test-support --test stub_device_bindings` | 6 | 0 | 0 |
| `core --features test-support --test binding_device_default` | 1 | 0 | 0 |
| `core --features test-support,api-validation --test scoped_device_forward` | 19 | 0 | 0 |
| `core --features test-support,api-validation --test scoped_device_scopes` | 11 | 0 | 0 |
| `core --features test-support,api-validation --test validation_layer_forward` | 21 | 0 | 0 |
| `core --features test-support --test device_trace_ops binding_labels_are_not_written` | 1 | 0 | 0 |
| `core --test binding_group_check` | 13 | 0 | 0 |
| `core --doc binding::ops` | 7 | 0 | 0 |
| `contract --features backend-vulkan,backend-cuda --lib binding_ops::` | 14 | 0 | 0 |
| `contract --test binding_ops_wiring` | 2 | 0 | 0 |
| `contract --features backend-vulkan,backend-cuda --test backend_vulkan_bindings` | 0 | 0 | 2 |
| `contract --features backend-vulkan,backend-cuda --test backend_cuda_bindings` | 0 | 0 | 2 |

`backend_{metal,vulkan,cuda}_bindings.rs` の 6 本は device が要る `#[ignore]` の試験（行頭の属性は各ファイルに 2）で、ここでは流していない。`backend_metal_bindings.rs` は macOS 向けだけで、`make darwin-clippy` の型検査に含まれる。

### ほかの検査

次はどれも終了コードが 0。

```bash
make check && make verify && make deny && make deps-check
make public-api-check && make public-api-webgpu-check && make public-name-check
make doctest-error-code-check && make profile-test-count-check && make exec-surface-check
make darwin-clippy && make wasm-verify && make build-profiles
```

### 依存と unsafe の差

各段の squash そのものの差で測った。

| 段 | squash | 依存の差（ルートの `Cargo.toml`・`Cargo.lock`・`deps-approved.toml`） | `crates` の変更行のうち `unsafe` を含む行 | 行頭が `#[ignore` の追加行 |
| -- | ------ | ------------------------------------------------------------------ | ------------------------------------------ | -------------------------- |
| 1/4 | `42653265` | 0 行 | 0 | 0 |
| 2/4 | `2ff141ab` | 0 行 | 0 | 0 |
| 3/4 | `0defc306` | 0 行 | 1（`binding_ops.rs` の doc コメント） | 6 |

### CI の run

| 項目 | 値 |
| ---- | -- |
| 3/4 を祖先に持つ main の push の run | `52672172077` |
| run の head | `91a46001733a28e44accd6ea1a27347ef02bb218` |
| 結論 | success |

3/4 の squash 自身の push の run（`52670897489`）の結論は cancelled。

## 可視性の値の口と照らしの関数（TASK-2000）

置き場は `crates/core/src/binding/visibility_check.rs`（`ShaderStageSet` の 2 つの口は `binding.rs`）。公開のパスは `binding::`。

| 名前 | 種類 | 内容 |
| ---- | ---- | ---- |
| `ShaderStageSet::empty` | 関数 | 空の集合（`NONE` と等しい） |
| `ShaderStageSet::bits` | 関数 | ビットの値を返す |
| `visibility_requirements` | 関数 | 可視性が要る機能の要求の列（mesh 系が先、ray tracing 系が後。段階は呼び手が渡す） |
| `check_visibility_capability` | 関数 | 描画の口が無いと `COMPUTE` 以外を拒み、あれば要求を能力の問合せに当てる |
| `StageBindings`・`StageUse` | 型 | 段と、その段が使う束縛（取り出した列か、取り出していないか） |
| `validate_stage_visibility` | 関数 | 配置に対し、段ごとの使用の可視性を照らす |

- 拒否の値は、描画の口が無いときが `Unsupported`、機能の不足が `CapabilityInsufficient`、段の照らしが `InvalidArgument`（文字列の頭は `C2:`）
- 取り出していない段は、配置のすべての項目を使うものとして照らす。同じ番号の項目が複数あるときは、すべてが段を含むときだけ通る
- 確かめ方: `cargo test -p fandhe-silicon-core --doc binding` と `cargo test -p fandhe-silicon-core --lib visibility_check`

## 可視性の値と照らしの試験（TASK-2000）

試験は `crates/core/tests/binding_visibility.rs`。外の crate から公開のパスだけで次を確かめる。

- 値の固定: 11 個の定数のビット、単独の 9 値が互いに重ならないこと、空の集合と和
- 能力の照らし: 描画の口が無いときの `Unsupported`、機能の不足の `CapabilityInsufficient`（欄は 3 つとも完全一致）、要求の順と段階が呼び手の渡す値であること、`NONE`・`COMPUTE` では能力を問い合わせないこと
- 段の照らし: 取り出していない段と取り出した段の拒否、単独でない段の拒否、段・グループ・束縛の番号の小さい順、`None` のグループの扱い、文字列の全文の固定、入力を変えないこと

確かめ方: `cargo test -p fandhe-silicon-core --test binding_visibility`

## 完了の条件の確かめ（4/4）

引く対象は `b5b15d2356dedfef06990f26db846918d3f75fea`（3/4 の squash）。下の件数は、このコミットに対する `git grep` の出力の行数と、`cargo test` の出力の件数。

### 型・関数・試験の所在

`git grep -nE '^ *(pub )?(const )?(fn|struct|enum) <名前>\b' <コミット> -- <ファイル>` を名前ごとに引いた。どれも 1 件。

| 種別 | ファイル | 名前 | 件数 |
| ---- | -------- | ---- | ---- |
| 口 2 | `crates/core/src/binding.rs` | `empty`・`bits` | 各 1 |
| 関数 3 | `crates/core/src/binding/visibility_check.rs` | `visibility_requirements`・`check_visibility_capability`・`validate_stage_visibility` | 各 1 |
| 型 2 | 同上 | `StageBindings`・`StageUse` | 各 1 |
| module の中の試験 8 | 同上 | `requirements_order_mesh_before_ray`・`capability_insufficient_returns_first_shortfall`・`non_single_stage_is_rejected`・`not_extracted_reports_minimum_group_and_binding`・`extracted_missing_and_minimum_and_duplicates`・`stages_are_checked_in_contract_bit_order`・`capability_without_graphics_boundaries`・`empty_layout_slots_are_skipped` | 各 1 |
| 外の crate の試験 12 | `crates/core/tests/binding_visibility.rs` | `constant_bits_are_fixed`・`none_is_empty_and_union_is_bitwise_or`・`requirements_follow_mesh_then_ray_order`・`without_graphics_only_none_and_compute_pass`・`with_graphics_missing_features_are_reported_with_their_levels`・`required_levels_come_from_the_callback`・`not_extracted_requires_every_entry_to_include_the_stage`・`extracted_checks_presence_and_visibility`・`stage_must_be_a_single_stage_and_is_checked_first`・`violations_are_reported_in_stage_group_binding_order`・`empty_group_slots_are_skipped_or_missing`・`validation_does_not_change_its_inputs` | 各 1 |

### 試験の件数

| コマンド | passed | failed | ignored |
| -------- | ------ | ------ | ------- |
| `cargo test -p fandhe-silicon-core --test binding_visibility` | 12 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --lib visibility_check` | 8 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --doc binding` | 16 | 0 | 0 |

### `make public-api-check`

最終行は `ok: 10 public API document(s) checked, no wgpu-family references`。

### `#[ignore]` の数

行頭の `#[ignore` の属性は、`visibility_check.rs` と `binding_visibility.rs` のどちらも 0。

### 依存と unsafe の差

各段の squash そのものの差で測った。

| 段 | squash | 依存の差（ルートの `Cargo.toml`・`Cargo.lock`・`deps-approved.toml`） | `crates` の変更行のうち `unsafe` を含む行 | 同じく `#[ignore` を含む行 |
| -- | ------ | ------------------------------------------------------------------ | ------------------------------------------ | -------------------------- |
| 2/4 | `081762c9` | 0 行 | 0 | 0 |
| 3/4 | `b5b15d23` | 0 行 | 0 | 0 |

### CI の run

| 項目 | 値 |
| ---- | -- |
| 3/4 の squash | `b5b15d2356dedfef06990f26db846918d3f75fea` |
| 3/4 を祖先に持つ main の push の run | `50220627091` |
| run の head | `3c75f837605667b673a16faf73bc7edb0f55df01` |
| 結論 | success |

3/4 の squash 自身の push の run（`50219125777`）の結論は cancelled。

### 変換の表の試験（#22492）

このブランチの作業木に対する `git grep` と `cargo test` の件数。`git grep -nE '^ *fn <名前>\b' -- crates/core/tests/binding_visibility.rs` の件数は次のとおり。

| 試験 | 件数 |
| ---- | ---- |
| `conversion_table_columns_match_by_name` | 1 |
| `conversion_table_changes_only_six_stages` | 1 |
| `conversion_drops_values_with_unknown_bits` | 1 |

`cargo test -p fandhe-silicon-core --test binding_visibility` は passed 15・failed 0・ignored 0。

TASK-2004 の束縛の能力の鍵と配列の配置は [binding-array-layout.md](binding-array-layout.md) に置く。

## 束縛の配列の型と試験の所在（TASK-1147）

引く対象は `a6a39f2f78914607650188deea1bdf3e99b11b90`（1/2 の squash）。下の件数は、`git grep` の出力の行数と、`cargo test` の出力の件数。

### 型・関数・試験の所在

名前ごとに次の式で引いた。

- 型・関数・試験: `git grep -nE '^ *(pub )?(const )?(fn|struct|enum) <名前>\b' <コミット> -- <ファイル>`
- 定数: `git grep -nE '^ *pub const <名前>\b' <コミット> -- <ファイル>`
- 欄: `git grep -nE '^ *pub <名前>:' <コミット> -- <ファイル>`

| 種別 | ファイル | 名前 | 件数 |
| ---- | -------- | ---- | ---- |
| 型 1 | `crates/core/src/binding.rs` | `BindGroupLayoutFlags` | 1 |
| 関数 3 | 同上 | `array`・`with_flags`・`flags` | 各 1 |
| 関数 4（`ShaderStageSet` と `BindGroupLayoutFlags` の 2 つの impl にある） | 同上 | `is_empty`・`contains`・`bitor`・`bitor_assign` | 各 2 |
| 定数 1 | 同上 | `NON_UNIFORM_INDEXING` | 1 |
| 定数 1（同じく 2 つの impl にある） | 同上 | `NONE` | 2 |
| 欄 2 | 同上 | `count`（`BindingDeclaration`）・`flags`（`BindGroupLayoutDescriptor`） | 各 1 |
| 外の crate の試験 8 | `crates/core/tests/binding_array_declaration.rs` | `array_keeps_fields_for_every_binding_type`・`zero_count_is_not_representable`・`count_distinguishes_declarations`・`flags_are_a_set`・`descriptor_flags_default_to_none_and_with_flags_keeps_entries`・`layout_copies_declarations_and_flags`・`pipeline_layout_keeps_flags_and_counts`・`stage_visibility_result_is_same_for_arrays` | 各 1 |

### 試験の件数

このブランチの作業木で流した。`binding.rs`・`binding/` と下の 4 つの試験のファイルは、引く対象との差が 0。

| コマンド | passed | failed | ignored |
| -------- | ------ | ------ | ------- |
| `cargo test -p fandhe-silicon-core --test binding_array_declaration` | 8 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --test binding_types` | 8 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --test binding_non_exhaustive` | 5 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --test binding_visibility` | 15 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --doc binding`（`test result` の 1 行目） | 35 | 0 | 0 |
| 同（`test result` の 2 行目） | 21 | 0 | 0 |

### `make public-api-check`

最終行は `ok: 10 public API document(s) checked, no wgpu-family references`。

### `#[ignore]` の数

行頭の `#[ignore` の属性は、`binding.rs` と `binding_array_declaration.rs` のどちらも 0。

### 依存と unsafe の差

1/2 の squash そのものの差（`a6a39f2f^..a6a39f2f`）で測った。

| 項目 | 値 |
| ---- | -- |
| `Cargo.toml`・`Cargo.lock`・`deps-approved.toml`・`deny.toml` の差 | 0 行 |
| `crates` の変更行のうち `unsafe` を含む行 | 0 |
| 同じく `#[ignore` を含む行 | 0 |

### CI の run

| 項目 | 値 |
| ---- | -- |
| 1/2 の squash | `a6a39f2f78914607650188deea1bdf3e99b11b90` |
| 1/2 を祖先に持つ main の push の run | `50985233921` |
| run の head | `a6a39f2f78914607650188deea1bdf3e99b11b90` |
| 結論 | success |

### この module が持たないもの

`BindingResource` の変種は単体の資源だけで配列の資源の変種は無く、配列の宣言について種類ごとの可否を照らす処理も `binding` の module に無い。

## 関連

storage texture の束縛のアクセスの値の型 `StorageTextureAccess` と、束縛の用途・シェーダーとの照合の純粋関数は `texture` モジュールにある（[storage-texture-access.md](storage-texture-access.md)、TASK-1944）。今の `BindingType` の変種は 6 種である（[binding-type-check.md](binding-type-check.md)、TASK-1999）。

バッファの範囲・全体から `BufferBinding`・`BindingResource` を作る口は `memory` モジュールにある（[buffer-slice.md](buffer-slice.md)、TASK-311）。
