# Metal の背後実装の `Rgba8Unorm` の描画先の大きさの作成の試験（TASK-381）の所在と本リポの現状

TASK-381 の作業のうち、`Rgba8Unorm` の描画先を決まった大きさで作る試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-381。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| device に触らない試験の module | `crates/contract/src/backend_metal.rs` の `imp` の外の `offscreen_size_plan_tests`。cfg は `all(test, feature = "graphics")` | 同左 |
| device の要る試験の module | 同じファイルの `imp` の中の `offscreen_size_device_tests`。cfg は `all(test, feature = "graphics")` | 同左 |
| 上限ちょうどの試験のファイル | `crates/contract/tests/backend_metal_offscreen_size.rs` | 同左 |
| `[[test]]` の feature | `backend-metal`・`graphics` | `crates/contract/Cargo.toml` |
| cfg | 試験のファイルは `target_os = "macos"`。macOS 以外では 0 件 | 下の「確かめ方」 |
| 描画先の作成の口 | `docs/metal-offscreen-target.md` | 同左 |
| 1 画素のバイト数の関数 | `docs/offscreen-target-check.md` | 同左 |

## 試験（1/2）

3 か所の試験を足した。device の要る 2 本は `#[ignore]` が付く。

| 試験 | 呼ぶ口 | 入力 | 照らす値 |
| ---- | ------ | ---- | -------- |
| `plan_counts_four_bytes_per_pixel_for_rgba8unorm_sizes`（lib。device に触らない） | `offscreen_target_plan` | `Rgba8Unorm`、(1,1)・(1920,1080)・(16384,1)・(1,16384)・(16384,16384)、上限 16384、深度なし | `Ok((幅 × 高さ × 4, None))`。16384×16384 は `1 << 30` |
| `rgba8unorm_targets_have_requested_sizes_and_four_bytes_per_pixel`（lib。device の要る試験） | `create_offscreen_target`・`target_shape`・`offscreen_target_plan` | `Graphics` の device、`Rgba8Unorm`、(1,1)・(640,480)・(1920,1080)・(4096,4096)・(16384,1)・(1,16384)。1 つずつ作って破棄する | 作成が `Ok`、`target_shape` が `RGBA8Unorm` の形（`Private`・`RenderTarget \| ShaderRead`・`Type2D`・mip 1・sample 1）と幅・高さ、計画が `Ok((幅 × 高さ × 4, None))` |
| `one_target_of_one_gib_is_created_or_reports_its_exact_bytes`（ファイル。device の要る試験） | `MetalDeviceProvider::request`（`Metal`・`Graphics`・`ProductIndependent`）の `Device::graphics()` の `create_offscreen_target` | `Rgba8Unorm`、16384×16384 を 1 回 | `max_texture_size` が 16384。`Ok` なら破棄して `created`、ちょうど 1 GiB（1073741824）の `AllocationFailed` なら `failed`、ほかはパニック。`offscreen_size: <created\|failed> 16384x16384 Rgba8Unorm requested_bytes=1073741824` を 1 行出す |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib offscreen_size_plan_tests
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib offscreen_size_device_tests
cargo test -p fandhe-silicon-contract --features backend-metal,graphics --test backend_metal_offscreen_size
cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --features backend-metal,graphics -- -D warnings
```

- 1 本目は 1 件が通る。
- 2 本目の device の要る試験と 3 本目は、macOS 以外では 0 件。macOS では `ignored` になる。
