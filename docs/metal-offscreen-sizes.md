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

## 完了の条件の確かめ（2/2）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-381。ポインタのみ）。

時点のコミット: `4d768737`。`docs/spec` の gitlink は `e6a53745ab803d3e0d7f080e21e784122c4cc8e1`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 試験の宣言 | `offscreen_size_plan_tests`・`offscreen_size_device_tests` の `#[test]`・`#[ignore` の数は `awk` で module を切り出して `grep -c`。`crates/contract/tests/backend_metal_offscreen_size.rs` の `grep -c '#\[test\]'`、`grep -c '^[[:space:]]*#\[ignore'` | `offscreen_size_plan_tests` の `#[test]` は 1、`#[ignore` は 0。`offscreen_size_device_tests` の `#[test]` は 1、`#[ignore` は 1。ファイルの `#[test]` は 1、`#[ignore` は 1 |
| 2 | 試験の名前 | 下の (2) の `git grep` | 下の (2) の出力（3 行） |
| 3 | device に触らない試験 | `cargo test -p fandhe-silicon-contract --features backend-metal,graphics --lib offscreen_size_plan_tests` | `test result: ok. 1 passed; 0 failed` |
| 4 | macOS の型検査 | `cargo clippy -p fandhe-silicon-contract --target aarch64-apple-darwin --all-targets --features backend-metal,graphics -- -D warnings`、同じコマンドの `--all-features` | 2 組とも終了コード 0 |
| 5 | CI の macOS のビルド | `gh run view 47537723953 --log --job 145729198176`（`make verify + build-profiles (macos-latest)`）の `backend_metal_offscreen_size` の部分。run は `pull_request` の run | `Running tests/backend_metal_offscreen_size.rs` の行は 2 か所（`make verify` と `make build-profiles`）。`make verify` の部分は `test result: ok. 0 passed; 0 failed; 1 ignored`。run の conclusion `success`、headSha `5875f0334c8dafc87aca21375eb40e838fdf75f3` |
| 6 | 依存 0・unsafe 0 | `git diff --stat 4d768737^..HEAD -- Cargo.lock deps-approved.toml crates/core crates/contract/tests/backend_metal_unsafe_count.rs`、`make deps-check`、`cargo test -p fandhe-silicon-contract --test backend_metal_unsafe_count` | 1 つ目は出力なし、`make deps-check` は終了コード 0、`test result: ok. 1 passed; 0 failed` |
| 7 | main の push の CI | `gh run view 47546413151 --json conclusion,headSha,jobs` | conclusion `success`。`make verify (fmt + clippy + test)`・`make verify + build-profiles (macos-latest)`・`make deny (cargo-deny)` が `success`、headSha `4d768737da26fb38308bfb0124fa6ade4f317c13` |

(6) の `4d768737^` は、1/2 の 1 つ前のコミット。

(2) の出力（`git grep -n "fn plan_counts_four_bytes_per_pixel_for_rgba8unorm_sizes\|fn rgba8unorm_targets_have_requested_sizes_and_four_bytes_per_pixel\|fn one_target_of_one_gib_is_created_or_reports_its_exact_bytes" -- crates/contract`）。

```text
crates/contract/src/backend_metal.rs:4120:    fn plan_counts_four_bytes_per_pixel_for_rgba8unorm_sizes() {
crates/contract/src/backend_metal.rs:12816:        fn rgba8unorm_targets_have_requested_sizes_and_four_bytes_per_pixel() {
crates/contract/tests/backend_metal_offscreen_size.rs:22:fn one_target_of_one_gib_is_created_or_reports_its_exact_bytes() {
```

(5) の出力（`make verify` の部分）。

```text
Running tests/backend_metal_offscreen_size.rs (target/debug/build/fandhe-silicon-contract/9186ac4960cfd192/out/backend_metal_offscreen_size-9186ac4960cfd192)

running 1 test
test one_target_of_one_gib_is_created_or_reports_its_exact_bytes ... ignored, touches the Metal device and allocates 1 GiB; run alone in a dedicated device session

test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s
```
