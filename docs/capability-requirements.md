# 能力の要求の宣言・パイプラインが持つ要求・要求を照らす共通の関数（TASK-2961）の所在と本リポの現状

TASK-2961 の作業を進めるにあたり、記録の所在と本リポの現状の事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。
本書の事実はすべて、本リポのコードと下の「確かめ方」のコマンドの出力から書いている。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-2961。ポインタのみ）。
内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 値 |
| ---- | -- |
| ファイル | `crates/core/src/capability_requirement.rs` |
| 公開のパス | `fandhe_silicon_core::capability_requirement` |
| 公開の条件 | feature の条件なし（`crates/core/src/lib.rs`） |

## 要求の型と共通の関数（1/4）

| 名前 | 種類 | 役割 |
| ---- | ---- | ---- |
| `Requirement` | 構造体（公開の欄 `feature`・`required`） | 機能 1 つと、その機能に要る段階の組 |
| `RequirementRow<K>` | 構造体（公開の欄 `applies`・`requirement`） | 引数の値から要求を引く表の 1 行 |
| `satisfies` | 関数 | `actual` が `required` を満たすか |
| `requirements_from_table` | 関数 | 表を上から見て、当たる行の要求を表の並びで返す |
| `merge_requirements` | 関数 | 表で引いた要求と宣言を 1 つの列にまとめる |
| `check_requirements` | 関数 | 要求の列を能力の問合せに当て、満たさない最初の 1 件を返す |

### 段階の比較（`satisfies`）

| `actual` | `required` | 返し |
| -------- | ---------- | ---- |
| `S1`〜`S6` | `S1`〜`S6` | `S1` から `S6` への順で `actual` が `required` 以上なら `true` |
| `S0`・`Unsupported` | どれでも | `false` |
| どれでも | `S0`・`Unsupported` | `false` |

`CapabilityLevel` に大小の比較は足していない。比較は `capability_requirement.rs` の中の明示の `match` で決める。

### まとめ方（`merge_requirements`）

| 順 | 振る舞い |
| -- | -------- |
| 1 | 宣言（`declared`）を前から照らし、`required` が `S0`・`Unsupported` の最初の宣言で `InvalidArgument` を返す |
| 2 | 表で引いた要求（`derived`）の並び、続けて宣言の並びで積む |
| 3 | 同じ機能は最初に出た位置の 1 件にまとめ、段階は高いほうにする |
| 4 | どちらも空なら空の列 |

### 能力の問合せに当てる（`check_requirements`）

| 入力 | 返し |
| ---- | ---- |
| 空の列 | `query` を呼ばずに `Ok(())` |
| すべて満たす列 | 要求ごとに `query` を 1 回ずつ前から呼び、`Ok(())` |
| 満たさない要求を含む列 | 最初のその要求で止め、`CapabilityInsufficient { feature, required, actual }`。`actual` は `query` の値のまま（`S0`・`Unsupported` を含む）。後ろの要求の `query` は呼ばない |

`Capabilities` を満たす値（`Device` を含む）なら何でも渡せる。

## 対応するテスト

`crates/core/src/capability_requirement.rs` の `mod tests`（20 本）

| 名前 | 確かめること |
| ---- | ------------ |
| `satisfies_follows_the_order_for_every_pair` | 8 値どうしの 64 組の `satisfies` |
| `s0_and_unsupported_satisfy_nothing_and_are_satisfied_by_nothing` | `S0`・`Unsupported` の両側 |
| `rank_orders_s1_to_s6` | `S1`〜`S6` の順 |
| `declared_s0_or_unsupported_is_invalid_argument` | 宣言の `S0`・`Unsupported` の拒否と文言 |
| `declared_s1_to_s6_are_accepted` | 宣言の `S1`〜`S6` |
| `first_invalid_declaration_is_named` | 誤った宣言が 2 件のとき前の 1 件 |
| `merge_keeps_derived_then_declared_order` | 表の要求、続けて宣言の並び |
| `merge_folds_the_same_feature_into_the_first_position_with_the_higher_level` | 同じ機能の 1 件へのまとめ |
| `merge_of_empty_lists_is_empty` | 空どうし |
| `empty_list_passes_without_query` | 空の列で `query` 0 回 |
| `satisfied_list_passes_and_queries_each_once_in_order` | 満たす列で `query` を前から 1 回ずつ |
| `lower_level_names_feature_required_and_actual` | 3 つの欄 |
| `s0_query_gives_actual_s0` | 問合せが `S0` のとき `actual: S0` |
| `unsupported_query_gives_actual_unsupported` | 問合せが `Unsupported` のとき `actual: Unsupported` |
| `first_shortage_is_returned_and_later_ones_are_not_queried` | 不足が複数のとき最初の 1 件、後ろは問い合わせない |
| `same_list_gives_the_same_result_again` | 同じ列で同じ結果 |
| `table_rows_are_taken_in_table_order` | 表の並びと空の表 |
| `table_predicate_is_called_once_per_row` | 行ごとに 1 回 |
| `derived_and_declared_flow_through_merge_and_check` | 表 → まとめ → 照らし |
| `row_debug_shows_the_requirement` | 行の `Debug`・`Copy` |

`crates/core/tests/capability_requirement.rs`（9 本。`required-features` は `test-support`・`fault-injection`）

| 名前 | 確かめること |
| ---- | ------------ |
| `requirements_met_by_the_stub_device_pass` | 試験用の device（3 つの `BackendKind`）の作る操作の行の 2 つの鍵（`S2`）で、満たす列と空の列が通る |
| `a_higher_requirement_names_feature_required_and_actual` | `S3` の要求に `actual: S2`、種類は `Capability` |
| `an_unsupported_feature_gives_actual_unsupported` | 行の無い鍵で `actual: Unsupported` |
| `a_query_failure_gives_actual_s0_for_every_feature` | 筋書き `CapabilityQueryFails` のデコレータで `actual: S0` |
| `an_overridden_level_is_compared_in_order` | 筋書き `CapabilityOverride` で差し替えた段階の比較 |
| `only_the_first_of_several_shortages_is_returned` | 不足が 2 件のとき前の 1 件 |
| `derived_requirements_come_before_declared_ones` | 表の要求が宣言より前 |
| `declared_s0_or_unsupported_is_invalid_argument_before_any_query` | 宣言の誤りは `InvalidArgument` で、種類は `Capability` でない |
| `the_same_list_gives_the_same_result_again` | 同じ列で同じ結果 |

doctest: `Requirement`・`satisfies`・`requirements_from_table`・`merge_requirements`・`check_requirements` の 5 本。

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --lib capability_requirement
cargo test -p fandhe-silicon-core --features test-support,fault-injection --test capability_requirement
cargo test -p fandhe-silicon-core --doc capability_requirement
grep -n 'pub mod capability_requirement' crates/core/src/lib.rs
```

## パイプラインが持つ要求と compute の口（2/4）

### パイプラインの印（`PipelineHandle`）

| 口 | 振る舞い |
| -- | -------- |
| 非公開の欄 `requirements` | 作成の時点で照らした要求の列。外の crate は構造体式で作れない（`compile_fail,E0451`） |
| `__backend_new(id, device_id)` | 要求の列は空（`#[doc(hidden)]`。署名は変えていない） |
| `__backend_new_with_requirements(id, device_id, requirements)` | 渡した列をそのまま持つ。検査はしない（`#[doc(hidden)]`） |
| `__backend_requirements()` | 持つ列を返す（`#[doc(hidden)]`） |

### `ComputeOps` の既定の本体（`crates/core/src/execution/compute.rs`）

| 操作 | 既定の本体 |
| ---- | ---------- |
| `create_pipeline_with_requirements(input, layout, requirements)` | 1. `merge_requirements(&[], requirements)` の `InvalidArgument` を返す。2. 宣言が空なら `create_pipeline` を 1 回呼び、結果をそのまま返す。3. 空でなければ `create_pipeline` を呼ばず `UnsupportedExtensionDefault { op: "create_pipeline_with_requirements" }` |
| `create_pipeline_checked_with_requirements(input, layout, declared, requirements)` | `validate_declared_operands(declared, layout)` の `Err` を返す。通れば `create_pipeline_with_requirements` を 1 回呼ぶ |

必須のメソッドは `create_pipeline` のまま。`crates/contract` の `ComputeOps` の実装は 2 つの操作を上書きせず、既定の本体を継ぐ。

### 試験用の device（`crates/core/src/stub_device.rs`）

| 口 | 振る舞い |
| -- | -------- |
| `create_pipeline_with_requirements` | 宣言をまとめて（`InvalidArgument`）、device の能力の問合せの値に当て（`CapabilityInsufficient`）、通れば通し番号を払い出して、まとめた列を持つ印を返す。拒否では通し番号は進まない |
| `create_pipeline_checked_with_requirements` | 既定の本体（引数の宣言の照らしの後に上の行） |
| queue の `dispatch_ex` | 印の要求の列を同じ値に当て、満たさなければその `CapabilityInsufficient`。通れば今までどおり `Unsupported { op: "dispatch_ex", backend }` |
| queue の `dispatch`・`dispatch_checked`・`dispatch_prechecked` | 既定の本体が `dispatch_ex` を呼ぶので同じ結果。`dispatch_checked` は C8・C7・C4・C5・C6 の検査の後に当てる |

device の能力の問合せの値は `StubDevice` の `Capabilities` と同じ（非公開の `StubCaps` を共に使う）。

### 対応するテスト

`crates/core/tests/compute_pipeline_requirements.rs`（10 本。`required-features` は `test-support`）

| 名前 | 確かめること |
| ---- | ------------ |
| `default_body_with_no_requirements_calls_create_pipeline_once` | 既定の本体の空の宣言 |
| `default_body_rejects_requirements_without_creating` | 既定の本体の空でない宣言で `UnsupportedExtensionDefault`、`create_pipeline` 0 回 |
| `default_body_rejects_s0_or_unsupported_declarations_first` | 既定の本体の宣言の誤り |
| `checked_default_body_checks_operands_before_requirements` | 引数の宣言の `C1` が要求の宣言の誤りより先 |
| `stub_creates_a_pipeline_holding_the_merged_requirements` | 3 つの `BackendKind` で、印がまとめた列を持つ |
| `stub_rejections_do_not_advance_the_serial` | 拒否 3 通りで通し番号が進まない |
| `stub_reports_only_the_first_shortage` | 不足が 2 件のとき前の 1 件 |
| `stub_checked_version_checks_operands_then_requirements` | 引数の宣言、要求の順 |
| `stub_queue_rechecks_the_pipeline_requirements` | `dispatch_ex`・`dispatch`・`dispatch_checked`・`dispatch_prechecked` の当て直し |
| `stub_queue_checks_operands_before_the_pipeline_requirements` | `dispatch_checked` の `C8` が当て直しより先 |

doctest: `PipelineHandle`（要求の列の読み出しと `compile_fail,E0451`）・`ComputeOps::create_pipeline_with_requirements`。

### 確かめ方

```sh
cargo test -p fandhe-silicon-core --features test-support --test compute_pipeline_requirements
cargo test -p fandhe-silicon-core --doc execution::compute
grep -n '^    fn ' crates/core/src/execution/compute.rs
```

## 描画のパイプラインの要求と描画の口（3/4）

feature `graphics` の裏。

### `GraphicsOps` の既定の本体（`crates/core/src/graphics.rs`）

| 操作 | 既定の本体 |
| ---- | ---------- |
| `create_render_pipeline_with_requirements(vs, fs, layout, requirements)` | 1. 宣言の `InvalidArgument`。2. 宣言が空なら `create_render_pipeline` を 1 回呼ぶ。3. 空でなければ `UnsupportedExtensionDefault { op: "create_render_pipeline_with_requirements" }` |
| `create_render_pipeline_with_depth_and_requirements(vs, fs, layout, depth_format, requirements)` | 同じ順。空なら `create_render_pipeline_with_depth` を 1 回呼ぶ。空でなければ `UnsupportedExtensionDefault { op: "create_render_pipeline_with_depth_and_requirements" }` |

必須の操作は 30 個のまま。`crates/contract` の `GraphicsOps` の実装は 2 つの操作を上書きせず、既定の本体を継ぐ。

### 試験用の device

| 口 | 振る舞い |
| -- | -------- |
| 2 つの作る操作 | 宣言をまとめて（`InvalidArgument`）、device の能力の問合せの値に当て（`CapabilityInsufficient`）、通れば通し番号を取り、まとめた列を持つ印を返す。拒否では通し番号は進まない |
| `draw`・`draw_ex` | 記録先の拒否の値・パイプラインの device の識別子・記録先の device の識別子と世代・描画先の生存を照らした後に、印の要求の列を当て、満たさなければその `CapabilityInsufficient`。通れば今までどおり `Unsupported` |
| `set_pipeline` | 同じ照らしを通ると、印の要求の列を当てずに `Unsupported` |

### 既存の試験の直し

`crates/core/tests/graphics_ops_doctest_shape.rs` は、署名の終わりの行が `;` の操作を必須、`{` の操作を既定の本体として分け、必須の操作が 30 個で、既定の本体を持つ操作が上の 2 つであることを確かめる。`compile_fail,E0046` の例は 19 本で、各例が必須の操作から異なる 1 操作だけを除いた集合であることは変えていない。

### 対応するテスト

`crates/core/tests/graphics_pipeline_requirements.rs`（5 本。`required-features` は `test-support`・`graphics`）

| 名前 | 確かめること |
| ---- | ------------ |
| `stub_render_pipelines_hold_the_merged_requirements` | 3 つの `BackendKind` で、2 つの作る操作の印がまとめた列を持つ。空の宣言では空 |
| `stub_render_pipeline_rejections_do_not_advance_the_serial` | 能力の不足 2 通りと宣言の誤り 2 通りで通し番号が進まない |
| `stub_draw_rechecks_the_pipeline_requirements` | `draw`・`draw_ex` の当て直しと、満たす印での `Unsupported` |
| `stub_draw_checks_the_device_before_the_pipeline_requirements` | 別の device の識別子の印は `DeviceMismatch` が先 |
| `stub_set_pipeline_does_not_recheck_the_pipeline_requirements` | 満たさない要求の列を持つ印でも、`set_pipeline` は当て直さず `Unsupported` |

`crates/core/tests/graphics_types.rs` に 3 本（局所の実装 `FixedGraphics` で既定の本体を通す）

| 名前 | 確かめること |
| ---- | ------------ |
| `requirement_defaults_pass_an_empty_declaration_to_the_plain_operations` | 空の宣言で元の 2 つの作る操作の値が返る |
| `requirement_defaults_reject_a_non_empty_declaration` | 空でない宣言で `UnsupportedExtensionDefault` |
| `requirement_defaults_reject_s0_or_unsupported_declarations` | 宣言の誤りで `InvalidArgument` |

### 確かめ方

```sh
cargo test -p fandhe-silicon-core --features test-support,graphics --test graphics_pipeline_requirements
cargo test -p fandhe-silicon-core --features graphics --test graphics_types --test graphics_ops_doctest_shape
```

## 完了の条件の確かめ（4/4）

### 規則と試験の対応

| 規則 | 受ける試験 |
| ---- | ---------- |
| 宣言の `S0`・`Unsupported` は `InvalidArgument` | `--lib capability_requirement` の `declared_s0_or_unsupported_is_invalid_argument`・`first_invalid_declaration_is_named`、`--test capability_requirement` の `declared_s0_or_unsupported_is_invalid_argument_before_any_query`、`--test compute_pipeline_requirements` の `default_body_rejects_s0_or_unsupported_declarations_first`・`stub_rejections_do_not_advance_the_serial`、`--test graphics_pipeline_requirements` の `stub_render_pipeline_rejections_do_not_advance_the_serial` |
| 段階は `S1` から `S6` への順で比べ、`S0`・`Unsupported` は満たさない | `--lib capability_requirement` の `satisfies_follows_the_order_for_every_pair`・`s0_and_unsupported_satisfy_nothing_and_are_satisfied_by_nothing`、`--test capability_requirement` の `an_overridden_level_is_compared_in_order` |
| 問合せが `S0` なら `actual: S0` の `CapabilityInsufficient` | `--lib capability_requirement` の `s0_query_gives_actual_s0`、`--test capability_requirement` の `a_query_failure_gives_actual_s0_for_every_feature` |
| 不足が複数なら最初の 1 件 | `--lib capability_requirement` の `first_shortage_is_returned_and_later_ones_are_not_queried`、`--test capability_requirement` の `only_the_first_of_several_shortages_is_returned`、`--test compute_pipeline_requirements` の `stub_reports_only_the_first_shortage` |
| 作ったパイプラインが要求の列を持ち、記録の操作が当て直す | `--test compute_pipeline_requirements` の `stub_creates_a_pipeline_holding_the_merged_requirements`・`stub_queue_rechecks_the_pipeline_requirements`、`--test graphics_pipeline_requirements` の `stub_render_pipelines_hold_the_merged_requirements`・`stub_draw_rechecks_the_pipeline_requirements` |
| 描画パスの状態を設定する操作は当て直さない | `--test graphics_pipeline_requirements` の `stub_set_pipeline_does_not_recheck_the_pipeline_requirements` |

対応づけ: TASK-2961（ポインタのみ）。

### 公開 API の検査と品質ゲート

base `f217fe9` で流した。どれも終了コード 0。

| 入口 | 締めの行（抜き出し） |
| ---- | -------------------- |
| `make public-api-check` | `wgpu_type_refs_total=0 wgpu_other_refs_total=0` |
| `make public-api-sdk-check` | `sdk_type_refs_total=0 sdk_other_refs_total=0 common_declared_deps=0 common_chip_deps=0` |
| `make public-name-check` | `name_hits_total=0` |
| `make public-api-webgpu-check` | `pipeline_create_functions_total=4 pipeline_input_checked=1 pipeline_input_violations_total=0` |
| `make doctest-error-code-check` | `doctest error codes ok` |
| `make check`・`make verify`・`make deny`・`make deps-check`・`make build-profiles`・`make profile-test-count-check`・`make wasm-verify`・`make measure-verify`・`make baseline-verify` | 終了コード 0 |

`crates/core` に足した行に `unsafe` の語は無く、`Cargo.lock`・`deps-approved.toml`・各 `Cargo.toml` の依存の節は変えていない（`crates/core/Cargo.toml` の差は `[[test]]` の 12 行だけ）。

### 確かめ方

```sh
cargo test -p fandhe-silicon-core --lib capability_requirement
cargo test -p fandhe-silicon-core --features test-support,fault-injection --test capability_requirement
cargo test -p fandhe-silicon-core --features test-support --test compute_pipeline_requirements
cargo test -p fandhe-silicon-core --features test-support,graphics --test graphics_pipeline_requirements
make public-api-check public-api-sdk-check public-name-check public-api-webgpu-check
```

## 段の表

| 段 | Issue | 内容 |
| -- | ----- | ---- |
| 1/4 | #8515 | 要求の型と共通の関数 |
| 2/4 | #8516 | パイプラインが持つ要求と compute の口 |
| 3/4 | #8517 | 描画のパイプラインの要求と描画の口 |
| 4/4 | #8518 | 完了の条件の確かめ |

## 今の値の補い（base afd723c）

記録時点の表と既存の節は書き換えない。以下は base `afd723c` に対するこの変更の後の今の値。所在は [cuda-capability-insufficient](cuda-capability-insufficient.md) の 3/5 の節（TASK-178）。

| 表の行 | 前の値 → 今の値 | 照らす試験 |
| ------ | --------------- | ---------- |
| CUDA の `ComputeOps` の `create_pipeline_with_requirements` | 既定の本体を継ぐ → 上書きする。ロスト、宣言の誤り、入力の分類、`slots` の重複、能力の順に照らしてから作り、不足は最初の 1 件の `CapabilityInsufficient` で返す | `pipeline_request_checks_declarations_input_slots_then_capability` |
| CUDA の `create_pipeline` の照らす順 | 変わらない（空の宣言では能力を問い合わせない） | `pipeline_request_checks_declarations_input_slots_then_capability` |
| CUDA で作るパイプラインの印が持つ要求の列 | 空 → 宣言をまとめた列 | `create_pipeline_with_requirements_creates_a_pipeline_holding_the_merged_requirements`（device の要る試験） |

## 今の値の補い（base 8da468ea）

記録時点の表と既存の節は書き換えない。以下は base `8da468ea` に対するこの変更の後の今の値。所在は [cuda-declared-param-check](cuda-declared-param-check.md) の 1/3 の節（TASK-458）。

| 表の行 | 前の値 → 今の値 | 確かめ方 |
| ------ | --------------- | -------- |
| 「`ComputeOps` の既定の本体」の節の「`crates/contract` の `ComputeOps` の実装は 2 つの操作を上書きせず」（CUDA） | 既定の本体を継ぐ → CUDA の `ComputeOps` は `create_pipeline_checked_with_requirements` も上書きする。照らす順は [cuda-declared-param-check](cuda-declared-param-check.md) の「照らす順」 | `grep -n 'fn create_pipeline_checked_with_requirements' crates/contract/src/backend_cuda.rs` |

## 今の値の補い（base a2511372）

記録時点の表と既存の節は書き換えない。以下は base `a2511372` に TASK-2041 の 3/8 を当てた後の値（実行環境は GPU なしの Linux）。所在は [compute-extension-capability](compute-extension-capability.md)（TASK-2041）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「今の値の補い」の `ComputeOps` の必須のメソッド | `create_pipeline` の 1 本 → `create_pipeline` と `compute_extension_values` の 2 本。既定の本体を持つメソッドの一覧は変わらない | `grep -n '^    fn ' crates/core/src/execution/compute.rs` |

## 今の値の補い（base 796e99c0）

記録時点の表と既存の節は書き換えない。以下は base `796e99c0` に TASK-2041 の 4/8 を当てた後の値（実行環境は GPU なしの Linux）。所在は [compute-extension-capability](compute-extension-capability.md)（TASK-2041）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「今の値の補い（base a2511372）」の `ComputeOps` の必須のメソッド | `create_pipeline` と `compute_extension_values` の 2 本 → ほかに `compute_pipeline_extension_values` の 3 本。既定の本体を持つメソッドの一覧は変わらない | `grep -n '^    fn ' crates/core/src/execution/compute.rs` |
