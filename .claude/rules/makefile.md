---
paths:
  - "Makefile"
  - "scripts/*.sh"
description: >
  Makefile と scripts/*.sh（scripts/hooks/ を除く）を編集する際の方針。Makefile は scripts/ を呼ぶだけの
  薄い入口とし、処理の定義は scripts/ に置く。ターゲットを増減するときの同期点と、各ターゲットの契約を規定する。
---

# Makefile / scripts 編集ルール

`scripts/hooks/**` と `lefthook.yml` は [git-hooks.md](./git-hooks.md) の担当。本ファイルは扱わない。
詳細な設計指針は make スキル（`.claude/skills/make`）を参照する。

## 基本方針

- Makefile は**薄い入口**。レシピは `@scripts/<name>.sh` か、言語ネイティブの 1 行コマンドのみ
- 複数行・条件分岐・`for`・環境依存の処理は `scripts/` の bash スクリプトへ置く
- 中身の無いターゲット（`@true` 等）は置かない（呼び出し元が終了コードを信用してしまう）
- GNU Make 3.81（macOS 標準）互換。`.ONESHELL`・`.RECIPEPREFIX` 等の 3.82+ 専用機能は使わない
- `.DEFAULT_GOAL := help` を維持する。一覧は各ターゲット行の `## ` コメントから生成される

## ターゲットを追加・改名・削除するとき

1. `.PHONY` を更新する
2. `## ` コメントを書く（無いターゲットは `make help` に出ない）
3. `scripts/help.sh`（Make 非依存の一覧）を同じ変更で同期する
4. 呼び出し元を洗い出して更新する: `grep -rn "make " .github .claude docs README.md CLAUDE.md AGENTS.md lefthook.yml scripts`
5. `make help` と `make -n <target>` で確認する
6. 「既存ターゲットの契約」の表に行を足す・直す（削除なら消す）

## 新規スクリプトの規約

- 先頭に `#!/usr/bin/env bash` と `set -euo pipefail`、`scripts/lib.sh` を `source` する
- 引数を取らないなら `reject_args`、必須コマンドは `require_cmd` を使う
- 実行権限を付与し（`chmod +x`）、`shellcheck` を通す（`make check` が `scripts/**/*.sh` を検査する）
- エラー出力は英語（既存の `lib.sh` に合わせる）。人向けのコメントは日本語

## 既存ターゲットの契約

この表の行のうち、次のターゲットの行は、そのスクリプト（wasm と依存・層の境界の行は、行が入力に使う `scripts/build-profiles.sh` と、行のターゲットが呼ぶ `scripts/deps-check.sh`・`scripts/public-api-check.sh` も）の編集時だけ読み込まれる別のファイルへ原文のまま移した。行を足す・直すときは、該当するファイルの表を直す。

| ターゲット | 移動先 |
| --- | --- |
| `wasm-verify`・`wasm-size`・`test-wasm-size`・`wasm-build-check`・`test-wasm-build-check`・`wasm-backend-check`・`test-wasm-backend-check`・`wasm-compile-probe-check`・`test-wasm-compile-probe-check`・`wasm-node-check`・`test-wasm-node-check`・`wasm-web-load-check`・`test-wasm-web-load-check`・`wasm-bundler-load-check`・`test-wasm-bundler-load-check` | [makefile-wasm.md](./makefile-wasm.md) |
| `public-api-check`・`public-name-check`・`public-api-webgpu-check`・`test-public-api-check`・`public-api-sdk-check`・`test-public-api-sdk-check`・`doctest-error-code-check`・`test-doctest-error-code-check`・`test-public-api-webgpu-check`・`test-public-name-check`・`test-public-api-diff`・`test-publish-check` | [makefile-public-api.md](./makefile-public-api.md) |
| `deny`・`deps-check`・`test-deps-check`・`core-deps-check`・`test-core-deps-check`・`exec-deps-check`・`test-exec-deps-check`・`exec-surface-check`・`test-exec-surface-check`・`dep-graph-wgpu-check`・`test-dep-graph-wgpu-check`・`profile-dep-graph-check`・`test-profile-dep-graph-check`・`profile-dep-graph-positive-control`・`test-profile-dep-graph-positive-control`・`profile-test-count-check`・`test-profile-test-count-check`・`baseline-positive-control`・`test-baseline-positive-control`・`upper-layer-check`・`test-upper-layer-check`・`upper-source-check`・`test-upper-source-check`・`publish-config-check`・`test-publish-config-check` | [makefile-deps-layers.md](./makefile-deps-layers.md) |
| `test-inventory-trace-check`・`test-texture-format-key-check`・`feature-key-check`・`test-feature-key-check`・`test-session-record-check`・`test-perf-record-check`・`test-metal-session`・`test-record-summary`・`ci-frame-check`・`test-ci-frame-check`・`test-rerun-compare`・`test-spirv-repro-check`・`inventory-trace-check` | [makefile-records.md](./makefile-records.md) |

このファイルに残す行（下の表）: `check`・`verify`・`build-profiles`・`darwin-clippy`・`gl-target-check`・`test-gl-target-check`・`gl-windows-clippy`・`test-gl-windows-clippy`・`measure-verify`・`baseline-verify`・`test-hooks`・`doctor`・`setup`。新しいターゲットの行は、主題の合うファイルの表に足す（合うものが無ければ下の表に足す）。

| ターゲット | 契約 |
| ---------- | ---- |
| `check` | editorconfig-checker + shellcheck。ソースを変更しない。ツール未導入は成功扱いにせず失敗 |
| `verify` | `cargo fmt --check` + clippy（`-D warnings`）+ test。ソースを変更しない（整形は別途 `cargo fmt --all`） |
| `build-profiles` | feature の組ごとの build / clippy / test と exec・upper の feature なしと `native-blocking-wait` 付きの clippy・test と exec の `fault-injection` 付きの clippy・test と wasm32 の check（contract に加え exec・upper、exec は `fault-injection` 付きも）・契約の crate の wasm32 の lint。ソースを変更しない。wasm32 の target 未導入は失敗（skip しない） |
| `build-profiles-shard-1`・`build-profiles-shard-2` | `build-profiles` の分担（`scripts/build-profiles.sh --shard <n>`）。2 つを合わせると `build-profiles` の呼び出しと一致する。組を足すと自動でどちらかに入る。新しい節は `if in_shard <n>` で 1 つの分担に入れる。CI は `build-profiles-1`・`build-profiles-2`（ubuntu）と `test-hooks-macos`・`verify-macos`（macOS）の各ジョブが呼ぶ |
| `build-profiles-shard-check`・`test-build-profiles-shard-check` | 分担に漏れ・重複・空が無く `ci.yml` が ubuntu と macOS のそれぞれで各分担を 1 回ずつ呼ぶことの検査と、その回帰テスト（偽の cargo。何もビルドしない）。終了コード 0 合格・1 違反・2 誤用か前提の不足。CI の `verify` ジョブが呼ぶ |
| `darwin-clippy` | macOS 向け（`aarch64-apple-darwin`）の clippy（`-D warnings`。`--all-targets`。workspace の `--all-features`、契約の crate の `backend-metal` だけの組、契約の crate の `backend-vulkan` を含む 3 組〈既定の feature なし〉の計 5 回）を Linux でも流す型検査（リンク・実行はしない）。ソースを変更しない。macOS でだけ使う依存が手元に無ければ、初回は依存の取得が要る。target 未導入は失敗（skip しない。終了コード 2）。CI の `verify` ジョブが target を入れた後に呼ぶ |
| `gl-target-check` | GL と DX12 の compute の背後実装のモジュールの型検査。`x86_64-unknown-linux-gnu` と `x86_64-pc-windows-msvc` の 2 つの target の依存を `cargo fetch --locked` で取得してから、一時の crate を `cargo check --offline` し、試験の表の行ごとに `record:` を出す。引数なし。ソースを変更しない（出力先は `target/gl-target-check`）・依存が取得済みならネットワーク不要。終了コード 0 全行 ok・1 ng あり・2 誤用か前提の不足（target 未導入と依存の取得の失敗を含む。skip せず、導入もしない）。CI の `verify` ジョブが target を入れた後に呼ぶ |
| `test-gl-target-check` | `gl-target-check` の回帰テスト。偽の cargo で判定・引数・環境変数・出力を、一時 workspace の写しの実物の cargo で全行と子の `cfg` を外す陽性対照を確かめる。実物の部分は cargo と `x86_64-unknown-linux-gnu`・`x86_64-pc-windows-msvc` の target が要り、未導入は失敗（skip しない）。依存が取得済みならネットワーク不要・リポジトリのファイルを変更しない。CI の `verify` ジョブが target を入れた後に呼ぶ |
| `gl-windows-clippy` | Windows 向け（`x86_64-pc-windows-msvc`）の clippy（`-D warnings`。契約の crate の `--all-targets --no-default-features --features backend-gl`、共通の crate の `--all-targets --no-default-features --features ext-interop`、契約の crate の `--all-targets --no-default-features --features contract-core,cpu-isa,cpu-ops,backend-dx12-compute` の 3 組）を Linux でも流す型検査（リンク・実行はしない）。引数なし。ソースを変更しない。target 未導入は失敗（skip しない。終了コード 2）。CI の `verify` ジョブが target を入れた後に呼ぶ |
| `test-gl-windows-clippy` | `gl-windows-clippy` の回帰テスト。偽の cargo・rustup で引数・終了コード・target 未導入・誤用を、一時 workspace の写しの実物の cargo で合格と、`wgl` の子・共通の crate の `cfg(windows)` の欄・DX12 の compute のモジュールに違反を足す陽性対照を確かめる。実物の部分は cargo と `x86_64-pc-windows-msvc` の target が要り、未導入は失敗（skip しない）。ネットワーク不要・リポジトリのファイルを変更しない。CI の `verify` ジョブが target を入れた後に呼ぶ |
| `measure-verify` | 測定専用の別 workspace（`measure/`）の `cargo fmt --check` + clippy（`-D warnings`）+ test（`--locked`）+ `deps-check.sh --allow-path-root crates measure/Cargo.toml`。ソースを変更しない・ネットワーク不要。ツール未導入は失敗。CI の `deny-wasm` ジョブが呼ぶ。回帰テストは持たない（検査本体を持たず既存の道具を順に呼ぶ入口のため） |
| `baseline-verify` | 比較基準の別 workspace（`baseline-wgpu/`）の `cargo fmt --check` + clippy（`-D warnings`）+ test（`--locked`。`--all-features` なし）。ソースを変更しない・ネットワーク不要。ツール未導入は失敗。CI の `deny` ジョブが呼ぶ。回帰テストは持たない（検査本体を持たず既存の道具を順に呼ぶ入口のため） |
| `test-hooks` | `scripts/hooks/` の回帰テスト（bash + git のみ） |
| `doctor` | 診断のみ。何も導入しない |
| `setup` | Git hooks 有効化と `.env` 作成。再実行可（冪等） |

CI（`.github/workflows/ci.yml`）はこれらのターゲットを呼ぶ。名前・引数・終了コードを変えるときは CI も同じ PR で更新する。
