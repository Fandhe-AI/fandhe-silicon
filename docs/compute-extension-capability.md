# compute の拡張の能力の鍵と語彙の型（TASK-2041）の所在と本リポの現状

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
