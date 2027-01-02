#!/usr/bin/env bash
# Make を介さない操作一覧。`make help` は Makefile の `## ` コメントから
# 機械的に生成されるのに対し、本ファイルは手動で保守する一覧であり、
# 両者を自動で同期する仕組みは無い。Makefile のターゲットを追加・改名・
# 削除したら同じ変更で本ファイルも更新すること。
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=./lib.sh
source "${DIR}/lib.sh"

reject_args "$(basename "$0")" "$@"

cat <<'EOF'
このリポジトリの操作と、Make を使わずに直接実行する方法:

  help            scripts/help.sh                この一覧を表示する
  doctor          scripts/doctor.sh              開発環境を診断する（読み取りのみ。何も導入・修復しない）
  setup           scripts/setup.sh               Git hooks 有効化と .env 雛形の配置（再実行しても安全）
  check           scripts/check.sh               editorconfig-checker + shellcheck（ソースは変更しない）
  verify          scripts/verify.sh              cargo fmt --check + clippy + test（ソースは変更しない。試験の枠の記録から集計の表を標準出力に出す）
  build-profiles  scripts/build-profiles.sh      feature の組ごとの build / clippy / test（exec・upper を含む。exec は fault-injection 付きも）と wasm32 の check（exec は fault-injection 付きも）・契約の crate の wasm32 の lint（scalar・simd128）・wasm-abi の 2 版の release ビルド（ソースは変更しない）
  build-profiles-shard-1 scripts/build-profiles.sh --shard 1  build-profiles の分担 1（NATIVE_SETS の偶数番目と core。CI の build-profiles-1・test-hooks-macos ジョブ）
  build-profiles-shard-2 scripts/build-profiles.sh --shard 2  build-profiles の分担 2（残りの NATIVE_SETS と既定の組・全 feature・exec・upper・wasm32。CI の build-profiles-2・verify-macos ジョブ）
  build-profiles-shard-check scripts/build-profiles-shard-check.sh  build-profiles の分担に漏れ・重複・空が無く ci.yml が ubuntu と macOS の両方で全部を呼ぶことの検査（偽の cargo。何もビルドしない。CI の verify ジョブも実行する）
  test-build-profiles-shard-check scripts/test-build-profiles-shard-check.sh  build-profiles-shard-check 自体の回帰テスト（合成の木と偽の cargo。CI の verify ジョブも実行する）
  deny            scripts/deny.sh                cargo deny check + path が crates/ の外を指さない検査 + 依存グラフの wgpu 系の検査（python3・git も要る）+ 契約の crate のプロファイルごとの依存グラフの検査と陽性対照 + 別 workspace（measure/・baseline-wgpu/・wasm/）の cargo deny と baseline-wgpu/・wasm/ の deps-check（jq が要る）
  measure-verify  scripts/measure-verify.sh      測定専用の別 workspace（measure/）の fmt --check / clippy（-D warnings）/ test / 依存の検査（cargo + jq + perl〔POSIX の module 付き〕。ソースは変更しない・ネットワーク不要・CI の deny-wasm ジョブも実行する）
  baseline-verify scripts/baseline-verify.sh     比較基準の別 workspace（baseline-wgpu/）の fmt --check / clippy（-D warnings）/ test（cargo。ソースは変更しない・ネットワーク不要・CI の deny ジョブも実行する）
  wasm-verify     scripts/wasm-verify.sh         wasm32 向けの別 workspace（wasm/）の fmt --check / clippy（ホストと wasm32、-D warnings）/ test / wasm32 の build / `crates/core` と `crates/exec`・`crates/upper` の試験の wasm32 型検査（exec は fault-injection 付きも、upper は sync-request だけ・graphics だけも） / `crates/contract` の試験の wasm32 型検査 / `crates/contract` の試験の wasm32 の simd128 の構成と simd128 なしの構成の clippy（`-D warnings`） / wasm32 のコンパイル試験の検査 / `crates/` の simd128 の cfg の検査 / 依存の検査（cargo + jq。ソースは変更しない・初回は依存の取得が要る・CI の deny-wasm・wasm-arm64 ジョブも実行する）
  wasm-size       scripts/wasm-size.sh           wasm-bindgen の glue を含めた成果物の量（gzip 後）を 8 組で測って閾値と比べる（bash + python3 + cargo + wasm-bindgen の CLI 0.2.128。欠けた組は not-run で終了コード 1・前提の不足は 2。CI は wasm-arm64 ジョブが呼び、deny ジョブは呼ばない）。make wasm-size は --require-exports を付けて呼び、期待の export（7 名）が足りない組は not-run（missing-export）、数えない余分の項目がある組は not-run（unexpected-output）で終了コード 1。--from-dir <dir> なら生成済みの出力だけを測る
  deps-check      scripts/deps-check.sh          依存の版指定が =x.y.z の完全固定で承認の記録と一致するかを検査する（cargo metadata + jq）
  test-deps-check scripts/test-deps-check.sh     deps-check 自体の回帰テスト（一時 workspace の fixture。cargo + jq + python3）
  inventory-trace-check scripts/inventory-trace-check.sh  一覧の鍵が項目ファイルに現れるかの検査（既定はファイル単位。行単位は直接実行で --item-rows。--list で対応の一覧を標準出力へ。要 docs/spec の取得。CI では実行しない）
  test-inventory-trace-check scripts/test-inventory-trace-check.sh  inventory-trace-check 自体の回帰テスト（合成 fixture。bash + python3。docs/spec の取得は不要）
  test-texture-format-key-check scripts/test-texture-format-key-check.sh  texture-format-key-check 自体の回帰テスト（合成の入力。bash + python3。cargo があれば example の出力の形も確かめる）。検査本体は make ターゲットなし: scripts/texture-format-key-check.sh --enumerate-json <path> --enumerate-list <key> --enumerate-item <key>
  feature-key-check scripts/feature-key-check.sh  機能の問合せの鍵の一覧を機能一覧の CSV に突き合わせて検査（要 docs/spec の取得。--keys 省略時は cargo で example を実行。CI では実行しない）
  test-feature-key-check scripts/test-feature-key-check.sh  feature-key-check 自体の回帰テスト（合成の入力。bash + python3。cargo があれば example の出力の形も確かめる。docs/spec の取得は不要）
  test-session-record-check scripts/test-session-record-check.sh  session-record-check 自体の回帰テスト（合成 fixture。bash + python3）。検査本体は make ターゲットなし: scripts/session-record-check.sh <path>（--input-fd <番号> は perf-record-check から 1 回だけ読んだバイト列を受ける連携用の口）
  test-perf-record-check scripts/test-perf-record-check.sh  perf-record-check 自体の回帰テスト（合成 fixture。bash + python3。cargo 不要）。検査本体は make ターゲットなし: scripts/perf-record-check.sh <path> または --session <回の記録> [--clock <時計の 1 行>...] [<path>...]
  test-record-summary scripts/test-record-summary.sh  record-summary と verify.sh の記録の扱いの回帰テスト（合成の部品と偽の cargo。bash + python3）。集計の本体は make ターゲットなし: scripts/record-summary.sh <部品のディレクトリ>
  ci-frame-check  scripts/ci-frame-check.sh      ci.yml が CI の枠の事実（集約・実行場所・失敗の扱い）を保っているかの検査（bash + python3。--workflow <path> で入力を差し替え可）
  test-ci-frame-check scripts/test-ci-frame-check.sh  ci-frame-check 自体の回帰テスト（合成 fixture。bash + python3）
  public-api-check scripts/public-api-check.sh   4 crate の公開 API の wgpu 系の参照を rustdoc の JSON から数える検査。走査した公開アイテムの数を標準出力の scanned: と締めの record: に出す（bash + python3 + cargo。検査の経路は doc(hidden) の公開アイテムも走査する。JSON を作る経路は git で HEAD のコミットを取り、取れなければ終了コード 2。--json <path>... で JSON を差し替え可。CI の deny ジョブも実行する）。回帰テストは make test-public-api-check
  public-api-sdk-check scripts/public-api-sdk-check.sh  4 crate の公開 API と共通の crate の依存宣言にチップの SDK の crate が無いことの検査。件数を標準出力の scanned: と締めの record: に出す（bash + python3 + cargo + git。JSON を作る段は public-api-check.sh --emit-json を共有。--json <path>... / --metadata-json <path> で差し替え可。CI の deny ジョブも実行する）。回帰テストは make test-public-api-sdk-check
  test-public-api-sdk-check scripts/test-public-api-sdk-check.sh  公開 API のチップの SDK の検査（make public-api-sdk-check）の回帰テスト（合成 JSON・合成 metadata・偽のコマンドと、一時 workspace の実物の rustdoc の JSON と cargo metadata。bash + python3 + cargo + git・ネットワーク不要・リポジトリのファイルは変更しない・CI の deny ジョブも実行する）
  doctest-error-code-check scripts/doctest-error-code-check.sh  doctest の compile_fail,E… のエラーコードを RUSTC_BOOTSTRAP=1 の cargo test --doc で照合する（bash + cargo・ネットワーク不要・CI の deny ジョブも実行する）。回帰テストは make test-doctest-error-code-check
  test-doctest-error-code-check scripts/test-doctest-error-code-check.sh  doctest-error-code-check の回帰テスト（依存の無い一時 crate。bash + cargo・ネットワーク不要・リポジトリのファイルは変更しない・CI の deny ジョブも実行する）
  core-deps-check scripts/core-deps-check.sh  共通の crate の外部依存の一覧の完全一致と feature の転送の検査（bash + python3 + cargo + git。--metadata-json <path> で差し替え可・ネットワーク不要・CI の deny ジョブも実行する）。回帰テストは make test-core-deps-check
  exec-deps-check scripts/exec-deps-check.sh  下-2 の crate（crates/exec）の依存の向きと feature・unsafe の検査（依存の宣言・依存グラフ・ソースの crate 名・feature の転送・lib の unsafe の禁止の宣言。bash + python3 + cargo + git。--metadata-json <path> --tree-text <path> で差し替え可・ネットワーク不要・ソースは変更しない・CI の deny ジョブも実行する）
  test-core-deps-check scripts/test-core-deps-check.sh  共通の crate の依存の検査（make core-deps-check）の回帰テスト（合成 metadata・偽のコマンドと、一時 workspace の実物の cargo metadata。bash + python3 + cargo + git・ネットワーク不要・リポジトリのファイルは変更しない・CI の deny ジョブも実行する）
  test-exec-deps-check scripts/test-exec-deps-check.sh  下-2 の依存の向きの検査（make exec-deps-check）の回帰テスト（合成の metadata・tree、偽のコマンドと、一時 workspace の実物の cargo metadata / cargo tree。bash + python3 + cargo + git・製品の依存が取得済みであること以外ネットワーク不要・リポジトリのファイルは変更しない・CI の deny ジョブも実行する）
  exec-surface-check scripts/exec-surface-check.sh  下-2 の crate（crates/exec）のソースの環境変数・ファイルの読み取りの字句と、既定の feature と all-features の rustdoc の JSON の試験用の口の名前と、操作を実行する関数の戻り値の型・一覧に無い公開の関数と、両方の組の公開の引数・戻り値・欄に現れるシェーダー・成果物の型と引数の str の検査（cargo を呼ぶ。終了コード 0 合格・1 違反・2 誤用または前提の不足。bash + python3 + cargo + git・ソースは変更しない・ネットワーク不要・CI の deny ジョブも実行する。直接: scripts/exec-surface-check.sh [--crate-dir <dir>] [--workspace-dir <dir>] [--json-default <path> --json-all <path>]）
  test-exec-surface-check scripts/test-exec-surface-check.sh  下-2 のソースの走査（make exec-surface-check）の回帰テスト（合成の入力と合成の rustdoc の JSON の場面（公開の面の名前の足し引き・戻り値の型・一覧に無い公開の関数・シェーダー・成果物の型と引数の str・不正な JSON）と、実物の crates/exec を写した変異体と、実物の下-2 を写した一時 workspace の変異体。bash + python3 + cargo・ネットワーク不要・リポジトリのファイルは変更しない・CI の deny ジョブも実行する）
  dep-graph-wgpu-check scripts/dep-graph-wgpu-check.sh  製品の workspace の依存グラフの wgpu 系 crate を狭い定義と広い定義で数える検査。件数を標準出力の record: に出す（bash + python3 + cargo + git・ソースは変更しない・make deny も呼ぶ）
  test-dep-graph-wgpu-check scripts/test-dep-graph-wgpu-check.sh  dep-graph-wgpu-check 自体の回帰テスト（合成 JSON・合成 tree と、一時 workspace の実物の cargo metadata / cargo tree。bash + python3 + cargo + git・製品の依存が取得済みであること以外ネットワーク不要・リポジトリのファイルは変更しない・CI の deny ジョブも実行する）
  profile-dep-graph-check scripts/profile-dep-graph-check.sh  契約の crate のプロファイルごとの依存グラフ（CpuOnly・ComputeOnly の Metal・Graphics の Vulkan の組・Graphics と相互運用の組・Windows の target で数える DX12 の compute の組とそれに Vulkan の描画を足した組。D3D12・DXC の crate 名は全部の組で、wgpu 系は DX12 の 2 組で判定する。ComputeOnly の Metal の組は objc2-metal の per-header feature も数え、Graphics の Vulkan の組は ash・libloading だけを許し、Graphics と相互運用の組は ash・cudarc・libloading だけを許し、ComputeOnly の Metal の組は objc2-metal だけを許す。比較基準の単一ビルド（--all-features）は判定せず baseline: / baseline-count: / diff: の行で記録する）で判定に使う crate 名を数える検査。件数を標準出力の record: / count: に出す（bash + python3 + cargo + git・ソースは変更しない・make deny も呼ぶ）
  test-profile-dep-graph-check scripts/test-profile-dep-graph-check.sh  profile-dep-graph-check 自体の回帰テスト（合成 tree・偽の cargo / git と、一時 workspace の実物の cargo tree。bash + python3 + cargo + git）
  profile-dep-graph-positive-control scripts/profile-dep-graph-positive-control.sh  profile-dep-graph-check の陽性対照。判定の名前の一覧に実物の依存グラフへ載っている名前を 1 件足して流し、全プロファイルで違反が出ることを確かめる（make deny も呼ぶ。bash + python3 + cargo + git）
  test-profile-dep-graph-positive-control scripts/test-profile-dep-graph-positive-control.sh  profile-dep-graph-positive-control 自体の回帰テスト（偽の内側の検査と実物のリポジトリ。bash + python3 + cargo + git）
  darwin-clippy   scripts/darwin-clippy.sh      macOS 向け（aarch64-apple-darwin）の clippy（-D warnings）を Linux でも流す型検査（cargo + rustup の target。CI の verify ジョブも実行する）
  gl-target-check scripts/gl-target-check.sh    GL と DX12 の compute の背後実装のモジュールの型検査を 2 つの target（x86_64-unknown-linux-gnu・x86_64-pc-windows-msvc）で流す（cargo + rustup の target。未導入は失敗。CI の verify ジョブも実行する）
  test-gl-target-check scripts/test-gl-target-check.sh  gl-target-check 自体の回帰テスト（偽の cargo と、一時 workspace の実物の cargo・陽性対照。bash + cargo + rustup の target。未導入は失敗・依存が取得済みならネットワーク不要・リポジトリのファイルは変更しない・CI の verify ジョブも実行する）
  gl-windows-clippy scripts/gl-windows-clippy.sh  Windows 向け（x86_64-pc-windows-msvc）の clippy（-D warnings）を契約の crate の backend-gl だけの組・共通の crate の ext-interop だけの組・契約の crate の backend-dx12-compute を含む組で流す（cargo + rustup の target。リンクしない・未導入は失敗。CI の verify ジョブも実行する）
  test-gl-windows-clippy scripts/test-gl-windows-clippy.sh  gl-windows-clippy 自体の回帰テスト（偽の cargo・rustup と、一時 workspace の実物の cargo・陽性対照。bash + cargo + rustup の target。未導入は失敗・ネットワーク不要・リポジトリのファイルは変更しない・CI の verify ジョブも実行する）
  profile-test-count-check scripts/profile-test-count-check.sh  stub_device_profiles を 3 つのプロファイルの組に test-support を足して流し、通った本数と graphics_ の試験の本数を期待と照らす検査（bash + cargo。CI の verify・verify-macos ジョブも実行する）
  test-profile-test-count-check scripts/test-profile-test-count-check.sh  profile-test-count-check 自体の回帰テスト（合成の build-profiles.sh と偽の cargo。bash。CI の verify ジョブも実行する）
  baseline-positive-control scripts/baseline-positive-control.sh  比較基準の別 workspace に依存グラフの検査と公開 API の検査を当てる陽性対照（狭い定義・広い定義・公開 API のそれぞれが 1 件以上で合格・どれか 0 件なら失敗・読めない入力や誤用は終了コード 2。件数は record: の行。bash + python3 + cargo + git・make deny には含めない・CI の deny ジョブが make deny の後に呼ぶ）
  test-baseline-positive-control scripts/test-baseline-positive-control.sh  baseline-positive-control 自体の回帰テスト（偽の検査で定義ごとの判定を、一時 workspace の実物の出力でも確かめる。python3 + cargo + git・ネットワーク不要・CI の deny ジョブも実行する）
  upper-layer-check scripts/upper-layer-check.sh  上の層（crates/upper）と測定の workspace（measure/）に、unsafe の不在・チップの crate の不在・直接依存の許可リスト・測定のビルドで検証用の feature が有効でないことの 4 つの検査を当てる。合格は終了コード 0 と ok: の行・違反は 1・誤用や前提の不足は 2。件数は record: の行に残る（bash + python3 + cargo + git。ソースは変更しない・ネットワーク不要。make deny には含めない・CI の deny ジョブが呼ぶ）
  test-upper-layer-check scripts/test-upper-layer-check.sh  upper-layer-check の回帰テスト（合成の入力・ツールが無いとき・偽のコマンドと、一時 workspace の実物の cargo metadata・実物のリポジトリの合格。python3 + cargo + git・ネットワーク不要・リポジトリのファイルは変更しない・CI の deny ジョブも実行する）
  upper-source-check scripts/upper-source-check.sh  上の層（crates/upper）のソースに、グローバルな状態と環境変数・ファイルの読み取りの字句の走査と、関数ごとの契約の呼び出しと失敗の構築の走査を当て、上の層と下-2（crates/exec）の src/ で頭が __backend_ の識別子が無いことを確かめる。合格は終了コード 0 と ok: の行・違反は 1・誤用や前提の不足は 2。件数は record: の行に残る（bash + python3。cargo を呼ばない・ソースは変更しない・ネットワーク不要。make deny には含めない・CI の deny ジョブが呼ぶ）。直接: scripts/upper-source-check.sh [--crate-dir <dir>] [--exec-dir <dir>] [--queue-trait-file <path>]
  test-upper-source-check scripts/test-upper-source-check.sh  upper-source-check の回帰テスト（実物の crates/upper・crates/exec を写した変異体・陰性の対照・誤用（契約の呼び出しと失敗の構築を含む）と、実物のリポジトリの合格。python3・ネットワーク不要・リポジトリのファイルは変更しない・CI の deny ジョブも実行する）。直接: scripts/test-upper-source-check.sh
  publish-config-check scripts/publish-config-check.sh  公開しない crate が publish の設定で公開できないこと・全 member の数え漏れ・公開する crate の依存の向きと取得元・名前が crates.io に未登録であることの検査。公開はしない。索引を読むためネットワークが要る（--part config はネットワーク不要）。違反は 1・前提の不足と索引が読めないときは 2。CI の deny ジョブも呼ぶ
  test-publish-config-check scripts/test-publish-config-check.sh  publish-config-check の回帰テスト（合成の入力と偽の cargo / git。合格・違反の種類ごと・索引の「在る」「無い」「読めない」・公開の操作の引数。python3・実物の cargo とネットワークは使わない・一時フォルダは target/ の下に残る・CI の deny ジョブも実行する）
  public-name-check scripts/public-name-check.sh   製品の crate の公開アイテムの名前に語の一覧（public-name-check.conf）の語が出ていないことの検査。--source でソースの単語・呼び出しの形、--exact-fields で struct の公開フィールドの集合も数える。この入口は決定表のソース（crates/core/src/decision.rs）と DecisionInput のフィールドを渡す（bash + python3 + cargo + git。JSON は public-api-check.sh --emit-json で作る。--json <path>... で差し替え可。CI の deny ジョブも実行する）
  public-api-webgpu-check scripts/public-api-webgpu-check.sh  feature native-blocking-wait を外した構成で、契約のコアの公開面にブロッキング待ちの名前の公開アイテムが無いこと・パイプライン生成の入力の形・拡張 trait の閉じ込めと submit 系の wait の形の検査（TASK-241 の (1)(2)(3)。あわせて WebGPU の語を名前に含む公開の操作・型の検査〔TASK-155 の (4)〕と、SubmitToken を受ける公開の口を許可の一覧と照らす TASK-313 の検査〔(5)。3 回目の all-features の JSON を読む〕。語・名前は public-api-webgpu-check.conf。bash + python3 + cargo + git。CI の deny ジョブも実行する）
  test-public-api-webgpu-check scripts/test-public-api-webgpu-check.sh  public-api-webgpu-check 自体の回帰テスト（ダミーの語の一覧の合成 JSON と、一時 workspace の実物の rustdoc の JSON。内容の (1)〜(5) を通す。TASK-241・TASK-155・TASK-313。bash + python3 + cargo + git。CI の deny ジョブも実行する）
  test-public-name-check scripts/test-public-name-check.sh  public-name-check 自体の回帰テスト（ダミーの語の一覧の合成 JSON・合成ソースと、一時 workspace の実物の rustdoc の JSON。bash + python3 + cargo + git。CI の deny ジョブも実行する）
  test-wasm-size  scripts/test-wasm-size.sh      wasm-size 自体の回帰テスト（合成の入力と偽の cargo / wasm-bindgen だけ。bash + python3・CLI もネットワークも不要）
  wasm-backend-check scripts/wasm-backend-check.sh  背後実装の feature を付けた wasm32 の cargo check・Vulkan・CUDA・GL のモジュールの除外と Metal のモジュールが空であること・wasm32 の依存グラフのチップの SDK の件数を行ごとに出す（bash + python3 + cargo + wasm32 の target。CI の deny-wasm ジョブも実行する）
  test-wasm-backend-check scripts/test-wasm-backend-check.sh  wasm-backend-check 自体の回帰テスト（合成の入力と偽の cargo、一時 workspace の実物の検査と陽性対照。CI の deny-wasm ジョブも実行する）
  wasm-build-check scripts/wasm-build-check.sh   wasm32 の cdylib の 2 版の成果物の判別・公開の型の存在・simd128 がビルド時の cfg で決まることを行ごとに match / mismatch / not-run で出す（bash + python3 + cargo + wasm32 の target。終了コード 0 全行 match・1 mismatch か not-run・2 誤用か前提の不足。CI の deny-wasm ジョブも実行する）
  test-wasm-build-check scripts/test-wasm-build-check.sh  wasm-build-check 自体の回帰テスト（合成の入力と偽の cargo、一時 workspace の実物のビルド。CI の deny-wasm ジョブも実行する）
  wasm-compile-probe-check scripts/wasm-compile-probe-check.sh  wasm32 の組で一時の crate を cargo check し、呼べない呼び出しが期待のエラーコードで落ち、呼べる呼び出しと feature を足した陽性対照が通ることを行ごとに出す（bash + cargo + wasm32 の target。make wasm-verify の中でも流れる〔CI の deny-wasm・wasm-arm64 ジョブ〕）
  test-wasm-compile-probe-check scripts/test-wasm-compile-probe-check.sh  wasm-compile-probe-check 自体の回帰テスト（合成の build-profiles.sh と偽の cargo。CI の deny-wasm ジョブも実行する）
  test-public-api-diff scripts/test-public-api-diff.sh  public-api-diff 自体の回帰テスト（合成 JSON だけ。bash + python3）。本体は引数が要るため make ターゲットなし: scripts/public-api-diff.sh <基準の JSON> <新しい版の JSON>（終了コード 0 差分なし・1 差分あり・2 誤用または前提の不足）
  test-publish-check scripts/test-publish-check.sh  publish-check 自体の回帰テスト（一時ディレクトリの合成の workspace と文書。bash + python3 + cargo + git）。本体は引数が要るため make ターゲットなし: scripts/publish-check.sh text --words <語の一覧> [--spec <dir>] / tag <.crate>... / api-record <dir> / api-diff <古い dir> <新しい dir>（終了コード 0 当たりなし・1 当たりあり・2 誤用・前提の不足・読み切れない入力）
  test-rerun-compare scripts/test-rerun-compare.sh  rerun-compare 自体の回帰テスト（合成の記録の部品だけ。bash + python3）。本体は引数が要るため make ターゲットなし: scripts/rerun-compare.sh <前の記録のディレクトリ> <新しい記録のディレクトリ>（終了コード 0 差分なし・1 差分あり・2 誤用・前提の不足・読めない記録）
  test-spirv-repro-check scripts/test-spirv-repro-check.sh  spirv-repro-check 自体の回帰テスト（偽のコマンドと合成の入力だけ。bash + python3）。本体は引数が要るため make ターゲットなし: scripts/spirv-repro-check.sh [--glslang <コマンド>] [--spirv-val <コマンド>] <名前>=<GLSL のパス>...（終了コード 0 再現かつ報告なし・1 不一致または報告あり・2 誤用・前提の不足・コンパイルの失敗）
  test-metal-session scripts/test-metal-session.sh  metal-session 自体の回帰テスト（偽のコマンドで macOS のコマンドを差し替える。bash + python3 + git）。本体は make ターゲットなし: scripts/metal-session.sh <probe|run|redact|scan>
  wasm-node-check scripts/wasm-node-check.sh     wasm32 の .wasm を glue 越しに Node で呼び参照と照合して行ごとに match / mismatch / not-run を出す土台（Node v24.13.0 と wasm-bindgen の CLI が要る実物の実行。CI の wasm-arm64 ジョブが呼ぶ。--wasm-simd128 <path> で simd128 の .wasm も渡せる。--output-dir <dir> で native-scalar の生成の行の保存の形を書き出し、--recount <dir> で保存の形だけから件数を数え直す（python3 だけ。--expect-cases <cases.json> を足すと保存の形の行・ケースを期待の入力と突き合わせる）。--record-dir と --record-combination を組で渡したときだけ行の結果を記録の部品へ書く。終了コード 0 全行一致・1 不一致か未実施・2 前提の不足か不正）
  test-wasm-node-check scripts/test-wasm-node-check.sh  wasm-node-check 自体の回帰テスト（偽の node・wasm-bindgen・cargo と合成の結果。bash + python3 + node。CI の test-hooks ジョブも実行する）
  wasm-web-load-check scripts/wasm-web-load-check.sh  wasm-bindgen の --target web の出力を Node で読み込み 4 組 × 11 項目の行を出す検査（Node v24.13.0 と wasm-bindgen の CLI が要る実物の実行。CI の wasm-arm64 ジョブが呼ぶ）
  test-wasm-web-load-check scripts/test-wasm-web-load-check.sh  wasm-web-load-check 自体の回帰テスト（偽の node・cargo・wasm-bindgen と、本物の node で偽の glue を読む。bash + python3 + node。CI の deny-wasm ジョブも実行する）
  wasm-bundler-load-check scripts/wasm-bundler-load-check.sh  wasm-bindgen の --target bundler の出力を Rspack で束ねて Node で読み込み 4 組 × 11 項目の行を出す検査（Node v24.13.0 と wasm-bindgen の CLI と wasm/node/bundler の npm ci が要る実物の実行。CI の wasm-arm64 ジョブが呼ぶ）
  test-wasm-bundler-load-check scripts/test-wasm-bundler-load-check.sh  wasm-bundler-load-check 自体の回帰テスト（偽の node・cargo・wasm-bindgen と、本物の node で偽の glue を読む。bash + python3 + node。CI の deny-wasm ジョブも実行する）
  test-hooks      scripts/hooks/test-hooks.sh    フックスクリプト自体の回帰テスト（bash + git のみ）

Git hooks（lefthook.yml から呼ばれる。直接実行も可）:

  scripts/hooks/secret-scan.sh          staged 差分の簡易シークレット検知
  scripts/hooks/commit-msg-check.sh F   コミットメッセージ F の Conventional Commits 検証

`make <target>` は上記と同じコマンドを呼ぶだけの薄い入口であり、
処理の定義は scripts/ 側にのみ存在する。
EOF
