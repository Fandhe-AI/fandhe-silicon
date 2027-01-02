# WGSL の検証（TASK-1619）

private spec 側の記録に従う（ポインタのみ）。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| ファイル | `crates/core/src/wgsl/` の `validate.rs`・`validate_flow.rs`・`validate_index.rs`・`validate_types.rs`・`validate_layout.rs`・`validate_accept.rs`・`validate_builtin.rs`・`validate_usage.rs`・`validate_entry.rs`・`validate_uniformity.rs`・`uniformity.rs`・`uniformity_flow.rs`・`uniformity_coop.rs`・`validate_compute.rs`・`immediates.rs`。module の中の試験は `validate_tests.rs` と各ファイルの `tests` |
| 公開のパス | `fandhe_silicon_core::wgsl`。feature `wgsl` の裏 |
| 公開しないもの | 上の module は crate の中だけ。公開するのは次節の名前だけ |
| 呼び出し元 | CUDA の背後実装の `Wgsl` の入力が、作る操作で `validate_compute_for_slots`、`compile_diagnostics` で `compile_diagnostics_for_slots` を呼ぶ（[cuda-wgsl-input.md](./cuda-wgsl-input.md)）。Metal の背後実装の compute の作る操作は、WGSL を MSL にする変換の口がある入力で `validate_compute_for_slots` を呼ぶ。単体試験のほかのビルドで口があるのは `Wgsl` だけ（[metal-wgsl-input.md](./metal-wgsl-input.md)）。Metal の `compile_diagnostics` は、口に関わらず `compile_diagnostics_for_slots` を呼ぶ（[wgsl-compile-diagnostics.md](./wgsl-compile-diagnostics.md)）。GL の背後実装（feature `backend-gl`）は、WGSL を GLSL にする `translate_compute`（`crates/contract/src/backend_gl/device/compute_shaders.rs`）で `validate_compute_for_slots` を呼ぶ。Vulkan の背後実装と描画の操作からは呼ばれていない。`check_immediate_size` は背後実装から呼ばれていない |

## 公開の入口

| 項目 | 内容 |
| ---- | ---- |
| 公開の名前 | `validate_compute`・`validate_compute_for_slots`・`ValidatedCompute`（`entry_point()`・`workgroup_size()`・`storage_buffer_bindings()`・`storage_buffers()`・`immediate_size()`）・`check_immediate_size`・`WgslBinding`（`new`・フィールド `group`・`binding`）・`WgslStorageBuffer`（フィールド `binding`・`layout`）・`WgslBufferLayout`（フィールド `min_size`・`align`）・`ValidationFailure`（`diagnostics()`・`into_diagnostics()`・`to_contract_error()`） |
| 入力 | ソース・入口点の名前・`WgslBinding` の列（`validate_compute_for_slots` はバッファの番号の `u32` の列）・`PipelineConstant` の列・`Capabilities`・`BackendKind` |
| 照らす順 | 名前、ソースの意味の検査、規則の検証、入口点の解決、`override` の代入と評価、代入した後の添字とレイアウト、束縛、`workgroup` の上限、能力に照らした受理の規則、届く `var<immediate>` の大きさ |
| 失敗 | 名前に NUL があれば `InvalidArgument`。描画の段は、渡した背後実装が描画の段を扱わないときだけ `Unsupported`。`validate_compute_for_slots` は受けない束縛も `Unsupported`（機能の足りない `binding_array` は下の「束縛と上限」のとおり `ArtifactRejected`）。ほかは `ArtifactRejected`（`kind` は `wgsl`）。最初の 1 件で止める |
| 作り方 | `ValidatedCompute` は外から構造体式では作れない（`compile_fail` の doctest）。`Debug` は名前を出さない |

照らす順の共通の部分（`validate_compute.rs`）は、描画の入口点の検証も使う（[wgsl-validated-render-stage.md](./wgsl-validated-render-stage.md)、TASK-2975）。

## 検証の土台

- 入口は検査を通したモジュール（`CheckedModule`）を受ける
- 失敗は診断 1 件で（位置の無いものもある）、`ArtifactRejected` に写せる。入力の断片を載せない。受けない束縛の `Unsupported` は診断が空で、`Display` は拒否の値の文を出す
- compute の入口（`validate_compute`・`validate_compute_for_slots`）の失敗のうち、診断の `location` が `None` のものは次のとおり
    - 入口点の名前の NUL（`InvalidArgument`）
    - 入口点が見つからない
    - `@workgroup_size` の定数の引数の拒否（選んでいない入口点の引数も照らす）
    - `override` の段の失敗の全部。`constants` の渡し方（`InvalidArgument`）、鍵と型の照合、値の欠け、初期値の評価、代入した後の `@workgroup_size`・配列の個数・届く宣言と関数の本体の評価
    - CUDA で描画の段の入口点を指したときの `Unsupported`
- 上のうち `ArtifactRejected` のものは、`location` が `None` でも `reason` と診断の `message` の先頭に `<行>:<列>: ` が付く。付かないのは、入口点が見つからない拒否と、`constants` の鍵と型の照合の拒否
- 入口点ごとに届く関数と、宣言ごとの段の和を求める
- 全部の関数の本体を型づけの流れで 1 回たどる
- 規則はモジュールの全部の入口点に当てる。選んだ入口点のほかの入口点の違反も拒否する
- 手数に上限があり、超えると固定の句で拒否する。panic せず、新しい再帰を持たない

## 検証の中身

| module | 照らすもの |
| ------ | ---------- |
| `validate_flow.rs` | `break`・`continue`・`return` の置き場所、`switch` の `default` の個数、値を返さない経路 |
| `validate_index.rs` | 値が検証の時点で決まる添字の、基底の長さに対する範囲。判定は値と長さを受けるので、代入した後の長さでも呼べる |
| `validate_types.rs` | モジュールの `var` の空間・型（`binding_array` の要素を含む）・束縛・初期値・メモリ属性、関数の引数と戻り型 |
| `validate_layout.rs` | 構造体メンバーの `@align`・`@size`・実行時の長さの置き場・大きさの上限、`var` の空間ごとのレイアウト。個数が `override` の配列は個数を引く口で受ける |
| `validate_accept.rs` | 宣言と本体に現れる型・リテラル・呼び出しの結果の型を、型・空間・テクスチャ・`atomic` の受理の規則へ渡す。`@size`・`@location`・`@workgroup_size` など、引数が式の属性の中も照らす |
| `validate_builtin.rs` | 組み込み関数の呼び出しを受理の規則へ渡す。一様な制御流を要する語は、一様性の解析が要件を照らす語だけ受理し、ほかは拒否 |
| `validate_usage.rs` | 入口点から届く `var` の `@group`・`@binding` の重なり、`var<immediate>` の 2 つ以上の使用、fragment 以外から届く `discard` |
| `validate_entry.rs` | 全部の段の入口点の入出力。`@location`・`@builtin` の束縛・型・重なり、`@blend_src`・`@per_primitive`、task・mesh の出力、レイの段の `@incoming_payload`。頂点の入口点に `@builtin(position)` の出力が無いことと、fragment 以外の入口点の `@early_depth_test` は拒否する |
| `uniformity.rs`・`uniformity_flow.rs`・`uniformity_coop.rs` | 値の一様性、制御の流れの一様性、協調行列の呼び出しが制御の流れの途切れの中にないか |
| `validate_uniformity.rs` | 一様性の解析を検証へつなぐ。一様性を要する語の受理はこの解析が必ず走る経路だけで開く |
| `immediates.rs` | 届く `var<immediate>` の型の大きさを数える。大きさを求められない型は断る。必要量と配置の大きさを照らす |

## 属性の引数の式の 16 ビットの値

引数が式の属性（`@align`・`@binding`・`@blend_src`・`@group`・`@id`・`@location`・`@size`・`@workgroup_size`）の中の `f16`（`1h` を含む）・`i16`・`u16` にも、`enable f16`・`enable wgpu_int16` が要る。無ければ `language rule not satisfied: f16: enable f16` などの句で拒否する。位置は、その型の値になる最初のリテラルか呼び出しの頭（`validate_accept.rs` の `attribute_expressions_need_the_enable`）。

## 型の中に置ける型

`validate_accept.rs` が、使わない宣言を含む全部の型で照らす。

- 構造体のメンバーに、テクスチャ・サンプラー・加速構造・ポインタ・`binding_array` は置けない。`language rule not satisfied: struct: type` で、メンバーの型の位置で拒否する（`struct_members_are_storable`）
- ポインタの先にも、テクスチャ・サンプラー・加速構造・`binding_array` は置けない。実行時に大きさの決まる配列と、それを末尾に持つ構造体は、`storage` のポインタだけで指せる。`language rule not satisfied: ptr: type` で、宣言の型の位置で拒否する（`pointer_targets_are_storable`）

## `RayIntersection` を置ける空間

`RayIntersection` は `bool` のメンバーを持つので、ホストと共有できない。`uniform`・`storage`・`immediate` の `var` に置くと、そのまま・配列の要素・構造体のメンバーのどれでも `type is not allowed in this address space` で拒否する（`validate_types.rs` の `ray_intersection_is_not_host_shareable`）。`RayDesc` は置ける。ただし `RayDesc`（持つ構造体を含む）を置いた `immediate` の `var` は、入口点から届くと大きさを求められないので、compute の検証が断る（`immediates.rs` の `rejects_type_without_layout`）。

## `binding_array` の型

- 型 `binding_array` を使うソースは `enable wgpu_binding_array` が要る。無ければ `ArtifactRejected`（`kind` は `wgsl`）で、文言は `language rule not satisfied: binding_array: enable wgpu_binding_array`、位置はソースで最初の `binding_array` の語
- この照らしは、入口点から届かない `var`・`alias`・構造体のメンバー・引数と戻り型にも当たる。型の規則より前にあり、能力は問い合わせない。利用者が `binding_array` という名前で宣言した型は対象にしない
- モジュールの `var` の要素の種類は次のとおり。外れれば `type is not allowed in this address space`

| `var` の空間 | 要素 |
| ------------ | ---- |
| 書かない | テクスチャ（`texture_external` を除く）・サンプラー・加速構造 |
| `uniform`・`storage` | 構造体と `RayDesc` |
| ほか | 受けない |

- `var` に使わない型（`alias`・構造体のメンバー・ポインタの先・`binding_array` の入れ子）の要素も、空間によらない規則で照らす。スカラー・ベクトル・行列・`atomic`・配列・`ray_query`・協調行列・`texture_external`・組み込み関数の結果の型（`modf`・`frexp`・`atomicCompareExchangeWeak`）と、個数が `override` の配列を含む構造体は、`language rule not satisfied: binding_array: type` で拒否する。位置はその宣言の型（`validate_accept.rs` の `binding_array_elements_in_types`）
- `uniform`・`storage` の要素は、同じ空間に 1 つだけ置いた `var` と同じ性質とレイアウトの規則を満たす。末尾が実行時の長さの配列の構造体は `storage` だけで受ける
- 入口点から届く `binding_array` の扱いは「束縛と上限」。届かない `var` は、変換の出力に出ない（`cuda_c_tests.rs` の `unreached_binding_arrays_do_not_change_the_output`）

## 束縛と上限

- `bindings` は集合として扱い、並びと重複は結果に効かない
- 入口点から届く `@group`・`@binding` つきの `var` が集合に無ければ拒否する。届かない `var` と、集合だけにある組は拒否しない
- `validate_compute_for_slots` は、届く `var` を宣言の順に見る。受けるのは `var<private>`・`var<workgroup>` と、`@group(0)` の `var<storage>`（`binding_array` を除く）。ほかが 1 つでもあれば `Unsupported`（`op` は `create_pipeline`）
- ただし、宣言の順で最初の受けない `var` が `binding_array`（`alias` を辿った物と、`var<storage>` 以外の形を含む）なら、返す前にその要素の種類が要る機能を固定の順に照らす。足りなければ、`check_language_extensions` の変数の段と同じ値（`ArtifactRejected`、`kind` は `wgsl`、変数の名前の位置、満たさない最初の機能の名前）を返す。全部足りるか、要素の種類が決められなければ `Unsupported`
- `enable wgpu_binding_array` の無いソースは、この照らしより前に、上の「`binding_array` の型」の拒否で返る
- この照らしは、その変数の要素の機能だけを見る。`enable` の名前と、ほかの `var` は照らさない。`binding_array` より先に宣言された受けない `var` があれば、そちらの `Unsupported` が先に返る
- 全部受けるときに、`@binding(n)` の `n` が `slots` に無ければ、上の集合に無い場合と同じ句で拒否する。`slots` の並びと重複は結果に効かず、`slots` だけにある番号は拒否しない
- `storage_buffer_bindings()` は、届く `var<storage>` の組を `(group, binding)` の昇順・重複なしで返す（`binding_array` の `var<storage>` を含む）
- `storage_buffers()` は、同じ並びと件数で、型の最小の大きさ（バイト）と整列を返す。長さを書かない配列は 1 要素と数え、構造体の大きさは整列まで切り上げる
- `binding_array` と、レイアウトを決めない組み込みの構造体（`RayDesc` など）を含む型は、拒否せずに `layout` を `None` で返す
- 大きさは `u64` で、`i32::MAX` を超えることがある（1 要素分を足した値）。受け付ける型の範囲は変えない
- 上限は次元ごとの 3 つと呼び出し数の 1 つの値の鍵から読む。読めないとき・超えるときは拒否し、上限なしは受理する
- `override` を代入した後の `@workgroup_size`・添字・レイアウトを見直す。届かない宣言は見ない
- `immediate_size()` は、入口点から届く `var<immediate>` の型の大きさ（バイト。間と末尾の詰め物を含む）を返す。届かなければ 0
- `check_immediate_size` は、配置の大きさが必要量以上なら通し、足りなければ `ArtifactRejected`（`kind` は `wgsl`）。大きさの 4 の倍数と上限は `binding::validate_immediate_size` が照らす
- `var<immediate>` を使うソースは、能力 `FEATURE_IMMEDIATES` が足りなければ `ArtifactRejected`
- `validate_compute_for_slots` は、届く `var<immediate>` を `Unsupported` で断る

## 試験

| 所在 | 内容 |
| ---- | ---- |
| module の中 | `validate_tests.rs` と各ファイルの `tests`（拒否 1 つ・受理 1 つ以上） |
| `crates/core/tests/wgsl_validation.rs` | 最上位の 8 件、`mod validate_compute_public` の 10 件、`mod validate_compute_for_slots_public` の 15 件。`crates/core/Cargo.toml` の `[[test]]`、feature `wgsl` が要る |
| `crates/core/tests/wgsl_immediate_size.rs` | 3 件。`crates/core/Cargo.toml` の `[[test]]`、feature `wgsl` が要る。device は要らない |
| `crates/core/tests/wgsl_render_validation.rs` | 3 件。`crates/core/Cargo.toml` の `[[test]]`、feature `wgsl` が要る。compute の入口点を選んだ検証が、同じモジュールの描画の入口点の誤りを位置つきの診断 1 件で返すこと |
| `crates/contract/tests/wgsl_validation_front.rs` | 4 件。`crates/contract/Cargo.toml` の `[[test]]`、feature `wgsl` が要る。device・背後実装には触れない |

`crates/core/tests/wgsl_validation.rs` の最上位:

| 試験 | 入力と返し |
| ---- | ---------- |
| `constant_conversions_out_of_range_are_rejected` | 抽象の整数の範囲外の定数の変換は位置つきの句で拒否される |
| `rejection_reason_has_no_spelling` | 拒否の `reason` に入力の綴りが載らない |
| `runtime_conversions_are_accepted` | 実行時の値の変換は拒否されない |
| `rule_violating_inputs_pass_check_source` | 規則の違反になる入力のうち、`check_source` は拒否しないものがある |
| `runtime_indices_pass_check_source` | 実行時の添字は `check_source` を通る |
| `runtime_division_by_zero_passes_check_source` | 実行時の 0 での除算は `check_source` を通る |
| `unbounded_loops_pass_check_source` | 上限の無いループは `check_source` を通る |
| `whole_modules_pass_check_source` | 資源・添字・ループ・組み込み関数を使う compute と描画のモジュールが通る |

`mod validate_compute_public` の中:

| 試験 | 入力と返し |
| ---- | ---------- |
| `override_index_after_substitution` | 代入した値で添字を照らす。端は受理し、届かない関数は見ない |
| `override_layout_after_substitution` | 個数が `override` の `workgroup` 配列を代入した後の大きさで照らす |
| `bindings_set` | 届く `var` の束縛が集合に無ければ拒否。余分・重複・並びは効かない |
| `entry_point_errors` | 入口点の選び方の誤りの種類 |
| `workgroup_limits` | 次元ごと・積・ちょうどの境目 |
| `limit_values_unavailable_or_unlimited` | 鍵の値が無い・形が違うと拒否し、上限なしは受理 |
| `override_workgroup_size_is_limited` | `override` で決まる大きさを代入した後の値で照らす |
| `capability_gates` | 能力が足りない拡張・型は拒否 |
| `order_and_syntax` | 規則の誤りは能力の不足より先に返り、構文の誤りは同じ句で返る |
| `result_value` | 結果の値の読み出しと `Debug` |

`mod validate_compute_for_slots_public` の中:

| 試験 | 入力と返し |
| ---- | ---------- |
| `refused_bindings` | 受けない束縛は届けば `Unsupported`、届かなければ通る |
| `private_and_workgroup_pass` | `private` と `workgroup` は通る |
| `slot_numbers` | 無い番号は拒否し、並び・重複・余分は効かない |
| `refused_binding_comes_before_missing_number` | 受けない束縛は番号の不足より先に返る |
| `binding_stage_comes_before_limits` | 受けない束縛は上限が読めない拒否より先に返る |
| `same_result_per_backend` | 3 つの背後実装で結果が同じ（`Unsupported` の `backend` だけ違う） |
| `unsupported_failure_accessors` | `Unsupported` の失敗の取り出し口と `Display` |
| `storage_bindings_are_sorted_and_reached_only` | 組は昇順で、届かないものは入らない |
| `storage_bindings_from_the_set_entry` | `validate_compute` の結果でも同じ欄が読める |
| `storage_buffers_have_minimum_sizes` | 型ごとの最小の大きさと整列。長さを書かない配列は 1 要素、構造体は整列まで切り上げ |
| `storage_buffers_without_a_layout` | レイアウトを決めない組み込みの構造体は通り、`layout` が `None` |
| `storage_buffers_follow_the_bindings` | 並びと件数が組の一覧と同じで、`binding_array` は `None` |
| `reached_binding_array_names_the_missing_feature` | 届く `binding_array` は、要素の機能が足りなければ機能名つきの拒否、足りれば `Unsupported` |
| `only_the_refused_binding_array_is_queried` | 照らすのは断る変数の要素の機能だけで、束縛の段の順は変わらない |
| `binding_array_without_its_enable_is_a_rule_violation` | `enable` の無い `binding_array` は、届くかに依らず、能力を問い合わせずに語の位置で拒否 |

`crates/core/tests/wgsl_immediate_size.rs`:

| 試験 | 入力と返し |
| ---- | ---------- |
| `layout_size_covers_the_required_size` | 必要量ちょうどと、それより大きい配置は通る。届かない `var<immediate>` は数えず、入口点ごとに別の大きさになる |
| `short_layout_is_rejected` | 足りない配置は拒否し、理由は 2 つの大きさを載せて変数の名前を載せない |
| `same_result_for_every_backend_kind` | `BackendKind` の 5 つの値で、受理と拒否（配置の不足・機能の不足・2 つの `var<immediate>`）の結果が同じ |

`crates/contract/tests/wgsl_validation_front.rs`:

| 試験 | 入力と返し |
| ---- | ---------- |
| `validation_table_is_identical_across_feature_sets` | 同じ入力の結果が feature の組に依らずバイトで同じ |
| `failure_accessors_agree` | 失敗の 3 つの取り出し口が同じ内容を返す |
| `input_spelling_is_not_echoed` | 拒否に入力の綴りが載らない |
| `pipeline_input_matches_direct_call` | パイプラインの入力として渡した結果が直接の呼び出しと一致する |

## 完了の条件の確かめ

下の値は `95bd1b37f25d747ecc5766d888178bcdb2a43501`（`origin/main`）で取った出力。名前の行は `git grep -noE '^ *pub (const )?(fn|struct|enum|const) [A-Za-z_0-9]+'` の出力を並べ直したもので、出力そのままではない。

private spec 側の記録に従う（ポインタのみ）。

公開の名前（行番号つき）:

```text
validate.rs:75:pub struct ValidationFailure
validate.rs:131:    pub fn diagnostics
validate.rs:136:    pub fn into_diagnostics
validate.rs:141:    pub fn to_contract_error
validate_compute.rs:58:pub struct WgslBinding
validate_compute.rs:68:    pub const fn new
validate_compute.rs:83:pub struct ValidatedCompute
validate_compute.rs:90:    pub fn entry_point
validate_compute.rs:95:    pub fn workgroup_size
validate_compute.rs:208:pub fn validate_compute
mod.rs:98:pub use validate::ValidationFailure;
mod.rs:99:pub use validate_compute::{ValidatedCompute, WgslBinding, validate_compute};
```

件数（ファイルごと。`pub(crate)` は全ファイルで 0）:

| ファイル | `pub(super)` | `#[test]` | `#[ignore` |
| -------- | ------------ | --------- | ---------- |
| `validate.rs` | 21 | 9 | 0 |
| `validate_accept.rs` | 6 | 11 | 0 |
| `validate_builtin.rs` | 1 | 5 | 0 |
| `validate_compute.rs` | 0 | 3 | 0 |
| `validate_entry.rs` | 2 | 19 | 0 |
| `validate_flow.rs` | 5 | 9 | 0 |
| `validate_index.rs` | 5 | 11 | 0 |
| `validate_layout.rs` | 19 | 15 | 0 |
| `validate_tests.rs` | 0 | 49 | 0 |
| `validate_types.rs` | 1 | 14 | 0 |
| `validate_uniformity.rs` | 3 | 13 | 0 |
| `validate_usage.rs` | 2 | 10 | 0 |
| `uniformity.rs` | 60 | 21 | 0 |
| `uniformity_coop.rs` | 1 | 0 | 0 |
| `uniformity_flow.rs` | 10 | 22 | 0 |
| `wgsl_validation.rs`（`fn` 28） | - | 18 | 0 |
| `wgsl_validation_front.rs`（`fn` 22） | - | 4 | 0 |

試験の結果:

| コマンド | passed | failed | ignored |
| -------- | ------ | ------ | ------- |
| `-p fandhe-silicon-core --features wgsl --test wgsl_validation` | 18 | 0 | 0 |
| `-p fandhe-silicon-contract --features wgsl --test wgsl_validation_front` | 4 | 0 | 0 |
| `-p fandhe-silicon-core --features wgsl --lib wgsl::`（うち `wgsl::validate` 168・`wgsl::uniformity` 43） | 592 | 0 | 0 |
| `-p fandhe-silicon-core --features wgsl --doc wgsl`（通常 42・`compile_fail` 11） | 53 | 0 | 0 |

`make doctest-error-code-check` の最後の行は `doctest error codes ok`。

2/20〜19/20 の squash ごとの差（`git show --format= -U0 <sha> -- crates` など）。`unsafe` を含む変更行・`Cargo.lock`・`deps-approved.toml`・`[dependencies]`・`#[ignore` の行の増減は、全部の段で 0。`[[test]]` を足したのは 12/20（`ddd38fc4`、core）と 19/20（`95bd1b37`、contract）の 2 段だけ。

| 段 | squash | 段 | squash | 段 | squash |
| -- | ------ | -- | ------ | -- | ------ |
| 2 | `18212293` | 8 | `c00ca215` | 14 | `2b2ecc37` |
| 3 | `63cfd7c4` | 9 | `cf28e716` | 15 | `56cbdd8f` |
| 4 | `66038959` | 10 | `a78e00a8` | 16 | `d80cf0df` |
| 5 | `6220c263` | 11 | `b3a6e9bb` | 17 | `91072e5d` |
| 6 | `6af536f3` | 12 | `ddd38fc4` | 18 | `12452c59` |
| 7 | `99b4274d` | 13 | `d1fe74f9` | 19 | `95bd1b37` |

19/20 のマージを祖先に持つ main の push の CI の run: 50744326255（head は `95bd1b37`、`success`）。
