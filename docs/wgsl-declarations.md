# WGSL の宣言の受理（TASK-1625）

private spec 側の記録に従う（ポインタのみ）。

## 所在

- `crates/core/src/wgsl/type_rules.rs`。公開のパスは `fandhe_silicon_core::wgsl`（feature `wgsl`）
- `AddressSpace::from_name(name, access)` は `crates/core/src/wgsl/acceptance.rs`。9 つの綴りの完全一致で、`storage` はアクセスが無ければ `Read`、`storage` のほかにアクセスがあれば `None`

## 型とアドレス空間とテクスチャ型の入口

| 関数 | 入力 | 返し |
| ---- | ---- | ---- |
| `check_scalar_type` | 数値型・変数の空間・`enable` の集合 | `Result<(), ContractError>` |
| `check_opaque_type` | 名前・`vertex_return`・`enable` の集合 | 同上 |
| `check_address_space` | 空間・ステージの集合・書き込みを含むか・`enable` の集合 | 同上 |
| `check_texture_type` | 名前 | 同上 |
| `storage_texel_format` | 形式の綴り | `Option<TextureFormat>` |
| `check_storage_texture_type` | 名前・形式・アクセス・ステージの集合 | `Result<(), ContractError>` |

- 判定の関数は最後の引数の前に `Option<DiagnosticLocation>` を受け、最後の引数は能力
- 照らす順は、表に無い名前、宣言、ステージ、型・アクセスの規則、能力。最初に外れた 1 件だけを返し、能力より前の拒否では能力を問い合わせない
- 拒否は `ContractError::ArtifactRejected`（`kind` は `"wgsl"`）。文言の句は `language item not recognized: `・`language rule not satisfied: `・`language item not supported by device: `
- 空のステージの集合では、ステージの規則と書き込みの機能を当てない
- `check_storage_texture_type` は `Capabilities::texture_format_features` を能力の最後に 1 回だけ呼び、形式ごとの値を返さない device ではどの組も拒む。`requires` の宣言は見ない
- どの関数も状態・ファイル・背後実装に触れず、panic しない。`unsafe`・依存・I/O は無い

## 試験

所在は `crates/core/src/wgsl/type_rules.rs` と `acceptance.rs` の `tests`、`check_scalar_type` の doctest。
形式の綴りの写し、テクスチャ型の名前と能力、宣言・空間・ステージの拒否、書き込みの機能、storage texture の照らす順を、リテラルの期待で確かめる。

## メモリレイアウト

所在は `crates/core/src/wgsl/host_layout.rs`。公開のパスは `fandhe_silicon_core::wgsl`（feature `wgsl`）。

| 名前 | 入力 | 返し |
| ---- | ---- | ---- |
| `HostLayout::scalar`・`vector`・`matrix`・`array`・`structure` | 数値型・成分数・個数・`StructMember` の列 | `Result<HostLayout, ContractError>` |
| `HostLayout::align`・`size` | なし | 整列と大きさ（実行時の長さは `None`） |
| `StructMember::new`・`with_size`・`with_align` | 型の値と `@size`・`@align` | `StructMember` |
| `check_host_layout` | 組み立てた値・アドレス空間 | `Result<(), ContractError>` |

- 型の木は作らず、値を下から順に組み立てる。再帰の関数は無い。`atomic<T>` は `T` の値を使う
- 組み立ての中の照らす順は、型（`type`）、レイアウト（`layout`）。`check_host_layout` の照らす順は、空間、アクセス、レイアウト
- 拒否は `ContractError::ArtifactRejected`（`kind` は `"wgsl"`）。文言の句は `language rule not satisfied: `。語は種類の名前（`scalar`・`vector`・`matrix`・`array`・`struct`）で、利用者の名前は載せない。空間の拒否の語は空間の綴り
- 位置の前置きは付かない。能力は問い合わせない
- uniform の規則に外れる値は組み立てを通り、`check_host_layout` で返す
- 計算は全部 `checked_*`。溢れるか、大きさ・offset が `i32::MAX` を超えたら `layout` で拒む。どの関数も panic しない。`unsafe`・依存・I/O は無い

所在の試験は `host_layout.rs` の `tests` と `HostLayout` の doctest。
数値型・ベクトル・行列の表、配列・構造体の大きさ、uniform の規則、属性、実行時の長さ、溢れの境、空間、深い入れ子を、リテラルの期待で確かめる。

## 組み込み値と補間

所在は `crates/core/src/wgsl/stage_io.rs`。公開のパスは `fandhe_silicon_core::wgsl`（feature `wgsl`）。

| 名前 | 入力 | 返し |
| ---- | ---- | ---- |
| `check_builtin_value` | `BuiltinValueUse`（名前・入口点の段 1 つ・向き・型。大きさと task からの受け渡しは任意）・`EnabledExtensions`・`Capabilities` | `Result<(), ContractError>` |
| `check_interpolation` | `InterpolationUse`（段・向き・型。補間とサンプリングは任意）・`EnabledExtensions`・`Capabilities` | `Result<(), ContractError>` |
| `Interpolation::from_name`・`InterpolationSampling::from_name` | WGSL の綴り | `Option<Self>`（大文字と小文字を区別する完全一致） |

- `check_builtin_value` の照らす順は、表に無い名前、段の数（1 つだけ。`stage`）、`enable` の宣言、ステージ（`stage`）、向き（`direction`）、型（`type`）、ワークグループの大きさ（`workgroup size`）・task からの受け渡し（`task payload`）、能力。語は値の名前
- `vertices`・`primitives` は型を見ない。大きさや受け渡しの有無が渡されないときは、それを要る値を拒む
- `check_interpolation` の照らす順は、段の数、`per_vertex` の宣言・ステージ・向き・型、他の補間の型、補間の組（`interpolation`）、能力。語は `flat, sample` の形。補間が無ければ `interpolate`
- 整数の成分は、頂点の出力・mesh の頂点とプリミティブの出力・fragment の入力で `flat` を要る
- 拒否は `ContractError::ArtifactRejected`（`kind` は `"wgsl"`）。文言の句は `language item not recognized: `・`language rule not satisfied: `・`language item not supported by device: `
- 能力は、宣言・規則を全部通った後にだけ鍵ごとに順に問い合わせる。`requires` の宣言は見ない
- どの関数も状態・ファイル・背後実装に触れず、panic しない。`unsafe`・依存・I/O は無い

所在の試験は `stage_io.rs` の `tests`。値の数と名前の重複、綴りの往復、段の数・名前・向き・大きさ・`per_vertex`・整数の `flat` の拒否と、能力より前の拒否で問合せが 0 回であることを確かめる。

## 組み込み値と補間の試験

所在は `crates/core/tests/wgsl_declarations.rs`（feature `wgsl` と `test-support` が要る）。公開のパスだけを使い、能力は `CapabilityTable`、引いた鍵の並びは `StepLog` から読む。

```sh
cargo test -p fandhe-silicon-core --features wgsl,test-support --test wgsl_declarations
```

- 全部の値を、9 つの段と 5 つの向きの全組に当て、受理・拒否と引いた鍵の並びを照らす。ワークグループの大きさ（`[8, 1, 1]`・`[8, 2, 1]`・`[8, 1, 2]`・渡さない）と task からの受け渡しの有無も変える
- `enable` の宣言を 1 つずつ欠いた集合と、能力の鍵を 1 つずつ `S0` にした表で、拒否の `reason` の全文と鍵の並びを照らす。`ProvidedBySameGpu` の拒否には理由の名前だけが載り、背後実装の名前は載らない
- 型が違う値は `type` で拒み、`vertices` と `primitives` だけは型を見ない。`clip_distances` は個数 1〜8 だけを通す
- mesh の頂点の出力とプリミティブの出力の両方で、`position` と `clip_distances` を受ける。`primitive_index` はプリミティブの出力だけで受ける
- 補間は、補間 4 個と「なし」、サンプリング 5 個と「なし」の 30 通りを照らす。整数の成分は、補間を要る 4 か所で `flat` だけを通す。`per_vertex` は宣言・ステージ・向き・型・機能を順に照らす
- 表に無い名前（空文字・65 バイト・非 ASCII を含む）と、段が 0 個・2 つ以上の入力は、能力を問い合わせずに拒む
- 期待の語・機能名・`reason` は試験の中にリテラルで書き、実装の表を呼んで作らない

## 型とアドレス空間とテクスチャ型の試験

所在は `crates/core/tests/wgsl_declarations.rs`（feature `wgsl` と `test-support` が要る。流し方は上の節と同じ）。公開のパスだけを使い、鍵の並びは `StepLog` から読む。

- 数値型 10 個を、空間なしと 11 個の空間、宣言の有無、段階 14 通り（`S0`〜`S6`、`Unsupported` の理由 3 つ、`ProvidedBySameGpu` の背後実装 4 つ）に当てる。照らす順は宣言、空間、能力。能力を要らない型は鍵を引かず、拒否の文言に背後実装の名前は載らない
- 名前だけの型は、`vertex_return` と 3 つの宣言の全 8 通り、能力の鍵の欠け方 6 通りで、宣言、型の規則、能力の順に照らす。表に無い名前は能力を引かずに拒み、載せられない名前はバイト数にする
- 空間 11 個を、9 つの単独の段、段の和、空の集合、`writes` の真偽、宣言の有無に当てる。順は宣言、段、書き込み、能力。空の集合は段の規則と書き込みの鍵を当てず、宣言と能力は照らす
- 書き込める storage の鍵は頂点と fragment の段だけが引き、`writes` に依らない。頂点と fragment の和で両方欠ければ頂点の鍵を返す。`Storage(Read)` は鍵を引かず、`Storage(Write)` は鍵を引く前に拒む
- テクスチャ型 13 個は鍵の有無で通る・拒むを照らし、storage の 4 個は `check_texture_type` では `operand`、`check_storage_texture_type` にほかの 13 個を渡すと表に無い名前で拒む
- storage の形式 41 個の綴りを `storage_texel_format` の返しと照らし、41 個の外の綴りは `None`
- 形式 41 個とアクセス 4 個は、形式ごとの値を全部 `S2` で返す device で通る。形式・アクセスの鍵と要素を 1 つずつ欠くと欠けたものの名前で拒む。`R64Uint` の `atomic` は形式の鍵だけを引く
- 書き込みの鍵は `ReadOnly` 以外が頂点と fragment で引く。形式やアクセスの鍵が欠ければそちらが先に返る
- 形式ごとの値を返さない device では、どの組も要素の欠けで拒み、形式の鍵を 1 回だけ引く。形式ごとの値の呼び出しは 1 回までで、表に無い名前と `operand` の拒否では 0 回
- 期待の語・鍵・段階の文言は試験の中にリテラルで書き、実装の表を呼んで作らない

## メモリレイアウトの試験

所在は `crates/core/tests/wgsl_declarations.rs`（feature `wgsl` と `test-support` が要る。流し方は上の節と同じ）。公開のパスだけを使う。

- 数値型 9 個の整列と大きさ、ベクトルの成分数 2〜4、行列の列数・行数 2〜4 と浮動小数点の成分だけを通す規則を照らす。`Bool` は型の規則が成分数の規則より先に拒む
- 配列は要素の stride で大きさが決まり、uniform は 16 バイトの stride を求める。構造体のメンバーは整列した offset に置かれ、全体は最大の整列へ切り上がる
- uniform は入れ子の構造体の前後の 16 バイトの間隔と、幅の狭い配列を入れ子のどの段でも拒み、拒否の語はいちばん外の種類になる。storage は求めない
- `@align` は 2 の冪で元の整列以上の値だけを通し、`@size` は 2 の冪でなくても元の大きさ以上なら通す。どちらも次の offset に効く
- 実行時の長さは storage の構造体の最後の配列だけが持てる。uniform と immediate は拒み、配列の要素や構造体のメンバーにはできない
- 個数 0、空の構造体、`u32` の溢れ、`i32::MAX` 超えは panic せずに拒む。1 万段の入れ子も返る
- 空間、アクセス、レイアウトの順に照らし、拒否の語は空間の綴りになる
- 期待の整列・大きさ・語・文言は試験の中にリテラルで書き、実装の表を呼んで作らない

## 完了の条件の確かめ

本書の節は、本リポで観測できる値だけを書く。完了の条件の正は private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-1625）。

### 名前の `git grep` の件数

`git grep -n -w '<名前>' -- crates/core` の行数（公開の型・口・試験の名前。基準の tree で引いた値）。2/8 の `from_name` だけは `git grep -n 'fn from_name' -- crates/core/src/wgsl/acceptance.rs` の行数。

| 段 | PR | squash | 名前と件数 |
| -- | -- | ------ | ---------- |
| 2/8 | #22460 | `78a7b320` | `check_address_space` 17・`check_opaque_type` 19・`check_scalar_type` 16・`check_storage_texture_type` 13・`check_texture_type` 13・`storage_texel_format` 11・`from_name` 2 |
| 3/8 | #22486 | `ba955121` | `HostLayout` 97・`StructMember` 29・`check_host_layout` 29 |
| 4/8 | #22495 | `69ab3a16` | `BuiltinValueUse` 34・`Interpolation` 47・`InterpolationSampling` 34・`InterpolationUse` 17・`PlainType` 35・`StageIoDirection` 39・`StageIoType` 61・`check_builtin_value` 24・`check_interpolation` 24 |
| 5/8 | #22515 | `1f44e522` | `compute_and_subgroup_values_follow_stage_direction_and_size`・`vertex_and_fragment_values_follow_stage_direction_declaration_and_keys`・`mesh_and_task_values_follow_stage_direction_declaration_and_keys`・`ray_values_follow_stage_declaration_and_keys`・`values_reject_other_types_except_vertices_and_primitives`・`interpolation_pairs_follow_the_table`・`integer_components_need_flat_where_interpolation_is_required`・`per_vertex_follows_declaration_stage_direction_type_and_key`・`unknown_names_and_stage_counts_are_rejected_without_queries`（各 1） |
| 6/8 | #22523 | `3861444b` | `scalar_types_follow_declaration_space_and_capability_order`・`opaque_types_follow_declaration_and_capability`・`opaque_unknown_names_are_rejected_without_reads`・`address_spaces_follow_declaration_stage_access_and_capability`・`writable_storage_reads_keys_only_for_vertex_and_fragment`・`texture_types_follow_the_table`・`storage_texel_formats_map_exactly_forty_one_names`・`storage_textures_follow_format_access_and_elements`・`storage_texture_write_keys_follow_stage_and_access`・`devices_without_format_elements_reject_every_pair`・`format_elements_are_read_once_and_only_after_the_rules`・`every_storage_texture_name_is_accepted_and_named_in_errors`（各 1） |
| 7/8 | #22527 | `003376c3` | `layout_scalars_have_width_alignment_and_size`・`layout_vectors_follow_component_count_and_width`・`layout_matrices_follow_column_vectors`・`layout_arrays_use_element_stride`・`layout_structs_place_members_at_aligned_offsets`・`layout_uniform_nested_structs_need_sixteen_byte_spacing`・`layout_uniform_rejects_nested_narrow_arrays`・`layout_member_attributes_are_checked_and_applied`・`layout_runtime_sized_arrays_only_end_storage_structs`・`layout_bounds_reject_without_panicking`・`layout_bool_is_rejected_as_type`・`layout_spaces_check_space_then_access_then_layout`・`layout_deep_nesting_returns`（各 1） |

引いた tree は `fdaf3bc5f3a9de43177d1fc0d95200d37dd34704`。

### 試験の件数

| コマンド | 結果 |
| -------- | ---- |
| `cargo test -p fandhe-silicon-core --features wgsl,test-support --test wgsl_declarations` | 34 passed; 0 failed; 0 ignored |
| `cargo test -p fandhe-silicon-core --features wgsl,test-support --lib wgsl::` | 170 passed; 0 failed; 0 ignored |

### 差と run

| 項目 | 値 |
| ---- | -- |
| `#[ignore` の行頭の属性の数（`wgsl_declarations.rs`・`type_rules.rs`・`host_layout.rs`・`stage_io.rs`） | 0 |
| `#[ignore` の増減（各 squash の差の行） | 6 つの squash とも 0 |
| 依存の差（各 squash で `Cargo.lock`・`Cargo.toml`・`deps-approved.toml`） | 6 つの squash ともファイル 0 |
| `crates/core/Cargo.toml` の差 | 5/8 だけが変え、`[[test]]` の 1 項目（`wgsl_declarations`）の追加。依存の表の変更は無い |
| unsafe の差（各 squash の `crates` の追加・削除行で `unsafe` を含む行） | 6 つの squash とも 0 行 |
| CI の run | main の push の run `50275504939`（head `439b57a0`。`003376c3` を祖先に持つ）が success |

確かめた base は `7c73e226cbadba97d76bb46d56aaac9350b7379e`。
