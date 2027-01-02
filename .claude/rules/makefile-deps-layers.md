---
paths:
  - "scripts/deny.sh"
  - "scripts/deps-check.sh"
  - "scripts/test-deps-check.sh"
  - "scripts/core-deps-check.sh"
  - "scripts/test-core-deps-check.sh"
  - "scripts/exec-deps-check.sh"
  - "scripts/test-exec-deps-check.sh"
  - "scripts/exec-surface-check.sh"
  - "scripts/test-exec-surface-check.sh"
  - "scripts/dep-graph-wgpu-check.sh"
  - "scripts/test-dep-graph-wgpu-check.sh"
  - "scripts/profile-dep-graph-check.sh"
  - "scripts/test-profile-dep-graph-check.sh"
  - "scripts/profile-dep-graph-positive-control.sh"
  - "scripts/test-profile-dep-graph-positive-control.sh"
  - "scripts/profile-test-count-check.sh"
  - "scripts/test-profile-test-count-check.sh"
  - "scripts/baseline-positive-control.sh"
  - "scripts/test-baseline-positive-control.sh"
  - "scripts/upper-layer-check.sh"
  - "scripts/test-upper-layer-check.sh"
  - "scripts/upper-source-check.sh"
  - "scripts/test-upper-source-check.sh"
  - "scripts/publish-config-check.sh"
  - "scripts/test-publish-config-check.sh"
  - "scripts/build-profiles.sh"
  - "scripts/public-api-check.sh"
description: >
  Makefile のターゲットの契約のうち、依存と層の境界の検査（deny・deps-check・core-deps-check・exec-deps-check・exec-surface-check・dep-graph-wgpu-check・profile-dep-graph-check・陽性対照・profile-test-count-check・upper-layer-check・upper-source-check とその回帰テスト）。
  makefile.md の「既存ターゲットの契約」から分けた。
---

# Makefile / scripts 編集ルール: 依存と層の境界のターゲットの契約

[makefile.md](./makefile.md) の「既存ターゲットの契約」から分けた表の行（原文のまま）。基本方針・ターゲットの追加と改名と削除の手順・新規スクリプトの規約と、表の後の注記は makefile.md にある。

| ターゲット | 契約 |
| ---------- | ---- |
| `deny` | cargo-deny の検査 + workspace の path が `crates/` の外を指さないことの検査（TASK-6）+ 製品の workspace の依存グラフの wgpu 系 crate の検査（`dep-graph-wgpu-check.sh`。TASK-11 のポインタ。python3・git が要る）+ 契約の crate のプロファイルごとの依存グラフの検査と陽性対照（`profile-dep-graph-check.sh`・`profile-dep-graph-positive-control.sh`。TASK-228 のポインタ）+ `measure/`・`baseline-wgpu/`・`wasm/` の cargo-deny（`baseline-wgpu/` は `baseline-wgpu/deny.toml` を `--config` で明示。他はルートの `deny.toml`）+ `baseline-wgpu/`・`wasm/` の deps-check（TASK-27・TASK-22。`wasm/` は `--allow-path-root crates`。jq が要る・ビルドはしない） |
| `deps-check` | 依存の版指定が `=x.y.z` の完全固定かと承認の記録（`deps-approved.toml`）との一致の検査（cargo metadata + jq）。`--allow-path-root <dir>` を付けた直接実行だけ、`<dir>` 配下への path 依存を免除する（`wasm/`・`measure/` の検査用。make ターゲットは付けない）。ソースを変更しない・ネットワーク不要。ツール未導入は失敗、違反は終了コード 1 |
| `test-deps-check` | `scripts/deps-check.sh` の回帰テスト。一時ディレクトリの fixture だけを使い、リポジトリのファイルを変更しない・ネットワーク不要。ツール未導入は失敗（skip しない） |
| `core-deps-check` | 共通の crate（`crates/core`）が宣言する外部の crate の一覧が決められた一覧と完全に一致することと、その feature が契約の crate の同じ名前の feature から転送されていることの検査（TASK-258 のポインタ）。cargo metadata の依存の宣言と feature を読む（`--metadata-json <path>` なら渡した metadata だけで cargo・git を呼ばない）。期待の一覧はスクリプトの 1 か所だけに持つ。ソースを変更しない・ネットワーク不要。標準出力は `scanned:` の行と締めの `record:`。終了コード 0 違反なし・1 違反あり・2 誤用または前提の不足または読み切れない入力。python3・cargo・git 未導入は失敗（skip しない）。CI の deny ジョブも実行する |
| `test-core-deps-check` | `scripts/core-deps-check.sh`（TASK-258 のポインタ）の回帰テスト。合成 cargo metadata の節（合格・依存の違反・feature の違反・誤用）、偽の git / cargo と PATH を絞った環境の節、実行時に一時ディレクトリへ作る一時 workspace で実物の cargo metadata を通す節（外部の crate を足すと落ちること）、実物のリポジトリの節。リポジトリのファイルを変更しない・ネットワーク不要。判定は終了コード + 出力の部分一致。python3・cargo・git 未導入は失敗（skip しない）。CI の deny ジョブも実行する |
| `exec-deps-check` | 下-2 の crate（`crates/exec`）の依存の向きの検査（TASK-259 のポインタ）。依存の宣言（cargo metadata）・依存グラフ（cargo tree）・ソースの crate 名と、feature が転送だけであること・`src/lib.rs` の `#![forbid(unsafe_code)]` の 5 つを当てる（`--metadata-json <path> --tree-text <path>` なら渡した 2 つだけで cargo・git を呼ばない。片方だけは誤用）。終了コード 0 合格・1 違反・2 誤用または前提の不足または読み切れない入力。標準出力の `record:` の行に件数、合格時は `ok:` の行。ソースと `Cargo.lock` を変更しない・ネットワーク不要。python3・cargo・git 未導入は失敗（skip しない）。`make deny` には含めない。CI の deny ジョブも実行する |
| `test-exec-deps-check` | `scripts/exec-deps-check.sh`（TASK-259 のポインタ）の回帰テスト。合成 metadata・tree の節（合格・依存の宣言の違反・依存グラフの違反・ソースの違反・誤用）、偽の git / cargo と PATH を絞った環境の節、実行時に一時ディレクトリへ作る一時 workspace で実物の cargo metadata / cargo tree を通す節（向きの違う依存・転送でない feature・宣言の欠けを 1 つ足すと落ちること）、実物のリポジトリの節。リポジトリのファイルを変更しない・製品の依存が取得済みであること以外ネットワーク不要。判定は終了コード + 出力の部分一致。python3・cargo・git 未導入は失敗（skip しない）。CI の deny ジョブも実行する |
| `exec-surface-check` | 下-2 の crate（`crates/exec`）のソースの環境変数・ファイルの読み取りの字句の検査（TASK-923 のポインタ）。crate ディレクトリの下のすべての `.rs` を生のテキストで数える（`--crate-dir <dir>` で差し替え可）。加えて既定の feature と all-features の rustdoc の JSON の試験用の口の名前と、既定の feature の操作を実行する関数の戻り値の型・一覧に無い公開の関数と、両方の組の公開の引数・戻り値・欄に現れるシェーダー・成果物の型と引数の `str` を数える（cargo を呼ぶ。`--json-default <path> --json-all <path>` なら渡した JSON だけで cargo を呼ばない。`--workspace-dir <dir>` なら <dir> を cargo の作業ディレクトリにして <dir>/crates/exec を走査する）。標準出力に `scanned:` の行と締めの `record:`。終了コード 0 合格・1 違反・2 誤用または前提の不足または読み切れない入力。python3・cargo・git 未導入は失敗（skip しない）。ソースを変更しない・ネットワーク不要。CI の deny ジョブも実行する |
| `test-exec-surface-check` | `scripts/exec-surface-check.sh`（TASK-923 のポインタ）の回帰テスト。合成の rustdoc の JSON の場面（公開の面の名前の足し引き・戻り値の型・一覧に無い公開の関数・シェーダー・成果物の型と引数の `str`・不正な JSON）、実物の `crates/exec` を一時ディレクトリへ写して 1 か所だけ字句を足した変異体、実物の下-2 を写した一時 workspace の変異体、陰性の対照、誤用の入力を確かめる。リポジトリのファイルを変更しない・ネットワーク不要。判定は終了コード + 出力の部分一致。python3・cargo 未導入は失敗（skip しない）。CI の deny ジョブも実行する |
| `dep-graph-wgpu-check` | 製品の workspace の依存グラフ（全 feature・全 target）の wgpu 系 crate を狭い定義と広い定義で数えて検査する（TASK-11 のポインタ）。件数は標準出力の `record:` の行に出す。終了コード 0 合格・1 違反・2 誤用または前提の不足。ソースを変更しない・ネットワーク不要。python3・cargo・git 未導入は失敗（skip しない）。`make deny`（`scripts/deny.sh`）が呼ぶので、CI の `deny` ジョブの `make deny` の中で流れる（別ステップにしない） |
| `test-dep-graph-wgpu-check` | `scripts/dep-graph-wgpu-check.sh`（TASK-11 のポインタ）の回帰テスト。合成 JSON・合成 tree の節（2 定義とも 0 件・狭い定義 1 件・広い定義だけ 1 件の失敗・読めない入力は終了コード 2）と、実行時に一時ディレクトリへ作る合成 path crate の一時 workspace で実物の `cargo metadata` / `cargo tree` を通す節（比較基準の `baseline-wgpu/` ではない）。偽の cargo / git と PATH を絞った環境でツール未導入も確かめる。リポジトリのファイルを変更しない・ネットワーク不要。判定は終了コード + 出力の部分一致。python3・cargo・git 未導入は失敗（skip しない）。CI の `deny` ジョブが呼ぶ |
| `profile-dep-graph-check` | 契約の crate（`fandhe-silicon-contract`）をプロファイルの feature の組にした依存グラフ（`cargo tree -e normal,build,dev`。CpuOnly・ComputeOnly の Metal・Graphics の Vulkan・Graphics と相互運用の組は `--target all`、DX12 の compute の組とそれに Vulkan の描画を足した組は `--target x86_64-pc-windows-msvc`。D3D12・DXC の crate 名は全部の組で、wgpu 系は DX12 の 2 組で判定し、DX12 の 2 組が許す SDK は描画を足した組の `ash`・`libloading` だけ。ComputeOnly の Metal の組は `-e features`〔逆向きを含む〕で `objc2-metal` の per-header feature も数え、Graphics の Vulkan の組は SDK のうち `ash`・`libloading` だけを許し、Graphics と相互運用の組は `ash`・`cudarc`・`libloading` だけを許す）で、判定に使う crate 名を数えて検査する（TASK-228・TASK-229 のポインタ）。件数は標準出力の `record:`・`count:` の行に出す。`--tree-text <path> --profile <name>` なら渡した tree だけを数えて cargo・git を呼ばない（per-header feature を数えるプロファイルは `--features-text <path>` が必須、他は受け付けない）。`--extra-judged-crate <名前>` は確かめ用の opt-in で、全プロファイルの判定の名前の一覧の末尾に 1 件だけ足して数える（足す向きにしか働かない。既に一覧にある名前・2 回の指定・不正な文字は終了コード 2。渡したときだけ `record:`・`ok:` の末尾に `extra_judged_crate=` が付く）。ComputeOnly の Metal の組は `objc2-metal` だけを許す。比較基準の単一ビルド（`--all-features`）は判定せず、`baseline:`・`baseline-count:`・`diff:` の行で SDK の件数とプロファイルごとの差を記録する（`--tree-text` の経路は `--baseline-text <path>` を渡したときだけ。単独は誤用）。終了コード 0 合格・1 違反・2 誤用・前提の不足・読めない入力・0 件の tree。ソースと `Cargo.lock` を変更しない・ネットワーク不要。python3・cargo・git 未導入は失敗（skip しない）。`make deny`（`scripts/deny.sh`）が呼ぶので、CI の `deny` ジョブの `make deny` の中で流れる（別ステップにしない） |
| `test-profile-dep-graph-check` | `scripts/profile-dep-graph-check.sh`（TASK-228 のポインタ）の回帰テスト。合成 tree の節（0 件・違反・名前の折りたたみ・接頭辞に広げない・per-header feature の判定と記録のみ・読めない入力は終了コード 2）、偽の cargo / git と PATH を絞った環境の節、一時 workspace の実物の `cargo tree` の節（feature の組・全 target・dev の依存・per-header feature の各経路）、実物のリポジトリの節。リポジトリのファイルを変更しない・ネットワーク不要。判定は終了コード + 出力の部分一致。python3・cargo・git 未導入は失敗（skip しない）。CI のジョブからは呼ばない（手元で流す） |
| `profile-dep-graph-positive-control` | `profile-dep-graph-check.sh` の陽性対照（TASK-228・BUILD-1・BUILD-2 のポインタ）。内側を引数なしで流して終了コード 0 を基準に取り、次に `--extra-judged-crate <実物の tree に載る名前>` で判定の名前の一覧へ 1 件足して流して、終了コード 1・全プロファイルで 1 件以上・judged_total の差が件数に一致・足した名前以外の `violation:` が無いことを確かめる（通常の検査と向きが逆で、検出が合格、0 件が失敗）。足す名前は本体の 1 箇所だけに置く。終了コード 0 全プロファイルで検出・1 どれかが 0 件または基準が違反・2 誤用・前提の不足・読めない入力・想定外の終了・件数の食い違い（2 は 1 に勝つ）。内側の出力はそのまま流し直す。ソースと `Cargo.lock` を変更しない・ネットワーク不要。python3・cargo・git 未導入は失敗（skip しない）。`make deny`（`scripts/deny.sh`）が呼ぶので、CI の `deny` ジョブの `make deny` の中で流れる（別ステップにしない） |
| `test-profile-dep-graph-positive-control` | `scripts/profile-dep-graph-positive-control.sh` の回帰テスト。本体と lib.sh を一時ディレクトリへ写し、偽の内側の検査（環境変数で振る舞いを切り替える）で検出・0 件・基準の違反・fail-closed の各経路を確かめ、実物のリポジトリでも本物の本体を通す。リポジトリのファイルを変更しない・ネットワーク不要。判定は終了コード + 出力の部分一致。python3・cargo・git 未導入は失敗（skip しない）。CI のジョブからは呼ばない（手元で流す） |
| `profile-test-count-check` | 契約の crate の試験 `stub_device_profiles` を、`scripts/build-profiles.sh` の注記の行から取った 3 つのプロファイルの組に `test-support` を足した組で流し、通った本数と `graphics_` で始まる試験の本数をスクリプトの 1 か所の定数と照らす（TASK-227 のポインタ）。`build-profiles.sh` は読むだけで実行しない。組ごとに標準出力へ `record:` の行、全組合格で最終行。引数は `--build-profiles <path>`（回帰テスト用）だけ。終了コード 0 合格・1 不合格の組がある・2 誤用・cargo 無し・読めない入力。ソースを変更しない・ネットワーク不要。cargo 未導入は失敗（skip しない）。CI の `verify` と `verify-macos` ジョブが呼ぶ |
| `test-profile-test-count-check` | `scripts/profile-test-count-check.sh` の回帰テスト。合成の `build-profiles.sh` と `PATH` の先頭に置く偽の cargo だけを使い、実物の cargo は流さない。判定は終了コード + 標準出力 + 標準エラーの部分一致。途中で止めず最後に件数を出す。リポジトリのファイルを変更しない・ネットワーク不要。bash 3.2 互換。CI の `verify` ジョブが本体と同じジョブで呼ぶ |
| `baseline-positive-control` | 比較基準の別 workspace（`baseline-wgpu/`）に `dep-graph-wgpu-check.sh`（`--allow-metadata-superset` 付き）と `public-api-check.sh` を `--manifest-path` で当てる陽性対照（TASK-12 のポインタ）。内側の終了コードと `record:` の行を読み、狭い定義・広い定義・公開 API のそれぞれが 1 件以上で合格（0 件の定義があれば終了コード 1・読めない入力・食い違い・2 や想定外は終了コード 2）。片方が失敗しても両方を流し、`record:` の行をログに残す。`make deny` には含めない（`make deny` は製品の workspace だけ）。内側の cargo は `--locked` で、ソースと `Cargo.lock` を変更しない。python3・cargo・git 未導入は失敗（skip しない）。CI の `deny` ジョブが `make deny` の後のステップで呼ぶ |
| `test-baseline-positive-control` | `scripts/baseline-positive-control.sh` の回帰テスト。本体を一時ディレクトリへ写し、偽の検査で定義ごとの判定と引数の渡し方を確かめ、一時 workspace の実物の出力でも通す。python3・cargo・git が要る（無ければ失敗）・ネットワーク不要・リポジトリのファイルを変更しない。判定は終了コード + 出力の部分一致。CI の `deny` ジョブが呼ぶ |
| `upper-layer-check` | `scripts/upper-layer-check.sh`。上の層（`crates/upper`）と測定の workspace に、unsafe の不在・チップの crate の不在・直接依存の許可リスト・測定の feature の 4 つの検査を当てる（TASK-15 のポインタ）。終了コードは 0 合格・1 違反・2 誤用や前提の不足。標準出力の `record:` の行に件数を残し、合格時は `ok:` の行。python3・cargo・git 未導入は失敗（skip しない）。ソースと `Cargo.lock` を変更しない・ネットワーク不要。`make deny` には含めない。CI の `deny` ジョブが呼ぶ |
| `test-upper-layer-check` | `scripts/upper-layer-check.sh` の回帰テスト。合成の入力・ツールが無いとき・偽のコマンドと、一時 workspace の実物の cargo metadata、実物のリポジトリの合格を確かめる。python3・cargo・git が要る（無ければ失敗）・ネットワーク不要・リポジトリのファイルを変更しない。CI の `deny` ジョブが呼ぶ |
| `upper-source-check` | `scripts/upper-source-check.sh`（TASK-2387 のポインタ）。上の層（`crates/upper`）の `src/` と `build.rs` に、グローバルな状態と環境変数・ファイルの読み取りの字句の走査と、関数ごとの契約の呼び出しと失敗の構築の走査を当てる。上の層と下-2（`crates/exec`）の `src/` で、頭が `__backend_` の識別子が無いことも確かめる。`--crate-dir <dir>` で上の層として走査する crate を（`--exec-dir` が無ければ `crates/exec` は読まない）、`--exec-dir <dir>` で下-2 の crate を、`--queue-trait-file <path>` で契約の操作の名前を読む trait のファイルを差し替えられる。終了コードは 0 合格・1 違反・2 誤用や前提の不足。標準出力の `record:` の行に件数を残し、合格時は `ok:` の行。python3 未導入は失敗（skip しない）。cargo を呼ばない・ソースを変更しない・ネットワーク不要。`make deny` には含めない。CI の `deny` ジョブが呼ぶ |
| `test-upper-source-check` | `scripts/upper-source-check.sh` の回帰テスト。実物の `crates/upper`・`crates/exec` を一時ディレクトリへ写した変異体と陰性の対照・誤用の入力（契約の呼び出しと失敗の構築を含む）・実物のリポジトリの合格を確かめる。python3 未導入は失敗（skip しない）・ネットワーク不要・リポジトリのファイルを変更しない。CI の `deny` ジョブが呼ぶ |
| `publish-config-check` | `scripts/publish-config-check.sh`（TASK-1517 のポインタ）。4 つの workspace の member の数え漏れ、公開しない crate の `publish = false` と `cargo publish --dry-run` がその設定を理由に断ること、公開する crate の通常・build の依存の向きと取得元、公開する名前が crates.io の索引に無いことを照らす。`--part config` はネットワーク不要、`--part names` は索引の読み取りだけ。差し替えの口（`--metadata-dir`・`--dry-run-dir`・`--index-dir`）は script の先頭を参照。公開はせず（cargo には常に `--dry-run` と `--offline`）、認証の情報を使わない。終了コード 0 合格・1 違反・2 誤用か前提の不足（索引が読めないことを含む）。CI の `deny` ジョブが呼ぶ |
| `test-publish-config-check` | `scripts/publish-config-check.sh` の回帰テスト。合成の入力で合格・違反の種類ごと・索引の「在る」「無い」「読めない」を、偽の cargo / git で公開の操作に渡る引数と環境を、script の字面で引数の並びを確かめる。python3 が要る（無ければ失敗）。実物の cargo とネットワークは使わない。一時フォルダは `target/publish-config-check/` の下に作り、消さない（`cargo clean` で消える）。CI の `deny` ジョブが呼ぶ |
