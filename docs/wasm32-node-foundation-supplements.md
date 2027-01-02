# wasm32 のビルドと Node での照合の土台（TASK-22）の今の値の補い

[wasm32-node-foundation](wasm32-node-foundation.md) から分けた頁。本頁の「記録時点の表と既存の節」「上の節」「冒頭の表」と `:NN` の行番号は、分ける前の同書の並びを指す。今は、冒頭の表と Node の照合の節が同書に、量の節が [wasm32-node-foundation-size](wasm32-node-foundation-size.md) にある。

## 今の値の補い（base 801a89d）

上の節の表と文は記録時点の値で、書き換えていない。今の値は次のとおり（実行環境は GPU なしの Linux。wasm-bindgen の CLI は PATH に無いので `make wasm-size`・`make wasm-node-check` は流していない）。

glue の 7 つの export は TASK-2957 の範囲（量の測定の再測定は TASK-247）。上の節で export の持ち主を TASK-1350・1351・1352・237 のポインタで書いた箇所は、この向きに読み替える。

| 節 | 記録の値 → 今の値 | 測ったコマンド |
| -- | ----------------- | -------------- |
| 別 workspace の表の「export」の行 | `roundtrip_f32` の 1 つ → `roundtrip_f32` に加え `gemm_scalar`・`gemm_simd`・`topk_scalar`・`topk_simd`・`elementwise_scalar`・`elementwise_simd`・`detect_isa_bits` の 7 つ（`wasm_bindgen` の属性は 8 行、`pub fn` は 8 本）。`scripts/wasm-size.sh` の `REQUIRED_EXPORTS` の 7 名と同じ | `grep -c wasm_bindgen wasm/crates/glue/src/lib.rs`、`grep -n 'pub fn' wasm/crates/glue/src/lib.rs`、`grep -n -A3 '^REQUIRED_EXPORTS' scripts/wasm-size.sh` |
| 同・「対応するテスト」の行と完了の条件の確かめ（6/6）の A1 | 単体テスト 3 件、`3 passed; 0 failed` → `15 passed; 0 failed`（`#[test]` は 16 行）。終了コード 0 | `make wasm-verify` |
| 「glue の export の現状」の行（93 行付近）・「測った成果物の位置づけ」「閾値との関係」の行（138・139 行付近）・完了の条件の確かめの A6（172 行付近）・178 行付近の文 | export が `roundtrip_f32` だけ → ソースには `REQUIRED_EXPORTS` の 7 名が揃っている。`--require-exports` を付けた実物の成果物での 8 組の結果は流していない。量の表と A7 の CI の測定は `roundtrip_f32` だけの時点の成果物のまま（測り直しは TASK-247） | 上の `grep`。合成の入力のケース `exports-only-roundtrip` は今も合成の「`roundtrip_f32` だけの成果物」を作って確かめる（`grep -n 'exports-only-roundtrip' scripts/test-wasm-size.sh`） |
| 量の測定の側の確かめの A1（回帰テスト） | `82 passed, 0 failed` → 同じ。終了コード 0 | `make test-wasm-size` |
| 「Node のスクリプト」の行と「入力」の行 | Node から呼べる export は許可表の `roundtrip_f32` だけ、`wasm/node/cases.json` は 3 行 → 同じ（7 つの export は Node の照合の入力に無い） | `grep -n 'roundtrip_f32' wasm/node/run-glue.cjs`、`jq '.rows \| length' wasm/node/cases.json` |
| 完了の条件の確かめ（6/6）の A3 | `passed: 65, failed: 0` → `passed: 141, failed: 0`。終了コード 0 | `make test-wasm-node-check` |

## 今の値の補い（base 5ea11ff）

記録時点の表と既存の節は書き換えない。以下は base `5ea11ff` で観測した今の値（実行環境は GPU なしの Linux。node・wasm-bindgen の CLI は入れていないので `make wasm-node-check` の実物の実行は流していない）。

| 節 | 記録の値 → 今の値 | 測ったコマンド |
| -- | ----------------- | -------------- |
| 「入口」の行 | `scripts/wasm-node-check.sh [--wasm <path>] [--cases <path>] [--record-dir <dir> --record-combination <name>]` → 口に `--wasm-simd128 <path>`・`--output-dir <dir>` が加わり、`--recount <dir>` の単独の形も加わった | `sed -n 6,12p scripts/wasm-node-check.sh` |
| 「Node のスクリプト」の行 | 呼べる export は許可表の `roundtrip_f32` の 1 つ → `roundtrip_f32`（引数 1 つ）・`detect_isa_bits`（引数 0）・`gemm_scalar`・`gemm_simd`（どちらも引数 6 つ）の 4 つ | `grep -n 'call:' wasm/node/run-glue.cjs` |
| 「入力」の行 | `wasm/node/cases.json` は 3 行 → 14 行（`roundtrip_f32` 3・`detect_isa_bits` 2・`gemm_scalar`・`gemm_simd` 9）。`reference_source` の値は `fixed`・`native-neon` の 2 つ → `native-scalar` が加わった 3 つ。同梱の行は `fixed` と `native-scalar` | `jq '.rows \| length' wasm/node/cases.json` |
| 「`roundtrip_f32` と Node の入力」の行（上の「Node のスクリプト」「入力」の今の値の行）の「7 つの export は Node の照合の入力に無い」 | glue の export のうち Node の照合の入力に無いものは `topk_scalar`・`topk_simd`・`elementwise_scalar`・`elementwise_simd` の 4 つ（残りの 4 つは入る） | `grep -n 'pub fn' wasm/crates/glue/src/lib.rs`、`jq -r '.rows[].export' wasm/node/cases.json \| sort -u` |
| 完了の条件の確かめ（6/6）の A3、「`passed: 141, failed: 0`」 | `passed: 141, failed: 0` → `passed: 342, failed: 0`。終了コード 0 | `make test-wasm-node-check` |

## 今の値の補い（base 42731d8）

記録時点の表と既存の節は書き換えない。以下は base `42731d8` で観測した今の値（実行環境は GPU なしの Linux。node・wasm-bindgen の CLI は入れていないので `make wasm-node-check` の実物の実行は流していない）。

| 節 | 記録の値 → 今の値 | 測ったコマンド |
| -- | ----------------- | -------------- |
| 「Node のスクリプト」の行（`:305`）の呼べる export | `roundtrip_f32`・`detect_isa_bits`・`gemm_scalar`・`gemm_simd` の 4 つ → `topk_scalar`・`topk_simd`（kind `topk`）・`elementwise_scalar`・`elementwise_simd`（kind `elementwise`）が加わった 8 つ | `grep -n 'call:' wasm/node/run-glue.cjs` |
| 「入力」の行（`:306`）の `wasm/node/cases.json` | 14 行 → 32 行（`roundtrip_f32` 3・`detect_isa_bits` 2・`gemm_scalar` 6・`gemm_simd` 3・`topk_scalar` 5・`topk_simd` 5・`elementwise_scalar` 4・`elementwise_simd` 4） | `jq '.rows \| length' wasm/node/cases.json`、`jq -r '.rows[].export' wasm/node/cases.json \| sort \| uniq -c` |
| 「入力に無い export」の行（`:307`） | 入力に無い glue の export は 4 つ → 0（glue の 8 つの `pub fn` は全部が入力の行に現れる） | `grep -n 'pub fn' wasm/crates/glue/src/lib.rs`、上の `jq` |
| 回帰テストの最終行（`:308`） | `passed: 342, failed: 0` → `passed: 505, failed: 0` | `make test-wasm-node-check` |

## 今の値の補い（base e416527）

記録時点の表と既存の節は書き換えない。以下は base `e416527` で観測した今の値（実行環境は GPU なしの Linux。node・wasm-bindgen の CLI は入れていないので `make wasm-node-check` の実物の実行は流していない）。

| 節 | 記録の値 → 今の値 | 測ったコマンド |
| -- | ----------------- | -------------- |
| 「Node での照合の土台」の冒頭の文（`:193`）と「判定」の行（`:202`）の比べ方 | 比べるのはビット列の完全一致だけ → `gemm` の `gemm_simd`・`simd128` の行は閾値で語ごとに比べる（`t1:` の行も出す）。ほかの行はビットの完全一致のまま。所在は [wasm32-native-parity](wasm32-native-parity.md) の「Node での照合の閾値の比べ（1/4）」 | `grep -n 't1\|T1' scripts/wasm-node-check.sh` |
| 「入力」の行の `wasm/node/cases.json`（`:317` の今の値の行） | 32 行 → 55 行（`gemm_scalar` 6・`gemm_simd` 6・`topk_scalar` 15・`topk_simd` 15・`roundtrip_f32` 3・`detect_isa_bits` 2・`elementwise_scalar` 4・`elementwise_simd` 4） | `jq '.rows \| length' wasm/node/cases.json`、`jq -r '.rows[].export' wasm/node/cases.json \| sort \| uniq -c` |
| 回帰テストの最終行（`:319` の今の値の行） | `passed: 505, failed: 0` → `passed: 544, failed: 0` | `make test-wasm-node-check` |

## 今の値の補い（base 0f8b01c）

記録時点の表と既存の節は書き換えない。以下は base `0f8b01c` で観測した今の値（実行環境は GPU なしの Linux x86_64。node・wasm-bindgen の CLI は入れていないので `make wasm-node-check` の実物の実行は流していない）。

| 節 | 記録の値 → 今の値 | 測ったコマンド |
| -- | ----------------- | -------------- |
| 「今の値の補い（base e416527）」の比べ方（`:327`） | `gemm` の `gemm_simd`・`simd128` の行だけ閾値で語ごとに比べる → 特殊値の入力の 2 種類（`gemm-special`・`elementwise-special`）の 4 組も閾値で比べ（`t1:` の行を出す）、CPU 参照の欄を持つ種類は CPU 参照とも比べる。所在は [wasm32-native-parity](wasm32-native-parity.md) | `sed -n 28,40p scripts/wasm-node-check.sh` |
| `wasm/node/cases.json`（`:328`） | 55 行 → 123 行（`gemm_scalar` 34・`gemm_simd` 34・`topk_scalar` 17・`topk_simd` 17・`roundtrip_f32` 3・`detect_isa_bits` 2・`elementwise_scalar` 8・`elementwise_simd` 8） | `jq '.rows \| length' wasm/node/cases.json`、`jq -r '.rows[].export' wasm/node/cases.json \| sort \| uniq -c` |
| 回帰テストの最終行（`:329`） | `passed: 544, failed: 0` → `passed: 642, failed: 0` | `make test-wasm-node-check` |

## 今の値の補い（base 2f35b9e）

記録時点の表と既存の節は書き換えない。以下は base `2f35b9e` で観測した今の値（`summary:`・`recount-summary:` の行は main の push の CI の run 42255828793 の `wasm32 build + size + node (macos-latest)` のログ。ほかの値の実行環境は GPU なしの Linux x86_64 で、node・wasm-bindgen の CLI は入れていないので `make wasm-node-check` の実物の実行は流していない）。

| 節 | 記録の値 → 今の値 | 測ったコマンド |
| -- | ----------------- | -------------- |
| 「判定」の行と対応の表（`:202`・`:217`） | `native-neon` の全行が `not-run (reference-unavailable)` → 固定の行の `native-neon` と、manifest のケースに `native_neon_file` が無い生成の行の `native-neon` が `not-run (reference-unavailable)`。鍵があるケースの生成の行は比べる（[wasm32-native-parity](wasm32-native-parity.md) の 2 つの 5/5 の節） | `grep -n 'native_neon_file' scripts/wasm-node-check.sh` |
| `wasm/node/cases.json`（`:338`） | 123 行 → 141 行（`gemm_scalar` 34・`gemm_simd` 37・`topk_scalar` 21・`topk_simd` 21・`roundtrip_f32` 3・`detect_isa_bits` 2・`elementwise_scalar` 10・`elementwise_simd` 13） | `jq '.rows \| length' wasm/node/cases.json`、`jq -r '.rows[].export' wasm/node/cases.json \| sort \| uniq -c` |
| 回帰テストの最終行（`:339`） | `passed: 642, failed: 0` → `passed: 702, failed: 0` | `make test-wasm-node-check` |

## 今の値の補い（base 3e32680）

記録時点の表と既存の節は書き換えない。以下は base `3e32680` で観測した今の値（実行環境は GPU なしの Linux）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 冒頭の表の「deps-approved.toml の件数」の行（`:34`） | ルート 4 件（`crates/contract` の macOS 向け）→ ルート 5 件（macOS 向けの `objc2` 系 4 件と、wasm32 以外向けの `cudarc` 1 件。どれも `crates/contract`）。`wasm/` の crate を `used_by` に持つ記録は無いまま・`measure/` 0 件・`baseline-wgpu/` 1 件・`wasm/` 1 件のまま | `grep -c '^\[\[approval\]\]' deps-approved.toml measure/deps-approved.toml baseline-wgpu/deps-approved.toml wasm/deps-approved.toml`（5・0・1・1）、`grep -c '^used_by = .*wasm' deps-approved.toml`（0 が返る） |

## 今の値の補い（base 3c5c6d1）

記録時点の表と既存の節は書き換えない。以下は base `3c5c6d1` に本 PR の変更を当てた今の値。

| 表の行 | 前の値 → 今の値 | 確かめ方 |
| ------ | --------------- | -------- |
| `wasm-macos` ジョブが流す make | `make wasm-verify`・`make wasm-size`・`make wasm-node-check` の 3 つ → 続けて `make wasm-web-load-check` の step があり 4 つ | `grep -n 'run: make wasm-' .github/workflows/ci.yml`（`wasm-macos` ジョブの 4 件の最後が `make wasm-web-load-check`） |

## 今の値の補い（base f38e148）

記録時点の表と既存の節は書き換えない。以下は base `f38e148` に本 PR の変更を当てた今の値。

| 表の行 | 前の値 → 今の値 | 確かめ方 |
| ------ | --------------- | -------- |
| check 21 の npm パッケージのファイルの検査 | pathspec に除外なし → `wasm/node/bundler` を除く（同じ置き場は別の 5 行で照らす） | `grep -n '21 no npm package files' scripts/test-wasm-node-check.sh` |

## 今の値の補い（base b40f25f）

記録時点の表と既存の節は書き換えない。以下は base `b40f25f` に本 PR の変更を当てた今の値。

| 表の行 | 前の値 → 今の値 | 確かめ方 |
| ------ | --------------- | -------- |
| `wasm-arm64` ジョブが流す make | `make wasm-verify`・`make wasm-size`・`make wasm-node-check`・`make wasm-web-load-check` の 4 つ → 続けて `make wasm-bundler-load-check` があり 5 つ | `grep -n 'run: make wasm-\|run: npm ci' .github/workflows/ci.yml` |
| `wasm-arm64` ジョブの npm の step | なし → `make wasm-web-load-check` の後に `npm ci --ignore-scripts --no-audit --no-fund`（`working-directory: wasm/node/bundler`）があり、その次が `make wasm-bundler-load-check` | 同上 |
