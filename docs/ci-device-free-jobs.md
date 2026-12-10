# 機材の要らないジョブの枠（TASK-112）の所在と現状の事実

CI で動かす、機材（実機・GPU）の要らない検査の枠について、本リポのコードと公開テストから説明できる事実を記録する。
記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-112・TASK-18。ポインタのみ）。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。
ジョブ・runner の一覧は [ci-job-split](./ci-job-split.md) を指す。本書は「枠に関わる事実」と「どの検査をどのジョブが呼ぶか」だけを置く。

## 枠の対象

- GitHub ホステッドの runner の上で完結する検査（軽量の job の `pr-title`・`ci-complete` は org の public 用の軽量ランナー `gha-light-public`。下の「実行場所」）。入力は本リポの追跡ファイルと合成 fixture で、ソースを変更しない
- `ci.yml` の `runs-on` は `ubuntu-latest` と、`wasm-arm64`（GitHub ホステッドの `ubuntu-24.04-arm`）、`test-hooks-macos`・`verify-macos`（`macos-latest`）、軽量の job（`pr-title`・`ci-complete`）の単独の `gha-light-public` だけ。`self-hosted` の指定は無い

## 分類（どのジョブに足すか）

検査は、要る道具をすでに用意しているジョブへ、ステップとして足す。

| ジョブ | 用意しているもの | 足せるステップ |
| ------ | ---------------- | -------------- |
| `check` | 版固定の editorconfig-checker・shellcheck（Rust の toolchain は入れていない） | 書式・シェルの静的検査 |
| `verify` | `rust-toolchain.toml` の toolchain | workspace のビルド・lint・試験、feature の組・target ごとの確かめ、足した検査の回帰テスト（本体と同じジョブ） |
| `deny` | toolchain、版固定の cargo-deny、runner 同梱の jq・python3 | 依存グラフ・manifest・`ci.yml` を読む検査、検査スクリプト自体の回帰テスト |
| `test-hooks`・`test-hooks-macos` | bash + git、runner 同梱の python3（ubuntu・macOS）。`test-hooks` は `rust-toolchain.toml` の toolchain と runner 同梱の node も | `scripts/hooks/` と、macOS の上で直接実行する手順のスクリプトの回帰テスト。`test-hooks` は、検査本体を `deny` で流さない検査スクリプトの回帰テストのうち、依存の取得（`--offline` で前の step の取得に頼る形）に頼らないものも受け持つ |
| `wasm-arm64` | toolchain、版固定・SHA256 検証済みの Node と wasm-bindgen の CLI（linux-arm64）、runner 同梱の jq・python3 | wasm32 のビルド・glue 込みの量・Node での照合（実物の道具が要るもの） |
| `verify-macos` | `rust-toolchain.toml` の toolchain（macOS arm64 の標準の runner）、runner 同梱の python3 | macOS でだけ有効になる Metal の背後実装（`backend-metal`）の workspace のビルド・lint・device の要らない試験、feature の組ごとの確かめ。device の要る試験（`#[ignore]`）とシェーダーのコンパイラ（`xcrun metal`）は流さない |
| `pr-title` | `pull_request` のときだけ動く | PR の題の検査だけ |

- 当てはまるジョブが無い（別の OS・別の toolchain・別の時間の上限が要る）ときだけ、新しいジョブを検討する
- 新しいジョブ・ラベル・matrix で check 名が変わる場合の扱いは [github-actions](../.claude/rules/github-actions.md)（「必須チェックと集約ジョブ」）に従う

## 実行場所

- `runs-on` は既存のラベルのまま（[github-actions](../.claude/rules/github-actions.md) の「runner 方針」）
- 許可ラベルは `ubuntu-latest`・`macos-latest` と、`wasm-arm64` のためだけの `ubuntu-24.04-arm`。加えて、軽量の job（`check`・`ci-complete`・`pr-title` の 3 つ。`LIGHT_PUBLIC_JOBS`）の `runs-on` にだけ、単独の `gha-light-public`（org の public 用の軽量ランナー。承認済み 2026-12-10。条件は Fandhe-AI/actions の `docs/runner-policy.md` §3）を許す。ほかのジョブ・`self-hosted`・配列・matrix の要素には許さない。`ci-frame-check` の F3 が確かめる

## 失敗したときの扱い

| 層 | 守ること | 根拠 |
| -- | -------- | ---- |
| スクリプト | 違反で非 0 終了。ツール未導入・入力なし・誤用を成功にしない | `scripts/lib.sh`、[makefile](../.claude/rules/makefile.md) の契約の表 |
| make | 1 行の呼び出しで終了コードをそのまま返す。中身の無いターゲットを置かない | [makefile](../.claude/rules/makefile.md) |
| ステップ | `continue-on-error`・`\|\| true`・`if: always()` を付けない。条件で黙って飛ばさない。ジョブごと飛ばす条件を足すなら、`ci-complete` で明示的に許容する（`pr-title`、`test-hooks-macos`・`verify-macos` の先例） | `ci.yml` の現状。F4〜F6 が確かめる |
| ジョブ | `ci-complete` の `needs` にあるジョブへ足す | `ci.yml`。F2 が確かめる |
| 集約 | `ci-complete` は success 以外を失敗にする。skipped を許すのは、`pr-title` が `pull_request` 以外のイベントで skip された場合と、`test-hooks-macos`・`verify-macos` が `pull_request` で skip された場合だけ（2026-12-08 から。PR では起動せず main への push でだけ起動する。それまでは main 向けの `pull_request` で変更のパスの判定が false の場合だけ） | `ci.yml` の `ci-complete` |
| 失敗することの確かめ | 検査ごとに合成 fixture の回帰テストを置き、違反の入力で非 0 終了と文言を確かめる。実物の違反をコミットしない。期待値を緩めない | `scripts/test-*-check.sh` の先例、[unsafe-policy](./unsafe-policy.md) の同じ考え方 |
| 必須チェック | 登録は本リポの PR では変えない | [github-actions](../.claude/rules/github-actions.md)（「必須チェックと集約ジョブ」） |

## `ci.yml` が呼ぶ検査と make ターゲットの対応

`ci.yml` のジョブが `run` で呼ぶ make ターゲットを全件挙げる（`pr-title`・`ci-complete` は make を呼ばない）。ツールの導入・版の表示のステップは含めない。

| ジョブ ID | 呼ぶ make ターゲット | 実体 | 検査の内容 |
| --------- | -------------------- | ---- | ---------- |
| `check` | `make check` | `scripts/check.sh` | 整形・シェルの静的検査 |
| `test-hooks` | `make test-hooks` | `scripts/hooks/test-hooks.sh` | フックの回帰テスト |
| `test-hooks` | `make test-session-record-check` | `scripts/test-session-record-check.sh` | 回ごとの記録の形の検査の回帰テスト |
| `test-hooks` | `make test-metal-session` | `scripts/test-metal-session.sh` | Metal の実機の回の手順のスクリプトの回帰テスト |
| `test-hooks` | `make test-spirv-repro-check` | `scripts/test-spirv-repro-check.sh` | SPIR-V の再現を確かめる道具 `scripts/spirv-repro-check.sh` の回帰テスト（偽のコマンドと合成の入力だけ） |
| `verify` | `make verify` | `scripts/verify.sh` | fmt・clippy・workspace の試験。試験の枠の記録から集計の表をジョブのログに出す（[test-frame](./test-frame.md)） |
| `verify` | `make build-profiles` | `scripts/build-profiles.sh` | feature の組ごとの build・clippy・test と wasm32 の check、`crates/wasm-abi` の scalar 版・simd128 版の release ビルド（成果物の在りかと wasm の先頭 4 バイトの確かめ）、core の feature なしの clippy・test、core の `test-support` だけの clippy・test |
| `verify` | `make profile-test-count-check` | `scripts/profile-test-count-check.sh` | 契約の crate の試験 `stub_device_profiles` を、`build-profiles.sh` の 3 つのプロファイルの組に `test-support` を足した組で流し、通った本数と `graphics_` の試験の本数を期待と照らす（`record:` の行がログに残る。[profile-switch-check](./profile-switch-check.md)） |
| `verify` | `make test-profile-test-count-check` | `scripts/test-profile-test-count-check.sh` | 上の回帰テスト（合成の `build-profiles.sh` と偽の cargo）。本体と同じジョブで流す |
| `verify-macos` | `make verify` | `scripts/verify.sh` | `verify` と同じ fmt・clippy・workspace の試験を macOS で流す（`--all-features` に `backend-metal` が入る。`--ignored` は付けない） |
| `verify-macos` | `make build-profiles` | `scripts/build-profiles.sh` | `verify` と同じ feature の組ごとの確かめを macOS で流す（`backend-metal` 単独の組と `--all-features` の組を含む。Linux では macOS 向けの依存がビルドされない） |
| `verify-macos` | `make profile-test-count-check` | `scripts/profile-test-count-check.sh` | `verify` と同じ照合を macOS で流す（ComputeOnly の組が Metal の依存を実際にビルドする） |
| `verify-macos` | `make measure-verify` | `scripts/measure-verify.sh` | `deny` と同じ測定専用の別 workspace（`measure/`）の fmt / clippy / test / 依存の検査を macOS で流す（回帰テストは持たない） |
| `deny` | `make deny` | `scripts/deny.sh` | 依存（ライセンス・ソース・禁止対象）と workspace の path の検査、製品の依存グラフの wgpu 系 crate の検査（`record:` の件数がログに残る）、契約の crate のプロファイルごとの依存グラフの検査と陽性対照（`record:`・`positive-control:` の行がログに残る） |
| `deny` | `make measure-verify` | `scripts/measure-verify.sh` | 測定専用の別 workspace（`measure/`）の fmt / clippy / test / 依存の検査（回帰テストは持たない） |
| `deny` | `make wasm-verify` | `scripts/wasm-verify.sh` | wasm32 向けの別 workspace（`wasm/`）の fmt / clippy（ホストと wasm32）/ test / wasm32 の build / `crates/core` と `crates/contract` の試験の wasm32 型検査 / wasm32 のコンパイル試験の検査（[wasm32-compile-probe-check](./wasm32-compile-probe-check.md)）/ 依存の検査（回帰テストは持たない） |
| `deny` | `make wasm-build-check` | `scripts/wasm-build-check.sh` | wasm32 の cdylib（`crates/wasm-abi`）の 2 版の成果物の判別・公開の型の存在・simd128 がビルド時の cfg で決まることを行ごとに `match` / `mismatch` / `not-run` で出す（`make wasm-verify` の後のステップ。`mismatch` か `not-run` の行があれば失敗。[wasm32-build](./wasm32-build.md)） |
| `wasm-arm64` | `make wasm-verify` | `scripts/wasm-verify.sh` | wasm32 向けの別 workspace の fmt / clippy / test / build / `crates/core` と `crates/contract` の試験の wasm32 型検査 / wasm32 のコンパイル試験の検査（[wasm32-compile-probe-check](./wasm32-compile-probe-check.md)）/ 依存の検査（依存の取得もここ。後の 2 つは `--offline`） |
| `wasm-arm64` | `make wasm-size` | `scripts/wasm-size.sh` | glue 込みの量（gzip 後）を 8 組で測って閾値と比べる実物の測定 |
| `wasm-arm64` | `make wasm-node-check` | `scripts/wasm-node-check.sh` | wasm32 の `.wasm` を glue 越しに Node で呼び参照と照合する実物の実行 |
| `wasm-arm64` | `make wasm-web-load-check` | `scripts/wasm-web-load-check.sh` | web の出力を Node で読み込み 4 組 × 11 項目を判定する実物の実行（[wasm32-web-load-check](./wasm32-web-load-check.md)） |
| `wasm-arm64` | `make wasm-bundler-load-check` | `scripts/wasm-bundler-load-check.sh` | bundler の出力を Rspack で束ねて Node で読み込み 4 組 × 11 項目を判定する実物の実行（`wasm/node/bundler` で `npm ci --ignore-scripts` で入れた道具を使う。[wasm32-bundler-load-check](./wasm32-bundler-load-check.md)） |
| `deny` | `make wasm-backend-check` | `scripts/wasm-backend-check.sh` | 背後実装の feature を付けた wasm32 の cargo check・モジュールの有無・wasm32 の依存グラフのチップの SDK の件数（[wasm32-backend-check.md](./wasm32-backend-check.md)） |
| `deny` | `make test-wasm-compile-probe-check` | `scripts/test-wasm-compile-probe-check.sh` | wasm32 のコンパイル試験の検査 `scripts/wasm-compile-probe-check.sh` の回帰テスト（合成の `build-profiles.sh` と偽の cargo。実物の cargo は流さない。ネットワーク不要。[wasm32-compile-probe-check](./wasm32-compile-probe-check.md)） |
| `deny` | `make test-wasm-backend-check` | `scripts/test-wasm-backend-check.sh` | `scripts/wasm-backend-check.sh` の回帰テスト（合成の入力・偽の cargo と一時 workspace の実物の検査。ネットワーク不要） |
| `deny` | `make test-wasm-build-check` | `scripts/test-wasm-build-check.sh` | wasm32 の cdylib の 2 版の検査 `scripts/wasm-build-check.sh` の回帰テスト（合成の入力・偽の cargo と一時 workspace のダミーの crate。ネットワーク不要） |
| `deny` | `make test-wasm-size` | `scripts/test-wasm-size.sh` | glue 込みの量の測定の道具 `scripts/wasm-size.sh` の回帰テスト（合成の入力と偽のコマンド。wasm-bindgen の CLI は要らない） |
| `deny` | `make test-wasm-node-check` | `scripts/test-wasm-node-check.sh` | Node での照合の土台（`scripts/wasm-node-check.sh`）の回帰テスト（偽の node・wasm-bindgen・cargo と合成の結果） |
| `deny` | `make test-wasm-web-load-check` | `scripts/test-wasm-web-load-check.sh` | web の出力の Node での読み込みの検査 `scripts/wasm-web-load-check.sh` の回帰テスト（偽の node・cargo・wasm-bindgen と、本物の node で偽の glue を読む。ネットワーク不要。[wasm32-web-load-check](./wasm32-web-load-check.md)） |
| `deny` | `make test-wasm-bundler-load-check` | `scripts/test-wasm-bundler-load-check.sh` | bundler の出力の Rspack での束ねと Node での読み込みの検査 `scripts/wasm-bundler-load-check.sh` の回帰テスト（偽の node・cargo・wasm-bindgen と、本物の node で偽の glue を読む。ネットワーク不要。[wasm32-bundler-load-check](./wasm32-bundler-load-check.md)） |
| `deny` | `make deps-check` | `scripts/deps-check.sh` | 依存の `=x.y.z` 固定と承認の記録の一致 |
| `deny` | `make test-deps-check` | `scripts/test-deps-check.sh` | 上の回帰テスト |
| `deny` | `make test-inventory-trace-check` | `scripts/test-inventory-trace-check.sh` | 一覧と項目の対応の検査の回帰テスト（合成 fixture） |
| `deny` | `make test-texture-format-key-check` | `scripts/test-texture-format-key-check.sh` | テクスチャの形式の問合せの鍵の検査 `scripts/texture-format-key-check.sh`（make ターゲットなし）の回帰テスト（合成の入力。cargo があれば example の出力の形も確かめる。ネットワーク不要） |
| `deny` | `make test-feature-key-check` | `scripts/test-feature-key-check.sh` | 機能の問合せの鍵の検査 `scripts/feature-key-check.sh` の回帰テスト（合成の入力。`docs/spec` の取得は不要。ネットワーク不要） |
| `deny` | `make test-session-record-check` | `scripts/test-session-record-check.sh` | 上記 `test-hooks` と同じ回帰テスト |
| `deny` | `make test-perf-record-check` | `scripts/test-perf-record-check.sh` | run ごとの記録の形の検査の回帰テスト（`test-hooks` では流さない） |
| `deny` | `make ci-frame-check` | `scripts/ci-frame-check.sh` | `ci.yml` が枠の事実を保っているかの検査 |
| `deny` | `make test-ci-frame-check` | `scripts/test-ci-frame-check.sh` | 上の回帰テスト（合成 fixture） |
| `deny` | `make test-metal-session` | `scripts/test-metal-session.sh` | 上記 `test-hooks` と同じ回帰テスト |
| `deny` | `make public-api-check` | `scripts/public-api-check.sh` | 製品の workspace の crate の公開 API に wgpu 系の crate の型・経路が出ていないことの検査（走査した公開アイテムの数が `scanned:` / `record:` の行としてログに残る） |
| `deny` | `make test-public-api-check` | `scripts/test-public-api-check.sh` | 上の回帰テスト（合成 JSON と一時 workspace の実物の rustdoc の JSON） |
| `deny` | `make public-name-check` | `scripts/public-name-check.sh` | 製品の workspace の crate の公開アイテムの名前に語の一覧の語が出ていないことの検査（走査の件数が `scanned:` / `record:` の行としてログに残る） |
| `deny` | `make test-public-name-check` | `scripts/test-public-name-check.sh` | 上の回帰テスト（ダミーの語の合成 JSON・合成ソースと、一時 workspace の実物の rustdoc の JSON） |
| `deny` | `make public-api-sdk-check` | `scripts/public-api-sdk-check.sh` | 公開 API と共通の crate の依存にチップの SDK の crate が無いことの検査（件数が `scanned:` / `record:` の行としてログに残る） |
| `deny` | `make test-public-api-sdk-check` | `scripts/test-public-api-sdk-check.sh` | 上の回帰テスト（合成 JSON・合成 metadata・偽のコマンドと、一時 workspace の実物） |
| `deny` | `make core-deps-check` | `scripts/core-deps-check.sh` | 共通の crate の外部依存の一覧の完全一致と feature の転送の検査（件数が `scanned:` / `record:` の行としてログに残る） |
| `deny` | `make test-core-deps-check` | `scripts/test-core-deps-check.sh` | 上の回帰テスト（合成 metadata・偽のコマンド・一時 workspace の実物・TASK-13 の検査との突き合わせ） |
| `deny` | `make exec-deps-check` | `scripts/exec-deps-check.sh` | 下-2 の crate（`crates/exec`）の依存の向きの検査（依存の宣言・依存グラフ・ソースの crate 名。件数が `record:` の行としてログに残る） |
| `deny` | `make test-exec-deps-check` | `scripts/test-exec-deps-check.sh` | 上の回帰テスト（合成の metadata・tree、偽のコマンドと、一時 workspace の実物の cargo metadata / cargo tree） |
| `deny` | `make exec-surface-check` | `scripts/exec-surface-check.sh` | 下-2 の crate（`crates/exec`）のソースの字句と rustdoc の JSON の走査（`make exec-deps-check` の後のステップ。数えた件数が `record:` の行としてログに残り、違反があれば失敗） |
| `deny` | `make test-exec-surface-check` | `scripts/test-exec-surface-check.sh` | 上の走査の回帰テスト（合成の入力・実物の `crates/exec` を写した変異体・実物の下-2 を写した一時 workspace の変異体・陰性の対照・誤用の入力） |
| `deny` | `make doctest-error-code-check` | `scripts/doctest-error-code-check.sh` | doctest の `compile_fail,E…` のエラーコードを `RUSTC_BOOTSTRAP=1` の `cargo test --doc` で照合する（ソースは変更しない・ネットワーク不要） |
| `deny` | `make test-doctest-error-code-check` | `scripts/test-doctest-error-code-check.sh` | 上の回帰テスト（依存の無い一時 crate。正しいコードは通り誤ったコードは落ちること、素の stable では誤りが通る対照を確かめる） |
| `deny` | `make public-api-webgpu-check` | `scripts/public-api-webgpu-check.sh` | 契約のコアの公開面の WebGPU 系の検査（内容の (1)〜(5)〔TASK-241・TASK-155・TASK-313 のポインタ〕。件数が `scanned:` / `record:` の行としてログに残る） |
| `deny` | `make test-public-api-webgpu-check` | `scripts/test-public-api-webgpu-check.sh` | 上の回帰テスト（合成 JSON と一時 workspace の実物の rustdoc の JSON） |
| `deny` | `make baseline-positive-control` | `scripts/baseline-positive-control.sh` | 比較基準の別 workspace に依存グラフの検査と公開 API の検査を当てる陽性対照（`make deny` の後のステップ。検出の件数が `record:` の行としてログに残り、狭い定義・広い定義・公開 API のどれかが 0 件なら失敗） |
| `deny` | `make test-baseline-positive-control` | `scripts/test-baseline-positive-control.sh` | 上の回帰テスト（偽の検査で定義ごとの判定を、一時 workspace の実物の出力でも確かめる） |
| `deny` | `make baseline-verify` | `scripts/baseline-verify.sh` | 比較基準の別 workspace（`baseline-wgpu/`）の fmt / clippy / test（回帰テストは持たない） |
| `deny` | `make upper-layer-check` | `scripts/upper-layer-check.sh` | 上の層（`crates/upper`）と測定の workspace に 4 つの検査（unsafe の不在・チップの crate の不在・直接依存の許可リスト・測定の feature）を当てる（`make deny` の後のステップ。数えた件数が `record:` の行としてログに残り、違反があれば失敗） |
| `deny` | `make test-upper-layer-check` | `scripts/test-upper-layer-check.sh` | 上の検査の回帰テスト（合成の入力、一時 workspace の実物の cargo metadata、実物のリポジトリの合格） |
| `deny` | `make upper-source-check` | `scripts/upper-source-check.sh` | 上の層（`crates/upper`）のソースの字句の走査（`make deny` の後のステップ。数えた件数が `record:` の行としてログに残り、違反があれば失敗） |
| `deny` | `make test-upper-source-check` | `scripts/test-upper-source-check.sh` | 上のソースの走査の回帰テスト（実物の `crates/upper` を写した変異体・陰性の対照・誤用の入力・実物のリポジトリの合格） |
| `deny` | `make test-dep-graph-wgpu-check` | `scripts/test-dep-graph-wgpu-check.sh` | 依存グラフの wgpu 系 crate の検査（`make deny` の中で流れる）の回帰テスト（合成 JSON・合成 tree と一時 workspace の実物の cargo metadata / cargo tree） |
| `deny` | `make test-public-api-diff` | `scripts/test-public-api-diff.sh` | 公開 API の差分の道具 `scripts/public-api-diff.sh` の回帰テスト（合成 JSON だけ） |
| `deny` | `make test-rerun-compare` | `scripts/test-rerun-compare.sh` | 前の記録と比べる道具 `scripts/rerun-compare.sh` の回帰テスト（合成の記録の部品だけ） |
| `deny` | `make test-record-summary` | `scripts/test-record-summary.sh` | 試験の枠の記録から集計を出す道具と、`make verify` の記録の扱いの回帰テスト（合成の部品と偽の cargo） |

- `test-hooks-macos` だけで、`/bin/bash` による直接実行のステップ（`scripts/hooks/test-hooks.sh` と、`scripts/test-session-record-check.sh`・`scripts/test-metal-session.sh`・`scripts/test-record-summary.sh`）がある
- `wasm-arm64` ジョブには、make ターゲットのほかに Node と wasm-bindgen の CLI の導入（版固定・SHA256 検証）と版の確認のステップがある
- `verify-macos` ジョブには、make ターゲットのほかに toolchain の導入と python3 の版の表示のステップがある（版の判定はせず、3.8 未満・欠落は `make verify` の集計の道具が終了コード 2 で失敗させる）。ruleset の必須チェックに登録している
- `deny` ジョブには、上の make ターゲットのほかに cargo-deny の導入・版の確認・jq / python3 の版の表示のステップがある（枠の検査ではないため表から外した）

### CI が呼ばない make ターゲット

| ターゲット | 理由（コード内の記述による） |
| ---------- | ---------------------------- |
| `help`・`doctor`・`setup` | 開発者向けの案内・環境確認・導入。検査ではない |
| `dep-graph-wgpu-check` | `make deny` の中で同じスクリプトを呼ぶので、別ステップにしない（`scripts/deny.sh`） |
| `profile-dep-graph-check` | `make deny` の中で同じスクリプトを呼ぶので、別ステップにしない（`scripts/deny.sh`） |
| `profile-dep-graph-positive-control` | `make deny` の中で検査の直後に同じスクリプトを呼ぶので、別ステップにしない（`scripts/deny.sh`） |
| `test-profile-dep-graph-check`・`test-profile-dep-graph-positive-control` | 本体は `make deny` の中で流れる。回帰テストは CI のジョブからは呼ばず、手元で流す（`CLAUDE.md` の品質ゲートの記述。[profile-dep-graph-check](./profile-dep-graph-check.md)） |
| `wasm-compile-probe-check` | `make wasm-verify` の中で同じスクリプトを呼ぶので、別ステップにしない（`scripts/wasm-verify.sh`） |
| `inventory-trace-check` | 入力が private 側にあり、本リポの CI には組み込まない（`ci.yml` の `deny` ジョブのコメント） |
| `feature-key-check` | 入力が private 側にあり、本リポの CI には組み込まない（`scripts/feature-key-check.sh` の先頭コメント）。回帰テストの `test-feature-key-check` は `deny` ジョブが呼ぶ |

`make wasm-verify`（上の表の `deny`・`wasm-arm64` の行）は `scripts/wasm-build-check.sh --cfg-only` を呼び、`cfg:` の行だけを出す（TASK-2954 のポインタ。[wasm32-build](./wasm32-build.md) を参照）。`make wasm-build-check`（全行）は CI から呼ばない。

現状の `crates/` では `scripts/wasm-build-check.sh --cfg-only` の `cfg:` の行が `sites=5 label=match`（`record:` は `mode=cfg-only cfg_sites=5 not_run=0`、終了コード 0）になる。型の名前を渡す全行の経路で not-run になるのは `type:` の行だけで、上の表の `wasm-build-check` の行はこの点で記録時点の書き方のままになっている。上の表の `deny`・`wasm-arm64` の `make wasm-verify` の行が挙げる段のほかに、`make wasm-verify` は `crates/contract` の試験の wasm32 の simd128 の構成の clippy（`-D warnings`）と、`scripts/wasm-build-check.sh --cfg-only` の段（`crates/` の simd128 の cfg の検査）も流す（`scripts/wasm-verify.sh`。TASK-2954 のポインタ）。

今の値の補い（base 8c52335）: `make wasm-verify` は上の simd128 の構成の clippy の隣で、同じ feature の組（`--no-default-features --features contract-core,cpu-isa,cpu-ops,test-support`）の契約の crate の試験を simd128 なしの wasm32 でも clippy（`-D warnings`）にかける（`scripts/wasm-verify.sh`。`--target-dir` は `<target_directory>/wasm32-scalar`）。

今の値の補い（base 09a69f3）: `deny` ジョブは `make wasm-verify` の後のステップで `make wasm-build-check`（全行。`Makefile` の入口が共通の crate の型の名前を `--require-type` で渡す）も呼ぶ。`wasm-build-check` は上の「CI が呼ばない make ターゲット」の表から外した。その後の段落の「`make wasm-build-check`（全行）は CI から呼ばない」と、続く段落の「上の表の `wasm-build-check` の行は記録時点の書き方のまま」は記録時点の書き方のまま。

`scripts/session-record-check.sh`・`scripts/metal-session.sh`・`scripts/record-summary.sh`・`scripts/public-api-diff.sh`・`scripts/rerun-compare.sh`・`scripts/spirv-repro-check.sh` の本体は引数が要るため make ターゲットを持たない（各スクリプトの先頭コメントと [makefile](../.claude/rules/makefile.md)）。

## `ci-frame-check`（`scripts/ci-frame-check.sh`）

`ci.yml` 自身を入力にして枠の事実を確かめる。YAML の汎用パーサではなく、行とインデントだけを読む（Python 3.8 以上の標準ライブラリ）。

### 入口と終了コード

| 入口 | 内容 |
| ---- | ---- |
| `make ci-frame-check` | 既定の入力 `.github/workflows/ci.yml` を検査する |
| `scripts/ci-frame-check.sh` | 直接実行 |
| `scripts/ci-frame-check.sh --workflow <path>` | 入力を差し替える（回帰テストが合成 fixture を渡すために使う） |

| 終了コード | 意味 |
| ---------- | ---- |
| 0 | 合格（`ok: ci workflow frame (<ジョブ数> jobs, rules F1-F6)` を標準出力へ） |
| 1 | 違反（`violation: <規則> line <行> job <ジョブ>: <文言>` と `FAILED: <件数> violation(s)` を標準エラーへ） |
| 2 | 誤用・前提の不足（未知の引数・パスが無い・python3 が無い。成功扱いにしない） |

入力を読むだけで、ファイルを作らず、ネットワークを使わない。

### 規則

許可ラベルの定数はスクリプトの 1 か所だけ。

| 規則 | 内容 |
| ---- | ---- |
| F1 | 集約ジョブ `ci-complete` があり、ジョブ単位の `if` が `always()` である |
| F2 | `ci-complete` の `needs` が、それ以外の全ジョブ ID と過不足なく一致する |
| F3 | 各ジョブの `runs-on` が許可ラベル（`ubuntu-latest`・`macos-latest`・`ubuntu-24.04-arm`）か、軽量の job 3 つに限った単独の `gha-light-public` か、リテラルの並びの matrix 参照である（matrix の要素は許可ラベルだけ。matrix に `include` / `exclude` があれば読み切れないとして違反。`self-hosted`・配列・他のセルフホストのラベルも違反） |
| F4 | `continue-on-error` のキーがどこにも無い（値・引用符・フロー形式の中でも問わない） |
| F5 | コメント行以外に `\|\| true`・`\|\| :` の綴りが無い |
| F6 | `always()` が F1 の 1 か所以外に現れない |

読めない形（タブのインデント・アンカー・マージキー・対応外の `needs` / `runs-on` / matrix の書き方・ジョブ ID の重複・`jobs` の欠落）は違反にする。行の途中の `#` 以降は読み飛ばさないので、行中コメントの綴りも違反になる。

### 検査しないもの

`ci-complete` の判定式の中身、`ci.yml` 以外の workflow、ruleset の登録、ステップ単位の `if`、F5 の綴り以外の握りつぶし（`set +e` など）。

## 規則とテストの対応

テストは `scripts/test-ci-frame-check.sh`（`make test-ci-frame-check`）。合成 fixture と実物の写しだけを使い、リポジトリのファイルを変更しない。判定は終了コード・標準出力・標準エラーの部分一致・違反の件数で行う。ケース名の接頭辞が規則に対応する。

| 規則・項目 | ケース名（接頭辞または名前） |
| ---------- | ---------------------------- |
| 合格 | `pass: real ci.yml (no arguments)`、`pass: synthetic base`、`pass: needs in flow form`、`pass: needs in flow form with trailing comment`、`pass: '\|\| { ...; exit 1; }' form`、`pass: spellings only in comment lines`、`pass: indented comment line` |
| F1 | `F1: ci-complete without if`、`F1: ci-complete with other condition`、`F1: always() with extra condition`、`F1: ci-complete missing` |
| F2 | `F2: needs lacks a job`、`F2: needs names unknown job and lacks one`、`F2: needs scalar covers only one job`、`F2: needs in unsupported form`、`F2: needs missing`、`F2: real ci.yml copy without one needs line` |
| F3 | `F3: self-hosted`、`F3: runs-on as array`、`F3: label outside the allowed set`、`F3: matrix element outside the allowed set`、`F3: other expression`、`F3: matrix key not found`、`F3: job without runs-on`、`F3: matrix from an expression`、`F3: matrix include is rejected`、`F3: matrix exclude is rejected`、`pass: gha-light-public on ci-complete`、`pass: gha-light-public in single quotes on ci-complete`、`pass: gha-light-public on real check job`、`pass: gha-light-public on real pr-title job`、`F3: gha-light-public on a job outside the lightweight set`、`F3: gha-light-public on real verify job`、`F3: gha-light-public on real wasm-arm64 job`、`F3: gha-light-public as array`、`F3: self-hosted with gha-light-public`、`F3: private label gha-light`、`F3: label that only starts with gha-light-public`、`F3: template expression is not accepted`、`F3: matrix element gha-light-public` |
| F4 | `F4: step-level continue-on-error`、`F4: job-level continue-on-error with false`、`F4: single-quoted continue-on-error key`、`F4: double-quoted continue-on-error key` |
| F5 | `F5: '\|\| true'`、`F5: '\|\| :'`、`F5: spelling in a trailing comment is still a violation` |
| F6 | `F6: step-level always() in another job`、`F6: job-level always() in another job` |
| 複数の違反 | `multiple: F3 and F5` |
| 読めない形 | `unreadable: no jobs key`、`unreadable: tab in indentation`、`unreadable: duplicate job id`、`unreadable: anchor`、`unreadable: merge key` |
| 誤用（終了コード 2） | `misuse: unknown argument`、`misuse: stray positional`、`misuse: --workflow without value`、`misuse: path does not exist`、`misuse: directory instead of file` |
| 入力を変更しない | `invariant: input and directory unchanged` |

python3 が無い場合の終了コード 2 を確かめるケースは無い。

## 検査を足すときの手順

1. 実体を `scripts/<name>.sh` に置く（[makefile](../.claude/rules/makefile.md) の「新規スクリプトの規約」）
2. `make` のターゲットを足し、同期点（`.PHONY`・`## `・`scripts/help.sh`・契約の表・`README.md`・`CLAUDE.md`）を同じ PR で直す
3. 回帰テスト（`scripts/test-<name>.sh` と `make test-<name>`）を足す
4. 「分類」の表で選んだ既存ジョブへ、検査と回帰テストのステップを足す。`ci.yml` 先頭のコメントの列挙と、規約の必須チェックの括弧書きを合わせる。本書の対応表も直す
5. ツールを足すなら版固定 + SHA256 検証（[github-actions](../.claude/rules/github-actions.md) のジョブ追加の 7）。外部依存の追加は承認フロー（[dependency-policy](../.claude/rules/dependency-policy.md)）
6. `lefthook` と重複させない（[git-hooks](../.claude/rules/git-hooks.md)）
7. PR の題・ブランチ名など PR 由来の文字列を `run` へ直接展開しない（`pr-title` の先例）

## 確かめ方

| コマンド | 確かめること |
| -------- | ------------ |
| `make ci-frame-check` | 実物の `ci.yml` が F1〜F6 を満たす（終了コード 0） |
| `make test-ci-frame-check` | 検査自体の回帰テスト（末尾に `passed: <件数>, failed: <件数>`） |
| `make check` | 整形・シェルの静的検査 |
| `grep -n "run: make " .github/workflows/ci.yml` | 上の対応表と `ci.yml` の突き合わせ |

`ci.yml`・`scripts/ci-frame-check.sh` を変えたら、`make ci-frame-check` と `make test-ci-frame-check` を通す。

## 今の値の補い（base ed82c18）

（注: 2026-11-30 に `wasm-macos`〔macos-latest〕は `wasm-arm64`〔ubuntu-24.04-arm〕に置き換え、`test-hooks` の matrix は `test-hooks`・`test-hooks-macos` の 2 ジョブに分け、`test-hooks-macos`・`verify-macos` は step 単位の skip からジョブ単位の skip に変えた。以下の記録の `wasm-macos`・matrix・step 単位の skip は当時の形）

記録時点の表と既存の節は書き換えない。以下は base `ed82c18` で観測した今の値（実行環境は GPU なしの Linux x86_64）。

| 節 | 記録の値 → 今の値 | 測ったコマンド |
| -- | ----------------- | -------------- |
| `:134` の `cfg:` の行 | `sites=5 label=match`（`cfg_sites=5`）→ `sites=6 label=match`（`cfg_sites=6`） | `scripts/wasm-build-check.sh --cfg-only` |

## 今の値の補い（base 80164f4）

記録時点の表と既存の節は書き換えない。以下は base `80164f4` で観測した今の値（実行環境は GPU なしの Linux x86_64）。

| 節 | 記録の値 → 今の値 | 測ったコマンド |
| -- | ----------------- | -------------- |
| `base ed82c18` の補いの `:134` | `sites=5` を含む `cfg:` の行は `:134` ではなく `:133` | `grep -n "sites=5 label=match" docs/ci-device-free-jobs.md` |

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
| `grep -n "run: make " .github/workflows/ci.yml` | 上の対応表と `ci.yml` の突き合わせ |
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

## 関連

- 関連: TASK-18（[ci-job-split](./ci-job-split.md)。`verify-macos` は TASK-18 の記録と TASK-158 のポインタ）、TASK-23（[test-frame](./test-frame.md)）
- [unsafe-policy](./unsafe-policy.md)
- [github-actions](../.claude/rules/github-actions.md)・[makefile](../.claude/rules/makefile.md)・[git-hooks](../.claude/rules/git-hooks.md)
- [spec-confidentiality](../.claude/rules/spec-confidentiality.md)

## 今の値の補い（base 5fa953d）

記録時点の表と既存の節は書き換えない。以下は base `5fa953d` で観測した今の値（実行環境は GPU なしの Linux）。

| 節 | 記録の値 → 今の値 | 測ったコマンド |
| -- | ----------------- | -------------- |
| 上の `verify-macos` の make ターゲットの対応表 | 行は `make verify`・`make build-profiles`・`make profile-test-count-check`・`make measure-verify` → `make measure-verify` の次のステップとして `make baseline-verify`（`scripts/baseline-verify.sh`。`deny` と同じ比較基準の別 workspace `baseline-wgpu/` の fmt / clippy / test を macOS で流す。macOS 向けの module をコンパイル・lint する。回帰テストは持たない）が加わる。条件・`continue-on-error` は無く、`timeout-minutes`・check 名・`ci-complete` の `needs` は変えていない | `grep -n "run: make baseline-verify" .github/workflows/ci.yml` |

## 今の値の補い（`verify-macos` の `graphics` 無しの Metal の組）

記録時点の表と既存の節は書き換えない。`verify-macos` の `make verify` は `--all-features` なので `graphics` が常に付き、`graphics` 無しでだけコンパイルされる Metal の試験（`backend_metal_fault.rs` の `#[cfg(not(feature = "graphics"))]` の部分と `backend_metal_request_no_fallback.rs` の graphics 無しの形）が流れなかった。`scripts/build-profiles.sh` の `NATIVE_SETS` に `backend-metal,fault-injection` の組を足し、`verify` と `verify-macos` の `make build-profiles` が build・clippy（`-D warnings`）・test を流す。ジョブ・ステップ・check 名・`ci-complete` の `needs` は変えていない。Linux では Metal の試験は cfg で外れ 0 本になり、本数が流れるのは macOS だけ。

| 節 | 記録の値 → 今の値 | 測ったコマンド |
| -- | ----------------- | -------------- |
| 上の `make build-profiles` の行 | `NATIVE_SETS` の組に `backend-metal,fault-injection` が加わる | `grep -n '"backend-metal,fault-injection"' scripts/build-profiles.sh` |

## 今の値の補い（base 7cb3d6e）

記録時点の表と既存の節は書き換えない。以下は base `7cb3d6e` に本 PR の変更を当てた今の値（実行環境は GPU なしの Linux）。

| 節 | 記録の値 → 今の値 | 測ったコマンド |
| -- | ----------------- | -------------- |
| `ci.yml` が呼ぶ検査と make ターゲットの対応の `deny` の `make test-session-record-check`・`make test-metal-session` の 2 行 | `deny` も呼ぶ（「上記 `test-hooks` と同じ回帰テスト」）→ `deny` からは外れ、`test-hooks`（`ubuntu-latest`・`macos-latest`）だけが呼ぶ。どちらも合成 fixture・偽のコマンドの試験でツールチェーンに依らず、同じ `ubuntu-latest` の 2 つのジョブで同じ件数（passed 146・298）だった（件数は OS で変わる。手元の macOS では `make test-session-record-check` が passed 149）。check 名・`ci-complete` の `needs` は変えていない | `grep -n -E 'run: make test-(session-record-check\|metal-session)' .github/workflows/ci.yml` |
| 失敗したときの扱いの「ステップ」の行（条件で黙って飛ばさない） | 例外として、`test-hooks`・`verify`・`deny`・`wasm-macos`・`verify-macos` の重い step に `if: github.base_ref != 'main' || steps.paths.outputs.run != 'false'` が付く。`main` 向けの PR の変更が検査の読まないパス（`ci.yml` の env `CHANGED_PATHS_SKIP_GLOBS`）だけのときだけ省き、判定の `run` と `reason` は `Detect changed paths` の step のログに残る。ツールの導入と版の確かめ・依存の監査（`deny` ジョブの `make measure-verify` を含む）・依存の向きと公開面の検査と `make doctest-error-code-check` の本体・`make ci-frame-check` と、依存の監査・依存グラフの検査と CI の枠の検査の回帰テスト（`make test-deps-check`・`make test-dep-graph-wgpu-check`・`make test-core-deps-check`・`make test-exec-deps-check`・`make test-ci-frame-check`）には付けない。区分と skip-globs の条件は [github-actions](../.claude/rules/github-actions.md)（「発火条件」） | `grep -c "^ *if: .*steps.paths.outputs.run != 'false'" .github/workflows/ci.yml`（43） |

## 今の値の補い（`deny` から `test-hooks` へ移した回帰テスト）

記録時点の表と既存の節は書き換えない（上の分類の表の `test-hooks` の行は、どのジョブに足すかの規則なので直した）。以下は本 PR の変更を当てた今の値（2026-12-05。`deny` ジョブの所要を縮めるため）。

| 節 | 記録の値 → 今の値 | 確かめ方 |
| -- | ----------------- | -------- |
| `ci.yml` が呼ぶ検査と make ターゲットの対応の `deny` の `make test-inventory-trace-check`・`make test-texture-format-key-check`・`make test-feature-key-check`・`make test-record-summary`・`make test-wasm-node-check`・`make test-public-api-diff`・`make test-rerun-compare` の 7 行 | job の列 `deny` → `test-hooks`（`ubuntu-latest`。`test-hooks-macos` は変えない）。どれも実物の cargo を呼ばないか、呼んでも `--offline` ではなく前の step の取得に頼らない。`if: github.base_ref != 'main' \|\| steps.paths.outputs.run != 'false'` は元のまま。`test-hooks` に toolchain の step（`rust-toolchain.toml`）を足し、`timeout-minutes` を 10 → 20 にした。check 名・`ci-complete` の `needs` は変えていない | `grep -n -E 'run: make test-(inventory-trace-check\|texture-format-key-check\|feature-key-check\|record-summary\|wasm-node-check\|public-api-diff\|rerun-compare)$' .github/workflows/ci.yml`（`test-hooks` ジョブの 7 件だけが返る） |
| 同じ表の `deny` の `make test-perf-record-check`・`make test-upper-source-check`・`make test-doctest-error-code-check` の行 | 変えない（`deny` のまま）。`test-perf-record-check` は表の「`test-hooks` では流さない」に従う。`test-upper-source-check`・`test-doctest-error-code-check` は検査本体（`make upper-source-check`・`make doctest-error-code-check`）が `deny` で流れるので、本体と同じジョブに置く | `grep -n -E 'run: make test-(perf-record-check\|upper-source-check\|doctest-error-code-check)$' .github/workflows/ci.yml`（`deny` ジョブの 3 件） |
| 記録の文書（`docs/feature-keys.md`・`docs/limit-downlevel-keys.md`・`docs/texture-format-keys.md`・`docs/public-api-diff.md`・`docs/rerun-frame.md`・`docs/wasm32-node-foundation.md`・`docs/wasm32-native-parity.md`・`docs/cpu-ops-topk-signed-zero.md`）の「`deny` ジョブが呼ぶ」「`make deny (cargo-deny)` ジョブの step」 | 当時の値として書き換えない。上の 7 本は今は `test-hooks` ジョブ（check 名 `hook script tests (ubuntu-latest)`）の同じ名前の step で流れる | `git grep -n 'deny' -- docs/feature-keys.md docs/rerun-frame.md` ほか |

## 今の値の補い（`verify-macos` の `make public-api-webgpu-check`）

記録時点の表と既存の節は書き換えない。上の `verify-macos` の make ターゲットの対応表の行に、`make profile-test-count-check` の後のステップとして `make public-api-webgpu-check`（`scripts/public-api-webgpu-check.sh`）が加わる。`deny` と同じ公開面の WebGPU の名前の検査を macOS で流す（rustdoc の JSON は流した OS の target で作る。回帰テストは流さない）。

| 節 | 記録の値 → 今の値 | 測ったコマンド |
| -- | ----------------- | -------------- |
| 上の `verify-macos` の make ターゲットの対応表 | `make public-api-webgpu-check` の行なし → 加わる | `grep -n "run: make public-api-webgpu-check" .github/workflows/ci.yml`（`deny` と `verify-macos` の 2 か所） |

## 今の値の補い（`verify` の `make darwin-clippy`）

記録時点の表と既存の節は書き換えない。上の make ターゲットの対応表の `verify` の行に、`make build-profiles` の後・`make profile-test-count-check` の前のステップとして `make darwin-clippy`（`scripts/darwin-clippy.sh`。macOS 向け〈`aarch64-apple-darwin`〉の clippy〈`-D warnings`〉を Linux で流す型検査）が加わる。直前に `rustup target add aarch64-apple-darwin` のステップがあり、どちらも `if: github.base_ref != 'main' || steps.paths.outputs.run != 'false'` を持つ。`continue-on-error` は無く、check 名・`ci-complete` の `needs` は変えていない。

| 節 | 記録の値 → 今の値 | 確かめ方 |
| -- | ----------------- | -------- |
| 対応表の `verify` の行 | `make darwin-clippy` の行なし → 加わる | `grep -n "run: make darwin-clippy" .github/workflows/ci.yml` |

## 今の値の補い（`make darwin-clippy` の `backend-metal` だけの組）

記録時点の表と既存の節は書き換えない。`scripts/darwin-clippy.sh` は、workspace の `--all-features` の clippy の後に、契約の crate の `--features backend-metal` だけの組の clippy（`-D warnings`）も流す。既定で無効の feature の裏にだけ定義があり、無効の組から参照している形は `--all-features` では見えないため。CI のステップ・check 名・`ci-complete` の `needs` は変えていない。

| 節 | 記録の値 → 今の値 | 確かめ方 |
| -- | ----------------- | -------- |
| 上の節の `make darwin-clippy` | `--all-features` の 1 回 → `--features backend-metal` の組を足した 2 回 | `grep -n -- "--features backend-metal" scripts/darwin-clippy.sh` |
