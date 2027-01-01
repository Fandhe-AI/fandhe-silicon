# Vulkan の背後実装の `Bgra8Unorm`・`Rgba32Float` の描画先の作成の試験（TASK-395）の所在と本リポの現状

TASK-395 の作業のうち、描画先の作成の試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-395。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| device の要る試験の module | `crates/contract/src/backend_vulkan/graphics.rs` の `device_tests`。cfg は `backend-vulkan`・`graphics`・`not(target_arch = "wasm32")`。Apple の target では `backend-vulkan-portability` も要る（[vulkan-apple-build](vulkan-apple-build.md)） | 同左 |
| 描画先の作成の口 | `docs/vulkan-offscreen-target.md`（TASK-393） | 同左 |

## `Bgra8Unorm` の描画先の作成の試験（2/4）

device の要る 1 本を足した。`#[ignore = "requires a Vulkan device"]` が付き、`--ignored` を付けたときだけ走る。

| 試験 | 呼ぶ口 | 入力 | 照らす値 |
| ---- | ------ | ---- | -------- |
| `a_bgra8_color_target_is_a_b8g8r8a8_image_in_device_local_memory` | `create_offscreen_target` | `Vulkan`・`Graphics`・`ProductIndependent` の device、`Bgra8Unorm`、1280×720 | 作成が `Ok`。問合せ・image・確保・結び付け・view を 1 回ずつ呼ぶ。image の形式は `B8G8R8A8_UNORM`、用途は `COLOR_ATTACHMENT \| TRANSFER_SRC`、aspect は `COLOR`。要るメモリは 1280 × 720 × 4 バイト以上で `DEVICE_LOCAL`。破棄は view・image・メモリの順 |

## `Rgba32Float` の描画先の作成の試験（3/4）

`device_tests` に device の要る 1 本を足した。`#[ignore = "requires a Vulkan device"]` が付き、`--ignored` を付けたときだけ走る。

| 試験 | 呼ぶ口 | 入力 | 照らす値 |
| ---- | ------ | ---- | -------- |
| `a_color_target_in_rgba32float_is_an_r32g32b32a32_sfloat_image` | `create_offscreen_target` | `Rgba32Float`、1280×720 | 作成が `Ok`。問合せ・image・確保・結び付け・view を 1 回ずつ呼ぶ。image の形式は `R32G32B32A32_SFLOAT`、用途は `COLOR_ATTACHMENT \| TRANSFER_SRC`、aspect は `COLOR`。要るバイト数は 1280 × 720 × 16 = 14,745,600、Vulkan が返した要る大きさはそれ以上。確保は 1 件で、破棄は view・image・メモリの順 |

## 公開の口からの 2 形式の試験

`crates/contract/tests/backend_vulkan_offscreen_target.rs`（`required-features` は `backend-vulkan` と `graphics`）に、`#[ignore = "requires a Vulkan device"]` 付きの 1 本を足した。`TEX-7` に対応する。

| 試験 | 確かめること |
| ---- | ------------ |
| `graphics_device_creates_bgra8unorm_and_rgba32float_targets` | `Profile::Graphics` の device で、`Bgra8Unorm`・`Rgba32Float` の順に `create_offscreen_target(1280, 720, ..)` が `Ok` を返し、handle の device の識別子と世代が、同じ device の `allocate` の handle の値と等しい。作った描画先は 1 つずつ破棄する |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,fault-injection --lib backend_vulkan::graphics::device_tests
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics --lib backend_vulkan::graphics::device_tests
```

`--ignored` を付けないと、前者は `9 ignored`、後者は `8 ignored` の形で通る。公開の口の試験ファイルは、次の確かめで `4 ignored` の形で通る。

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics --test backend_vulkan_offscreen_target
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 2/4 | `Bgra8Unorm` の描画先の作成の試験 | #4642 |
| 3/4 | `Rgba32Float` の描画先の作成の試験と公開の口の 2 形式の試験 | #4643 |
