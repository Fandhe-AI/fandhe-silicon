# 機材の要らないジョブの枠の今の値の補いと `verify-macos` に足した検査

枠の頁と対応の頁の今の値の補いと、`verify-macos` に足した検査を置く頁。
枠の全体は [ci-device-free-jobs](./ci-device-free-jobs.md)、対応の表は [ci-device-free-jobs-make-targets](./ci-device-free-jobs-make-targets.md) を指す。

## 今の値の補い（base ed82c18）

（注: 2026-11-30 に `wasm-macos`〔macos-latest〕は `wasm-arm64`〔ubuntu-24.04-arm〕に置き換え、`test-hooks` の matrix は `test-hooks`・`test-hooks-macos` の 2 ジョブに分け、`test-hooks-macos`・`verify-macos` は step 単位の skip からジョブ単位の skip に変えた。以下の記録の `wasm-macos`・matrix・step 単位の skip は当時の形）

記録時点の表と既存の節は書き換えない。以下は base `ed82c18` で観測した今の値（実行環境は GPU なしの Linux x86_64）。

| 節 | 記録の値 → 今の値 | 測ったコマンド |
| -- | ----------------- | -------------- |
| 分ける前の頁の `:134` の `cfg:` の行（[対応の頁](./ci-device-free-jobs-make-targets.md)の `:105`） | `sites=5 label=match`（`cfg_sites=5`）→ `sites=6 label=match`（`cfg_sites=6`） | `scripts/wasm-build-check.sh --cfg-only` |

## 今の値の補い（base 80164f4）

記録時点の表と既存の節は書き換えない。以下は base `80164f4` で観測した今の値（実行環境は GPU なしの Linux x86_64）。

| 節 | 記録の値 → 今の値 | 測ったコマンド |
| -- | ----------------- | -------------- |
| `base ed82c18` の補いの `:134`（分ける前の頁の行番号） | `sites=5` を含む `cfg:` の行は `:134` ではなく `:133`（[対応の頁](./ci-device-free-jobs-make-targets.md)では `:105`） | `grep -n "sites=5 label=match" docs/ci-device-free-jobs-make-targets.md` |

## `verify-macos` の測定の別 workspace（TASK-1008）

`ci.yml` の `verify-macos` に、`make profile-test-count-check` の後のステップとして `make measure-verify` を足している。条件・`continue-on-error` は無く、`timeout-minutes`・check 名・`ci-complete` の `needs` は変えていない。

`scripts/measure-verify.sh` は 4 段を順に流す。`deny` ジョブの同じステップも残っている。

- `cargo fmt --all --check`
- `cargo clippy --workspace --all-targets --all-features --locked -- -D warnings`
- `cargo test --workspace --all-features --locked`
- `scripts/deps-check.sh --allow-path-root crates measure/Cargo.toml`

| コマンド | 確かめること |
| -------- | ------------ |
| `make ci-frame-check` | 実物の `ci.yml` が F1〜F6 を満たす（終了コード 0） |
| `make test-ci-frame-check` | 検査自体の回帰テスト（末尾に `passed: <件数>, failed: <件数>`） |
| `grep -n "run: make " .github/workflows/ci.yml` | [対応表](./ci-device-free-jobs-make-targets.md)と `ci.yml` の突き合わせ |
| PR の CI の `verify-macos` のログ | `[measure-verify.sh] cargo fmt --all --check (measure/)`・`[measure-verify.sh] cargo clippy (measure/) -D warnings`・`[measure-verify.sh] cargo test (measure/)`・`[measure-verify.sh] deps-check (measure/)` の 4 行が出る |

## `verify-macos` の公開面の WebGPU の名前の検査（TASK-155）

`ci.yml` の `verify-macos` に、`make profile-test-count-check` の後のステップとして `make public-api-webgpu-check` を足している。条件・`continue-on-error` は無く、`timeout-minutes`・check 名・`ci-complete` の `needs` は変えていない。`deny` ジョブの同じステップも残っている。

`verify-macos` は PR では起動せず main への push でだけ起動するので、このステップの結果は main への push の run で読む。

| コマンド | 確かめること |
| -------- | ------------ |
| `make ci-frame-check` | 実物の `ci.yml` が F1〜F6 を満たす（終了コード 0） |
| `make test-ci-frame-check` | 検査自体の回帰テスト（末尾に `passed: <件数>, failed: <件数>`） |
| `grep -n "run: make " .github/workflows/ci.yml` | `make public-api-webgpu-check` が `deny` と `verify-macos` の 2 か所にある |
| `make public-api-webgpu-check`（Linux で流した場合） | `ok:` の行が出て終了コード 0 |

## 今の値の補い（base 5fa953d）

記録時点の表と既存の節は書き換えない。以下は base `5fa953d` で観測した今の値（実行環境は GPU なしの Linux）。

| 節 | 記録の値 → 今の値 | 測ったコマンド |
| -- | ----------------- | -------------- |
| [`verify-macos` の make ターゲットの対応表](./ci-device-free-jobs-make-targets.md) | 行は `make verify`・`make build-profiles`・`make profile-test-count-check`・`make measure-verify` → `make measure-verify` の次のステップとして `make baseline-verify`（`scripts/baseline-verify.sh`。`deny` と同じ比較基準の別 workspace `baseline-wgpu/` の fmt / clippy / test を macOS で流す。macOS 向けの module をコンパイル・lint する。回帰テストは持たない）が加わる。条件・`continue-on-error` は無く、`timeout-minutes`・check 名・`ci-complete` の `needs` は変えていない | `grep -n "run: make baseline-verify" .github/workflows/ci.yml` |

## 今の値の補い（`verify-macos` の `graphics` 無しの Metal の組）

記録時点の表と既存の節は書き換えない。`verify-macos` の `make verify` は `--all-features` なので `graphics` が常に付き、`graphics` 無しでだけコンパイルされる Metal の試験（`backend_metal_fault.rs` の `#[cfg(not(feature = "graphics"))]` の部分と `backend_metal_request_no_fallback.rs` の graphics 無しの形）が流れなかった。`scripts/build-profiles.sh` の `NATIVE_SETS` に `backend-metal,fault-injection` の組を足し、`verify` と `verify-macos` の `make build-profiles` が build・clippy（`-D warnings`）・test を流す。ジョブ・ステップ・check 名・`ci-complete` の `needs` は変えていない。Linux では Metal の試験は cfg で外れ 0 本になり、本数が流れるのは macOS だけ。

| 節 | 記録の値 → 今の値 | 測ったコマンド |
| -- | ----------------- | -------------- |
| [対応表](./ci-device-free-jobs-make-targets.md)の `make build-profiles` の行 | `NATIVE_SETS` の組に `backend-metal,fault-injection` が加わる | `grep -n '"backend-metal,fault-injection"' scripts/build-profiles.sh` |

## 今の値の補い（base 7cb3d6e）

記録時点の表と既存の節は書き換えない。以下は base `7cb3d6e` に本 PR の変更を当てた今の値（実行環境は GPU なしの Linux）。

| 節 | 記録の値 → 今の値 | 測ったコマンド |
| -- | ----------------- | -------------- |
| [`ci.yml` が呼ぶ検査と make ターゲットの対応](./ci-device-free-jobs-make-targets.md)の `deny` の `make test-session-record-check`・`make test-metal-session` の 2 行 | `deny` も呼ぶ（「上記 `test-hooks` と同じ回帰テスト」）→ `deny` からは外れ、`test-hooks`（`ubuntu-latest`・`macos-latest`）だけが呼ぶ。どちらも合成 fixture・偽のコマンドの試験でツールチェーンに依らず、同じ `ubuntu-latest` の 2 つのジョブで同じ件数（passed 146・298）だった（件数は OS で変わる。手元の macOS では `make test-session-record-check` が passed 149）。check 名・`ci-complete` の `needs` は変えていない | `grep -n -E 'run: make test-(session-record-check\|metal-session)' .github/workflows/ci.yml` |
| [失敗したときの扱い](./ci-device-free-jobs.md)の「ステップ」の行（条件で黙って飛ばさない） | 例外として、`test-hooks`・`verify`・`deny`・`wasm-macos`・`verify-macos` の重い step に `if: github.base_ref != 'main' || steps.paths.outputs.run != 'false'` が付く。`main` 向けの PR の変更が検査の読まないパス（`ci.yml` の env `CHANGED_PATHS_SKIP_GLOBS`）だけのときだけ省き、判定の `run` と `reason` は `Detect changed paths` の step のログに残る。ツールの導入と版の確かめ・依存の監査（`deny` ジョブの `make measure-verify` を含む）・依存の向きと公開面の検査と `make doctest-error-code-check` の本体・`make ci-frame-check` と、依存の監査・依存グラフの検査と CI の枠の検査の回帰テスト（`make test-deps-check`・`make test-dep-graph-wgpu-check`・`make test-core-deps-check`・`make test-exec-deps-check`・`make test-publish-config-check`・`make test-ci-frame-check`）には付けない。区分と skip-globs の条件は [github-actions](../.claude/rules/github-actions.md)（「発火条件」） | `grep -c "^ *if: .*steps.paths.outputs.run != 'false'" .github/workflows/ci.yml`（43） |

## 今の値の補い（`deny` から `test-hooks` へ移した回帰テスト）

記録時点の表と既存の節は書き換えない（[分類の表](./ci-device-free-jobs.md)の `test-hooks` の行は、どのジョブに足すかの規則なので直した）。以下は本 PR の変更を当てた今の値（2026-12-05。`deny` ジョブの所要を縮めるため）。

| 節 | 記録の値 → 今の値 | 確かめ方 |
| -- | ----------------- | -------- |
| [`ci.yml` が呼ぶ検査と make ターゲットの対応](./ci-device-free-jobs-make-targets.md)の `deny` の `make test-inventory-trace-check`・`make test-texture-format-key-check`・`make test-feature-key-check`・`make test-record-summary`・`make test-wasm-node-check`・`make test-public-api-diff`・`make test-rerun-compare` の 7 行 | job の列 `deny` → `test-hooks`（`ubuntu-latest`。`test-hooks-macos` は変えない）。どれも実物の cargo を呼ばないか、呼んでも `--offline` ではなく前の step の取得に頼らない。`if: github.base_ref != 'main' \|\| steps.paths.outputs.run != 'false'` は元のまま。`test-hooks` に toolchain の step（`rust-toolchain.toml`）を足し、`timeout-minutes` を 10 → 20 にした。check 名・`ci-complete` の `needs` は変えていない | `grep -n -E 'run: make test-(inventory-trace-check\|texture-format-key-check\|feature-key-check\|record-summary\|wasm-node-check\|public-api-diff\|rerun-compare)$' .github/workflows/ci.yml`（`test-hooks` ジョブの 7 件だけが返る） |
| 同じ表の `deny` の `make test-perf-record-check`・`make test-upper-source-check`・`make test-doctest-error-code-check` の行 | 変えない（`deny` のまま）。`test-perf-record-check` は表の「`test-hooks` では流さない」に従う。`test-upper-source-check`・`test-doctest-error-code-check` は検査本体（`make upper-source-check`・`make doctest-error-code-check`）が `deny` で流れるので、本体と同じジョブに置く | `grep -n -E 'run: make test-(perf-record-check\|upper-source-check\|doctest-error-code-check)$' .github/workflows/ci.yml`（`deny` ジョブの 3 件） |
| 記録の文書（`docs/feature-keys.md`・`docs/limit-downlevel-keys.md`・`docs/texture-format-keys.md`・`docs/public-api-diff.md`・`docs/rerun-frame.md`・`docs/wasm32-node-foundation.md`・`docs/wasm32-node-foundation-size.md`・`docs/wasm32-native-parity.md`・`docs/cpu-ops-topk-signed-zero.md`）の「`deny` ジョブが呼ぶ」「`make deny (cargo-deny)` ジョブの step」 | 当時の値として書き換えない。上の 7 本は今は `test-hooks` ジョブ（check 名 `hook script tests (ubuntu-latest)`）の同じ名前の step で流れる | `git grep -n 'deny' -- docs/feature-keys.md docs/rerun-frame.md` ほか |

## 今の値の補い（`verify-macos` の `make public-api-webgpu-check`）

記録時点の表と既存の節は書き換えない。[`verify-macos` の make ターゲットの対応表](./ci-device-free-jobs-make-targets.md)の行に、`make profile-test-count-check` の後のステップとして `make public-api-webgpu-check`（`scripts/public-api-webgpu-check.sh`）が加わる。`deny` と同じ公開面の WebGPU の名前の検査を macOS で流す（rustdoc の JSON は流した OS の target で作る。回帰テストは流さない）。

| 節 | 記録の値 → 今の値 | 測ったコマンド |
| -- | ----------------- | -------------- |
| [`verify-macos` の make ターゲットの対応表](./ci-device-free-jobs-make-targets.md) | `make public-api-webgpu-check` の行なし → 加わる | `grep -n "run: make public-api-webgpu-check" .github/workflows/ci.yml`（`deny` と `verify-macos` の 2 か所） |

## 今の値の補い（`verify` の `make darwin-clippy`）

（注: この頁を分けたときに、[make ターゲットの対応表](./ci-device-free-jobs-make-targets.md)へ、`verify` の `make darwin-clippy` の行（`--features backend-metal` の組を含む 2 回の形）と、`make gl-target-check`・`make test-gl-target-check`・`make gl-windows-clippy`・`make test-gl-windows-clippy` の行を足した。`make darwin-clippy` についてのこの節と次の節の「記録の値」は、行を足す前の形）

記録時点の表と既存の節は書き換えない。[make ターゲットの対応表](./ci-device-free-jobs-make-targets.md)の `verify` の行に、`make build-profiles` の後・`make profile-test-count-check` の前のステップとして `make darwin-clippy`（`scripts/darwin-clippy.sh`。macOS 向け〈`aarch64-apple-darwin`〉の clippy〈`-D warnings`〉を Linux で流す型検査）が加わる。直前に `rustup target add aarch64-apple-darwin` のステップがあり、どちらも `if: github.base_ref != 'main' || steps.paths.outputs.run != 'false'` を持つ。`continue-on-error` は無く、check 名・`ci-complete` の `needs` は変えていない。

| 節 | 記録の値 → 今の値 | 確かめ方 |
| -- | ----------------- | -------- |
| [対応表](./ci-device-free-jobs-make-targets.md)の `verify` の行 | `make darwin-clippy` の行なし → 加わる | `grep -n "run: make darwin-clippy" .github/workflows/ci.yml` |

## 今の値の補い（`make darwin-clippy` の `backend-metal` だけの組）

記録時点の表と既存の節は書き換えない。`scripts/darwin-clippy.sh` は、workspace の `--all-features` の clippy の後に、契約の crate の `--features backend-metal` だけの組の clippy（`-D warnings`）も流す。既定で無効の feature の裏にだけ定義があり、無効の組から参照している形は `--all-features` では見えないため。CI のステップ・check 名・`ci-complete` の `needs` は変えていない。

| 節 | 記録の値 → 今の値 | 確かめ方 |
| -- | ----------------- | -------- |
| 上の節の `make darwin-clippy` | `--all-features` の 1 回 → `--features backend-metal` の組を足した 2 回 | `grep -n -- "--features backend-metal" scripts/darwin-clippy.sh` |

## 今の値の補い（`make darwin-clippy` の Vulkan を含む組）

記録時点の表と既存の節は書き換えない。`scripts/darwin-clippy.sh` は、上の 2 回の後に、契約の crate の `backend-vulkan` を含む 3 組（`--no-default-features --features <組>`）の clippy（`-D warnings`）も流す。組は同じスクリプトの `CONTRACT_SETS` に並べている。CI のステップ・check 名・`ci-complete` の `needs` は変えていない。

| 節 | 記録の値 → 今の値 | 確かめ方 |
| -- | ----------------- | -------- |
| 上の節の `make darwin-clippy` | 2 回 → 契約の crate の 3 組を足した 5 回 | `grep -n -A6 "CONTRACT_SETS=(" scripts/darwin-clippy.sh` |
