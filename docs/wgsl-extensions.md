# WGSL の enable・requires の表（TASK-1623）

`enable` の名前と機能の鍵の表、受け付ける `requires` の名前の集合の所在と、本リポの現状の事実を置く頁。
private spec 側の記録に従う（ポインタのみ）。

## 所在

- `crates/core/src/wgsl/extensions.rs`。公開のパスは `fandhe_silicon_core::wgsl`（feature `wgsl`）

## 表と集合

| 名前 | 内容 |
| ---- | ---- |
| `REQUIRES_NAMES: [&str; 3]` | `readonly_and_readwrite_storage_textures`・`packed_4x8_integer_dot_product`・`pointer_composite_access`（この順） |
| `enable_features(name: &str) -> Option<&'static [FeatureId]>` | 大文字と小文字を区別する完全一致。表に無い名前は `None` |

- `enable` の名前は 14 件。`wgpu_binding_array` は 6 件の鍵（`TEXTURE_BINDING_ARRAY`・`BUFFER_BINDING_ARRAY`・`SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING`・`UNIFORM_BUFFER_BINDING_ARRAYS`・`STORAGE_TEXTURE_ARRAY_NON_UNIFORM_INDEXING`・`ACCELERATION_STRUCTURE_BINDING_ARRAY`）、ほかの 13 件は 1 件の鍵
- 1 件の鍵の名前: `f16`→`SHADER_F16`、`clip_distances`→`CLIP_DISTANCES`、`dual_source_blending`→`DUAL_SOURCE_BLENDING`、`wgpu_mesh_shader`→`EXPERIMENTAL_MESH_SHADER`、`wgpu_ray_query`→`EXPERIMENTAL_RAY_QUERY`、`wgpu_ray_query_vertex_return`→`EXPERIMENTAL_RAY_HIT_VERTEX_RETURN`、`wgpu_ray_tracing_pipeline`→`EXPERIMENTAL_RAY_TRACING_PIPELINES`、`wgpu_cooperative_matrix`→`EXPERIMENTAL_COOPERATIVE_MATRIX`、`draw_index`→`SHADER_DRAW_INDEX`、`primitive_index`→`PRIMITIVE_INDEX`、`wgpu_per_vertex`→`SHADER_PER_VERTEX`、`wgpu_int16`→`SHADER_I16`、`subgroups`→`SUBGROUP`
- 関数は状態を持たず、能力の問合せも受理の判定もしない。`unsafe`・依存・I/O は無い

## 試験の入力と期待

所在は `crates/core/src/wgsl/extensions.rs` の `tests` と、`enable_features` の doctest。期待はリテラルで書く。

| 試験 | 入力 → 期待 |
| ---- | ---------- |
| 表 | 14 の名前 → 鍵の文字列（件数と順を含む） |
| 表に無い名前 | `F16`・空文字・`f16 `・`subgroup` → `None` |
| 集合 | `REQUIRES_NAMES` → 3 つの名前と順 |
| 重ならない | `REQUIRES_NAMES` の各名前 → `enable_features` が `None`、14 の名前に含まれない |
| doctest | `f16` → `SHADER_F16` の 1 件、表に無い名前 → `None` |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --features wgsl --lib wgsl::extensions
cargo test -p fandhe-silicon-core --features wgsl --doc wgsl
```

## device に尋ねる口（TASK-153）

`Device::wgsl_language_features(&self) -> &'static [&'static str]`（`crates/core/src/device.rs`。feature の条件なし）。

| device の `accepted_pipeline_inputs()` | 返す値 |
| ---- | ---- |
| `Wgsl` を含む | `REQUIRES_NAMES` の 3 つの名前（この順） |
| 含まない（空、`WgslWithOptions` だけ、ネイティブの種類だけ） | 空 |

- 失敗しない。受け付けない名前の一覧は返さない
- 名前の表の定義は `crates/core/src/device.rs` の 1 か所で、`fandhe_silicon_core::wgsl::REQUIRES_NAMES` はその再公開
- ほかの device を包む型は、中の device の値を返す

口を使えるかは、能力の問合せでも答える。

| 鍵 | 文字列 | 値 |
| -- | ------ | -- |
| `API_INSTANCE_WGSL_LANGUAGE_FEATURES` | `api:wgpu/src/api/instance.rs:wgsl_language_features:136` | `CUSTOM_PORT_AVAILABLE`（`S2`・理由なし・根拠 `RuntimeApi`） |

- Metal・Vulkan・CUDA・GL の device が、表を引かずにこの値を返す。返す名前が空の device と、能力の値を捕捉できなかった device でも同じ
- 試験用の device も同じ値を返す
- 鍵の一覧には入らない。`STRICT_WEBGPU_COMPLIANCE` の絞りの対象（`feature:`・`cap:` で始まる鍵）ではなく、device を包む型を通しても値は変わらない

| 試験 | 確かめること |
| ---- | ---- |
| `crates/core/tests/wgsl_language_features.rs`（feature `test-support`。一部は `wgsl`・`api-validation`） | 種類の集合ごとの答え、試験用の device、包んだ device、返る名前の `requires` が `check_language_extensions` を通り、ほかの名前は断られる。鍵の文字列と一覧の外であること、試験用の device と包んだ device（厳しい旗を含む）の問合せの値 |
| `crates/contract/src/shared_device.rs` の `wgsl_language_features_come_from_the_inner_device` | 分け合う device が中の値を返す |
| 同じファイルの `the_language_features_port_is_answered_by_the_inner_device` | 分け合う device の問合せの値 |
| `crates/contract/src/backend_metal.rs` の `the_language_features_port_is_available_for_every_capture_and_probe` | Metal の問合せの値（device に触らない） |
| `crates/contract/src/backend_vulkan.rs` の `the_language_features_port_is_available_for_every_capture` | Vulkan の問合せの値（device に触らない） |
| `crates/contract/src/backend_cuda.rs` の `the_language_features_port_is_available_for_every_capture_and_probe` | CUDA の問合せの値（device に触らない） |
| `crates/contract/src/backend_gl/device.rs` の `the_language_features_port_is_available_while_the_names_are_empty` | 名前が空の GL の device の問合せの値（模擬の context） |
| `crates/contract/tests/backend_metal_wgsl_extensions.rs` の `the_language_features_match_create_pipeline`（`#[ignore]`） | 同じ Metal の device の問合せの値と、答えと `create_pipeline` の受理と拒否の一致。投入しない |

```sh
cargo test -p fandhe-silicon-core --features test-support,wgsl,api-validation --test wgsl_language_features
```

## `binding_array` の変数の分類

所在は同じ `extensions.rs`。公開の名前は `BindingArrayElement`・`BindingArrayVariable`・`binding_array_variables(unit: &TranslationUnit, source: &str) -> Vec<BindingArrayVariable>`。

| 種類 | 要る機能の鍵（この順） |
| ---- | ---------------------- |
| `SampledTexture` | `TEXTURE_BINDING_ARRAY` |
| `StorageTexture` | `TEXTURE_BINDING_ARRAY`・`STORAGE_RESOURCE_BINDING_ARRAY` |
| `UniformBuffer` | `BUFFER_BINDING_ARRAY` |
| `StorageBuffer` | `BUFFER_BINDING_ARRAY`・`STORAGE_RESOURCE_BINDING_ARRAY` |
| `AccelerationStructure` | `ACCELERATION_STRUCTURE_BINDING_ARRAY` |

- module 段の `var` のうち、型が `alias` を辿って `binding_array` に着くものを、ソースの順で返す。`name` は変数の名前の範囲
- `var<uniform>` は `UniformBuffer`、`var<storage…>` は `StorageBuffer`。要素の型は見ない。ほかのアドレス空間は `element: None`
- `var<…>` が無いときは要素の型で決める。標本のテクスチャ 7・深度のテクスチャ 5・サンプラー 2 は `SampledTexture`、`texture_storage_*` 4 は `StorageTexture`、`acceleration_structure` は `AccelerationStructure`
- 要素が `struct`・未知の名前・引数なし・識別子でない式・`alias` の輪なら `element: None`。変数の型が輪・`struct` のものは返さない
- 利用者の `alias`・`struct` は組み込みの名前より先に引く。同じ名前は最初の宣言
- `alias` の行き先は名前ごとに 1 回だけ求め、再帰しない。関数の中の `var`・引数・`struct` のメンバーは見ない
- `source` が `unit` を作ったものと違っても panic しない

### 試験の入力と期待

| 試験 | 入力 → 期待 |
| ---- | ---------- |
| 名前の表 | 組み込みの名前 19 個 → 種類 |
| バッファ | `uniform`・`storage`・`storage, read_write` × `struct`・`f32`・`alias` → バッファの種類 |
| `alias` | 1 段・3 段・変数の型・後ろの宣言 → `SampledTexture` |
| 隠れた名前 | `struct sampler` → `None`、`struct binding_array` の型 → 返さない |
| 決められない要素 | `struct`・未知の名前・`texture_external`・引数なし・リテラル・`private`・`workgroup` → `None` |
| 輪 | 変数の型 → 返さない、要素 → `None` |
| 見ないもの | 型なし・`binding_array` でない・関数内・引数・メンバー → 空 |
| 名前の範囲と順 | 4 種類の並び → 名前の綴りとソースの順 |
| 大きい入力 | `alias` 10,000 段・変数 1,000 個 → 全部 `SampledTexture` |
| 別のソース | 空文字・短い文字列・多バイト文字 → panic しない |
| 要る機能 | 5 種類 → 鍵の文字列と順 |

## 能力に照らす入口

```rust
pub fn check_language_extensions<C: Capabilities + ?Sized>(
    unit: &TranslationUnit,
    source: &str,
    caps: &C,
) -> Result<(), ContractError>
```

- 指示をソースの順に、指示の中は名前の順に照らし、最初の拒否で返す。`enable wgpu_binding_array` が 1 回でもあり全部の指示が通ったときだけ、`binding_array_variables` の順に変数を照らす
- 段階は `Capabilities::query_ex` だけで得る。段階が `S2` 以上なら満たす。`S0`・`S1`・`Unsupported` は満たさない
- 機能が複数ある名前（`wgpu_binding_array`）は、満たす機能が見つかった時点で受理し、残りは引かない
- 拒否は `ContractError::ArtifactRejected`（`kind` は `"wgsl"`）。`reason` は `<行>:<列>: <文言>`
- 名前を載せるのは ASCII の英数字と `_` だけの 64 バイト以下のとき。それ以外はソースの範囲のバイト数だけを載せる
- 段階の文字列は `S0`〜`S6`・`Unsupported`。理由のある `Unsupported` は `Unsupported(NoApi)` などの形で、`ProvidedBySameGpu` の `backend` の値は載せない。`ProvidedByAlternative` の `feature` の値も載せない

| 照らすもの | 受理 | 文言 | 位置 |
| ---------- | ---- | ---- | ---- |
| `enable` の名前 | 機能のどれかが `S2` 以上 | `enable extension not supported by device: <名前>: <機能>=<段階>`（機能ごとに `, ` でつなぐ） | 名前 |
| 表に無い `enable` | しない。問合せを呼ばない | `unknown enable extension: <名前>` / `unknown enable extension of <n> bytes` | 名前 |
| `requires` の名前 | `REQUIRES_NAMES` に入る。問合せを呼ばない | `requires name not in the supported set: <名前>` / `…: <n> bytes` | 名前 |
| 変数の段 | 種類の機能が全部 `S2` 以上 | `enable extension not supported by device: wgpu_binding_array: <機能>=<段階>`（満たさない最初の 1 機能） | 変数の名前 |
| 種類が決められない変数 | しない | `binding_array element kind not recognized` | 変数の名前 |
| `diagnostic` の指示 | 見ない | - | - |

`<機能>` は鍵の文字列から `feature:` を除いた名前。

`enable wgpu_binding_array` の無いソースの `binding_array` は、この入口では見ない。compute の検証が、型の規則より前に断る（[wgsl-validation](wgsl-validation.md) の「`binding_array` の型」）。

変数の段の「機能が足りない」の値は、compute の検証の束縛の段も、受けない `var` が `binding_array` のときに返す（[wgsl-validation](wgsl-validation.md) の「束縛と上限」）。文言を作る所は `check_element_features` の 1 か所。

### 試験の入力と期待

| 試験 | 入力 → 期待 |
| ---- | ---------- |
| 段階・理由の文字列 | 8 段階・4 理由 → 固定の文字列 |
| 名前の境 | 64 バイト → 載せる、65 バイト・非 ASCII → 載せない |
| 未知の名前 | 表に無い `enable`・集合に無い `requires` → 拒否、問合せなし |
| 指示の順 | 先の指示が通り後の指示が拒否 → 最初の拒否の位置 |
| 6 機能 | 2 つ目で満たす → 2 つで止まる、全部不足 → 6 つ並ぶ |
| 変数の段 | 足りない機能 1 つ → その機能だけ、変数の名前の位置 |
| 種類が不明な変数 | `struct` の要素 → 別の文言 |
| 別のソース | 空文字・短い文字列・多バイト文字 → panic しない |

## `enable` の受理と拒否の統合試験

`crates/core/tests/wgsl_extensions.rs`（`wgsl` と `test-support` の feature が要る）は、公開のパスだけを使い、`parse_source` に通した WGSL を `CapabilityTable` に当てる。期待の機能名と `reason` の全文はリテラルで書き、各回に `StepLog` を付けて問合せの回数も照らす（TASK-1623）。

| 試験 | 入力 → 期待 |
| ---- | ---------- |
| 段階の表（名前ごとに 1 関数・13 個） | `S2`〜`S6` は受理。`S0`・`S1`・理由 4 種の `Unsupported` は `1:8: enable extension not supported by device: <名前>: <機能>=<段階>` の全文で拒否。見る鍵だけに段階を入れ、表の既定は逆の結果。記録は見る鍵の `ReadFeature` 1 件 |
| 理由の見分け | `NoApi` と `NotSupported` で `reason` が違う。`ProvidedBySameGpu` は背後実装 5 値のどれでも同じ全文で、値の名前が載らない |
| 表に無い機能 | 既定が `UNLISTED_FEATURE_QUERY` の表 → `Unsupported(UnknownFeature)` で拒否 |
| subgroup | `FEATURE_SUBGROUP` だけ `S2` で受理（記録はその 1 件）。宣言の無い組み込みの呼び出しは受理、記録は空 |
| 未知の名前 | `enable no_such;` と 64 バイトは名前が載る。65 バイトと非 ASCII は `of <n> bytes` で、バイト数だけ。記録は空 |
| 指示なし | 空のソース・宣言だけのソース → 受理、記録は空 |
| 問合せの範囲 | `enable f16;` → 記録は `FEATURE_SHADER_F16` の 1 件だけ |

実行: `cargo test -p fandhe-silicon-core --features wgsl,test-support --test wgsl_extensions`

## `binding_array` の 2 段の統合試験

同じ試験ファイル `crates/core/tests/wgsl_extensions.rs` で、`enable wgpu_binding_array;` の宣言の段と、`binding_array` の変数ごとの段を確かめる。期待の機能名と `reason` の全文はリテラルで書く（TASK-1623）。

| 試験 | 入力 → 期待 |
| ---- | ---------- |
| 宣言の段の受理 | 6 機能のどれか 1 つだけ `S2` → 受理。記録は満たした機能まで |
| 全部不足 | 6 機能とも `S1`・`S0`・理由なしと理由つきの `Unsupported` → 6 機能が引いた順に並ぶ全文で拒否。記録は 6 件 |
| 宣言の段で見ない機能 | `STORAGE_RESOURCE_BINDING_ARRAY` だけ `S2` → 拒否 |
| 変数の段 | 5 種類と、`alias` 越し・`struct` の要素の計 8 入力 → 全部 `S2` で受理。要る機能を 1 つ欠くと、その機能だけを載せて変数の名前の位置で拒否 |
| 要る機能だけ | その種類の機能だけ `S2`、ほかは `Unsupported` → 受理 |
| 先に見る機能 | storage のバッファで 2 機能とも不足 → `BUFFER_BINDING_ARRAY` だけが載る |
| 変数の順 | 不足の変数 2 つを両方の並びで → 先の変数の位置 |
| 種類が決められない要素 | `struct`・`texture_external` → `binding_array element kind not recognized`。能力の不足の句は含まない |
| 宣言なし | `enable` の無い変数 → 受理、記録は空 |

## `requires` と順の統合試験

同じ試験ファイル `crates/core/tests/wgsl_extensions.rs` で、`requires` の名前の受理と拒否、拒否の順・位置・文言の見分けを確かめる。期待の `reason` の全文はリテラルで書く（TASK-1623）。

| 試験 | 入力 → 期待 |
| ---- | ---------- |
| 集合の名前（名前ごとに 1 関数・3 個） | 全機能が `Unsupported` の表と `S0` の表 → どちらも受理、記録は空 |
| 集合の中身 | `REQUIRES_NAMES` → 3 つの名前と順。1 つの指示に 3 つ並べても受理、記録は空 |
| 集合に無い名前 | `unrestricted_pointer_parameters`・`immediate_address_space`・`no_such`・`f16`・64 バイト → 名前が載る拒否。65 バイトと非 ASCII はバイト数だけ。全機能が `S6` の表でも拒否で、記録は空 |
| `enable` に書いた `requires` の名前 | `enable pointer_composite_access;` → `unknown enable extension` で拒否、記録は空 |
| 文言の見分け | 能力の不足・未知の `enable`・集合に無い `requires`・種類が決められない要素・構文の誤り → 5 つの句のうち自分の句だけを含む |
| 最初の 1 件 | 同じ指示の中・別の指示・`enable` と `requires` の組を両方の並びで → ソースの順で先の名前 |
| 指示と変数の順 | 後ろの `enable`・`requires` の拒否 → 変数の拒否より先に返り、変数の機能は記録に無い。指示が全部通る → 変数の拒否 |
| 同じ入力を 2 度 | 受理 1 つ・拒否 2 つの入力 → 2 度とも同じ結果と記録。構文木は呼ぶ前と等しい |
| 位置 | 2 行目の名前・多バイト文字のコメントの後の名前 → 名前の先頭の行と列（列は UTF-8 のバイト） |

## 完了の条件の確かめ

base `038d5515f181caa5f1c94cf86532f70d975d8a83` の上で、各段のマージ（squash）が足した名前と件数を引き直した値。private spec 側の記録に従う（ポインタのみ）。

### 型・関数・試験の所在

名前は各段の squash の差から取り、`git grep -nE '^ *(pub )?(const|enum|struct|type|fn) <名前>\b' <base> -- <ファイル>` でそれぞれ 1 件を確かめた。非公開のメソッドと試験の補助は載せない。

2/8 `crates/core/src/wgsl/extensions.rs`（定数 1・関数 1・試験 4）

```text
REQUIRES_NAMES
enable_features
enable_table_matches_literals
unknown_names_are_none
requires_names_literal
requires_names_not_enable_names
```

3/8 同じファイル（型 4・関数 4・試験 11）

```text
BindingArrayElement
BindingArrayVariable
NamedType
TypeNames
required_features
address_space_element
builtin_element
binding_array_variables
binding_array_builtin_name_table
binding_array_buffers_by_address_space
binding_array_follows_alias
binding_array_user_names_hide_builtins
binding_array_undecidable_elements
binding_array_alias_cycles
binding_array_ignored_places
binding_array_names_and_order
binding_array_large_input
binding_array_foreign_source_does_not_panic
binding_array_required_features_literals
```

4/8 同じファイル（定数 1・関数 7・試験 8）

```text
MAX_PRINTED_NAME_BYTES
level_text
feature_name
is_printable_name
reject
reject_named
first_satisfied
check_language_extensions
level_and_reason_texts
printable_name_boundary
unknown_names_do_not_query
first_directive_in_source_order_wins
binding_array_stops_at_first_satisfied
variable_stage_reports_one_missing_feature
unknown_element_has_its_own_message
no_declaration_skips_variables_and_foreign_source_is_safe
```

5/8 `crates/core/tests/wgsl_extensions.rs`（試験 19）

```text
enable_f16_levels
enable_clip_distances_levels
enable_dual_source_blending_levels
enable_wgpu_mesh_shader_levels
enable_wgpu_ray_query_levels
enable_wgpu_ray_query_vertex_return_levels
enable_wgpu_ray_tracing_pipeline_levels
enable_wgpu_cooperative_matrix_levels
enable_draw_index_levels
enable_primitive_index_levels
enable_wgpu_per_vertex_levels
enable_wgpu_int16_levels
enable_subgroups_levels
reasons_are_distinguished
unlisted_feature_is_rejected
subgroups_are_gated_by_subgroup_only
unknown_names_are_rejected_without_queries
sources_without_directives_are_accepted
query_is_limited_to_the_feature_key
```

6/8 同じファイル（試験 9）

```text
binding_array_declaration_accepts_any_one_feature
binding_array_declaration_lists_all_six_features
binding_array_declaration_ignores_storage_resource_feature
binding_array_variable_requires_each_feature
binding_array_variable_needs_only_its_features
binding_array_variable_reports_first_missing_feature
binding_array_variables_are_checked_in_source_order
binding_array_unrecognized_elements_are_rejected
binding_array_without_declaration_is_accepted
```

7/8 同じファイル（試験 12）

```text
requires_readonly_and_readwrite_storage_textures_is_accepted
requires_packed_4x8_integer_dot_product_is_accepted
requires_pointer_composite_access_is_accepted
requires_unrestricted_pointer_parameters_is_rejected
requires_set_is_three_names
requires_names_outside_the_set_are_rejected_without_queries
requires_name_in_enable_is_unknown
rejection_phrases_are_distinguishable
first_rejection_in_source_order_is_returned
directive_rejection_precedes_variable_rejection
repeated_checks_return_the_same_result
positions_point_at_the_name
```

### 試験の件数

| コマンド | passed | failed | ignored |
| -------- | ------ | ------ | ------- |
| `cargo test -p fandhe-silicon-core --features wgsl,test-support --test wgsl_extensions` | 40 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --features wgsl --lib wgsl::extensions` | 23 | 0 | 0 |

`#[ignore` の属性の行は、上の 2 つのファイルのどちらも 0 件。

### 依存と unsafe の差

各段の squash そのもの（`git show --format= <sha> -- <パス>`）で測った変更行の数。

| 段 | `Cargo.lock`・`deps-approved.toml`・ルートの `Cargo.toml` | `crates/core/Cargo.toml` | unsafe | `#[ignore` |
| -- | -- | -- | -- | -- |
| 2/8 | 0 | 0 | 0 | 0 |
| 3/8 | 0 | 0 | 0 | 0 |
| 4/8 | 0 | 0 | 0 | 0 |
| 5/8 | 0 | 4 | 0 | 0 |
| 6/8 | 0 | 0 | 0 | 0 |
| 7/8 | 0 | 0 | 0 | 0 |

5/8 の 4 行は空行 1 行と `[[test]]` の 1 項目（3 行）の追加。

### CI の run

7/8 のマージ（`f1e86ccadb5abd1c0e6518e623ccf59a91161142`）の main の push の run `50093289068`（workflow `CI`、head は同じ commit）の結論は success。
