# Vulkan の背後実装の `Rgba8Unorm` の描画先の大きさの作成の試験（TASK-396）の所在と本リポの現状

TASK-396 の作業のうち、描画先の大きさの作成の試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-396。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| device の要る試験の module | `crates/contract/src/backend_vulkan/graphics.rs` の `device_tests`。cfg は `backend-vulkan`・`graphics`・`not(target_arch = "wasm32")` | 同左 |
| 描画先の作成の口 | `docs/vulkan-offscreen-target.md` | 同左 |

## 試験（1/2）

`device_tests` に device の要る 2 本を足した。どちらも `#[ignore = "requires a Vulkan device"]` が付き、`--ignored` を付けたときだけ走る。

| 試験 | 呼ぶ口 | 入力 | 照らす値 |
| ---- | ------ | ---- | -------- |
| `targets_of_other_sizes_are_created_with_the_bytes_of_their_image` | `create_offscreen_target` | `Rgba8Unorm`、(1,1)・(640,480)・(1920,1080)・(4096,4096) を 1 つずつ。各大きさは `limits.max_texture_size` 以下 | 作成が `Ok`。`offscreen_target_bytes(w, h, 4)` が `Ok(w × h × 4)`。控えの image は `R8G8B8A8_UNORM` で幅・高さが入力と同じ。Vulkan が返した要る大きさは w × h × 4 以上で、確保の大きさと等しい。破棄の後、描画先の表は空。大きさごとに `target_size: <w>x<h> bytes=<…> required_size=<…>` を 1 行出す |
| `a_target_at_the_size_limit_is_created_or_reports_its_exact_cause` | `create_offscreen_target` | `Rgba8Unorm`、幅・高さとも `limits.max_texture_size` | 結果は次の 3 通りのいずれか。`Ok` は、控えの image が `R8G8B8A8_UNORM` で幅・高さが上限、要る大きさが幅 × 高さ × 4 以上で、破棄する。`InvalidArgument` は、image の作成を呼んでいない。`AllocationFailed` は、`requested_bytes` が幅 × 高さ × 4。どの場合も破棄または失敗の後、描画先の表は空。`target_size_limit: <結果> <幅>x<高さ> Rgba8Unorm required_size=<…>` を 1 行出す |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics,fault-injection --lib backend_vulkan::graphics::device_tests
cargo test -p fandhe-silicon-contract --features backend-vulkan,graphics --lib backend_vulkan::graphics::device_tests
cargo clippy -p fandhe-silicon-contract --all-targets --features backend-vulkan,graphics -- -D warnings
```

`--ignored` を付けないと、前者は `11 ignored`、後者は `10 ignored` の形で通る。
