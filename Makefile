# 開発用 Makefile。変更時は .claude/rules/makefile.md に従う。
#
# Make は scripts/*.sh を呼ぶだけの薄い入口であり、処理の定義は scripts/ 側にのみ置く
# （各レシピは 1 行の呼び出しに限定し、ここでチェック内容を二重定義しない）。
# Make を使わない場合の同等コマンドは scripts/help.sh を参照。
#
# GNU Make 3.81（macOS 標準）で動作確認済み。3.82+ 専用機能（.ONESHELL・.RECIPEPREFIX 等）は使わない。
#
# 使い方: `make help`（既定ターゲット）でターゲット一覧を表示する。
# 一覧は下記の `## ` コメントから生成されるため、`## ` の無いターゲットは表示されない。
# ターゲットを追加・改名・削除したら scripts/help.sh も同じ変更で更新すること。
#
# Rust の品質ゲートは verify（fmt --check / clippy / test）と deny（cargo-deny）に分ける。
# 中身の無いターゲット（`@true` 等）は呼び出し元が終了コードを信用してしまうため置かない。

.DEFAULT_GOAL := help

.PHONY: help test-publish-config-check publish-config-check doctest-error-code-check test-doctest-error-code-check public-api-webgpu-check test-public-api-webgpu-check doctor setup check verify build-profiles build-profiles-shard-1 build-profiles-shard-2 build-profiles-shard-check test-build-profiles-shard-check darwin-clippy gl-target-check test-gl-target-check gl-windows-clippy test-gl-windows-clippy deny baseline-positive-control test-baseline-positive-control upper-layer-check exec-deps-check test-exec-deps-check exec-surface-check test-exec-surface-check test-upper-layer-check upper-source-check test-upper-source-check dep-graph-wgpu-check profile-dep-graph-check test-profile-dep-graph-check profile-dep-graph-positive-control test-profile-dep-graph-positive-control profile-test-count-check test-profile-test-count-check measure-verify baseline-verify wasm-verify wasm-size test-wasm-size wasm-build-check test-wasm-build-check wasm-backend-check test-wasm-backend-check wasm-compile-probe-check test-wasm-compile-probe-check deps-check test-deps-check inventory-trace-check test-inventory-trace-check test-texture-format-key-check feature-key-check test-feature-key-check test-session-record-check test-perf-record-check test-metal-session test-record-summary ci-frame-check test-ci-frame-check public-api-check test-public-api-check public-api-sdk-check test-public-api-sdk-check core-deps-check test-core-deps-check test-dep-graph-wgpu-check public-name-check test-public-name-check test-public-api-diff test-publish-check test-rerun-compare test-spirv-repro-check wasm-node-check test-wasm-node-check wasm-web-load-check test-wasm-web-load-check wasm-bundler-load-check test-wasm-bundler-load-check test-hooks

help: ## このヘルプを表示する（Make 非依存の一覧: scripts/help.sh）
	@awk 'BEGIN {FS = ":.*## "} /^[a-zA-Z0-9_-]+:.*## /{printf "  \033[36mmake %-10s\033[0m %s\n", $$1, $$2}' $(firstword $(MAKEFILE_LIST))

doctor: ## 開発環境を診断する（読み取りのみ・何も導入しない）。直接: scripts/doctor.sh
	@scripts/doctor.sh

setup: ## Git hooks を有効化し .env を雛形から作成する（再実行可）。直接: scripts/setup.sh
	@scripts/setup.sh

check: ## editorconfig-checker + shellcheck（ソースは変更しない）。直接: scripts/check.sh
	@scripts/check.sh

verify: ## cargo fmt --check + clippy（-D warnings）+ test（ソースは変更しない。試験の枠の記録から集計の表を標準出力に出す）。直接: scripts/verify.sh
	@scripts/verify.sh

build-profiles: ## feature の組ごとの build / clippy / test（exec・upper を含む）と wasm32 の check・wasm-abi の 2 版の release ビルド（ソースは変更しない）。直接: scripts/build-profiles.sh
	@scripts/build-profiles.sh

build-profiles-shard-1: ## build-profiles の分担 1（NATIVE_SETS の偶数番目と core。CI の build-profiles-1・test-hooks-macos ジョブ）。直接: scripts/build-profiles.sh --shard 1
	@scripts/build-profiles.sh --shard 1

build-profiles-shard-2: ## build-profiles の分担 2（残りの NATIVE_SETS と既定の組・全 feature・exec・upper・wasm32。CI の build-profiles-2・verify-macos ジョブ）。直接: scripts/build-profiles.sh --shard 2
	@scripts/build-profiles.sh --shard 2

build-profiles-shard-check: ## build-profiles の分担に漏れ・重複・空が無く ci.yml が ubuntu と macOS の両方で全部を呼ぶことの検査（偽の cargo。何もビルドしない。CI の verify ジョブ）。直接: scripts/build-profiles-shard-check.sh
	@scripts/build-profiles-shard-check.sh

test-build-profiles-shard-check: ## build-profiles-shard-check の回帰テスト（合成の木と偽の cargo。ネットワーク不要。CI の verify ジョブ）。直接: scripts/test-build-profiles-shard-check.sh
	@scripts/test-build-profiles-shard-check.sh

deny: ## cargo deny check（advisories / bans / licenses / sources）+ path 検査 + 依存グラフの wgpu 系の検査（dep-graph-wgpu-check。python3・git も要る）+ 契約の crate のプロファイルごとの依存グラフの検査と陽性対照（profile-dep-graph-check・profile-dep-graph-positive-control）+ 別 workspace の監査。直接: scripts/deny.sh
	@scripts/deny.sh

measure-verify: ## 測定専用の別 workspace（measure/）の fmt --check / clippy（-D warnings）/ test / 依存の検査（cargo + jq。ソースは変更しない・ネットワーク不要・CI の deny-wasm ジョブも実行する）。直接: scripts/measure-verify.sh
	@scripts/measure-verify.sh

baseline-verify: ## 比較基準の別 workspace（baseline-wgpu/）の fmt --check / clippy（-D warnings）/ test（cargo。ソースは変更しない・ネットワーク不要・CI の deny ジョブも実行する）。直接: scripts/baseline-verify.sh
	@scripts/baseline-verify.sh

wasm-verify: ## wasm32 向けの別 workspace（wasm/）の fmt --check / clippy（ホストと wasm32、-D warnings）/ test / wasm32 の build / `crates/core` と `crates/exec`・`crates/upper` の試験の wasm32 型検査 / `crates/contract` の試験の wasm32 型検査 / `crates/contract` の試験の wasm32 の simd128 の構成の clippy（`-D warnings`） / wasm32 のコンパイル試験の検査 / `crates/` の simd128 の cfg の検査 / 依存の検査（cargo + jq。ソースは変更しない・初回は依存の取得が要る・CI の deny-wasm・wasm-arm64 ジョブも実行する）。直接: scripts/wasm-verify.sh
	@scripts/wasm-verify.sh

wasm-size: ## wasm-bindgen の glue を含めた成果物の量（gzip 後）を 8 組で測って閾値と比べる（bash + python3 + cargo + wasm-bindgen の CLI 0.2.128。欠けた組は not-run で終了コード 1・前提の不足は 2・ネットワーク不要。手元と CI の wasm-arm64 ジョブ用で CI の deny ジョブは呼ばない）。期待の export（`REQUIRED_EXPORTS` の 7 名）を各組の成果物が持つことも確かめる（`--require-exports` を付けて呼ぶ。足りない組は not-run（missing-export）、数えない余分の項目がある組は not-run（unexpected-output）で終了コード 1）。直接: scripts/wasm-size.sh [--require-exports] [--from-dir <dir>]
	@scripts/wasm-size.sh --require-exports

deps-check: ## 依存の版指定が =x.y.z の完全固定で、承認の記録（deps-approved.toml）と一致するかを検査する（cargo metadata + jq。ソースは変更しない）。直接: scripts/deps-check.sh
	@scripts/deps-check.sh

test-deps-check: ## scripts/deps-check.sh 自体の回帰テスト（一時 workspace の fixture。cargo + jq + python3。ネットワーク不要）。直接: scripts/test-deps-check.sh
	@scripts/test-deps-check.sh

inventory-trace-check: ## 一覧の鍵が項目ファイルに現れるかを検査する（ファイル単位。行単位は直接実行で --item-rows。要 private submodule の取得。CI では実行しない。ソースは変更しない）。直接: scripts/inventory-trace-check.sh
	@scripts/inventory-trace-check.sh

test-inventory-trace-check: ## scripts/inventory-trace-check.sh 自体の回帰テスト（合成 fixture。bash + python3。ネットワーク不要・docs/spec の取得は不要）。直接: scripts/test-inventory-trace-check.sh
	@scripts/test-inventory-trace-check.sh

test-texture-format-key-check: ## scripts/texture-format-key-check.sh 自体の回帰テスト（合成の入力。bash + python3。cargo があれば example の実物の出力の形も確かめる。ネットワーク不要・docs/spec の取得は不要）。検査本体は引数が要るので make ターゲットを持たない（直接: scripts/texture-format-key-check.sh --enumerate-json <path> --enumerate-list <key> --enumerate-item <key>）。直接: scripts/test-texture-format-key-check.sh
	@scripts/test-texture-format-key-check.sh

feature-key-check: ## 機能の問合せの鍵の一覧を機能一覧の CSV に突き合わせて検査する（要 private submodule の取得。--keys 省略時は cargo で example を実行する。CI では実行しない。ソースは変更しない）。直接: scripts/feature-key-check.sh
	@scripts/feature-key-check.sh

test-feature-key-check: ## scripts/feature-key-check.sh 自体の回帰テスト（合成の入力。bash + python3。cargo があれば example の実物の出力の形も確かめる。ネットワーク不要・docs/spec の取得は不要）。直接: scripts/test-feature-key-check.sh
	@scripts/test-feature-key-check.sh

test-session-record-check: ## scripts/session-record-check.sh 自体の回帰テスト（合成 fixture。bash + python3。ネットワーク不要）。検査本体は引数が要るので make ターゲットを持たない（直接: scripts/session-record-check.sh <path>）。直接: scripts/test-session-record-check.sh
	@scripts/test-session-record-check.sh

test-perf-record-check: ## scripts/perf-record-check.sh 自体の回帰テスト（合成 fixture。bash + python3。cargo・ネットワーク不要）。検査本体は引数が要るので make ターゲットを持たない（直接: scripts/perf-record-check.sh <path>）。直接: scripts/test-perf-record-check.sh
	@scripts/test-perf-record-check.sh

test-metal-session: ## scripts/metal-session.sh 自体の回帰テスト（macOS のコマンドは偽のコマンドで差し替える。bash + python3 + git。ネットワーク不要・Linux でも流れる）。本体はサブコマンドと引数が要るので make ターゲットを持たない（直接: scripts/metal-session.sh <probe|run|redact|scan>）。直接: scripts/test-metal-session.sh
	@scripts/test-metal-session.sh

wasm-node-check: ## wasm32 の .wasm を wasm-bindgen の glue 越しに Node で呼び、結果を参照と照合して行ごとに match / mismatch / not-run を出す土台（Node v24.13.0 と wasm-bindgen の CLI が要る実物の実行。CI の wasm-arm64 ジョブが呼ぶ）。直接: scripts/wasm-node-check.sh [--wasm <path>] [--wasm-simd128 <path>] [--cases <path>] [--output-dir <dir>] [--record-dir <dir> --record-combination <name>] / scripts/wasm-node-check.sh --recount <dir> [--expect-cases <cases.json>]（書き出しは選んだときだけ。選ばなければ出力と終了コードは不変）
	@scripts/wasm-node-check.sh

test-wasm-node-check: ## scripts/wasm-node-check.sh 自体の回帰テスト（偽の node・wasm-bindgen・cargo と合成の結果。run-glue.cjs は本物の node で偽の glue を読ませる。bash + python3 + node。ネットワーク不要）。直接: scripts/test-wasm-node-check.sh
	@scripts/test-wasm-node-check.sh

wasm-web-load-check: ## wasm-bindgen の --target web の出力を Node で読み込み、4 組 × 11 項目の行を出す検査（bash + python3 + node v24.13.0 + cargo + wasm-bindgen の CLI。終了コード 0・1・2。CI の wasm-arm64 ジョブが呼ぶ）。直接: scripts/wasm-web-load-check.sh [--from-dir <dir>]
	@scripts/wasm-web-load-check.sh

test-wasm-web-load-check: ## scripts/wasm-web-load-check.sh 自体の回帰テスト（偽の node・cargo・wasm-bindgen と、本物の node で偽の glue を読む。bash + python3 + node・ネットワーク不要・リポジトリのファイルは変更しない。CI の deny-wasm ジョブも実行する）。直接: scripts/test-wasm-web-load-check.sh
	@scripts/test-wasm-web-load-check.sh

wasm-bundler-load-check: ## wasm-bindgen の --target bundler の出力を Rspack で束ねて Node で読み込み、4 組 × 11 項目の行を出す検査（bash + python3 + node v24.13.0 + cargo + wasm-bindgen の CLI + wasm/node/bundler の npm ci。終了コード 0・1・2。CI の wasm-arm64 ジョブが呼ぶ）。直接: scripts/wasm-bundler-load-check.sh [--from-dir <dir>]
	@scripts/wasm-bundler-load-check.sh

test-wasm-bundler-load-check: ## scripts/wasm-bundler-load-check.sh 自体の回帰テスト（偽の node・cargo・wasm-bindgen と、本物の node で偽の glue を読む。bash + python3 + node・ネットワーク不要・リポジトリのファイルは変更しない。CI の deny-wasm ジョブも実行する）。直接: scripts/test-wasm-bundler-load-check.sh
	@scripts/test-wasm-bundler-load-check.sh

test-record-summary: ## scripts/record-summary.sh（試験の枠の記録の部品から集計の表を出す）と scripts/verify.sh の記録の扱いの回帰テスト（合成の部品と偽の cargo。bash + python3。ネットワーク不要）。集計の本体は引数（部品のディレクトリ）が要るので make ターゲットを持たない（直接: scripts/record-summary.sh <dir>）。直接: scripts/test-record-summary.sh
	@scripts/test-record-summary.sh

ci-frame-check: ## .github/workflows/ci.yml が CI の枠の事実（集約・実行場所・失敗の扱い）を保っているかを検査する（bash + python3。ソースは変更しない・ネットワーク不要）。直接: scripts/ci-frame-check.sh [--workflow <path>]
	@scripts/ci-frame-check.sh

test-ci-frame-check: ## scripts/ci-frame-check.sh 自体の回帰テスト（合成 fixture。bash + python3。ネットワーク不要）。直接: scripts/test-ci-frame-check.sh
	@scripts/test-ci-frame-check.sh

public-api-check: ## 4 crate の公開 API に wgpu 系（wgpu*・naga）の crate の型・経路が出ていないことを、rustdoc の JSON から数えて検査し、走査した公開アイテムの数を標準出力に出す（bash + python3 + cargo + git。専用の target ディレクトリに出力しソースは変更しない・ネットワーク不要・CI の deny ジョブも実行する）。直接: scripts/public-api-check.sh [--json <path>...]
	@scripts/public-api-check.sh

public-name-check: ## 製品の crate の公開アイテムの名前に語の一覧（public-name-check.conf）の語が出ていないことを、rustdoc の JSON から数えて検査する。--source でソースの単語・呼び出しの形、--exact-fields で struct の公開フィールドの集合も数える。この入口は決定表のソース（crates/core/src/decision.rs）と DecisionInput のフィールドを渡す（bash + python3 + cargo + git。JSON は public-api-check.sh --emit-json で作る。専用の target ディレクトリに出力しソースは変更しない・ネットワーク不要・CI の deny ジョブも実行する）。直接: scripts/public-name-check.sh --config public-name-check.conf [--json <path>...] [--source <path>...] [--exact-fields <モジュール経路>::<名前>=<f1,f2,...>]
	@scripts/public-name-check.sh --config public-name-check.conf --source crates/core/src/decision.rs --exact-fields decision::DecisionInput=capability,scale,residency,scalar

public-api-webgpu-check: ## feature native-blocking-wait を外した構成で、契約のコアの公開面にブロッキング待ちの名前の公開アイテムが無いこと（内容の (1)）と、パイプライン生成の入力の形（PipelineInput の定義・Wgsl の variant・生成の関数の入力。内容の (2)）と、拡張 trait の feature ext-interop への閉じ込めと submit 系の wait 引数の形（内容の (3)）と、WebGPU の語を名前に含む公開の操作・型が無いこと（内容の (4)。TASK-155）と、SubmitToken を受ける公開の口が設定の [submit-token-ops] の名前の一覧に入っていること（内容の (5)。TASK-313）を、rustdoc の JSON から検査する（TASK-241。語・名前は public-api-webgpu-check.conf。bash + python3 + cargo + git。JSON は public-api-check.sh --emit-json で 3 回作る: --without-feature で外す feature ごとに 2 回と、(5) 用に --without-feature なしの all-features で 1 回。CI の deny ジョブも実行する）
	@scripts/public-api-webgpu-check.sh --config public-api-webgpu-check.conf

test-public-api-webgpu-check: ## public-api-webgpu-check の回帰テスト（ダミーの語の一覧の合成 JSON と、一時 workspace の実物の rustdoc の JSON。内容の (1)〜(5) を通す。TASK-241・TASK-155・TASK-313。bash + python3 + cargo + git。CI の deny ジョブも実行する）
	@scripts/test-public-api-webgpu-check.sh

test-public-name-check: ## public-name-check の回帰テスト（ダミーの語の一覧の合成 JSON・合成ソースと、一時 workspace の実物の rustdoc の JSON。bash + python3 + cargo + git・ネットワーク不要・リポジトリのファイルは変更しない・CI の deny ジョブも実行する）。直接: scripts/test-public-name-check.sh
	@scripts/test-public-name-check.sh

test-public-api-diff: ## public-api-diff の回帰テスト（合成 JSON だけ。bash + python3・cargo もネットワークも不要・リポジトリのファイルは変更しない・CI の test-hooks ジョブも実行する）。本体は比べる JSON の引数が要るため make ターゲットを持たない。直接: scripts/test-public-api-diff.sh / scripts/public-api-diff.sh <基準> <新>
	@scripts/test-public-api-diff.sh

test-publish-check: ## publish-check（crate を公開する前に流す照合）の回帰テスト（一時ディレクトリの合成の workspace と文書。bash + python3 + cargo + git・ネットワーク不要・docs/spec の取得は不要・リポジトリのファイルは変更しない・CI の test-hooks ジョブも実行する）。本体はサブコマンドと引数が要るため make ターゲットを持たない。直接: scripts/test-publish-check.sh / scripts/publish-check.sh <サブコマンド>
	@scripts/test-publish-check.sh

test-rerun-compare: ## rerun-compare の回帰テスト（合成の記録の部品だけ。bash + python3・cargo もネットワークも不要・リポジトリのファイルは変更しない・CI の test-hooks ジョブも実行する）。本体は比べる記録のディレクトリの引数が要るため make ターゲットを持たない。直接: scripts/test-rerun-compare.sh / scripts/rerun-compare.sh <前の記録> <新しい記録>
	@scripts/test-rerun-compare.sh
test-spirv-repro-check: ## spirv-repro-check の回帰テスト（偽のコマンドと合成の入力だけ。bash + python3・cargo もネットワークも不要・リポジトリのファイルは変更しない・CI の test-hooks ジョブも実行する）。本体は GLSL の引数が要るため make ターゲットを持たない。直接: scripts/test-spirv-repro-check.sh / scripts/spirv-repro-check.sh [--glslang <コマンド>] [--spirv-val <コマンド>] <名前>=<GLSL のパス>...
	@scripts/test-spirv-repro-check.sh

test-public-api-check: ## public-api-check の回帰テスト（合成 JSON と、実行時に作る一時 workspace の実物の rustdoc の JSON。bash + python3 + cargo + git・ネットワーク不要・リポジトリのファイルは変更しない・CI の deny ジョブも実行する）。直接: scripts/test-public-api-check.sh
	@scripts/test-public-api-check.sh

public-api-sdk-check: ## 製品の 4 crate の公開 API と共通の crate（crates/core）の依存宣言に、チップの SDK の crate が無いことを rustdoc の JSON と cargo metadata から数えて検査する（bash + python3 + cargo + git。JSON は public-api-check.sh --emit-json で作る。専用の target ディレクトリに出力しソースは変更しない・ネットワーク不要・CI の deny ジョブも実行する）。直接: scripts/public-api-sdk-check.sh [--json <path>...] [--metadata-json <path>]
	@scripts/public-api-sdk-check.sh

test-public-api-sdk-check: ## public-api-sdk-check の回帰テスト（合成 JSON・合成 metadata・偽のコマンドと、実行時に作る一時 workspace の実物の rustdoc の JSON と cargo metadata。bash + python3 + cargo + git・ネットワーク不要・リポジトリのファイルは変更しない・CI の deny ジョブも実行する）。直接: scripts/test-public-api-sdk-check.sh
	@scripts/test-public-api-sdk-check.sh

doctest-error-code-check: ## doctest の compile_fail,E… のエラーコードが期待どおりであることを RUSTC_BOOTSTRAP=1 の cargo test --doc で照合する（stable の rustdoc は照合しない。bash + cargo・ソースは変更しない・ネットワーク不要・CI の deny ジョブも実行する）。直接: scripts/doctest-error-code-check.sh
	@scripts/doctest-error-code-check.sh

test-doctest-error-code-check: ## doctest-error-code-check の回帰テスト（実行時に作る依存の無い一時 crate で、正しいコードは通り誤ったコードは落ちること、素の stable では誤りが通る対照を確かめる。bash + cargo・ネットワーク不要・リポジトリのファイルは変更しない・CI の deny ジョブも実行する）。直接: scripts/test-doctest-error-code-check.sh
	@scripts/test-doctest-error-code-check.sh

core-deps-check: ## 共通の crate（crates/core）が宣言する外部の crate の一覧が決められた一覧と完全に一致することと、その feature が契約の crate（crates/contract）から転送されていることを cargo metadata から検査する（bash + python3 + cargo + git・ソースは変更しない・ネットワーク不要・CI の deny ジョブも実行する）。直接: scripts/core-deps-check.sh [--metadata-json <path>]
	@scripts/core-deps-check.sh

test-core-deps-check: ## core-deps-check の回帰テスト（合成 metadata・偽のコマンドと、実行時に作る一時 workspace の実物の cargo metadata。bash + python3 + cargo + git・ネットワーク不要・リポジトリのファイルは変更しない・CI の deny ジョブも実行する）。直接: scripts/test-core-deps-check.sh
	@scripts/test-core-deps-check.sh

exec-deps-check: ## 下-2 の crate（crates/exec）の依存の向きを依存の宣言（cargo metadata）・依存グラフ（cargo tree）・ソースの crate 名で、あわせて feature の転送と lib の unsafe の禁止の宣言を検査する（bash + python3 + cargo + git・ソースは変更しない・ネットワーク不要・CI の deny ジョブも実行する）。直接: scripts/exec-deps-check.sh [--metadata-json <path> --tree-text <path>]
	@scripts/exec-deps-check.sh

test-exec-deps-check: ## exec-deps-check の回帰テスト（合成の metadata・tree、偽のコマンドと、実行時に作る一時 workspace の実物の cargo metadata / cargo tree。bash + python3 + cargo + git・製品の依存が取得済みであること以外ネットワーク不要・リポジトリのファイルは変更しない・CI の deny ジョブも実行する）。直接: scripts/test-exec-deps-check.sh
	@scripts/test-exec-deps-check.sh

exec-surface-check: ## 下-2 の crate（crates/exec）のソースの環境変数・ファイルの読み取りの字句と、既定の feature と all-features の rustdoc の JSON の試験用の口の名前と、既定の feature の操作を実行する関数の戻り値の型・一覧に無い公開の関数と、両方の組の公開の引数・戻り値・欄に現れるシェーダー・成果物の型と引数の str を数えて検査する（cargo を呼ぶ。終了コード 0 合格・1 違反・2 誤用または前提の不足。標準出力に record: の行。bash + python3 + cargo + git・ソースは変更しない・ネットワーク不要・CI の deny ジョブも実行する）。直接: scripts/exec-surface-check.sh [--crate-dir <dir>] [--workspace-dir <dir>] [--json-default <path> --json-all <path>]
	@scripts/exec-surface-check.sh

test-exec-surface-check: ## exec-surface-check の回帰テスト（合成の入力と合成の rustdoc の JSON の場面（公開の面の名前の足し引き・戻り値の型・一覧に無い公開の関数・シェーダー・成果物の型と引数の str・不正な JSON）と、実物の crates/exec を一時ディレクトリへ写した変異体と、実物の下-2 を写した一時 workspace の変異体。bash + python3 + cargo・ネットワーク不要・リポジトリのファイルは変更しない・CI の deny ジョブも実行する）。直接: scripts/test-exec-surface-check.sh
	@scripts/test-exec-surface-check.sh

dep-graph-wgpu-check: ## 製品の workspace の依存グラフの wgpu 系 crate を狭い定義と広い定義で数えて検査し、件数を record: の行に出す（bash + python3 + cargo + git。ソースは変更しない・ネットワーク不要。make deny も呼ぶ）。直接: scripts/dep-graph-wgpu-check.sh
	@scripts/dep-graph-wgpu-check.sh

test-dep-graph-wgpu-check: ## dep-graph-wgpu-check の回帰テスト（合成 JSON・合成 tree と、実行時に作る一時 workspace の実物の cargo metadata / cargo tree。bash + python3 + cargo + git・製品の依存が取得済みであること以外ネットワーク不要・リポジトリのファイルは変更しない・CI の deny ジョブも実行する）。直接: scripts/test-dep-graph-wgpu-check.sh
	@scripts/test-dep-graph-wgpu-check.sh

profile-dep-graph-check: ## 契約の crate のプロファイルごとの依存グラフ（CpuOnly・ComputeOnly の Metal・Graphics の Vulkan の組・Graphics と相互運用の組・Windows の target で数える DX12 の compute の組とそれに Vulkan の描画を足した組。D3D12・DXC の crate 名は全部の組で、wgpu 系は DX12 の 2 組で判定する。ComputeOnly の Metal の組は objc2-metal の per-header feature も数え、Graphics の Vulkan の組は ash・libloading だけを許し、Graphics と相互運用の組は ash・cudarc・libloading だけを許し、ComputeOnly の Metal の組は objc2-metal だけを許す。比較基準の単一ビルド（--all-features）は判定せず baseline: / baseline-count: / diff: の行で記録する）で判定に使う crate 名を数えて検査し、件数を record: / count: の行に出す（bash + python3 + cargo + git。ソースは変更しない・ネットワーク不要。make deny も呼ぶ）。直接: scripts/profile-dep-graph-check.sh
	@scripts/profile-dep-graph-check.sh

test-profile-dep-graph-check: ## profile-dep-graph-check の回帰テスト（合成 tree・偽の cargo / git と、実行時に作る一時 workspace の実物の cargo tree。bash + python3 + cargo + git・ネットワーク不要・リポジトリのファイルは変更しない）。直接: scripts/test-profile-dep-graph-check.sh
	@scripts/test-profile-dep-graph-check.sh

profile-dep-graph-positive-control: ## profile-dep-graph-check の陽性対照。判定の名前の一覧に実物の依存グラフへ載っている名前を 1 件足して流し、全プロファイルで違反が出る（終了コード 1・1 件以上）ことを確かめる（bash + python3 + cargo + git。ソースと Cargo.lock は変更しない・ネットワーク不要。make deny も呼ぶ）。直接: scripts/profile-dep-graph-positive-control.sh
	@scripts/profile-dep-graph-positive-control.sh

test-profile-dep-graph-positive-control: ## profile-dep-graph-positive-control の回帰テスト（偽の内側の検査で判定と fail-closed を、実物のリポジトリでも確かめる。bash + python3 + cargo + git・ネットワーク不要・リポジトリのファイルは変更しない）。直接: scripts/test-profile-dep-graph-positive-control.sh
	@scripts/test-profile-dep-graph-positive-control.sh

darwin-clippy: ## macOS 向け（aarch64-apple-darwin）の clippy（-D warnings）を Linux でも流す型検査（cargo + rustup の target。ソースは変更しない。target 未導入は失敗。CI の verify ジョブも実行する）。直接: scripts/darwin-clippy.sh
	@scripts/darwin-clippy.sh

gl-target-check: ## GL と DX12 の compute の背後実装のモジュールの型検査を Linux と Windows の 2 つの target で流し、期待する子だけがコンパイルされることを行ごとに record: で出す（bash + cargo + rustup の target の x86_64-unknown-linux-gnu と x86_64-pc-windows-msvc。型検査だけ・依存が取得済みならネットワーク不要・ソースは変更しない。target 未導入は失敗〔終了コード 2〕。CI の verify ジョブも実行する）。直接: scripts/gl-target-check.sh
	@scripts/gl-target-check.sh

test-gl-target-check: ## gl-target-check 自体の回帰テスト（偽の cargo と、一時 workspace の実物の cargo・cfg を外す陽性対照。bash + cargo + rustup の target の x86_64-unknown-linux-gnu と x86_64-pc-windows-msvc。target 未導入は失敗・依存が取得済みならネットワーク不要・リポジトリのファイルは変更しない。CI の verify ジョブも実行する）。直接: scripts/test-gl-target-check.sh
	@scripts/test-gl-target-check.sh

gl-windows-clippy: ## Windows 向け（x86_64-pc-windows-msvc）の clippy（-D warnings）を、契約の crate の backend-gl だけの組・共通の crate の ext-interop だけの組・契約の crate の backend-dx12-compute を含む組で Linux でも流す型検査（cargo + rustup の target。リンクしない・ソースは変更しない。target 未導入は失敗〔終了コード 2〕。CI の verify ジョブも実行する）。直接: scripts/gl-windows-clippy.sh
	@scripts/gl-windows-clippy.sh

test-gl-windows-clippy: ## gl-windows-clippy 自体の回帰テスト（偽の cargo・rustup と、一時 workspace の実物の cargo・違反を足す陽性対照。bash + cargo + rustup の target の x86_64-pc-windows-msvc。target 未導入は失敗・ネットワーク不要・リポジトリのファイルは変更しない。CI の verify ジョブも実行する）。直接: scripts/test-gl-windows-clippy.sh
	@scripts/test-gl-windows-clippy.sh

profile-test-count-check: ## 契約の crate の試験 stub_device_profiles を build-profiles.sh の 3 つのプロファイルの組に test-support を足した組で流し、通った本数と graphics_ の試験の本数を期待と照らす（bash + cargo。ソースは変更しない・ネットワーク不要。CI の verify・verify-macos ジョブも実行する）。直接: scripts/profile-test-count-check.sh
	@scripts/profile-test-count-check.sh

test-profile-test-count-check: ## profile-test-count-check の回帰テスト（合成の build-profiles.sh と偽の cargo。bash のみ・ネットワーク不要・リポジトリのファイルは変更しない。CI の verify ジョブも実行する）。直接: scripts/test-profile-test-count-check.sh
	@scripts/test-profile-test-count-check.sh

baseline-positive-control: ## 比較基準の別 workspace（baseline-wgpu/）に依存グラフの検査と公開 API の検査を当てる陽性対照。狭い定義・広い定義・公開 API のそれぞれが 1 件以上で合格・どれか 0 件なら失敗・読めない入力や誤用や前提の不足は終了コード 2。件数は record: の行に残る（bash + python3 + cargo + git。ソースは変更しない・依存の取得後に流す。make deny には含めない・CI の deny ジョブが make deny の後に呼ぶ）。直接: scripts/baseline-positive-control.sh
	@scripts/baseline-positive-control.sh

test-baseline-positive-control: ## baseline-positive-control の回帰テスト（偽の検査で定義ごとの判定を、一時 workspace の実物の出力でも確かめる。python3 + cargo + git・ネットワーク不要・リポジトリのファイルは変更しない・CI の deny ジョブも実行する）。直接: scripts/test-baseline-positive-control.sh
	@scripts/test-baseline-positive-control.sh

upper-layer-check: ## 上の層（crates/upper）と測定の workspace（measure/）に、unsafe の不在・チップの crate の不在・直接依存の許可リスト・測定のビルドで検証用の feature が有効でないことの 4 つの検査を当てる。合格は終了コード 0 と ok: の行・違反は 1・誤用や前提の不足は 2。件数は record: の行に残る（bash + python3 + cargo + git。ソースは変更しない・ネットワーク不要。make deny には含めない・CI の deny ジョブが呼ぶ）。直接: scripts/upper-layer-check.sh
	@scripts/upper-layer-check.sh

test-upper-layer-check: ## upper-layer-check の回帰テスト（合成の入力・ツールが無いとき・偽のコマンドと、一時 workspace の実物の cargo metadata・実物のリポジトリの合格。python3 + cargo + git・ネットワーク不要・リポジトリのファイルは変更しない・CI の deny ジョブも実行する）。直接: scripts/test-upper-layer-check.sh
	@scripts/test-upper-layer-check.sh

publish-config-check: ## 公開しない crate が publish の設定で公開できないこと・全 member の数え漏れ・公開する crate の依存の向きと取得元・名前が crates.io に未登録であることの検査（公開はしない。crates.io の索引を読むためネットワークが要る。違反は 1・前提の不足と索引が読めないときは 2。cargo + git + python3・CI の deny ジョブも実行する）。直接: scripts/publish-config-check.sh
	@scripts/publish-config-check.sh

test-publish-config-check: ## publish-config-check の回帰テスト（合成の入力と偽の cargo / git。合格・違反の種類ごと・索引の「在る」「無い」「読めない」・公開の操作の引数。python3・実物の cargo とネットワークは使わない・CI の deny ジョブも実行する）。直接: scripts/test-publish-config-check.sh
	@scripts/test-publish-config-check.sh

upper-source-check: ## 上の層（crates/upper）のソースに、グローバルな状態と環境変数・ファイルの読み取りの字句の走査と、関数ごとの契約の呼び出しと失敗の構築の走査を当て、上の層と下-2（crates/exec）の src/ で頭が __backend_ の識別子が無いことを確かめる。合格は終了コード 0 と ok: の行・違反は 1・誤用や前提の不足は 2。件数は record: の行に残る（bash + python3。cargo を呼ばない・ソースは変更しない・ネットワーク不要。make deny には含めない・CI の deny ジョブが呼ぶ）。直接: scripts/upper-source-check.sh [--crate-dir <dir>] [--exec-dir <dir>] [--queue-trait-file <path>]
	@scripts/upper-source-check.sh

test-upper-source-check: ## upper-source-check の回帰テスト（実物の crates/upper・crates/exec を写した変異体・陰性の対照・誤用（契約の呼び出しと失敗の構築を含む）と、実物のリポジトリの合格。python3・ネットワーク不要・リポジトリのファイルは変更しない・CI の deny ジョブも実行する）。直接: scripts/test-upper-source-check.sh
	@scripts/test-upper-source-check.sh

wasm-build-check: ## wasm32 の cdylib の 2 版の成果物の判別（target_features）・公開の型の存在・simd128 がビルド時の cfg で決まることを行ごとに match / mismatch / not-run で出す（bash + python3 + cargo + wasm32 の target。終了コード 0 全行 match・1 mismatch か not-run・2 誤用か前提の不足。CI の deny-wasm ジョブも実行する）。直接: scripts/wasm-build-check.sh [--require-type <path>]...
	@scripts/wasm-build-check.sh --require-type fandhe_silicon_core::capability::Capabilities --require-type fandhe_silicon_core::capability::CapabilityLevel --require-type fandhe_silicon_core::decision::DecisionInput --require-type fandhe_silicon_core::decision::Decision

wasm-backend-check: ## 背後実装の feature を付けた wasm32 向けの契約の crate の cargo check・Vulkan・CUDA・GL のモジュールが外れ Metal のモジュールが公開のアイテムを持たないこと・wasm32 の依存グラフのチップの SDK の件数を行ごとに出す（bash + python3 + cargo + wasm32 の target。終了コード 0 全行 match・1 mismatch・2 誤用か前提の不足。CI の deny-wasm ジョブも実行する）
	@scripts/wasm-backend-check.sh

test-wasm-backend-check: ## wasm-backend-check の回帰テスト（合成の rustdoc JSON・tree と偽の cargo、一時 workspace の実物の検査と陽性対照。bash + python3 + cargo + git + wasm32 の target・ネットワーク不要・リポジトリのファイルは変更しない。CI の deny-wasm ジョブも実行する）。直接: scripts/test-wasm-backend-check.sh
	@scripts/test-wasm-backend-check.sh

wasm-compile-probe-check: ## wasm32 の組（build-profiles.sh の注記の行の組）で一時の crate を cargo check し、呼べない呼び出しが期待のエラーコードで落ち、呼べる呼び出しと feature を足した陽性対照が通ることを行ごとに record: で出す（bash + cargo + wasm32 の target。終了コード 0 全行 ok・1 ng あり・2 誤用か前提の不足。ソースは変更しない・依存が取得済みでなければ cargo fetch --locked のネットワークが要る。make wasm-verify の中でも流れる〔CI の deny-wasm・wasm-arm64 ジョブ〕）。直接: scripts/wasm-compile-probe-check.sh
	@scripts/wasm-compile-probe-check.sh

test-wasm-compile-probe-check: ## wasm-compile-probe-check の回帰テスト（合成の build-profiles.sh と偽の cargo。bash のみ・ネットワーク不要・リポジトリのファイルは変更しない。CI の deny-wasm ジョブも実行する）。直接: scripts/test-wasm-compile-probe-check.sh
	@scripts/test-wasm-compile-probe-check.sh

test-wasm-build-check: ## wasm-build-check の回帰テスト（合成の wasm・rustdoc JSON・ソースと偽の cargo、一時 workspace の実物のビルド。bash + python3 + cargo + wasm32 の target・ネットワーク不要・リポジトリのファイルは変更しない。CI の deny-wasm ジョブも実行する）。直接: scripts/test-wasm-build-check.sh
	@scripts/test-wasm-build-check.sh

test-wasm-size: ## wasm-size の回帰テスト（合成の入力と偽の cargo / wasm-bindgen だけ。bash + python3・CLI もネットワークも不要・リポジトリのファイルは変更しない・CI の deny-wasm ジョブも実行する）。直接: scripts/test-wasm-size.sh
	@scripts/test-wasm-size.sh

test-hooks: ## scripts/hooks/ のフックスクリプト自体の回帰テスト（bash + git のみ）。直接: scripts/hooks/test-hooks.sh
	@scripts/hooks/test-hooks.sh
