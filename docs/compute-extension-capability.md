# compute の拡張の能力の鍵・語彙の型・device の値・パイプラインに依る値（TASK-2041）の所在と本リポの現状

TASK-2041 の作業の所在と、本リポの現状の事実を置く。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-2041。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 鍵の置き場と文字列の規則（2/8）

### 所在

- ファイル: `crates/core/src/compute_extension.rs`
- 公開のパス: `fandhe_silicon_core::compute_extension`（feature の条件なし）
- 鍵は `FeatureId` の `pub const` で 23 件。一覧は `COMPUTE_EXTENSION_KEYS`（長さ 23・下の表の順）
- 文字列は `cap:` ＋ 英大文字・数字・`_`。定数名は接頭辞を除いた部分と同じ
- 一覧は `FEATURE_QUERY_KEYS`（79 件）とも `OUT_OF_BOUNDS_ACCESS_KEYS` とも別で、重ならない

| 定数 | 文字列 |
| ---- | ------ |
| `SUBGROUP_SIZE_CONTROL` | `cap:SUBGROUP_SIZE_CONTROL` |
| `SPLIT_BARRIER` | `cap:SPLIT_BARRIER` |
| `DYNAMIC_SHARED_MEMORY_OPT_IN` | `cap:DYNAMIC_SHARED_MEMORY_OPT_IN` |
| `SHARED_MEMORY_LAYOUT_EXPLICIT` | `cap:SHARED_MEMORY_LAYOUT_EXPLICIT` |
| `SHARED_MEMORY_LAYOUT_VARIABLE_SIZE` | `cap:SHARED_MEMORY_LAYOUT_VARIABLE_SIZE` |
| `WORKGROUP_CLUSTER` | `cap:WORKGROUP_CLUSTER` |
| `CLUSTER_LAUNCH_CONTROL` | `cap:CLUSTER_LAUNCH_CONTROL` |
| `ASYNC_MEMORY_BARRIER` | `cap:ASYNC_MEMORY_BARRIER` |
| `ASYNC_MEMORY_COPY` | `cap:ASYNC_MEMORY_COPY` |
| `ASYNC_MEMORY_BULK_COPY` | `cap:ASYNC_MEMORY_BULK_COPY` |
| `ASYNC_MEMORY_CLUSTER_STORE` | `cap:ASYNC_MEMORY_CLUSTER_STORE` |
| `ASYNC_MEMORY_MULTICAST` | `cap:ASYNC_MEMORY_MULTICAST` |
| `DEPENDENT_LAUNCH` | `cap:DEPENDENT_LAUNCH` |
| `COOPERATIVE_LAUNCH` | `cap:COOPERATIVE_LAUNCH` |
| `COMPUTE_DERIVATIVES` | `cap:COMPUTE_DERIVATIVES` |
| `SHADER_CLOCK_SUBGROUP` | `cap:SHADER_CLOCK_SUBGROUP` |
| `SHADER_CLOCK_DEVICE` | `cap:SHADER_CLOCK_DEVICE` |
| `DEVICE_GENERATED_DISPATCH` | `cap:DEVICE_GENERATED_DISPATCH` |
| `WORK_GRAPHS` | `cap:WORK_GRAPHS` |
| `DEVICE_SIDE_LAUNCH` | `cap:DEVICE_SIDE_LAUNCH` |
| `COMMAND_CAPTURE_REPLAY` | `cap:COMMAND_CAPTURE_REPLAY` |
| `EXECUTION_CONTEXT_PARTITION` | `cap:EXECUTION_CONTEXT_PARTITION` |
| `EXECUTION_CONTEXT_PRIORITY` | `cap:EXECUTION_CONTEXT_PRIORITY` |

### 語彙の型

| 型 | 値 |
| -- | -- |
| `MemoryScope` | `Thread`・`Subgroup`・`Workgroup`・`Device` |
| `MemoryOrder` | `Relaxed`・`Acquire`・`Release`・`AcqRel` |
| `SyncOperation` | `AtomicAccess`・`Barrier` |

- 3 つとも `non_exhaustive` で、`Ord` は無い
- `SyncCombination` は `operation`・`scope`・`order` の 3 つの欄を持つ組で、`non_exhaustive` ではない
- 全値の並びの定数は公開しない

### 確かめ方

```sh
cargo test -p fandhe-silicon-core --test compute_extension_keys
cargo test -p fandhe-silicon-core --doc -- compute_extension::
```

## device の値（3/8）

### 所在

- ファイル: `crates/core/src/compute_extension.rs`（鍵と同じ module）
- 値を返す操作: `ComputeOps::compute_extension_values(&self) -> ComputeExtensionValues`（`crates/core/src/execution/compute.rs`）。既定の本体は無く、必須。`Result` ではなく、失敗しない
- 値の型は保持した値を読むだけで、下位の API を呼ばない

### 型と口

| 型 | 口 |
| -- | -- |
| `ComputeExtensionValues`（`non_exhaustive`・欄は非公開・`Eq`/`Hash` は無い） | `new()`・`Default`（全欄が値なしで集合が空）。読み出し `max_opt_in_dynamic_shared_memory_bytes()`（`Option<u64>`）・`max_cluster_size()`（`Option<u32>`）・`clock_period_nanoseconds()`（`Option<f64>`・ナノ秒 / 刻み）・`launch_attribute_kinds()`。設定は `with_` で始まる同名の 4 つ。値の検査はしない |
| `LaunchAttributeKinds`（`Eq`/`Hash`/`Default`） | `empty()`・`with(kind)`・`contains(kind)`・`is_empty()`（どれも `const fn`）。全値の定数は公開しない |
| `LaunchAttributeKind`（`non_exhaustive`） | `CooperativeLaunch`・`ClusterSize`・`ClusterPlacementPreference`・`DependentLaunch`・`NoEffect`・`AccessRange`・`SyncPolicy`・`SyncPartition`・`CacheResidency` |

- `None` と `Some(0)` は異なる
- 外の crate は `ComputeExtensionValues` を構造体式で作れない（`compile_fail,E0639`）

### 実装の返し

| 実装 | 返す値 |
| ---- | ------ |
| `StubDevice` の compute | 設定された値。既定は `ComputeExtensionValues::new()`。設定は `StubDevice::with_compute_extension_values`。パイプラインの通し番号の払い出しは変わらない |
| CUDA | [launch-attributes](launch-attributes.md) の CUDA の節の値 |
| Metal・`HostDevice`・試験の `impl ComputeOps` | `ComputeExtensionValues::new()`（`crates/core/tests/compute_extension_ops_shape.rs` の型は、組み立てのときに渡された値） |

### 確かめ方

```sh
cargo test -p fandhe-silicon-core --doc -- compute_extension::
cargo test -p fandhe-silicon-core --doc -- execution::compute
cargo test -p fandhe-silicon-core --lib compute_extension_values
```

## パイプラインに依る値と組の問合せ（4/8）

### 所在

- 型と検査の関数: `crates/core/src/compute_extension.rs`
- 値を返す操作: `ComputeOps::compute_pipeline_extension_values(&self, &PipelineHandle, [u32; 3], &[ThreadgroupMemory]) -> Result<PipelineExtensionValues, ContractError>`（`crates/core/src/execution/compute.rs`）。引数の型は `dispatch_ex` の同名の引数と同じ。既定の本体は無く、必須
- 組の問合せ: `Capabilities::query_sync_combination(&self, SyncCombination) -> CapabilityQuery`（`crates/core/src/capability.rs`）。既定の本体つき。既定の返しは `UNLISTED_FEATURE_QUERY` と等しい

### 型と口

| 型・関数 | 口 |
| -------- | -- |
| `PipelineExtensionValues`（`non_exhaustive`・欄は非公開・`Eq` あり） | `new()`・`Default`（全欄が値なし）。読み出し `max_cooperative_groups()`・`max_cluster_size()`（どちらも `Option<u32>`）。設定は `with_` で始まる同名の 2 つ。値の検査はしない |
| `checked_launch_totals(threads_per_threadgroup, threadgroup_memory)` | 3 軸の積（`u64`）と共有メモリの byte 数の合計（`u32`）を `Ok((積, 合計))` で返す。溢れは `InvalidArgument`。溢れだけを見て、0 の軸・番号の重複・整列・device の上限は照らさない |

- `None` と `Some(0)` は異なる
- 外の crate は `PipelineExtensionValues` を構造体式で作れない（`compile_fail,E0639`）

### 実装の返し

| 実装 | 返す値 |
| ---- | ------ |
| `StubDevice` の compute | 設定が無ければ入力を見ずに `Unsupported { op: "compute_pipeline_extension_values", backend }`。設定があれば `checked_launch_totals` を通し、溢れは `InvalidArgument`、通れば設定された値。パイプラインの印は読まない。設定は `StubDevice::with_compute_pipeline_extension_values` |
| CUDA | [launch-attributes](launch-attributes.md) の CUDA の節の値 |
| Metal・`HostDevice`・試験の `impl ComputeOps` | `Unsupported { op: "compute_pipeline_extension_values", backend }`（`backend` は各実装の背後実装の値）。`crates/core/tests/compute_extension_ops_shape.rs` の型は、組み立てのときに渡された結果 |
| `Capabilities` の既定の組の問合せ | 組を見ずに `UNLISTED_FEATURE_QUERY`。`StrictFeatureGate` は内側の答えをそのまま返す。`FaultInjecting` は `CapabilityQueryFails` のとき内側を呼ばずに `S0`（理由・根拠なし）を返し、ほかの筋書きでは内側の答えをそのまま返す |

値を起動の属性の検査に使う関数と、属性を付けて記録する操作は [launch-attributes](launch-attributes.md) にある（TASK-2066）。

### 確かめ方

```sh
cargo test -p fandhe-silicon-core --doc -- compute_extension:: execution::compute capability::
cargo test -p fandhe-silicon-core --lib extension_values
cargo test -p fandhe-silicon-core --features fault-injection --test fault_decorator_capability
```

## 鍵と行の返りの試験（5/8）

### 所在

| ファイル | 内容 |
| -------- | ---- |
| `crates/core/tests/compute_extension_key_rows.rs` | 23 鍵を能力問合せの口に通した返り。外の crate から公開のパスだけで引く。`test-support` が要る |

Metal の背後実装が鍵ごとに返す値は [metal-compute-extension-capability](metal-compute-extension-capability.md) にある（TASK-2051）。

- 期待する行の値と、行が無い場合の値はリテラルで書き、実装の関数から作らない

### 試験の入力と期待

| 試験 | 入力 → 期待 |
| ---- | ----------- |
| 鍵ごと | 1 鍵に提供する行 6 通り（段階 S1〜S6 と根拠の 6 値を 1 つずつ組にする。理由なし）か提供しない行 2 通り（理由 `NoApi`・`NotSupported`。根拠あり）を置く → `query_ex` が行と等しく、`query` が同じ段階で、`check_query_ex` が違反なしで通る。ほかの 22 鍵は行が無い値のまま。行を置かない表では、その鍵は行が無い値 |
| 全鍵 | 一覧の 23 鍵を回して上の入力を全部流す。長さは 23 で、文字列は互いに異なる |
| 混ぜた表 | 3 つの場合を 1 つの表に混ぜ、割り当てを 3 回ずらす → 正順と逆順で値が変わらない。照らした組は 23 × 3 |
| 取得の失敗 | 各鍵に `S0`（理由・根拠なし）の行を置く → そのまま返り、提供する行・提供しない行・行が無い値のどれとも異なる |
| 静的な表 | 行の無い静的な表 → 全 23 鍵が行が無い値を返し、規則の評価の関数は呼ばれない。1 鍵だけ行のある表 → その鍵だけ行の値、ほかは行が無い値 |

- 行が無い値は、段階 `Unsupported`・理由 `UnknownFeature`・根拠なし

### 確かめ方

```sh
cargo test -p fandhe-silicon-core --features test-support --test compute_extension_key_rows
```

## device の値・パイプラインに依る値・組の問合せの試験（6/8）

### 所在

| ファイル | 内容 |
| -------- | ---- |
| `crates/core/tests/compute_extension_device_values.rs` | device の値の 4 欄・属性の集合と鍵の行の一致・パイプラインに依る値。外の crate から公開のパスだけで引く。`test-support` が要る |
| `crates/core/tests/compute_extension_sync_combinations.rs` | 操作・スコープ・順序の 32 組の問合せと、組と 23 鍵の独立。組の表は試験の中のスタブが持つ。`test-support` が要る |

### 試験の入力と期待

| 試験 | 入力 → 期待 |
| ---- | ----------- |
| device の値 | 4 欄に異なる値を設定 → 欄ごとに設定どおりに読める。1 欄だけ設定 → ほかの欄は値なし・集合は空。設定なし → 3 欄が値なしで集合が空。`0` は値なしと異なる。値を設定しても 23 鍵の `query_ex` は変わらない |
| 属性の集合と鍵の行 | クラスタの大きさ・依存する起動・協調起動の 3 種類と、対応する 3 鍵の行が S1 以上であることの一致を試験の中の関数で検査する。集合 8 通り × 行 8 通りの 64 通りで、食い違いは 2 つの割り当ての差の組と等しい。S1〜S6 の行は一致の側、`S0`・`Unsupported`・行なしは食い違いの側。ほかの種類を集合に足しても結果は変わらない |
| パイプラインに依る値 | 設定した値がそのまま返る。設定なしの device は 5 つの背後実装の値のそれぞれで `Unsupported { op, backend }`。3 軸の積がちょうど `u64::MAX` は全 6 通りの並べ替えで通り、+1 は `InvalidArgument`。共有メモリ長の和がちょうど `u32::MAX` は通り、+1 は `InvalidArgument`。説明は入力の名前を含み、入力の数値を含まない。溢れの後も同じ device が設定値を返す |
| 組の問合せ | 32 組が互いに異なる。32 組に異なる値を設定 → 組ごとに設定値が返る。1 組だけの表 → その組だけ設定値で、ほかの 31 組は行が無い値。既定の本体は 32 組すべてで行が無い値 |
| 組と鍵の独立 | 組の表が空でも鍵の行が読める。組の表を埋めても鍵の行が無ければ行が無い値。組の値を変えても 23 鍵の `query_ex`・`query` は同じ。登録の順と問合せの順を変えても値は同じ |

- 行が無い値は、段階 `Unsupported`・理由 `UnknownFeature`・根拠なし

### 確かめ方

```sh
cargo test -p fandhe-silicon-core --features test-support --test compute_extension_device_values
cargo test -p fandhe-silicon-core --features test-support --test compute_extension_sync_combinations
```

## 必須のメソッドの形の試験（7/8）

### 所在

| ファイル | 内容 |
| -------- | ---- |
| `crates/core/tests/compute_extension_ops_shape.rs` | 必須の 3 つだけを実装した型の呼び出し・2 つの問合せの署名・既定の本体の返し・rustdoc の例の形。feature の条件なし |
| `crates/core/src/execution/compute.rs` | `ComputeOps` の rustdoc に、必須のメソッドを 1 つだけ欠く `compile_fail,E0046` の例が 3 本ある |

### 試験の入力と期待

| 試験 | 入力 → 期待 |
| ---- | ----------- |
| 必須の 3 つだけの実装 | `&dyn ComputeOps` から 3 つとも呼べ、返した値がそのまま戻る |
| 2 つの問合せの署名 | 関数ポインタの型に代入できる |
| 既定の本体 | 問合せが値を持たない実装と値を返す実装 → 既定の本体を持つ 5 つのメソッドの返しが同じ。2 つの問合せは呼ばれない |
| rustdoc の例 | 1 つだけ欠く例が 3 本あり、欠くメソッドは互いに異なる。例の行はどれも通る例にある |

### 確かめ方

```sh
cargo test -p fandhe-silicon-core --test compute_extension_ops_shape
make doctest-error-code-check
```

## 完了の条件の確かめ（8/8）

TASK-2041 の 2/8〜7/8 と、その後の直し（#22344）が足したものを、base `40981d29f35971810d73f950f5c6f6a64b63c9e9` で 1 つずつ引いた出力を置く。記録の正は private spec 側の記録に従う（ポインタのみ）。

### 型・必須の問合せ・試験の所在

定数・型・自由関数は `git grep -nE '^pub (const|enum|struct|fn) <名前>\b' <base> -- <ファイル>`、module の公開は `git grep -n '^pub mod compute_extension;' <base> -- crates/core/src/lib.rs`、メソッドの宣言と実装は `git grep -nE '^ +(pub )?fn <名前>\b' <base> -- <ディレクトリ>`、試験は `#[test]` の直後の `fn` を `git show <base>:<ファイル>` から引いた。出力は `パス:行:宣言` の形で、先頭の `<base>:` は落とした。

#### 2/8（`a2511372`）

```text
crates/core/src/lib.rs:142:pub mod compute_extension;
crates/core/src/compute_extension.rs:95:pub const COMPUTE_EXTENSION_KEYS: &[FeatureId] = &[
crates/core/src/compute_extension.rs:124:pub enum MemoryScope {
crates/core/src/compute_extension.rs:138:pub enum MemoryOrder {
crates/core/src/compute_extension.rs:152:pub enum SyncOperation {
crates/core/src/compute_extension.rs:180:pub struct SyncCombination {
crates/core/tests/compute_extension_keys.rs:38:fn keys_match_fixed_strings_in_order() {
crates/core/tests/compute_extension_keys.rs:70:fn keys_are_unique() {
crates/core/tests/compute_extension_keys.rs:77:fn keys_follow_string_rule() {
crates/core/tests/compute_extension_keys.rs:91:fn keys_are_independent_of_other_lists() {
crates/core/tests/compute_extension_keys.rs:103:fn memory_scope_stays_non_exhaustive() {
crates/core/tests/compute_extension_keys.rs:117:fn memory_order_stays_non_exhaustive() {
crates/core/tests/compute_extension_keys.rs:131:fn sync_operation_stays_non_exhaustive() {
crates/core/tests/compute_extension_keys.rs:143:fn combinations_are_distinct_and_fields_read_back() {
```

鍵の定数の数は `git grep -nE '^pub const .*: FeatureId' 40981d29f35971810d73f950f5c6f6a64b63c9e9 -- crates/core/src/compute_extension.rs | wc -l` で 23。

#### 3/8（`796e99c0`）

```text
crates/core/src/compute_extension.rs:192:pub enum LaunchAttributeKind {
crates/core/src/compute_extension.rs:243:pub struct LaunchAttributeKinds {
crates/core/src/compute_extension.rs:331:pub struct ComputeExtensionValues {
crates/contract/src/backend_cuda.rs:7590:    fn compute_extension_values(
crates/contract/src/backend_metal.rs:23001:        fn compute_extension_values(
crates/contract/src/dispatch_flow.rs:590:        fn compute_extension_values(
crates/core/src/execution/compute.rs:354:    fn compute_extension_values(&self) -> ComputeExtensionValues;
crates/core/src/stub_device.rs:687:    fn compute_extension_values(&self) -> ComputeExtensionValues {
crates/core/src/stub_device.rs:1721:    pub fn with_compute_extension_values(mut self, values: ComputeExtensionValues) -> Self {
crates/core/src/stub_device.rs:2025:    fn compute_extension_values_default_and_configured() {
crates/core/tests/compute_extension_keys.rs:189:fn launch_attribute_kind_stays_non_exhaustive() {
crates/core/tests/compute_extension_keys.rs:211:fn launch_attribute_kinds_bits_do_not_collide() {
crates/core/tests/compute_extension_keys.rs:228:fn launch_attribute_kinds_debug_lists_members() {
```

#### 4/8（`6d403688`）

```text
crates/core/src/compute_extension.rs:423:pub struct PipelineExtensionValues {
crates/core/src/compute_extension.rs:480:pub fn checked_launch_totals(
crates/contract/src/backend_cuda.rs:7596:    fn compute_pipeline_extension_values(
crates/contract/src/backend_metal.rs:23007:        fn compute_pipeline_extension_values(
crates/contract/src/dispatch_flow.rs:596:        fn compute_pipeline_extension_values(
crates/core/src/execution/compute.rs:360:    fn compute_pipeline_extension_values(
crates/core/src/stub_device.rs:693:    fn compute_pipeline_extension_values(
crates/contract/src/dispatch_call_probe.rs:312:    fn query_sync_combination(
crates/core/src/capability.rs:215:    fn query_sync_combination(
crates/core/src/fault/decorator.rs:278:    fn query_sync_combination(
crates/core/src/strict_gate.rs:233:    fn query_sync_combination(
crates/core/src/strict_gate.rs:292:        fn query_sync_combination(&self, _: SyncCombination) -> CapabilityQuery {
crates/core/src/stub_device.rs:1727:    pub fn with_compute_pipeline_extension_values(
crates/core/src/stub_device.rs:2062:    fn compute_pipeline_extension_values_default_and_configured() {
```

#### 5/8（`5a4fe9a2`）

```text
crates/core/tests/compute_extension_key_rows.rs:105:fn subgroup_size_control_runs_three_cases() {
crates/core/tests/compute_extension_key_rows.rs:111:fn split_barrier_runs_three_cases() {
crates/core/tests/compute_extension_key_rows.rs:117:fn dynamic_shared_memory_opt_in_runs_three_cases() {
crates/core/tests/compute_extension_key_rows.rs:123:fn shared_memory_layout_runs_three_cases() {
crates/core/tests/compute_extension_key_rows.rs:130:fn workgroup_cluster_runs_three_cases() {
crates/core/tests/compute_extension_key_rows.rs:136:fn cluster_launch_control_runs_three_cases() {
crates/core/tests/compute_extension_key_rows.rs:142:fn async_memory_runs_three_cases() {
crates/core/tests/compute_extension_key_rows.rs:152:fn dependent_launch_runs_three_cases() {
crates/core/tests/compute_extension_key_rows.rs:158:fn cooperative_launch_runs_three_cases() {
crates/core/tests/compute_extension_key_rows.rs:164:fn compute_derivatives_runs_three_cases() {
crates/core/tests/compute_extension_key_rows.rs:170:fn shader_clock_runs_three_cases() {
crates/core/tests/compute_extension_key_rows.rs:177:fn device_generated_dispatch_runs_three_cases() {
crates/core/tests/compute_extension_key_rows.rs:183:fn work_graphs_runs_three_cases() {
crates/core/tests/compute_extension_key_rows.rs:189:fn device_side_launch_runs_three_cases() {
crates/core/tests/compute_extension_key_rows.rs:195:fn command_capture_replay_runs_three_cases() {
crates/core/tests/compute_extension_key_rows.rs:201:fn execution_context_runs_three_cases() {
crates/core/tests/compute_extension_key_rows.rs:207:fn every_key_runs_three_cases() {
crates/core/tests/compute_extension_key_rows.rs:217:fn unlisted_value_is_the_literal_expectation() {
crates/core/tests/compute_extension_key_rows.rs:222:fn every_key_takes_every_case_in_a_mixed_table() {
crates/core/tests/compute_extension_key_rows.rs:250:fn query_failure_differs_from_the_three_cases() {
crates/core/tests/compute_extension_key_rows.rs:268:fn static_table_without_a_row_returns_the_unlisted_value() {
```

#### 6/8（`553cd144`）

```text
crates/core/tests/compute_extension_device_values.rs:85:fn four_fields_read_back_as_configured() {
crates/core/tests/compute_extension_device_values.rs:98:fn unconfigured_device_has_no_values_and_empty_set() {
crates/core/tests/compute_extension_device_values.rs:107:fn setting_one_field_leaves_the_others_absent() {
crates/core/tests/compute_extension_device_values.rs:140:fn zero_is_distinct_from_absent() {
crates/core/tests/compute_extension_device_values.rs:164:fn configuring_values_does_not_change_the_key_rows() {
crates/core/tests/compute_extension_device_values.rs:232:fn kinds_set_and_key_rows_agree_over_all_64_assignments() {
crates/core/tests/compute_extension_device_values.rs:253:fn every_provided_level_counts_as_a_row() {
crates/core/tests/compute_extension_device_values.rs:273:fn non_provided_rows_disagree_with_a_member_kind() {
crates/core/tests/compute_extension_device_values.rs:310:fn other_kinds_do_not_change_the_agreement() {
crates/core/tests/compute_extension_device_values.rs:376:fn configured_values_come_back_unchanged() {
crates/core/tests/compute_extension_device_values.rs:386:fn one_field_and_zero_stay_distinct() {
crates/core/tests/compute_extension_device_values.rs:420:fn unconfigured_device_is_unsupported_for_every_backend() {
crates/core/tests/compute_extension_device_values.rs:445:fn product_boundary_is_exact_for_all_axis_orders() {
crates/core/tests/compute_extension_device_values.rs:469:fn shared_memory_total_boundary_is_exact() {
crates/core/tests/compute_extension_device_values.rs:495:fn a_device_recovers_after_an_overflow() {
crates/core/tests/compute_extension_sync_combinations.rs:137:fn vocabulary_product_has_32_distinct_combinations() {
crates/core/tests/compute_extension_sync_combinations.rs:150:fn every_combination_returns_its_configured_value() {
crates/core/tests/compute_extension_sync_combinations.rs:162:fn a_single_row_table_answers_only_that_combination() {
crates/core/tests/compute_extension_sync_combinations.rs:180:fn default_bodies_return_the_no_row_value_for_all_32() {
crates/core/tests/compute_extension_sync_combinations.rs:204:fn split_barrier_is_independent_of_the_combination_table() {
crates/core/tests/compute_extension_sync_combinations.rs:225:fn combination_values_do_not_change_the_23_keys() {
crates/core/tests/compute_extension_sync_combinations.rs:248:fn registration_order_and_query_order_do_not_change_values() {
```

#### 7/8（`bfaf9aa5`）

```text
crates/core/tests/compute_extension_ops_shape.rs:93:fn required_methods_alone_satisfy_the_trait_and_are_callable_as_dyn() {
crates/core/tests/compute_extension_ops_shape.rs:127:fn query_signatures_are_pinned() {
crates/core/tests/compute_extension_ops_shape.rs:133:fn query_values_do_not_change_the_default_bodies() {
crates/core/tests/compute_extension_ops_shape.rs:242:fn each_e0046_example_lacks_exactly_one_required_method() {
crates/core/src/execution/compute.rs:242:/// ```compile_fail,E0046
crates/core/src/execution/compute.rs:280:/// ```compile_fail,E0046
crates/core/src/execution/compute.rs:301:/// ```compile_fail,E0046
crates/core/src/execution/compute.rs:326:/// ```compile_fail,E0046
```

#### 直し（`40981d29`、#22344）

```text
crates/core/src/strict_gate.rs:378:    fn gate_forwards_sync_combination() {
crates/core/tests/fault_decorator_capability.rs:197:fn query_fails_replaces_sync_combination_with_s0() {
crates/core/tests/fault_decorator_capability.rs:207:fn other_scripts_forward_sync_combination_to_inner() {
```

### `#[ignore]` の数

行頭の属性の行だけを数える。コマンドは `git show <base>:<ファイル> | grep -cE '^[[:space:]]*#\[ignore'`。

| ファイル | 数 |
| -------- | -- |
| `crates/core/src/compute_extension.rs` | 0 |
| `crates/core/tests/compute_extension_keys.rs` | 0 |
| `crates/core/tests/compute_extension_key_rows.rs` | 0 |
| `crates/core/tests/compute_extension_device_values.rs` | 0 |
| `crates/core/tests/compute_extension_sync_combinations.rs` | 0 |
| `crates/core/tests/compute_extension_ops_shape.rs` | 0 |

各段の squash での `#[ignore]` の行の増減は、下の表の末尾の列に置く。

### 依存と unsafe の差

各段の squash そのものの差で測る。依存の差は `git show --format= <sha> -- Cargo.lock deps-approved.toml Cargo.toml | wc -l`、`crates/core/Cargo.toml` の差は `git show --format= <sha> -- crates/core/Cargo.toml | wc -l`、unsafe の差は `git show --format= -U0 <sha> -- crates` の変更行（`---`・`+++` を除く）のうち `unsafe` を含む行の数、`#[ignore]` の増減は `git show --format= -U0 <sha>` の変更行のうち行頭の `#[ignore` の属性の行の数。

| 段 | squash | 依存の差（行） | `crates/core/Cargo.toml` の差（行） | unsafe の差（行） | `#[ignore]` の増減（行） |
| -- | ------ | -------------- | ------------------------------------ | ----------------- | ------------------------ |
| 2/8 | `a2511372` | 0 | 0 | 0 | 0 |
| 3/8 | `796e99c0` | 0 | 0 | 0 | 0 |
| 4/8 | `6d403688` | 0 | 0 | 0 | 0 |
| 5/8 | `5a4fe9a2` | 0 | 12 | 0 | 0 |
| 6/8 | `553cd144` | 0 | 0 | 0 | 0 |
| 7/8 | `bfaf9aa5` | 0 | 0 | 0 | 0 |
| 直し | `40981d29` | 0 | 0 | 0 | 0 |

5/8 の `crates/core/Cargo.toml` の差は `[[test]]` の項目 `compute_extension_key_rows` だけで、依存の行は無い。

### CI の run

7/8 のマージを含む main の push の run は `49930150412`（head は `bfaf9aa53d02cbbf1806faf284f50483c10b44f7`）で、結論は success。
直し（#22344）のマージを含む main の push の run は `49934212647`（head は `40981d29f35971810d73f950f5c6f6a64b63c9e9`）で、結論は success。
