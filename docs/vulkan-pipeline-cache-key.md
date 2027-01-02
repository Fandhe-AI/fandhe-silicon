# Vulkan の背後実装のパイプラインのキャッシュキー（TASK-519）の所在と本リポの現状

TASK-519 の作業のうち、Vulkan の背後実装の `pipeline_cache_key` の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-519。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 |
| ---- | ---- |
| キーを組み立てる関数 | `crates/contract/src/backend_vulkan/compute.rs` の非公開の関数 `vulkan_cache_key`。device にも Vulkan の API にも触らない |
| 上書き | `impl ComputeOps for VulkanDevice` の `pipeline_cache_key`。device が保持する driver の版と、空のオプションの列を `vulkan_cache_key` に渡す |
| driver の版の値 | `crates/contract/src/backend_vulkan.rs` の `open_device` が読んだ物理 device の `driverVersion`。`VulkanDevice` の欄 `driver_version` に保持する |

## キーの欄

`SpirV` の入力でキーを返し、ほかの入力は `None`。

| 欄 | 値 |
| -- | -- |
| `source_hash` | 各語の `to_le_bytes` を語の順につないだバイト列の `sha256_u64` |
| `compiler_id` | `"vulkan-driver"` |
| `compiler_version` | `driver_version` の欄と同じ値 |
| `target` | `"spirv"` |
| `options_hash` | `vulkan_cache_key` の引数のオプションの列を、順に改行でつないだ文字列の `sha256_u64`。上書きが渡す列は空で、空の文字列の値になる |
| `bounds_checked` | 引数の値 |
| `specialization_hash` | `entry=<入口名>` の `sha256_u64` |
| `driver_version` | `driverVersion` を `0x` と 8 桁の 16 進にした文字列の `sha256_u64` の `Some` |

- 物理 device の識別子は欄に入らない。同じ版の driver を使う別の物理 device とは区別しない。
- パイプラインを作らず、生成の門もロストも照らさず、下位の API を呼ばない。
- driver の版は device の作成で保持した値を使う。名前の文字列と環境変数は読まない。
- 語の列は渡されたまま使い、SPIR-V として正しいかは見ない。キーが返ることは、その入力が `create_pipeline` で受け付けられることを意味しない。生成の門が閉じたビルド（[vulkan-create-pipeline](vulkan-create-pipeline.md)）でもキーは返る。

## device に触らない試験

期待の値は、製品の組み立てを呼ばずに、材料のバイト列を試験の中に直に書いて求める。試験は `backend_vulkan/compute.rs` の `tests` module にある。

| 試験 | 照らすこと |
| ---- | ---------- |
| `cache_key_fields_for_a_spirv_input` | 8 つの欄が上の表の値。オプションの列は改行でつなぐ |
| `changing_one_cache_key_material_changes_only_its_field` | 語・driver の版・オプションの列・`bounds_checked`・入口名を 1 つずつ変えると、その材料の欄だけが変わる（driver の版は `compiler_version`・`driver_version` の 2 つの欄） |
| `the_same_input_gives_the_same_cache_key` | 同じ入力で 2 回とも同じキー |
| `inputs_other_than_spirv_have_no_cache_key` | `SpirV` のほかの入力の種類が `None` |

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib cache_key
```

## device の要る試験

2 本とも `#[ignore]` が付く。

| 試験 | 照らすこと |
| ---- | ---------- |
| `backend_vulkan/compute.rs` の `pipeline_device_tests::pipeline_cache_key_uses_the_held_driver_version` | 版の欄が、診断の `adapter_name` の `driver_version=` の値から求めた値。2 回読んで同じキーで、パイプラインの表は空のまま |
| `tests/backend_vulkan_create_pipeline.rs` の `pipeline_cache_key_reaches_through_the_public_device` | 公開の `Device` の `compute()` からキーに届き、模擬のロストの後も同じキー。`specialization_hash` の値を出力に出す |

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib -- --ignored pipeline_cache_key_
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection --test backend_vulkan_create_pipeline -- --ignored --nocapture pipeline_cache_key_
```

macOS 向けのビルドでは、feature に `backend-vulkan-portability` を足す（[vulkan-apple-build](vulkan-apple-build.md)）。
