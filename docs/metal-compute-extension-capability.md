# Metal の背後実装の compute の拡張の鍵の問合せの値（TASK-2051）の所在と本リポの現状

TASK-2051 の作業のうち、Metal の背後実装が compute の拡張の鍵ごとに返す値と、それを固定する試験の所在を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。鍵の意味は [compute-extension-capability](compute-extension-capability.md) にある。
同期の組の問合せの値は [metal-sync-combination](metal-sync-combination.md) にある。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-2051。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 表 | `METAL_COMPUTE_EXTENSION_TABLE`（`crates/contract/src/backend_metal.rs`） | `git grep -n "METAL_COMPUTE_EXTENSION_TABLE" -- crates/contract/src/backend_metal.rs` |
| 規則の当て方 | `metal_evaluate` | `git grep -n "fn metal_evaluate" -- crates/contract/src/backend_metal.rs` |
| 引く関数 | `metal_capability_of` | `git grep -n "fn metal_capability_of" -- crates/contract/src/backend_metal.rs` |
| 試験 | module `compute_extension_tests` | `git grep -n "mod compute_extension_tests" -- crates/contract/src/backend_metal.rs` |

## 引いた資料

| 資料 | 版 | URL |
| ---- | -- | --- |
| Metal Shading Language Specification | 4.1 | `https://developer.apple.com/metal/Metal-Shading-Language-Specification.pdf` |
| Metal Feature Set Tables | 2026-10-23 | `https://developer.apple.com/metal/Metal-Feature-Set-Tables.pdf` |
| Metal API reference | 版の表示なし | `https://developer.apple.com/documentation/metal` |

## 鍵ごとの結果

行の有る 16 の鍵は、理由が `UnknownFeature` から `NoApi` に変わった（段階と根拠は同じ）。行の無い 5 つの鍵は `UNLISTED_FEATURE_QUERY` と同じ値を返す。
捕捉の失敗でも、どの鍵も同じ値を返す。この頁の表は下の 21 の鍵。

| 鍵 | 段階 | 理由 | 根拠 | `source` |
| -- | ---- | ---- | ---- | -------- |
| `SUBGROUP_SIZE_CONTROL` | `Unsupported` | `NoApi` | なし | `Metal Shading Language Specification 4.1; Metal API reference` |
| `DYNAMIC_SHARED_MEMORY_OPT_IN` | `Unsupported` | `NoApi` | なし | `Metal Feature Set Tables 2026-10-23; Metal API reference` |
| `WORKGROUP_CLUSTER` | `Unsupported` | `NoApi` | なし | `Metal Shading Language Specification 4.1; Metal Feature Set Tables 2026-10-23; Metal API reference` |
| `CLUSTER_LAUNCH_CONTROL` | `Unsupported` | `NoApi` | なし | `Metal Shading Language Specification 4.1; Metal Feature Set Tables 2026-10-23; Metal API reference` |
| `ASYNC_MEMORY_BARRIER` | `Unsupported` | `NoApi` | なし | `Metal Shading Language Specification 4.1` |
| `ASYNC_MEMORY_BULK_COPY` | `Unsupported` | `NoApi` | なし | `Metal Shading Language Specification 4.1; Metal API reference` |
| `ASYNC_MEMORY_CLUSTER_STORE` | `Unsupported` | `NoApi` | なし | `Metal Shading Language Specification 4.1; Metal Feature Set Tables 2026-10-23; Metal API reference` |
| `ASYNC_MEMORY_MULTICAST` | `Unsupported` | `NoApi` | なし | `Metal Shading Language Specification 4.1; Metal Feature Set Tables 2026-10-23; Metal API reference` |
| `DEPENDENT_LAUNCH` | `Unsupported` | `NoApi` | なし | `Metal API reference` |
| `COMPUTE_DERIVATIVES` | `Unsupported` | `NoApi` | なし | `Metal Shading Language Specification 4.1` |
| `SHADER_CLOCK_SUBGROUP` | `Unsupported` | `NoApi` | なし | `Metal Shading Language Specification 4.1; Metal API reference` |
| `SHADER_CLOCK_DEVICE` | `Unsupported` | `NoApi` | なし | `Metal Shading Language Specification 4.1; Metal API reference` |
| `WORK_GRAPHS` | `Unsupported` | `NoApi` | なし | `Metal Shading Language Specification 4.1; Metal API reference` |
| `DEVICE_SIDE_LAUNCH` | `Unsupported` | `NoApi` | なし | `Metal Shading Language Specification 4.1` |
| `EXECUTION_CONTEXT_PARTITION` | `Unsupported` | `NoApi` | なし | `Metal API reference` |
| `EXECUTION_CONTEXT_PRIORITY` | `Unsupported` | `NoApi` | なし | `Metal API reference` |
| `SHARED_MEMORY_LAYOUT_EXPLICIT` | `Unsupported` | `UnknownFeature` | なし | 行なし |
| `SHARED_MEMORY_LAYOUT_VARIABLE_SIZE` | `Unsupported` | `UnknownFeature` | なし | 行なし |
| `ASYNC_MEMORY_COPY` | `Unsupported` | `UnknownFeature` | なし | 行なし |
| `COOPERATIVE_LAUNCH` | `Unsupported` | `UnknownFeature` | なし | 行なし |
| `COMMAND_CAPTURE_REPLAY` | `Unsupported` | `UnknownFeature` | なし | 行なし |

### 使う呼び出しの返し

どの呼び出しも、記録もコンパイルもせずに返す。

| 呼び出し | 返し |
| -------- | ---- |
| cluster の大きさか協調起動を指定した `dispatch_with_attributes` | `Unsupported { op: "dispatch_with_attributes", backend: Metal }`。何も指定しない組は `dispatch_ex` と同じ記録になる |
| `create_pipeline_with_group_memory` | `CapabilityInsufficient`（鍵は `DYNAMIC_SHARED_MEMORY_OPT_IN`、`required` は `S1`、`actual` は `Unsupported`） |
| `create_pipeline_with_subgroup_size` | `CapabilityInsufficient`（鍵は `SUBGROUP_SIZE_CONTROL`、`required` は `S1`、`actual` は `Unsupported`）。幅の値は読まない |
| 通る入力に、上の 21 の鍵のどれかを `S1` の要求として足した `create_pipeline_with_requirements` | `CapabilityInsufficient`（その鍵、`required` は `S1`、`actual` は `Unsupported`） |

## 対応するテスト

試験は `crates/contract/src/backend_metal.rs` の module `compute_extension_tests` にあり、どの OS でも流れる。期待の値は表からではなくリテラルの定数から作る。

| 試験 | 照らす値 |
| ---- | -------- |
| `the_table_rows_and_sources_are_fixed` | 表の `(feature, source)` の並びが 16 行と等しく、規則が全行 `MetalRule::NoApi` |
| `the_two_groups_are_disjoint_and_listed` | 16 と 5 の和が 21 件で互いに異なり、どれも `COMPUTE_EXTENSION_KEYS` に含まれる。残りは `SPLIT_BARRIER`・`DEVICE_GENERATED_DISPATCH` |
| `the_keys_have_no_row_in_the_other_tables` | 21 鍵が既存の 5 つの表に行を持たず、行の無い 5 鍵は `METAL_COMPUTE_EXTENSION_TABLE` にも無い |
| `the_sixteen_keys_keep_one_value_for_every_capture` | 16 鍵 × 捕捉 11 の `metal_capability_of` が上の値と等しい |
| `the_five_keys_keep_the_unlisted_value_for_every_capture` | 5 鍵 × 捕捉 11 の `metal_capability_of` が `UNLISTED_FEATURE_QUERY` と等しい |
| `the_values_do_not_change_with_probe_and_ledger` | 21 鍵 × 捕捉 11 × probe 3 通り（なし・全行不通過・全行通過）の `metal_capability_with_ledger` が上の値と等しい |
| `the_values_pass_the_common_checks` | 21 鍵 × 捕捉 11 が `capability_rule::check_query` で違反なし。feature `test-support` のビルドだけにある |
| `a_requirement_on_each_key_is_short_for_every_capture` | 21 鍵 × 捕捉 11 で、鍵を `S1` の要求に挙げた生成の受け付けがその鍵の `CapabilityInsufficient`。要求が無ければ通る |
| `the_group_memory_declaration_is_short_for_every_capture` | 捕捉 11 の `check_group_memory_opt_in` が `DYNAMIC_SHARED_MEMORY_OPT_IN` の `CapabilityInsufficient` |
| `the_subgroup_size_request_is_short_for_every_capture` | 捕捉 11 の `check_subgroup_size_control` が `SUBGROUP_SIZE_CONTROL` の `CapabilityInsufficient` で、`actual` が問合せの段階と同じ |

device から問い合わせた値を照らす試験は `crates/contract/tests/backend_metal_compute_extension_query.rs` にある（macOS だけ・`#[ignore]`。専用の device の回でだけ流す）。

| 試験 | 照らす値 |
| ---- | -------- |
| `the_twenty_one_keys_return_the_expected_values` | `MetalDeviceProvider::request` の device で、16 鍵の `query_ex` が `Unsupported`・`NoApi`・根拠なし、5 鍵が `Unsupported`・`UnknownFeature`・根拠なしで、`query` の段階も等しい。同じ問合せを 2 回しても同じ値。鍵はリテラルで、21 件で重ならず `COMPUTE_EXTENSION_KEYS` に含まれ、残りは `SPLIT_BARRIER`・`DEVICE_GENERATED_DISPATCH` |
| `the_extension_value_ports_return_the_current_values` | `compute()` の `compute_extension_values` が `ComputeExtensionValues::new()`（起動の属性の集合が空）と等しく、小さな MSL のパイプラインを作って呼んだ `compute_pipeline_extension_values` が `Unsupported` |

拒否が記録先とパイプラインの表を変えないことを照らす試験は、`crates/contract/src/backend_metal.rs` の module `imp::dispatch_check_device_tests::compute_extension_refusals` にある（macOS だけ・`#[ignore]`）。

| 試験 | 照らす値 |
| ---- | -------- |
| `launch_attributes_add_no_record` | 通るパイプラインと束縛に属性を指定した記録が `Unsupported` で、記録先の記録の件数が変わらない。投入の後の数え先は、何も指定しない組の 2 件の分の 8 |
| `extension_requirements_compile_nothing` | 通る MSL でも、21 鍵の要求と共有メモリの上限の宣言が `CapabilityInsufficient` で、コンパイルの回数とパイプラインの表が 0 のまま。要求が無ければどちらも 1 になる |
| `a_subgroup_size_compiles_nothing` | 幅の 4 つの値と、通る MSL・通らない MSL のどれでも `create_pipeline_with_subgroup_size` が `CapabilityInsufficient` で、コンパイルの回数とパイプラインの表が 1 のまま |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal --lib compute_extension_tests
cargo test -p fandhe-silicon-contract --features backend-metal,test-support --lib compute_extension_tests

# device の回（macOS）
cargo test -p fandhe-silicon-contract --features backend-metal --test backend_metal_compute_extension_query -- --ignored
cargo test -p fandhe-silicon-contract --features backend-metal --lib compute_extension_refusals -- --ignored
```

## 完了の条件の確かめ

基点は `aca90b510c43167f35258f04284bde7d312bce9f`（下の 4/6 のマージ）。2/6 と 4/6 のマージが足した表の行と試験を、この基点に対して引いた出力を置く。出力は `<基点>:crates/contract/src/backend_metal.rs:` を落とした `行:内容` の形にしてある。以下 `BASE=aca90b510c43167f35258f04284bde7d312bce9f`、`M=crates/contract/src/backend_metal.rs` とする。

| 段 | PR | マージ（squash） |
| -- | -- | ---------------- |
| 2/6 | #22417 | `0279b563f561ae5fe2e9bd57aebbb39bd27e569d` |
| 4/6 | #22421 | `aca90b510c43167f35258f04284bde7d312bce9f` |

### 表の行

```bash
git grep -nE 'static METAL_COMPUTE_EXTENSION_TABLE' $BASE -- $M
```

```text
8190:static METAL_COMPUTE_EXTENSION_TABLE: [FeatureRow<MetalRule>; 16] = [
```

16 鍵の `feature:` の行（`git grep -nE '^        feature: (<16 鍵を | でつなぐ>),$' $BASE -- $M`）。

```text
8192:        feature: SUBGROUP_SIZE_CONTROL,
8197:        feature: DYNAMIC_SHARED_MEMORY_OPT_IN,
8202:        feature: WORKGROUP_CLUSTER,
8207:        feature: CLUSTER_LAUNCH_CONTROL,
8212:        feature: ASYNC_MEMORY_BARRIER,
8217:        feature: ASYNC_MEMORY_BULK_COPY,
8222:        feature: ASYNC_MEMORY_CLUSTER_STORE,
8227:        feature: ASYNC_MEMORY_MULTICAST,
8232:        feature: DEPENDENT_LAUNCH,
8237:        feature: COMPUTE_DERIVATIVES,
8242:        feature: SHADER_CLOCK_SUBGROUP,
8247:        feature: SHADER_CLOCK_DEVICE,
8252:        feature: WORK_GRAPHS,
8257:        feature: DEVICE_SIDE_LAUNCH,
8262:        feature: EXECUTION_CONTEXT_PARTITION,
8267:        feature: EXECUTION_CONTEXT_PRIORITY,
```

`MetalRule::NoApi` の行の数。

| コマンド | 出力 |
| -------- | ---- |
| `git show --format= -U0 0279b563 -- $M \| grep -cE '^\+ +rule: MetalRule::NoApi,$'` | `16` |
| `git show $BASE:$M \| grep -c 'rule: MetalRule::NoApi'` | `22` |

行の無い 5 鍵（`SHARED_MEMORY_LAYOUT_EXPLICIT`・`SHARED_MEMORY_LAYOUT_VARIABLE_SIZE`・`ASYNC_MEMORY_COPY`・`COOPERATIVE_LAUNCH`・`COMMAND_CAPTURE_REPLAY`）。

```bash
git grep -nE 'feature: (SHARED_MEMORY_LAYOUT_EXPLICIT|SHARED_MEMORY_LAYOUT_VARIABLE_SIZE|ASYNC_MEMORY_COPY|COOPERATIVE_LAUNCH|COMMAND_CAPTURE_REPLAY),' $BASE -- $M
```

出力はなし。

### 試験

`git grep -n 'fn <名前>' $BASE -- $M` で 1 つずつ引いた行。

| 段 | 試験 | 行 |
| -- | ---- | -- |
| 2/6 | `the_table_rows_and_sources_are_fixed` | 12877 |
| 2/6 | `the_sixteen_keys_keep_one_value_for_every_capture` | 12889 |
| 4/6 | `the_two_groups_are_disjoint_and_listed` | 12902 |
| 4/6 | `the_keys_have_no_row_in_the_other_tables` | 12918 |
| 4/6 | `the_five_keys_keep_the_unlisted_value_for_every_capture` | 12944 |
| 4/6 | `the_values_do_not_change_with_probe_and_ledger` | 12957 |
| 4/6 | `the_values_pass_the_common_checks` | 12979 |

### `#[ignore]` の数

module `compute_extension_tests` の中の、行頭の属性の行だけを数える。

```bash
git show $BASE:$M | awk '/^mod compute_extension_tests \{/{f=1} f{print} f&&/^\}/{exit}' | grep -cE '^[[:space:]]*#\[ignore'
```

出力は `0`。

### 依存と unsafe の差

2 つのマージそのものの差で測る。

| 段 | 依存の差（行） | unsafe の差（行） | `#[ignore]` の増減（行） |
| -- | -------------- | ----------------- | ------------------------ |
| 2/6 `0279b563` | 0 | 0 | 0 |
| 4/6 `aca90b51` | 0 | 0 | 0 |

- 依存: `git show --format= <マージ> -- Cargo.lock deps-approved.toml deny.toml Cargo.toml '*/Cargo.toml' '*/Cargo.lock' | wc -l`
- unsafe: `git show --format= -U0 <マージ> -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe`
- `#[ignore]`: `git show --format= -U0 <マージ> -- crates | grep -cE '^[-+][[:space:]]*#\[ignore'`

### CI の run

2/6 と 4/6 のマージを祖先に持つ main の push の run は `50119735784`（`.github/workflows/ci.yml`、head は `aca90b510c43167f35258f04284bde7d312bce9f`、結論は `success`）。

```bash
gh api repos/Fandhe-AI/fandhe-silicon/actions/runs/50119735784 --jq '[.head_sha,.event,.head_branch,.conclusion]'
```
