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
| Metal・CUDA・`HostDevice`・試験の `impl ComputeOps` | `ComputeExtensionValues::new()` |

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
| Metal・CUDA・`HostDevice`・試験の `impl ComputeOps` | `Unsupported { op: "compute_pipeline_extension_values", backend }`（`backend` は各実装の背後実装の値） |
| `Capabilities` の既定の組の問合せ | 組を見ずに `UNLISTED_FEATURE_QUERY`。`StrictFeatureGate` と `FaultInjecting` は上書きして内側の問合せ結果をそのまま返す |

### 確かめ方

```sh
cargo test -p fandhe-silicon-core --doc -- compute_extension:: execution::compute capability::
cargo test -p fandhe-silicon-core --lib extension_values
```

## 鍵と行の返りの試験（5/8）

### 所在

| ファイル | 内容 |
| -------- | ---- |
| `crates/core/tests/compute_extension_key_rows.rs` | 23 鍵を能力問合せの口に通した返り。外の crate から公開のパスだけで引く。`test-support` が要る |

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
| パイプラインに依る値 | 設定した値がそのまま返る。設定なしの device は 4 つの背後実装の値のそれぞれで `Unsupported { op, backend }`。3 軸の積がちょうど `u64::MAX` は全 6 通りの並べ替えで通り、+1 は `InvalidArgument`。共有メモリ長の和がちょうど `u32::MAX` は通り、+1 は `InvalidArgument`。説明は入力の名前を含み、入力の数値を含まない。溢れの後も同じ device が設定値を返す |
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
