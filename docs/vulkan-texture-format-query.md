# Vulkan の背後実装のテクスチャの形式の鍵の値（TASK-1322）の所在と本リポの現状

Vulkan の背後実装が、テクスチャの形式の鍵（`texformat:<形式>`）の問合せに返す値の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1322。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 実装 | `crates/contract/src/backend_vulkan/format_query.rs`（表・捕捉・値の関数）と、`crates/contract/src/backend_vulkan.rs`（`request` での捕捉と `vulkan_capability_of` の引き分け） | `grep -n 'format_query' crates/contract/src/backend_vulkan.rs` |
| 部品 | `TEXTURE_FORMAT_TABLE`・`FormatRule`・`FormatSnapshot`・`capture_format_features`・`format_query_of` | `grep -n 'TEXTURE_FORMAT_TABLE\|capture_format_features\|format_query_of' crates/contract/src/backend_vulkan/format_query.rs` |
| cfg | feature `backend-vulkan` かつ `not(target_arch = "wasm32")` | `crates/contract/src/lib.rs` |
| 試験 | `format_query.rs` の `tests` module。device に触れない | `cargo test -p fandhe-silicon-contract --features backend-vulkan --lib format_query` |

## 捕捉

`request` の中で、表が指す `vk::Format` ごとに、同じ `vk::Format` は 1 回だけ `vkGetPhysicalDeviceFormatProperties2` を呼び、
optimal tiling の形式特性を `FormatSnapshot` に入れる。実効の版（instance に指定した版と物理 device の `apiVersion` の小さいほう）が 1.1 以上のときだけ呼ぶ。
1.1 未満（variant が 0 以外を含む）では呼ばず、捕捉は成り立たない。保持する前に `SAMPLED_IMAGE` の bit だけに絞る。
`query`・`query_ex` は捕捉した値と表だけから答え、下位の API を呼ばない。`query` の level は `query_ex` と同じ。

## 値

表は 8 ビット系の 15 形式を持つ。

| 鍵 | `vk::Format` |
| -- | ------------ |
| `texformat:R8Unorm`・`R8Snorm`・`R8Uint`・`R8Sint` | `R8_UNORM`・`R8_SNORM`・`R8_UINT`・`R8_SINT` |
| `texformat:Rg8Unorm`・`Rg8Snorm`・`Rg8Uint`・`Rg8Sint` | `R8G8_UNORM`・`R8G8_SNORM`・`R8G8_UINT`・`R8G8_SINT` |
| `texformat:Rgba8Unorm`・`Rgba8UnormSrgb`・`Rgba8Snorm`・`Rgba8Uint`・`Rgba8Sint` | `R8G8B8A8_UNORM`・`R8G8B8A8_SRGB`・`R8G8B8A8_SNORM`・`R8G8B8A8_UINT`・`R8G8B8A8_SINT` |
| `texformat:Bgra8Unorm`・`Bgra8UnormSrgb` | `B8G8R8A8_UNORM`・`B8G8R8A8_SRGB` |

| 捕捉の状態 | level | 理由 | 根拠 |
| ---------- | ----- | ---- | ---- |
| 成り立たない | `S0` | なし | なし |
| 形式特性に `SAMPLED_IMAGE` がある | `S2` | なし | `RuntimeApi` |
| 形式特性に `SAMPLED_IMAGE` が無い | `Unsupported` | `NotSupported` | `RuntimeApi` |

表に行の無い鍵は、今までと同じ値を返す。

## 確かめ方

```text
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib format_query
cargo test -p fandhe-silicon-contract --test backend_vulkan_unsafe_count
```
