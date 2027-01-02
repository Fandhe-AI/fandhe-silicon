# Vulkan の背後実装の compute の拡張の鍵の問合せの値（TASK-2061）の所在と本リポの現状

TASK-2061 の作業のうち、Vulkan の背後実装が compute の拡張の鍵ごとに返す値と、それを固定する試験の所在を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。鍵の意味は [compute-extension-capability](compute-extension-capability.md) にある。
Metal の背後実装の値は [metal-compute-extension-capability](metal-compute-extension-capability.md) にある。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-2061。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 表 | `VULKAN_COMPUTE_EXTENSION_TABLE`（`crates/contract/src/backend_vulkan/compute_extension.rs`） | `git grep -n "VULKAN_COMPUTE_EXTENSION_TABLE" -- crates/contract/src/backend_vulkan` |
| 規則の当て方 | `evaluate` | `git grep -n "fn evaluate" -- crates/contract/src/backend_vulkan.rs` |
| 引く関数 | `vulkan_capability_of` | `git grep -n "fn vulkan_capability_of" -- crates/contract/src/backend_vulkan.rs` |
| 試験 | 子モジュール `compute_extension` の `tests` | `git grep -n "mod tests" -- crates/contract/src/backend_vulkan/compute_extension.rs` |

問合せは下位の API を呼ばず、どの拡張も有効にしない。表の 12 の鍵の答えは、device が拡張を持つかに依らない。

## 引いた資料

| 資料 | 版 | URL |
| ---- | -- | --- |
| Vulkan registry | `VK_HEADER_VERSION` 371 | `https://registry.khronos.org/vulkan/` |

## 鍵ごとの結果

下の表は compute の拡張の 23 の鍵。表の行の `source` は、どれも `Vulkan registry (VK_HEADER_VERSION 371)`。
`NoApi` の行は基盤がこの背後実装で提供しない鍵、`NotSupported` の行は device の作成で拡張を有効にしていない鍵。

| 鍵 | 段階 | 理由 | 根拠 | 行 |
| -- | ---- | ---- | ---- | -- |
| `DYNAMIC_SHARED_MEMORY_OPT_IN` | `Unsupported` | `NoApi` | なし | あり |
| `WORKGROUP_CLUSTER` | `Unsupported` | `NoApi` | なし | あり |
| `CLUSTER_LAUNCH_CONTROL` | `Unsupported` | `NoApi` | なし | あり |
| `ASYNC_MEMORY_COPY` | `Unsupported` | `NoApi` | なし | あり |
| `ASYNC_MEMORY_BULK_COPY` | `Unsupported` | `NoApi` | なし | あり |
| `ASYNC_MEMORY_CLUSTER_STORE` | `Unsupported` | `NoApi` | なし | あり |
| `ASYNC_MEMORY_MULTICAST` | `Unsupported` | `NoApi` | なし | あり |
| `DEPENDENT_LAUNCH` | `Unsupported` | `NoApi` | なし | あり |
| `COOPERATIVE_LAUNCH` | `Unsupported` | `NoApi` | なし | あり |
| `ASYNC_MEMORY_BARRIER` | `Unsupported` | `NotSupported` | なし | あり |
| `WORK_GRAPHS` | `Unsupported` | `NotSupported` | なし | あり |
| `DEVICE_SIDE_LAUNCH` | `Unsupported` | `NotSupported` | なし | あり |
| `SUBGROUP_SIZE_CONTROL` | `Unsupported` | `UnknownFeature` | なし | なし |
| `SPLIT_BARRIER` | `Unsupported` | `UnknownFeature` | なし | なし |
| `SHARED_MEMORY_LAYOUT_EXPLICIT` | `Unsupported` | `UnknownFeature` | なし | なし |
| `SHARED_MEMORY_LAYOUT_VARIABLE_SIZE` | `Unsupported` | `UnknownFeature` | なし | なし |
| `COMPUTE_DERIVATIVES` | `Unsupported` | `UnknownFeature` | なし | なし |
| `SHADER_CLOCK_SUBGROUP` | `Unsupported` | `UnknownFeature` | なし | なし |
| `SHADER_CLOCK_DEVICE` | `Unsupported` | `UnknownFeature` | なし | なし |
| `DEVICE_GENERATED_DISPATCH` | `Unsupported` | `UnknownFeature` | なし | なし |
| `COMMAND_CAPTURE_REPLAY` | `Unsupported` | `UnknownFeature` | なし | なし |
| `EXECUTION_CONTEXT_PARTITION` | `Unsupported` | `UnknownFeature` | なし | なし |
| `EXECUTION_CONTEXT_PRIORITY` | `Unsupported` | `UnknownFeature` | なし | なし |

判定の材料が無いとき、行のある 12 の鍵は `S0`（理由・根拠なし）。公開 API からは届かず、表の関数に `None` を渡したときの値。行の無い 11 の鍵は、材料の有無によらず表の値。

## 使う呼び出しの返し

どの呼び出しも、パイプラインを作らず、記録もせずに返す。上の 2 行の呼び出しは、device がロストしていれば先にその `DeviceLost` を返す（表はロストしていないときの値）。下の 2 行の core の既定の本体は、ロストを照らさない。

| 呼び出し | 返し |
| -------- | ---- |
| cluster の大きさか協調起動を指定した `dispatch_with_attributes` | `Unsupported { op: "dispatch_with_attributes", backend: Vulkan }`。ほかの引数は見ない。何も指定しない組は `dispatch_ex` と同じ |
| `create_pipeline_with_group_memory` | `CapabilityInsufficient`（鍵は `DYNAMIC_SHARED_MEMORY_OPT_IN`、`required` は `S1`、`actual` は問合せの段階 `Unsupported`）。入力は読まない |
| 空でない要求を挙げた `create_pipeline_with_requirements` | `UnsupportedExtensionDefault { op: "create_pipeline_with_requirements" }`。Vulkan はこの口を上書きせず、core の既定の本体が、作成の口を呼ばずに返す。鍵の段階は照らさない |
| `S1` 未満（`S0`・`Unsupported`）の要求を挙げた `create_pipeline_with_requirements` | `InvalidArgument` |

デバイス側の起動・GPU 上で仕事を展開する仕組み・コマンドの列の捕捉と再生・重ねる起動・非同期のコピーには、使う操作の口が無い。問合せだけがある。

## 対応するテスト

device に触らない試験は `crates/contract/src/backend_vulkan/compute_extension.rs` の module `tests` にある。期待の値は表からではなくリテラルの定数から作る。

| 試験 | 照らす値 |
| ---- | -------- |
| `the_table_rows_are_fixed_and_apart_from_the_other_tables` | 表の `(鍵, 規則, source)` の並びが 12 行と等しく、どの鍵も `COMPUTE_EXTENSION_KEYS` に含まれ、ほかの 2 つの表に行が無い |
| `the_twelve_keys_answer_from_the_rows` | 材料のあるどの値でも 9 鍵が `NoApi`・3 鍵が `NotSupported`、材料が無ければ 12 鍵が `S0`。`query` の段階も等しい |
| `the_other_eleven_keys_are_unlisted` | 12 と 11 の和が鍵の一覧の全部で、11 鍵はどの材料でも `UNLISTED_FEATURE_QUERY` |
| `the_group_memory_declaration_is_short_for_every_capture` | どの材料でも、共有メモリの上限の宣言の照らし（`check_group_memory_opt_in`）が `DYNAMIC_SHARED_MEMORY_OPT_IN` の `CapabilityInsufficient` で、`actual` が問合せの段階と等しい |
| `the_table_passes_the_common_checks` | 表が core の共通の検査（`check_table_keys`・`check_table_queries`）を通る。feature `test-support` のビルドだけにある |

device の要る試験は次の 3 本で、どれも `#[ignore]`・時間の上限 30 秒。

| 試験 | 置き場 | 照らす値 |
| ---- | ------ | -------- |
| `the_thirteen_keys_return_the_expected_values` | `crates/contract/tests/backend_vulkan_compute_extension_query.rs` | `VulkanDeviceProvider::request` の device で、行のある 12 鍵と行の無い `COMMAND_CAPTURE_REPLAY` の `query_ex`・`query` が上の表の値。2 回とも同じ値 |
| `a_requirement_on_each_key_makes_no_pipeline` | 同上 | 12 鍵を 1 つずつ要求に挙げた `create_pipeline_with_requirements` が `UnsupportedExtensionDefault` |
| `refused_extension_calls_change_neither_the_record_nor_the_table` | `crates/contract/src/backend_vulkan/compute.rs` の module `dispatch_device_tests`（feature `native-blocking-wait`・`fault-injection` のビルドだけにある） | 属性を指定した記録の断りで記録先の件数が変わらず、共有メモリの上限の宣言の断りでパイプラインの表が変わらない |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib compute_extension
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --lib compute_extension

# device の要る試験
cargo test -p fandhe-silicon-contract --features backend-vulkan --test backend_vulkan_compute_extension_query -- --ignored
cargo test -p fandhe-silicon-contract --features backend-vulkan,native-blocking-wait,fault-injection --lib refused_extension_calls -- --ignored
```
