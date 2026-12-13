# 比較基準の別 workspace の、passthrough と hal で pipeline を作る腕（TASK-1012）の所在と本リポの現状

比較基準の別 workspace `baseline-wgpu/` の腕の crate にある、実行時に受けた MSL から compute の pipeline の作成まで進める 2 つの橋の所在と、本リポの現状の事実を置く。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1012。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 本リポの現状

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 置き場 | `baseline-wgpu/crates/gemm-arm`（crate の所在は [baseline-gemm-arm](baseline-gemm-arm.md)） | `baseline-wgpu/Cargo.toml` の `members` |
| device の前の部品 | `src/passthrough.rs`（検査・function constant の組・MSL の読み込み・結果の型。`unsafe` を書かない） | `pub mod passthrough;`（`src/lib.rs`） |
| 橋 | `src/bridge.rs`（`src/` で `unsafe` を持つ唯一の module） | `#[allow(unsafe_code)] mod bridge;`（`src/lib.rs`） |
| 試験 | `baseline-wgpu/crates/gemm-arm/tests/passthrough_request.rs`（device に触れない）・`tests/pipeline_passthrough.rs`（device の要る試験 2 本は `#[ignore]` 付き・device に触れない試験）と `tests/unsafe_count.rs` | ファイルの有無 |
| 流れる場所 | `make baseline-verify`（fmt --check / clippy `-D warnings` / test）に含まれる | `scripts/baseline-verify.sh` |

## passthrough と hal の pipeline の作成の橋（2/4）

### 入口

| 名前 | 種別 | 置き場 | 戻り |
| ---- | ---- | ------ | ---- |
| `run_g4_pipeline` | `pub unsafe fn` | `src/bridge.rs`（`lib.rs` が再輸出） | `Result<PipelineReport, ArmError>` |
| `run_g8_pipeline` | `pub unsafe fn` | 同上 | 同上 |

引数は腕の識別（`PassthroughArm`）・dtype・入力・読み込み済みの MSL（`PassthroughMsl`）・function constant の組（`FunctionConstants`）・入口の宣言に入れる workgroup の大きさ。
依存は足さず、`wgpu =30.0.1` の再輸出 `wgpu::hal` で hal に届く。

### 手順

| 順 | 内容 | 失敗の値 |
| -- | ---- | -------- |
| 1 | `check_passthrough_request`（腕・dtype と入力の種類・検証レイヤー） | `WrongArm`・`InputMismatch`・`ValidationLayerRequired` |
| 2 | macOS でない target では device に触れずに返す | `UnsupportedTarget` |
| 3 | Metal の adapter を選び、`PASSTHROUGH_SHADERS` だけを要求して device を開く（実験的な機能は要求しない） | `NoAdapter`・`MissingFeatures`・`RequestDevice` |
| 4 | 入口 1 件の宣言つきでシェーダーを作る（G4 は `create_shader_module_passthrough`、G8 は hal の `create_shader_module`） | `NotCreated(shader-module)` |
| 5 | compute の pipeline を作る。G4・G8 とも、束縛の組を持たない配置を明示して作って渡す（passthrough のシェーダーには配置を推論する反射情報が無いため、自動配置にしない） | `NotCreated(pipeline)` |
| 6 | 作った物を捨てる（G8 は作った逆順に破棄）。投入・読み戻しはしない | なし |

- G4 はシェーダーの作成と pipeline の作成を、それぞれ 3 種類のエラーの範囲（OutOfMemory・Validation・Internal）と未捕捉のエラーの旗で囲む。エラーの中身は読まない。
- G8 は `Device::as_hal` で取り出した hal の device だけを使う。取り出せないときは `NotCreated(hal-unavailable)` を返す。
- pipeline の作成と破棄の呼び出しは、関数ごとに `unsafe` を 1 つずつ持つ。

### 項目の表

pipeline の作成に成否のほかに、4 項目が渡せたかを結果に残す。2 つの腕で同じ値になる。

| 項目 | 結果 | 根拠（`wgpu-hal-30.0.1` の `src/metal/device.rs`） |
| ---- | ---- | ---- |
| function-constants | not-passed | 18 個は記述子の欄へ渡すが、`create_compute_pipeline` の passthrough の分岐は欄を読まず `newFunctionWithName` で関数を作る |
| threadgroup-memory | not-passed | pipeline の記述子にメモリ長の欄が無く、同じ分岐は `wg_memory_sizes` を空にする |
| math-mode | not-passed | シェーダーの記述子に欄が無く、`create_shader_module` の `ShaderInput::Msl` は既定の `MTLCompileOptions` で compile する |
| function-precision | not-passed | 同上 |

wgpu 側の根拠は `wgpu-30.0.1` の `src/api/device.rs`（`create_shader_module_passthrough`・`as_hal`）、`src/api/common_pipeline.rs`（`PipelineCompilationOptions`）、`wgpu-core-30.0.1` の `src/device/resource.rs`（`create_compute_pipeline_inner`）。

### 出力の行の形

`PipelineReport` の `Display` は 1 行で、入口名・パス・テキストの断片を含まない。

```text
arm=g4 pipeline=created passed=none not-passed=function-constants,threadgroup-memory,math-mode,function-precision
arm=g8 pipeline=not-created(pipeline) passed=none not-passed=function-constants,threadgroup-memory,math-mode,function-precision
```

### unsafe

- `src/` で `unsafe` を持つのは `src/bridge.rs` だけ。`#[allow(unsafe_code)]` は `src/lib.rs` の `mod bridge;` と、既存の device の試験（`tests/gate_external.rs`・`tests/gate_prime.rs`・`tests/pipeline_passthrough.rs` のファイル先頭の `#![allow(unsafe_code)]`）に限る。
- 個数は `tests/unsafe_count.rs` の表が持ち、ブロックごとに `// SAFETY:`、`unsafe fn` ごとに `/// # Safety` を書く。
- 呼び出し側の条件は、渡す MSL が固定の sha256 で照らしたバイト列であることと、その入口が束縛を宣言どおりにだけ使う監査済みのカーネルであること。

### 確かめ方

```bash
make baseline-verify
cargo test --manifest-path baseline-wgpu/Cargo.toml --locked -p baseline-wgpu-gemm-arm --test unsafe_count --test passthrough_request --test pipeline_passthrough
```

`--ignored` は付けない。device の要る確かめは含まない。

## pipeline の作成の device の要る試験（3/4）

`baseline-wgpu/crates/gemm-arm/tests/pipeline_passthrough.rs` に、G4・G8 の pipeline の作成を流す試験を置く。pipeline を作って捨てるだけで、投入はしない。

| 試験 | `#[ignore]` | 呼ぶ口 | 出すもの |
| ---- | ----------- | ------ | -------- |
| `g4_passthrough_pipeline` | あり | `run_g4_pipeline` | 結果の行を標準出力に 1 行 |
| `g8_hal_pipeline` | あり | `run_g8_pipeline` | 同上 |
| `odd_row_constants_cover_every_index` | なし | `FunctionConstants` | なし |
| `missing_source_fails_before_device` | なし | `PassthroughMsl::from_lookup` | なし（英語の panic を確かめる） |
| `report_line_has_fixed_names_only` | なし | `PipelineReport` の `Display` | なし |

### device の試験の順と失敗のしかた

1. 2 本は静的な lock で直列に流れる。
2. `FANDHE_SILICON_KERNEL_SOURCE`・`FANDHE_SILICON_KERNEL_SHA256`・`FANDHE_SILICON_KERNEL_ENTRY` を読む。通らなければ device を作る前に panic する。
3. 検証レイヤーの `MTL_DEBUG_LAYER`・`MTL_SHADER_VALIDATION` が無効なら、橋が device を作る前に `Err` を返し、試験は panic する。
4. `Err` は panic、`Ok` は結果の行を標準出力に 1 行出す。結果の値（作れたか・項目の渡せた数）は assert しない（腕の一致だけ assert する）。標準エラーには何も書かない。

### 渡す固定の値

- function constant: odd の行の 18 個の組（`measure/crates/metal-gemm-arm/src/launch.rs` の `constants` の odd の行の組と同じ値）
- workgroup の大きさ: `[32, 1, 1]`
- 入力: odd の行の f32 の入力、dtype は f32

## 完了の条件の確かめ（4/4）

2/4 の橋と 3/4 の試験を、本リポで観測できる形で確かめる手順を置く。完了の条件の正は private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-1012）。

### 所在の一覧

| 対象 | 置き場 | 頁の節 |
| ---- | ------ | ------ |
| 橋（`run_g4_pipeline`・`run_g8_pipeline`） | `baseline-wgpu/crates/gemm-arm/src/bridge.rs` | [passthrough と hal の pipeline の作成の橋（2/4）](#passthrough-と-hal-の-pipeline-の作成の橋24) |
| device の前の部品 | `baseline-wgpu/crates/gemm-arm/src/passthrough.rs` | 同上 |
| request の試験 | `baseline-wgpu/crates/gemm-arm/tests/passthrough_request.rs` | 同上 |
| device の要る試験 | `baseline-wgpu/crates/gemm-arm/tests/pipeline_passthrough.rs` | [pipeline の作成の device の要る試験（3/4）](#pipeline-の作成の-device-の要る試験34) |
| `unsafe` の個数 | `baseline-wgpu/crates/gemm-arm/tests/unsafe_count.rs` | 同上の「unsafe」 |

### 確かめ方（device に触れない）

```bash
make baseline-verify
cargo test --manifest-path baseline-wgpu/Cargo.toml --locked -p baseline-wgpu-gemm-arm --test passthrough_request --test pipeline_passthrough --test unsafe_count
cargo clippy --manifest-path baseline-wgpu/Cargo.toml -p baseline-wgpu-gemm-arm --all-targets --locked --target aarch64-apple-darwin -- -D warnings
```

- `--ignored` は付けない。既定の `cargo test` では `g4_passthrough_pipeline`・`g8_hal_pipeline` は ignored として数えられ、流れない。
- 3 行目は macOS 向けの型検査で、device には触れない。

### 出力の読み方

`PipelineReport` の `Display` は 1 行で、欄は次のとおり。

| 欄 | 値 |
| -- | -- |
| `arm=` | `g4` か `g8` |
| `pipeline=` | `created` か `not-created(<種類>)`。種類は `shader-module`・`pipeline`・`hal-unavailable`。手順の表のどの段で作れなかったかに当たる |
| `passed=` / `not-passed=` | 4 項目名（`function-constants`・`threadgroup-memory`・`math-mode`・`function-precision`）を固定の順にカンマでつなぐ。空のときは `none` |

- 行に入口名・パス・テキストの断片は入らない。
- 試験は行を標準出力に出す。結果の値（作れたか・項目の渡せた数）は assert せず、腕の一致だけ assert する。標準エラーには何も書かない。
- `Err` のときは英語の panic の文で終わる（例: `kernel source was not accepted: …`）。

### device の要る試験の名前と流し方

試験は `g4_passthrough_pipeline` と `g8_hal_pipeline`。どちらも `#[ignore = "touches the Metal device; run only in a dedicated device session"]` を持つ。

```bash
scripts/metal-session.sh run --combination <名前> --validation-layer -- env FANDHE_SILICON_KERNEL_SOURCE=<ファイル> FANDHE_SILICON_KERNEL_SHA256=<値> FANDHE_SILICON_KERNEL_ENTRY=<入口名> cargo test --manifest-path baseline-wgpu/Cargo.toml --locked -p baseline-wgpu-gemm-arm --test pipeline_passthrough -- --ignored --nocapture
```

- 回の前後の手順・回のディレクトリ・`probe` は [metal-run-procedure](metal-run-procedure.md) を引く。組み合わせの名前の正は `crates/core/src/test_frame/combination.rs`。
- `--validation-layer` を付けないと、橋が device を作る前に `Err` を返し、試験は panic する。
- `--nocapture` を付けないと、通った試験の結果の行は表示されない。

### 段

| 段 | Issue | 内容 |
| -- | ----- | ---- |
| 1/4 | #14758 | 所在と本リポの現状 |
| 2/4 | #14759 | passthrough と hal の pipeline の作成の橋 |
| 3/4 | #14760 | pipeline の作成の device の要る試験 |
| 4/4 | #14761 | 完了の条件の確かめ |
