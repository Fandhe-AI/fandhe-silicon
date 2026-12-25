# `unsafe` の局所化の文書の、今の値の補い

[unsafe-policy](unsafe-policy.md) の「所在」の表の行ごとの、base ごとに観測した今の値を記録する（TASK-9）。以下の節の「記録時点の表」「所在の表」は、その文書の「所在」の表を指す。

## 今の値の補い（base 55fd9c1）

記録時点の表と既存の節は書き換えない。以下は base `55fd9c1` で観測した今の値（実行環境は GPU なしの Linux）。

| 表の行 | 前の値 → 今の値 | 確かめ方 |
| ------ | --------------- | -------- |
| 所在の表の「個数テスト」の行 | 製品の `crates/contract/tests/` の個数テストだけを挙げている → 別 workspace の比較の腕の crate にも個数テストがある。`measure/crates/metal-gemm-arm/tests/unsafe_count.rs`（`src/metal.rs` の 1 行だけを表に持ち、block 11・ほか 0。5 件のテスト）と `baseline-wgpu/crates/gemm-arm/tests/unsafe_count.rs`（`src/bridge.rs` の 1 行だけを表に持ち、block 1・ほか 0。7 件のテスト）。どちらも数える道具をそのファイルの中に持ち、製品の crate のテストの道具には依存しない。`#[allow(unsafe_code)]` は腕の crate ごとに `src/lib.rs` の 1 箇所（`measure/crates/metal-gemm-arm/src/lib.rs` の 17 行目、`baseline-wgpu/crates/gemm-arm/src/lib.rs` の 10 行目） | `ls measure/crates/metal-gemm-arm/tests baseline-wgpu/crates/gemm-arm/tests`、`grep -n 'EXPECTED' -A2 measure/crates/metal-gemm-arm/tests/unsafe_count.rs baseline-wgpu/crates/gemm-arm/tests/unsafe_count.rs`、`cargo test --offline --manifest-path measure/Cargo.toml -p measure-metal-gemm-arm --test unsafe_count`（5 passed）、`cargo test --offline --manifest-path baseline-wgpu/Cargo.toml -p baseline-wgpu-gemm-arm --test unsafe_count`（7 passed）、`grep -rn 'allow(unsafe_code)' measure/crates/metal-gemm-arm/src baseline-wgpu/crates/gemm-arm/src` |

## 今の値の補い（base 5fa953d）

記録時点の表と既存の節は書き換えない。以下は base `5fa953d` で観測した今の値（実行環境は GPU なしの Linux）。

| 節・行 | 前の値 → 今の値 | 確かめ方 |
| ------ | --------------- | -------- |
| 前の補い（base 55fd9c1）の「個数テスト」の行（別 workspace の比較の腕の crate の個数テスト） | `measure/crates/metal-gemm-arm/tests/unsafe_count.rs` と `baseline-wgpu/crates/gemm-arm/tests/unsafe_count.rs` の 2 つ → 3 つ目として `baseline-wgpu/crates/mps/tests/unsafe_count.rs` がある。`src/mps.rs` の 1 行だけを表（`EXPECTED`）に持ち、block 8・extern block 1・ほか 0。テストは 7 件。数える道具はそのファイルの中に持ち、製品の crate のテストの道具には依存しない | `sed -n '/^const EXPECTED/,/^)\];/p' baseline-wgpu/crates/mps/tests/unsafe_count.rs`、`cargo test --manifest-path baseline-wgpu/Cargo.toml -p baseline-wgpu-mps --test unsafe_count`（7 件通過） |
| 同「`#[allow(unsafe_code)]` の所在」 | 腕の crate ごとに下位の API を呼ぶ module の宣言にだけ付く → `baseline-wgpu/crates/mps` では `src/lib.rs` の `mod mps;` の宣言（49 行目。`#[cfg(target_os = "macos")]` の次の行）にだけ付く | `grep -n 'allow(unsafe_code)' baseline-wgpu/crates/mps/src/lib.rs` |

## 今の値の補い（base ae152fb）

記録時点の表と既存の節は書き換えない。以下は base `ae152fb` で観測した今の値（実行環境は GPU なしの Linux）。

| 節・行 | 前の値 → 今の値 | 確かめ方 |
| ------ | --------------- | -------- |
| 前の補い（base 55fd9c1）の「個数テスト」の行の `measure/crates/metal-gemm-arm` の分（表は `src/metal.rs` の 1 行だけで block 11・ほか 0、`#[allow(unsafe_code)]` は `src/lib.rs` の 17 行目） | block 11 → block 15・ほか 0（表は今も `src/metal.rs` の 1 行だけ。`src/metallib.rs` は表に無く、全種別 0 を期待する）。`#[allow(unsafe_code)]` は 17 行目 → 21 行目（直後の 22 行目が `mod metal;`）。テストは今も 5 件 | `grep -n 'const EXPECTED' measure/crates/metal-gemm-arm/tests/unsafe_count.rs`、`grep -rn 'allow(unsafe_code)' measure/crates/metal-gemm-arm/src`、`cargo test --offline --manifest-path measure/Cargo.toml -p measure-metal-gemm-arm --test unsafe_count`（5 passed） |
| 前の補い（base 5fa953d）の表の `measure/crates/metal-gemm-arm` の分 | 上の行のとおり（前の補い（base 5fa953d）は `measure/crates/metal-gemm-arm` の値を直していない） | 同上 |

## 今の値の補い（base 2446902）

記録時点の表と既存の節は書き換えない。以下は base `2446902` で観測した今の値（実行環境は GPU なしの Linux）。

| 節・行 | 前の値 → 今の値 | 確かめ方 |
| ------ | --------------- | -------- |
| 前の補い（base ae152fb）の `measure/crates/metal-gemm-arm` の行（表は `src/metal.rs` の 1 行だけで block 15・ほか 0、`#[allow(unsafe_code)]` は `src/lib.rs` の 21 行目） | block 15・ほか 0 → block 15・fn 1・ほか 0（`unsafe fn` は `run_g5`。表は今も `src/metal.rs` の 1 行だけ）。`#[allow(unsafe_code)]` は 21 行目 → 25 行目（直後の 26 行目が `mod metal;`）。テストは今も 5 件 | `grep -n 'const EXPECTED' measure/crates/metal-gemm-arm/tests/unsafe_count.rs`、`grep -n 'allow(unsafe_code)' measure/crates/metal-gemm-arm/src/lib.rs`、`cargo test --offline --manifest-path measure/Cargo.toml -p measure-metal-gemm-arm --test unsafe_count`（5 passed） |
| 前の補い（base 55fd9c1）の「個数テスト」の行の `baseline-wgpu/crates/gemm-arm` の分（表は `src/bridge.rs` の 1 行だけで block 1・ほか 0、`#[allow(unsafe_code)]` は `src/lib.rs` の 10 行目） | block 1・ほか 0 → block 10・fn 2・ほか 0（`unsafe fn` は `run_g2`・`run_g3prime`。表は今も `src/bridge.rs` の 1 行だけ）。`#[allow(unsafe_code)]` は 10 行目 → 17 行目（直後の 18 行目が `mod bridge;`）。テストは今も 7 件 | `sed -n '/^const EXPECTED/,/^)\];/p' baseline-wgpu/crates/gemm-arm/tests/unsafe_count.rs`、`grep -n 'allow(unsafe_code)' baseline-wgpu/crates/gemm-arm/src/lib.rs`、`cargo test --offline --manifest-path baseline-wgpu/Cargo.toml -p baseline-wgpu-gemm-arm --test unsafe_count`（7 passed） |
| 前の補い（base 55fd9c1）の「`#[allow(unsafe_code)]` は腕の crate ごとに `src/lib.rs` の 1 箇所」 | `src/lib.rs` の 1 箇所 → `src/lib.rs` の 1 箇所に加えて、`unsafe fn` を呼ぶ `#[ignore]` 付きの device の試験ファイルの先頭（8 行目）にも `#![allow(unsafe_code)]` がある。`measure/crates/metal-gemm-arm/tests/gate_g5.rs`・`baseline-wgpu/crates/gemm-arm/tests/gate_external.rs`・`baseline-wgpu/crates/gemm-arm/tests/gate_prime.rs` | `grep -n 'allow(unsafe_code)' measure/crates/metal-gemm-arm/tests/gate_g5.rs baseline-wgpu/crates/gemm-arm/tests/gate_external.rs baseline-wgpu/crates/gemm-arm/tests/gate_prime.rs` |

## 今の値の補い（base 986bbeb）

記録時点の表と既存の節は書き換えない。以下は base `986bbeb` の上で観測した今の値。

| 箇所 | 前の値 → 今の値 |
| ---- | --------------- |
| 所在の表の「外部依存」の行 | Metal は macOS 向けに `objc2` 系の 4 件、CUDA は wasm32 以外に `cudarc` の 1 件 → 加えて Vulkan は wasm32 以外に `ash` の 1 件（`deps-approved.toml`）。ほかの crate は 0 件 |

## 今の値の補い（base 341dd687）

記録時点の表と既存の節は書き換えない。以下は base `341dd687` で観測した今の値（実行環境は GPU なしの Linux）。

| 節・行 | 前の値 → 今の値 | 確かめ方 |
| ------ | --------------- | -------- |
| 前の補い（base 2446902）の `measure/crates/metal-gemm-arm` の行 | block 15・fn 1・ほか 0 → block 15・fn 2・ほか 0（`unsafe fn` は `run_g5`・`run_g5_perf`。表は今も `src/metal.rs` の 1 行だけ）。`#[allow(unsafe_code)]` は 25 行目 → 37 行目（直後の 38 行目が `mod metal;`）。テストは今も 5 件 | `grep -n 'const EXPECTED' measure/crates/metal-gemm-arm/tests/unsafe_count.rs`、`grep -n 'allow(unsafe_code)' measure/crates/metal-gemm-arm/src/lib.rs`、`cargo test --manifest-path measure/Cargo.toml --locked -p measure-metal-gemm-arm --test unsafe_count`（5 passed） |
| 前の補い（base 2446902）の `baseline-wgpu/crates/gemm-arm` の行 | block 10・fn 2・ほか 0 → block 18・fn 5・ほか 0（`unsafe fn` は `run_g2`・`run_g2_perf`・`run_g3prime`・`run_g4_pipeline`・`run_g8_pipeline`。表は今も `src/bridge.rs` の 1 行だけ）。`#[allow(unsafe_code)]` は 17 行目 → 19 行目（直後の 20 行目が `mod bridge;`）。テストは今も 7 件 | `sed -n '/^const EXPECTED/,/^)\];/p' baseline-wgpu/crates/gemm-arm/tests/unsafe_count.rs`、`grep -n 'allow(unsafe_code)' baseline-wgpu/crates/gemm-arm/src/lib.rs`、`cargo test --manifest-path baseline-wgpu/Cargo.toml --locked -p baseline-wgpu-gemm-arm --test unsafe_count`（7 passed） |
| 前の補い（base 2446902）の、先頭に `#![allow(unsafe_code)]` がある device の試験ファイルの行 | 3 つ → 6 つ。`measure/crates/metal-gemm-arm/tests/perf_metal.rs`・`baseline-wgpu/crates/gemm-arm/tests/perf_external.rs`（どちらも 8 行目）と `baseline-wgpu/crates/gemm-arm/tests/pipeline_passthrough.rs`（9 行目）が加わる | `grep -rn '^#!\[allow(unsafe_code)\]' measure/crates/metal-gemm-arm/tests baseline-wgpu/crates/gemm-arm/tests` |
