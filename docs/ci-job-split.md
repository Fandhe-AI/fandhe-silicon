# CI の分け方（TASK-18）の決定の記録の所在と本リポの CI の現状

TASK-18 の決定の記録の所在と、本リポの CI（`.github/workflows/ci.yml`）のコードで確かめられる現状を案内する。
spec の本文・決定の内容は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

- 決定の記録の正は private spec 側にある（ポインタ: `docs/spec/05-tasks.md` の TASK-18）
- 本リポには決定の内容・経緯を置かない。完了の条件との対応と確認の記録も spec 側の TASK-18 の状態を正とする

## 本リポの CI の現状

`ci.yml` のジョブ（`pull_request` と `main` への `push` で発火）。

| ジョブ ID | 表示名（check 名） | runner | 呼んでいるもの |
| --------- | ------------------ | ------ | -------------- |
| `check` | `make check (editorconfig-checker + shellcheck)` | `ubuntu-latest` | `make check` |
| `test-hooks` | `hook script tests (ubuntu-latest)` | `ubuntu-latest` | `make test-hooks`、`make test-session-record-check`、`make test-metal-session`、`make test-spirv-repro-check`、`make test-publish-check` |
| `test-hooks-macos` | `hook script tests (macos-latest)` | `macos-latest` | `make test-hooks`、macOS の標準 bash 3.2 での `scripts/hooks/test-hooks.sh`・`scripts/test-session-record-check.sh`・`scripts/test-metal-session.sh`、`make test-session-record-check`、`make test-metal-session`、macOS の標準 bash 3.2 での `scripts/test-record-summary.sh` |
| `verify` | `make verify (fmt + clippy + test)` | `ubuntu-latest` | `make verify`、`make build-profiles`、`make darwin-clippy`、`make gl-target-check`、`make test-gl-target-check`、`make gl-windows-clippy`、`make test-gl-windows-clippy`、`make profile-test-count-check`、`make test-profile-test-count-check` |
| `deny` | `make deny (cargo-deny)` | `ubuntu-latest` | `make deny`、`make baseline-positive-control`、`make upper-layer-check`、`make upper-source-check`、`make measure-verify`、`make wasm-verify`、`make deps-check`、`make test-deps-check`、`make test-inventory-trace-check`、`make test-texture-format-key-check`、`make test-feature-key-check`、`make test-session-record-check`、`make test-perf-record-check`、`make test-record-summary`、`make ci-frame-check`、`make test-ci-frame-check`、`make test-metal-session`、`make test-wasm-node-check`、`make test-wasm-web-load-check`、`make public-api-check`、`make test-public-api-check`、`make test-dep-graph-wgpu-check`、`make test-baseline-positive-control`、`make test-upper-layer-check`、`make test-upper-source-check`、`make public-name-check`、`make test-public-name-check`、`make public-api-sdk-check`、`make test-public-api-sdk-check`、`make core-deps-check`、`make test-core-deps-check`、`make exec-deps-check`、`make test-exec-deps-check`、`make exec-surface-check`、`make test-exec-surface-check`、`make doctest-error-code-check`、`make test-doctest-error-code-check`、`make public-api-webgpu-check`、`make test-public-api-webgpu-check`、`make test-public-api-diff`、`make test-rerun-compare`、`make test-wasm-size`、`make test-wasm-build-check`、`make wasm-backend-check`、`make test-wasm-backend-check`、`make test-wasm-compile-probe-check` |
| `wasm-arm64` | `wasm32 build + size + node (ubuntu-24.04-arm)` | `ubuntu-24.04-arm`（Linux arm64） | `make wasm-verify`、`make wasm-size`、`make wasm-node-check`、`make wasm-web-load-check`（版固定・SHA256 検証済みの Node と wasm-bindgen の CLI を導入。キャッシュなし） |
| `verify-macos` | `make verify + build-profiles (macos-latest)` | `macos-latest`（arm64） | `make verify`、`make build-profiles`、`make profile-test-count-check`（`backend-metal` を有効にしたビルド・lint・device の要らない試験。device の要る試験と `xcrun metal` は流さない。キャッシュなし。ポインタ: TASK-18 の記録、TASK-158） |
| `pr-title` | `PR title (Conventional Commits)`（`pull_request` のみ） | `gha-light-public` | `scripts/hooks/commit-msg-check.sh` |
| `ci-complete` | `ci-complete` | `gha-light-public` | 上の 7 ジョブの結果の検証（`needs` に 7 件） |

確かめ方: `grep -n -E "^  [a-z-]+:|runs-on|make |needs" .github/workflows/ci.yml`

| 事実 | 確かめ方 |
| ---- | -------- |
| `ci.yml` の `runs-on` は GitHub ホステッドの `ubuntu-latest` と、`wasm-arm64` の `ubuntu-24.04-arm`、`test-hooks-macos`・`verify-macos` の `macos-latest`、軽量の job（`pr-title`・`ci-complete`）の単独の `gha-light-public` だけ。`self-hosted` の指定は無い | `grep -n -E "runs-on|self-hosted" .github/workflows/ci.yml` |
| `verify-macos` は ruleset の必須チェックに登録している（`ci-complete` の `needs` にも入っている） | `sed -n '/^  ci-complete:/,$p' .github/workflows/ci.yml` |
| GPU・実機を要るジョブは `ci.yml` に無い | `grep -n -i gpu .github/workflows/ci.yml`（0 件） |
| `ci-complete` は集約ジョブで、`needs` の結果が success でなければ失敗にする（`pr-title` は `pull_request` 以外でだけ skipped を許す） | `sed -n '/^  ci-complete:/,$p' .github/workflows/ci.yml` |
| wasm32 のビルドの確かめは `verify` ジョブの `make build-profiles` が呼ぶ `scripts/build-profiles.sh` にある（`wasm32-unknown-unknown` に対する `cargo check` と、`crates/wasm-abi` の scalar 版・simd128 版の release ビルド。target が無ければ skip せず失敗する） | `grep -n -E "WASM_TARGET|WASM_SETS|WASM_ABI_PKG" scripts/build-profiles.sh` |

## 実機が要る試験の扱い

- 実機 GPU が必要なテストの分け方は [coding-rust](../.claude/rules/coding-rust.md) の「テスト」の節に従う
- 実機での実行の条件と結果の扱いは spec 側の決定に従う（ポインタ: `docs/spec/05-tasks.md` の TASK-18・TASK-19）

## 本リポでの反映の方針

- 機材の要らないジョブを足す・変える作業は、それを受け持つタスクの PR で行う（ポインタ: TASK-112）
    - 枠の対象・分類・失敗の扱いは [ci-device-free-jobs](ci-device-free-jobs.md)、検査と make ターゲットの対応は [ci-device-free-jobs-make-targets](ci-device-free-jobs-make-targets.md)
- ジョブを足すときの手順（`ci-complete` の `needs`・必須チェック）は [github-actions](../.claude/rules/github-actions.md) に従う

## 関連

- [spec-confidentiality](../.claude/rules/spec-confidentiality.md)
- [github-actions](../.claude/rules/github-actions.md)
- [implementation-scope](implementation-scope.md)

## 今の値の補い（base d082bc1）

（注: 2026-11-30 に `wasm-macos`〔macos-latest〕は `wasm-arm64`〔ubuntu-24.04-arm〕に置き換え、`test-hooks` の matrix は `test-hooks`・`test-hooks-macos` の 2 ジョブに分け、`test-hooks-macos`・`verify-macos` は step 単位の skip からジョブ単位の skip に変えた。以下の記録の `wasm-macos`・matrix・step 単位の skip は当時の形）

記録時点の表と既存の節は書き換えない。以下は base `d082bc1` で確かめた今の値。

| 表の行 | 前の値 → 今の値 | 確かめ方 |
| ------ | --------------- | -------- |
| 本リポの CI の現状の `deny` ジョブの「呼んでいるもの」 | 列に `make baseline-verify`・`make wasm-build-check` が無い → `make baseline-positive-control` の次に `make baseline-verify`（269〜271 行目）、`make wasm-verify` の次に `make wasm-build-check`（289〜291 行目）が `deny` ジョブの `run:` にある | `grep -n 'run: make baseline-verify' .github/workflows/ci.yml`、`grep -n 'run: make wasm-build-check' .github/workflows/ci.yml` |

## 今の値の補い（base 55fd9c1）

記録時点の表と既存の節は書き換えない。以下は base `55fd9c1` で観測した今の値（実行環境は GPU なしの Linux）。

| 表の行 | 前の値 → 今の値 | 確かめ方 |
| ------ | --------------- | -------- |
| 本リポの CI の現状の `verify-macos` ジョブの「呼んでいるもの」 | 列は `make verify`・`make build-profiles`・`make profile-test-count-check` → 続けて `make measure-verify`（`ci.yml` の 537〜539 行目。`profile-test-count-check` の次のステップ）。`deny` ジョブの `make measure-verify`（283 行目）も残っている | `grep -n 'run: make measure-verify' .github/workflows/ci.yml`（283・539 行目が返る） |

## 今の値の補い（base 5fa953d）

記録時点の表と既存の節は書き換えない。以下は base `5fa953d` で観測した今の値（実行環境は GPU なしの Linux）。

| 表の行 | 前の値 → 今の値 | 確かめ方 |
| ------ | --------------- | -------- |
| `verify-macos` の「呼ぶ make」 | 列は `make verify`・`make build-profiles`・`make profile-test-count-check` → 続けて `make measure-verify` の次のステップに `make baseline-verify`（比較基準の別 workspace の fmt / clippy / test）がある。`deny` ジョブの同じステップも残っている | `grep -n 'run: make baseline-verify' .github/workflows/ci.yml`（`deny` ジョブと `verify-macos` ジョブの 2 件が返る） |

## 今の値の補い（base 7cb3d6e）

記録時点の表と既存の節は書き換えない。以下は base `7cb3d6e` に本 PR の変更を当てた今の値。

| 表の行 | 前の値 → 今の値 | 確かめ方 |
| ------ | --------------- | -------- |
| 本リポの CI の現状の `deny` ジョブの「呼んでいるもの」 | 列に `make test-session-record-check`・`make test-metal-session` がある → `deny` ジョブからは外れ、同じ `ubuntu-latest` で同じ make ターゲットを流す `test-hooks` ジョブ（`ubuntu-latest`・`macos-latest`）だけが呼ぶ。check 名・`ci-complete` の `needs` は変えていない | `grep -n -E 'run: make test-(session-record-check\|metal-session)' .github/workflows/ci.yml`（`test-hooks` ジョブの 2 件だけが返る） |
| 本リポの CI の現状の「`ci.yml` のジョブ（`pull_request` と `main` への `push` で発火）」 | 発火条件は変えていない。`test-hooks`・`verify`・`deny`・`wasm-macos`・`verify-macos` は、`main` 向けの PR の変更が検査の読まないパスだけなら重い step を changed-paths の判定で省く（ジョブ・check 名・runner は変えていない。main への `push` は常に全体実行） | `grep -n 'id: paths' .github/workflows/ci.yml`（5 件） |

## 今の値の補い（base 3c5c6d1）

記録時点の表と既存の節は書き換えない。以下は base `3c5c6d1` に本 PR の変更を当てた今の値。

| 表の行 | 前の値 → 今の値 | 確かめ方 |
| ------ | --------------- | -------- |
| `wasm-macos` ジョブが流す make | `make wasm-verify`・`make wasm-size`・`make wasm-node-check` の 3 つ → 続けて `make wasm-web-load-check` の step があり 4 つ | `grep -n 'run: make wasm-' .github/workflows/ci.yml`（`wasm-macos` ジョブの 4 件の最後が `make wasm-web-load-check`） |

## 今の値の補い（`deny` から `test-hooks` へ移した回帰テスト）

記録時点の表と既存の節は書き換えない。以下は本 PR の変更を当てた今の値。

| 表の行 | 前の値 → 今の値 | 確かめ方 |
| ------ | --------------- | -------- |
| 本リポの CI の現状の `deny` ジョブの「呼んでいるもの」 | 列に `make test-inventory-trace-check`・`make test-texture-format-key-check`・`make test-feature-key-check`・`make test-record-summary`・`make test-wasm-node-check`・`make test-public-api-diff`・`make test-rerun-compare` がある → `deny` ジョブからは外れ、`test-hooks` ジョブ（`ubuntu-latest`）が呼ぶ（依存の取得に頼らない回帰テスト。`test-hooks` は toolchain を入れる）。check 名・`ci-complete` の `needs` は変えていない | `grep -n -E 'run: make test-(inventory-trace-check\|texture-format-key-check\|feature-key-check\|record-summary\|wasm-node-check\|public-api-diff\|rerun-compare)$' .github/workflows/ci.yml`（`test-hooks` ジョブの 7 件だけが返る） |

## 今の値の補い（base b40f25f）

記録時点の表と既存の節は書き換えない。以下は base `b40f25f` に本 PR の変更を当てた今の値。

| 表の行 | 前の値 → 今の値 | 確かめ方 |
| ------ | --------------- | -------- |
| `wasm-arm64` ジョブが流す make | `make wasm-verify`・`make wasm-size`・`make wasm-node-check`・`make wasm-web-load-check` の 4 つ → 続けて `make wasm-bundler-load-check` があり 5 つ | `grep -n 'run: make wasm-\|run: npm ci' .github/workflows/ci.yml` |
| `wasm-arm64` ジョブの npm の step | なし → `make wasm-web-load-check` の後に `npm ci --ignore-scripts --no-audit --no-fund`（`working-directory: wasm/node/bundler`）があり、その次が `make wasm-bundler-load-check` | 同上 |

## 今の値の補い（`verify-macos` の WebGPU の名前の検査）

記録時点の表と既存の節は書き換えない。以下は本 PR の変更を当てた今の値。

| 表の行 | 前の値 → 今の値 | 確かめ方 |
| ------ | --------------- | -------- |
| `verify-macos` の「呼ぶ make」 | 上の補いの列に `make public-api-webgpu-check` が無い → `make profile-test-count-check` の次のステップに `make public-api-webgpu-check` がある（`deny` ジョブの同じステップも残っている。check 名・`ci-complete` の `needs` は変えていない） | `grep -n 'run: make public-api-webgpu-check' .github/workflows/ci.yml`（`deny` ジョブと `verify-macos` ジョブの 2 件が返る） |

## 今の値の補い（`build-profiles` と wasm32・`measure/` の検査の分割）

記録時点の表と既存の節は書き換えない。以下は本 PR の変更を当てた今の値。ほかの文書の記録で、下の make ターゲットを `verify`・`deny` ジョブが呼ぶと書いた箇所は記録時点の値である。

| ジョブ ID | 表示名（check 名） | runner | 呼んでいるもの |
| --------- | ------------------ | ------ | -------------- |
| `build-profiles-1` | `make build-profiles (shard 1/2)` | `ubuntu-latest` | `make build-profiles-shard-1`（`verify` から移した分担 1） |
| `build-profiles-2` | `make build-profiles (shard 2/2)` | `ubuntu-latest` | `make build-profiles-shard-2`（`verify` から移した分担 2） |
| `deny-wasm` | `make wasm-verify + measure-verify` | `ubuntu-latest` | `deny` から移した `make measure-verify`・`make wasm-verify`・`make wasm-build-check`・`make test-wasm-web-load-check`・`make test-wasm-bundler-load-check`・`make test-wasm-size`・`make test-wasm-build-check`・`make wasm-backend-check`・`make test-wasm-backend-check`・`make test-wasm-compile-probe-check` |

- `verify` は `make build-profiles` の代わりに `make build-profiles-shard-check` と `make test-build-profiles-shard-check` を呼ぶ
- `ci-complete` の `needs` は 11 件になった。`verify-macos` は引き続き `make build-profiles`（全部）を流す

## 今の値の補い（macOS の `build-profiles` の分割）

記録時点の表と既存の節は書き換えない。以下は本 PR の変更を当てた今の値。ほかの文書の記録で、`verify-macos` が `make build-profiles` を呼ぶと書いた箇所は記録時点の値である。

| 表の行 | 前の値 → 今の値 | 確かめ方 |
| ------ | --------------- | -------- |
| `verify-macos` の「呼ぶ make」 | `make build-profiles`（全部） → `make build-profiles-shard-2`（check 名は変えていない） | `grep -n 'run: make build-profiles-shard-' .github/workflows/ci.yml` |
| `test-hooks-macos` の「呼んでいるもの」 | フックと手順のスクリプトの試験 → 続けて toolchain の導入と `make build-profiles-shard-1`（check 名と `ci-complete` の `needs` は変えていない） | 同上 |

