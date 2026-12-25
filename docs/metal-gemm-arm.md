# Metal 直接の GEMM の腕の crate（TASK-1008）の所在と本リポの現状

TASK-1008 の作業のうち、測定専用の別 workspace `measure/` に置く腕の crate の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1008。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 置き場 | `measure/crates/metal-gemm-arm`（package `measure-metal-gemm-arm`、lib `measure_metal_gemm_arm`） | `measure/Cargo.toml` の `members` |
| 依存 | `crates/core`（feature `test-support`）への path の 1 つだけ。外部依存は無い | `measure/crates/metal-gemm-arm/Cargo.toml` |
| lints | workspace の表を継ぐ（`unsafe_code = "forbid"`） | `[lints] workspace = true` |
| 流れる場所 | `make measure-verify` | `scripts/measure-verify.sh` |
| 門の枠 | `crates/core` の `parity` の module（TASK-1005 のポインタ。所在は [gemm-test-inputs](gemm-test-inputs.md)） | `crates/core/src/parity/` |

今の値の補い: `crates/core` の `test-support` は、この crate の feature `gemm-gate`（既定で有効）が有効にする。GEMM の比較の腕（`coopmat`・`external`・`launch`・`metallib` の module と `run_g5`・`run_g6`・`run_g7`、その試験）はこの feature の裏にあり、単要素の加算（`single_add`・`run_single_element_add_gpu_times`）と `source` は feature 無しで使える。`measure-clock-resolution` は `default-features = false` で依存し、その通常の依存に `test-support` が入らないことを `make measure-verify` が確かめる（feature を外した構成の clippy と試験も流す）。性能の run の入口 `run_g5_perf`・`run_g7_perf` も同じ feature の裏にある（[gemm-perf](gemm-perf.md) の「g5・g7 の入口」）。

## カーネルのソースの取得と照合（2/5）

固定の rev・パス・sha256 は `src/source.rs` の定数（`SOURCE_REV`・`GEMM_SOURCE_PATH`・`GEMM_SOURCE_SHA256`）。値は本書に書かない。

| 関数 | 動き |
| ---- | ---- |
| `verify_source_against(bytes, expected)` | 長さが `MAX_SOURCE_BYTES` を超えれば `TooLarge`、sha256 が違えば `DigestMismatch`、UTF-8 でなければ `NotUtf8`、通れば `&str` |
| `verify_source(bytes)` | `GEMM_SOURCE_SHA256` で `verify_source_against` を呼ぶ |
| `load_source(path)` | 通常のファイルを上限つきで読み、`verify_source` を通ったものだけを `String` で返す。読めなければ `Unreadable` |

`SourceError` の文言は固定の英語で、パスやハッシュの値を含まない。

### bin `fetch-kernel-source`

使い方: `fetch-kernel-source <clone> <output>`。clone から `git show <rev>:<path>` で取り出し、`verify_source` を通ったときだけ `<output>` に新規作成で書く。取得したファイルは repo の中に置かない。

| 終了コード | 条件 |
| ---------- | ---- |
| 0 | 書いた |
| 1 | git の取得の失敗、上限超過、照合の失敗、書き込みの失敗（作ったファイルは消す） |
| 2 | 引数の数が違う、書き出し先が既にある、書き出し先を作れない |

- 書き出し先が既にあるかは git を起動する前に見る。上書きしない
- 標準エラーには固定の文言と引数の番号だけを出す。git の標準エラーは捨てる

### 試験

| ファイル | 内容 |
| -------- | ---- |
| `tests/source.rs` | 合成の入力での長さ・sha256・UTF-8 の拒否と受理、定数の形、`load_source` の失敗、`Display` の文言 |
| `tests/fetch_cmd.rs` | bin の引数の誤用、clone が無いときの終了コードと書き出し先が作られないこと、既にある書き出し先を変えないこと、標準エラーに引数の値が出ないこと |

確かめ方: `cargo test --manifest-path measure/Cargo.toml --locked -p measure-metal-gemm-arm`

## Metal 直接の GEMM の腕（3/5）

macOS 向けにだけ、Metal を直接呼んで門の 1 セルを 1 回だけ投入する腕を持つ。起動の表・詰め物・切り出しはどの OS でもコンパイルされる。

### 所在の補い

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 依存 | `crates/core` への path に加え、macOS 向けの外部依存 3 件（`objc2`・`objc2-metal`・`objc2-core-graphics`）。記録は `measure/deps-approved.toml` | `measure/crates/metal-gemm-arm/Cargo.toml`、`make deps-check` |
| lints | 自前の表（`unsafe_code = "deny"`、`unsafe_op_in_unsafe_fn`・`undocumented_unsafe_blocks`・`missing_safety_doc` は deny、`missing_docs` は warn） | `[lints.rust]`・`[lints.clippy]` |
| 起動の表 | `src/launch.rs` の `launch_for(cell)`。この腕の対象のセルだけが `Some` | `tests/launch.rs` |
| 詰め物・切り出し | `src/launch.rs` の `pad8_dim`・`pad_matrix`・`crop_matrix`。あふれと長さの食い違いは `Err` | `tests/launch.rs` |
| 型 | `src/lib.rs` の `ArmError`（固定の英語の文言）・`PipelineFacts` | `tests/launch.rs` |
| 橋の module | `src/metal.rs`。macOS 向けだけ。`run_g6` を `src/lib.rs` から出す | `src/lib.rs` |

### 腕の手順

`run_g6(cell, inputs, source)` は次の順で動き、投入は 1 回だけ。

1. 腕・dtype・入力の長さを照らす。食い違いは `Err`
2. A・B を実効の次元に詰める
3. 既定の device を得る。無ければ `Err`
4. コンパイルのオプションに数学モード `Safe`・関数の精度 `Precise` を設定する。設定の関数が無ければ `Err`。言語版は設定しない
5. ソースから library を作り、function constant を当てた入口の関数を作り、pipeline を作る
6. スレッド数が pipeline の上限を超えれば `Err`
7. 共有のバッファに A・B を書き、C を 0 で埋める
8. pipeline・バッファ・`setBytes`・threadgroup のメモリ長を設定して dispatch し、完了を待つ
9. 状態が完了でなければ `Err`。完了のときだけ C を読み、M×N に切り出して返す

### unsafe の置き場

- `unsafe` を書くのは `src/metal.rs` だけ。`#[allow(unsafe_code)]` は `src/lib.rs` の `mod metal;` の宣言にだけ付く
- すべての `unsafe` に `// SAFETY:` がある
- 個数は `tests/unsafe_count.rs` の表 `EXPECTED` が固定する。表に無いファイルは全種別 0 を期待する

### 試験

| ファイル | 内容 |
| -------- | ---- |
| `tests/launch.rs` | 起動の表の行の限界と式、function constant の index、dtype ごとの入口・割り当て、詰め物と切り出しの往復と失敗、`ArmError` の文言 |
| `tests/unsafe_count.rs` | `src/` の `unsafe` の個数と表の突き合わせ、数える道具の見本 |
| `src/metal.rs` の `tests` | `NSString` の往復、コンパイルのオプションの設定の読み戻し、function constant の設定（macOS でだけ流れる。device は作らない） |

確かめ方:

- `cargo test --manifest-path measure/Cargo.toml --locked -p measure-metal-gemm-arm`
- `cargo clippy --manifest-path measure/Cargo.toml -p measure-metal-gemm-arm --all-targets --target aarch64-apple-darwin --locked -- -D warnings`

## 門の run の device の試験（4/5）

門の 1 セルを腕で流す試験と、照合に合わないソースの拒否の試験を、macOS 向けに置く。どれも `#[ignore]` 付きで、device の要る専用の回でだけ `--ignored` で流す。既定の `cargo test` では流れない。

| ファイル | 試験 | 期待 |
| -------- | ---- | ---- |
| `tests/gate.rs` | 選ばれた 1 セルを枠の `run_selected_from_env` に腕を渡して流す | 出力が参照とビットで一致し、比べに外れが無い。検証レイヤーの下で流れる。pipeline の 2 つの値を標準出力に出し、起動の表の値と照らす |
| `tests/device.rs` | 照合に合わないソースの拒否 | `load_source` は `DigestMismatch`、`run_g6` は `SourceMismatch` を返す |

- `tests/gate.rs` は 1 つのテストのバイナリにつき 1 回だけの枠の入口を使うので、試験は 1 本だけ
- 照合済みのソースのパスは環境変数で渡す。値は表示にもエラーにも出さない。ソースは bin `fetch-kernel-source` で repo の外に書く
- 選ばれていない・不正・2 回目は失敗にし、成功や skip にしない

流すときの形:

```text
FANDHE_SILICON_G6_SOURCE=<repo の外のソースのパス> scripts/metal-session.sh run --combination <名前> --validation-layer --gate-cell <セルの識別名> -- cargo test --manifest-path measure/Cargo.toml --locked -p measure-metal-gemm-arm --test gate -- --ignored --nocapture
```

確かめ方:

- `cargo test --manifest-path measure/Cargo.toml --locked -p measure-metal-gemm-arm`（macOS では 2 つの試験のバイナリが ignored を数える。Linux では 0 本）
- `cargo clippy --manifest-path measure/Cargo.toml -p measure-metal-gemm-arm --all-targets --target aarch64-apple-darwin --locked -- -D warnings`

## 完了の条件の確かめ（5/5）

TASK-1008 の 5/5（#6313）として、ここまでの成果物を本リポで観測できる事実だけで確かめた記録。(1)〜(5) は GPU なしの Linux での手元の実行、(6)・(7) は 4/5 のマージの後の main の push の run（run id `42635014288`）の CI のログと conclusion。

| # | 確かめ | コマンド | 結果 |
| - | ------ | -------- | ---- |
| 1 | 腕の crate が `measure/` の member で、製品の workspace の外にある | `grep -n '^members' measure/Cargo.toml`、`grep -n '^exclude' Cargo.toml`、`make upper-layer-check` | `members = ["crates/cpu-ops-arm", "crates/detect", "crates/metal-gemm-arm", "crates/perf"]`、`exclude = ["baseline-wgpu", "measure", "wasm"]`、`record:` の行は `measure_pkgs=4 measure_contract_pkgs=1 measure_forbidden=0`、終了コード 0 |
| 2 | ソースの照合と取得の道具の試験が通る | `cargo test --manifest-path measure/Cargo.toml --locked -p measure-metal-gemm-arm --test source`、同 `--test fetch_cmd` | `source` は `ok. 10 passed; 0 failed; 0 ignored`、`fetch_cmd` は `ok. 3 passed; 0 failed; 0 ignored` |
| 3 | 起動の表の試験が通る | 同 `--test launch` | `ok. 9 passed; 0 failed; 0 ignored` |
| 4 | unsafe の個数 | 同 `--test unsafe_count`、`grep -rn 'allow(unsafe_code)' measure/crates/metal-gemm-arm/src` | `ok. 5 passed; 0 failed; 0 ignored`、`allow(unsafe_code)` は 1 件（`src/lib.rs:17`。直後の行が `mod metal;`） |
| 5 | 依存 | `measure/crates/metal-gemm-arm/Cargo.toml` の依存の欄、`make measure-verify` の `deps-check (measure/)`、`grep -c objc2-foundation measure/crates/metal-gemm-arm/Cargo.toml` | `[dependencies]` は `fandhe-silicon-core`（path）、macOS 向けは `objc2 =0.6.5`・`objc2-metal =0.3.2`・`objc2-core-graphics =0.3.2`、`ok: all dependency requirements are pinned to =x.y.z and match deps-approved.toml`、`objc2-foundation` の件数は 0 |
| 6 | macOS の腕の crate の試験 | `gh run view 42635014288 --log --job <verify-macos の job id>` の `make measure-verify` の `measure-metal-gemm-arm` の `Running` 行ごとの `test result:` | lib の unittests は `ok. 3 passed; 0 failed; 0 ignored`、`source` は 10 passed、`fetch_cmd` は 3 passed、`launch` は 9 passed、`unsafe_count` は 5 passed、`gate` は `0 passed; 0 failed; 1 ignored`、`device` は `0 passed; 0 failed; 2 ignored` |
| 7 | CI | `gh run view 42635014288 --json headSha,jobs` | headSha は `d9a72c5bd2ca1f7b6a9bf3041518f9698e49f82c`。`make verify (fmt + clippy + test)`・`make verify + build-profiles (macos-latest)`・`make deny (cargo-deny)` の conclusion はいずれも `success` |

完了の条件の正は private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-1008）。

確かめた base は `d9a72c5`、`docs/spec` の gitlink は `050073a33856cff4559718a8e760289ec3d5a65e`。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 2/5 | カーネルのソースの取得と照合 | #6310 |
| 3/5 | Metal 直接の GEMM の腕 | #6311 |
| 4/5 | 門の run の device の試験 | #6312 |
| 5/5 | 完了の条件の確かめ | #6313 |

## 今の値の補い（base ae152fb）

記録時点の表と既存の節は書き換えない。以下は base `ae152fb` で観測した今の値（実行環境は GPU なしの Linux）。

| 節・行 | 前の値 → 今の値 | 確かめ方 |
| ------ | --------------- | -------- |
| 所在の表の「依存」の行・「lints」の行 | 外部依存は無く、lints は `unsafe_code = "forbid"` → 外部依存は macOS 向けの `objc2`・`objc2-metal`・`objc2-core-graphics`（「所在の補い」の表のとおり）。lints は自前の表で `unsafe_code = "deny"` | `measure/crates/metal-gemm-arm/Cargo.toml` の `[target.'cfg(target_os = "macos")'.dependencies]`、`grep -n 'unsafe_code' measure/crates/metal-gemm-arm/Cargo.toml` |
| 「所在の補い」の「型」の行 | `ArmError`・`PipelineFacts` → `ArmError`・`PipelineFacts` に加えて `MetallibFacts`（pipeline の上限のスレッド数と、読み込んだ metallib の sha256）がある。`ArmError` の variant は 16 件（`UnsupportedCell`・`DtypeMismatch`・`LengthMismatch`・`NoDevice`・`MissingCompileOption`・`CompileFailed`・`FunctionFailed`・`PipelineFailed`・`ThreadsExceeded`・`AllocationFailed`・`SubmitFailed`・`Overflow`・`SourceMismatch`・`ToolFailed`・`WorkDirFailed`・`LibraryLoadFailed`）。`Display` の文言は variant ごとに固定の英語 | `grep -n 'pub struct\|pub enum' measure/crates/metal-gemm-arm/src/lib.rs`、`sed -n '/^pub enum ArmError/,/^}/p' measure/crates/metal-gemm-arm/src/lib.rs`（`^    [A-Z]` の行が 16 件）、`grep -c '            ArmError::' measure/crates/metal-gemm-arm/src/lib.rs`（16 が返る） |
| 同「橋の module」の行 | `src/metal.rs` の `run_g6` を `src/lib.rs` から出す → `src/lib.rs` は `pub use metal::{run_g6, run_g7};` で 2 つを出す（macOS 向けだけ）。`run_g7` は `src/metallib.rs`（macOS 向けだけ。`unsafe` は書かない）が MSL から作った metallib を投入する。`src/metallib.rs` は `mod metallib;` の宣言で、`#[allow(unsafe_code)]` は付かない。`src/lib.rs` は OS を問わず `pub mod coopmat;`・`pub mod launch;`・`pub mod source;` も持つ | `sed -n '14,28p' measure/crates/metal-gemm-arm/src/lib.rs`、`ls measure/crates/metal-gemm-arm/src`、`grep -n 'unsafe' measure/crates/metal-gemm-arm/src/metallib.rs`（コードとしての `unsafe` は 0 件。先頭のコメントに「書かない」とある） |
| 「unsafe の置き場」の節の `#[allow(unsafe_code)]` | `src/lib.rs` の `mod metal;` の宣言にだけ付く → 今も 1 件で、`src/lib.rs` の 21 行目（直後の 22 行目が `mod metal;`）。`EXPECTED` の表は `("metal.rs", [15, 0, 0, 0, 0])`（block 15・ほか 0。`metallib.rs` は表に無く全種別 0 を期待する） | `grep -rn 'allow(unsafe_code)' measure/crates/metal-gemm-arm/src`、`grep -n 'const EXPECTED' measure/crates/metal-gemm-arm/tests/unsafe_count.rs`、`cargo test --offline --manifest-path measure/Cargo.toml -p measure-metal-gemm-arm --test unsafe_count`（5 passed） |
| 「試験」の表の `src/metal.rs` の `tests` の行 | `src/metal.rs` の inline の試験だけ（3 本） → inline の試験は `src/metal.rs` の 4 本と `src/metallib.rs` の 3 本の計 7 本（どちらも macOS でだけコンパイルされ、device は作らない。Linux では lib の unittests は 0 本）。ほかに `tests/coopmat.rs`（6 本）、`tests/coopmat_macos.rs`（3 本。macOS でだけ流れる）、`tests/gate_g7.rs`（`#[ignore]` 付き 1 本）がある | `grep -c '#\[test\]' measure/crates/metal-gemm-arm/src/metal.rs measure/crates/metal-gemm-arm/src/metallib.rs`、`grep -c '^#\[test\]' measure/crates/metal-gemm-arm/tests/coopmat.rs measure/crates/metal-gemm-arm/tests/coopmat_macos.rs measure/crates/metal-gemm-arm/tests/gate_g7.rs` |
| 「門の run の device の試験（4/5）」の確かめ方の「2 つの試験のバイナリが ignored を数える」 | macOS で ignored を数える試験のバイナリは 2 つ（`gate`・`device`） → 3 つ（`gate`・`device`・`gate_g7`）。`#[ignore]` 付きの試験は `gate` に 1 本・`device` に 2 本・`gate_g7` に 1 本の計 4 本。`gate_g7` は `G7` のセルを `run_g7` で流す。Linux では 3 つのバイナリとも `0 passed; 0 failed; 0 ignored` | `grep -c '^#\[ignore' measure/crates/metal-gemm-arm/tests/gate.rs measure/crates/metal-gemm-arm/tests/device.rs measure/crates/metal-gemm-arm/tests/gate_g7.rs`（1・2・1 が返る）、`cargo test --offline --manifest-path measure/Cargo.toml -p measure-metal-gemm-arm --test gate_g7` |
| 「完了の条件の確かめ（5/5）」の表の (4) の `allow(unsafe_code)` の位置 | `src/lib.rs:17` → `src/lib.rs:21`（直後の行は `mod metal;`）。`unsafe_count` は今も `ok. 5 passed; 0 failed; 0 ignored` | `grep -rn 'allow(unsafe_code)' measure/crates/metal-gemm-arm/src` |
| 同表の (6) の lib の unittests | macOS の lib の unittests は `ok. 3 passed; 0 failed; 0 ignored` → `ok. 7 passed; 0 failed; 0 ignored`（Linux では 0 passed）。`source` は 10 passed、`fetch_cmd` は 3 passed、`launch` は 9 passed、`unsafe_count` は 5 passed のまま。`gate`・`device` の ignored は 1・2 のまま、`gate_g7` が `0 passed; 0 failed; 1 ignored` で加わる。`coopmat` は 6 passed、`coopmat_macos` は 3 passed | main の push の run `42670445568` の `verify-macos` のログの `measure-metal-gemm-arm` の `Running` 行ごとの `test result:`（`gh run view 42670445568 --log --job <verify-macos の job id>`）。Linux の値は `cargo test --offline --manifest-path measure/Cargo.toml -p measure-metal-gemm-arm` |

## 今の値の補い（base 2847d3c）

記録時点の表と既存の節は書き換えない。以下は base `2847d3c` で観測した今の値（実行環境は GPU なしの Linux）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 完了の条件の確かめの表の項目 1（`members` と `record:` の行） | `members = ["crates/cpu-ops-arm", "crates/detect", "crates/metal-gemm-arm", "crates/perf"]`（4 件）、`measure_pkgs=4 measure_contract_pkgs=1` → `members = ["crates/cpu-ops-arm", "crates/detect", "crates/kernel-accept", "crates/metal-gemm-arm", "crates/perf"]`（5 件）、`measure_pkgs=5 measure_contract_pkgs=2`（`measure_forbidden=0`、`exclude` は変わらない。終了コード 0） | `grep -n '^members' measure/Cargo.toml`、`grep -n '^exclude' Cargo.toml`、`make upper-layer-check` |

## 今の値の補い（base 4f2e2aac）

記録時点の表と既存の節は書き換えない。以下は base `4f2e2aac` の上で観測した今の値（TASK-2950 のポインタ）。

| 表の行 | 前の値 → 今の値 | 確かめ方 |
| ------ | --------------- | -------- |
| 橋の module から出す関数 | `run_g5`・`run_g6`・`run_g7` → 加えて safe な `run_single_element_add_gpu_times`（固定のソースの f32 の加算を要素数 1 で投入し、投入ごとの CPU の時間と GPU の時間〔整数 ns〕を warmup と計測に分けて返す）。ソースは `src/source.rs` の `ELEMENTWISE_SOURCE_SHA256` で照らし、合わなければ `SourceMismatch` | `grep -n 'pub use metal' measure/crates/metal-gemm-arm/src/lib.rs`、`grep -n 'pub fn run_single_element_add_gpu_times' measure/crates/metal-gemm-arm/src/metal.rs` |
| OS に依らない部分 | なし → `src/single_add.rs`（回数・dispatch の大きさ・束縛の宣言の検査と、GPU の時刻の秒の差を整数 ns にする関数）。試験は `tests/single_add.rs`（13 本） | `grep -c '^#\[test\]' measure/crates/metal-gemm-arm/tests/single_add.rs` |
| `ArmError` の variant | 18 件 → 20 件（`OutputMismatch`・`InvalidGpuTime` が加わる） | `sed -n '/^pub enum ArmError/,/^}/p' measure/crates/metal-gemm-arm/src/lib.rs` |
| device の要る試験 | `#[ignore]` 付きは `gate`・`device`・`gate_g7`・`gate_g5` → 加えて `tests/single_element_add_gpu_times.rs`（3 本のうち `#[ignore]` 付きは 2 本。`FANDHE_SILICON_ELEMENTWISE_SOURCE` にソースのパスを渡す。`unsafe fn` を呼ばないので `allow(unsafe_code)` は付かない） | `grep -c '^#\[ignore' measure/crates/metal-gemm-arm/tests/single_element_add_gpu_times.rs` |

### 要素ごとの演算のソースの取得と試験の流し方

2 引数の形（clone と書き出し先だけを渡す）は GEMM のソースを取り出すので、要素ごとの演算の試験には使えない。
5 引数の形に `src/source.rs` の `SOURCE_REV`・`ELEMENTWISE_SOURCE_PATH`・`ELEMENTWISE_SOURCE_SHA256` を渡す（`CLONE` は該当のリポジトリの clone、`OUTPUT` は repo の外の書き出し先）。
64 桁の小文字の 16 進で渡す値は `ELEMENTWISE_SOURCE_SHA256` で、定数と一致する。

Metal の device がある macOS で流し、`#[ignore]` 付きの 2 本が実際に流れて合格したことを出力で確かめる（試験ファイルは `#![cfg(target_os = "macos")]` なので、ほかの OS では 0 本のまま成功する。下の例は macOS 以外では失敗させる）。

```sh
(
  set -eu
  [ "$(uname -s)" = Darwin ]
  # 取得元の clone のパス（例）と、repo の外の一時ディレクトリの下の、まだ無い書き出し先。
  CLONE="$HOME/src/fandhe-ai"
  WORK="$(mktemp -d)"
  trap 'rm -rf "$WORK"' EXIT
  OUTPUT="$WORK/elementwise.metal"

  cargo run --manifest-path measure/Cargo.toml -p measure-metal-gemm-arm --bin fetch-kernel-source -- \
    "$CLONE" "$OUTPUT" b3c935c7d5816766c272388bc90b4e02fd498d7a \
    crates/backend-metal/src/shaders/elementwise.metal \
    3e2056a2849fca0b4ecde463d18a0109253a9ee9a1dba01c87edd0e863558bad

  # 取得したファイルで、この試験ファイルだけを流す。
  FANDHE_SILICON_ELEMENTWISE_SOURCE="$OUTPUT" cargo test --manifest-path measure/Cargo.toml \
    -p measure-metal-gemm-arm --test single_element_add_gpu_times -- --ignored
)
```

## 今の値の補い（base e5572007）

記録時点の表と既存の節は書き換えない。以下は base `e5572007` の上で観測した今の値（TASK-2950 のポインタ）。

| 表の行 | 前の値 → 今の値 | 確かめ方 |
| ------ | --------------- | -------- |
| `run_single_element_add_gpu_times` の戻り値 `SingleAddGpuTimes` | `warmup`・`measured`・`max_total_threads_per_threadgroup` → 加えて `device_name`（device が返した名前）と `final_value`（最後の出力の値。投入の総数と一致したものだけが入る）。`f32` を持つので `Eq` は外れ `PartialEq` だけになる | `sed -n '/^pub struct SingleAddGpuTimes/,/^}/p' measure/crates/metal-gemm-arm/src/single_add.rs` |
| `single_add.rs` の公開の定数と関数 | なし → `INITIAL_VALUE`（最初の入力の値）・`ADDEND_VALUE`（加数）・`MAX_DEVICE_NAME_BYTES`（device の名前の上限。256）と、上限を超えて書こうとした時点で失敗する（表示の実装が書き込みの失敗を捨てても失敗する）`display_bounded` | `grep -n 'pub const\|pub fn display_bounded' measure/crates/metal-gemm-arm/src/single_add.rs` |
| 初期化の書き込み | 最初の入力のバッファを 0 で埋める → `INITIAL_VALUE` を書く（値は同じ） | `grep -n 'INITIAL_VALUE\|ADDEND_VALUE' measure/crates/metal-gemm-arm/src/metal.rs` |
| OS に依らない部分の試験 | `tests/single_add.rs` → 加えて `tests/bounded_name.rs`（名前の上限の境界と、複数回に分けて書く表示と、書き込みの失敗を捨てる表示。3 本） | `grep -c '^#\[test\]' measure/crates/metal-gemm-arm/tests/bounded_name.rs` |
| `load_source`・`load_source_against` の開き方 | 開く前に `fs::metadata` が通常のファイルであることを確かめ（初めから FIFO などを指すパスは `open` を呼ばずに `Unreadable`）、開いた後の記述子の `metadata()` でもう一度確かめる（開く部分 `open_for_read` と再検査の部分 `ensure_regular_file` は分かれていて、試験が通常のファイルでない記述子を再検査へ直に渡して `Unreadable` を確かめる）。macOS と、値を確かめた Linux の arch（x86・x86_64・arm・aarch64・riscv32・riscv64・powerpc・powerpc64・s390x・loongarch64）では `O_NONBLOCK` で開くので、2 つの検査の間にパスが FIFO に置き換わっても `open` が止まらず `Unreadable` を返す（通常のファイルの読みには影響しない）。値は OS ごとの一次情報の定数で、macOS は `<sys/fcntl.h>` の `0x0004`、Linux は `asm-generic/fcntl.h` の `00004000`（`0x800`）。それ以外の Unix の target はコンパイルを止めず、フラグを付けずに開く（2 つの検査はどの target でも同じで、通常のファイル以外は `Unreadable`。フラグの無い target で `open` が止まりうるのは、開く前の検査と開く操作の間にパスが FIFO に置き換わったときだけ）。`libc` には依存しない。再検査に通常のファイルでない記述子を渡す試験は、名前の無いパイプの読み側を使い、ファイルを作らない（`a_non_regular_descriptor_given_to_the_recheck_is_unreadable`）。ディレクトリと無いパスの試験は、既にある crate のディレクトリとその下の作らない名前を使う。初めから FIFO を指すパスの拒否と、FIFO を `O_NONBLOCK` で開く部分は、`measure-clock-resolution` の bin `gpu-resolution` の試験が、試験の一時ディレクトリの中の実物の FIFO で確かめる | `grep -n 'O_NONBLOCK' measure/crates/metal-gemm-arm/src/source.rs`・`grep -n 'fn a_fifo_given_as_the_kernel_source_is_rejected_without_blocking' measure/crates/clock-resolution/src/bin/gpu-resolution/gpu_tests.rs` |
| `unsafe` の個数 | 変わらない（`tests/unsafe_count.rs` の表のまま） | `cargo test --manifest-path measure/Cargo.toml -p measure-metal-gemm-arm --test unsafe_count` |
