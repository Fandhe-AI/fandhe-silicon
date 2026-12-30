# 機材の要らないジョブの枠（TASK-112）の所在と現状の事実

CI で動かす、機材（実機・GPU）の要らない検査の枠について、本リポのコードと公開テストから説明できる事実を記録する。
記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-112・TASK-18。ポインタのみ）。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。
ジョブ・runner の一覧は [ci-job-split](./ci-job-split.md) を指す。本書は「枠に関わる事実」だけを置き、「どの検査をどのジョブが呼ぶか」は [ci-device-free-jobs-make-targets](./ci-device-free-jobs-make-targets.md) を指す。

## 枠の対象

- GitHub ホステッドの runner の上で完結する検査（軽量の job の `pr-title`・`ci-complete` は org の public 用の軽量ランナー `gha-light-public`。下の「実行場所」）。入力は本リポの追跡ファイルと合成 fixture で、ソースを変更しない
- `ci.yml` の `runs-on` は `ubuntu-latest` と、`wasm-arm64`（GitHub ホステッドの `ubuntu-24.04-arm`）、`test-hooks-macos`・`verify-macos`（`macos-latest`）、軽量の job（`pr-title`・`ci-complete`）の単独の `gha-light-public` だけ。`self-hosted` の指定は無い

## 分類（どのジョブに足すか）

検査は、要る道具をすでに用意しているジョブへ、ステップとして足す。

| ジョブ | 用意しているもの | 足せるステップ |
| ------ | ---------------- | -------------- |
| `check` | 版固定の editorconfig-checker・shellcheck（Rust の toolchain は入れていない） | 書式・シェルの静的検査 |
| `verify` | `rust-toolchain.toml` の toolchain | workspace のビルド・lint・試験、feature の組・target ごとの確かめ、足した検査の回帰テスト（本体と同じジョブ） |
| `build-profiles-1`・`build-profiles-2` | `rust-toolchain.toml` の toolchain | `make build-profiles` の分担（組は `scripts/build-profiles.sh` へ足す。ステップは足さない） |
| `deny` | toolchain、版固定の cargo-deny、runner 同梱の jq・python3 | 依存グラフ・manifest・`ci.yml` を読む検査、検査スクリプト自体の回帰テスト |
| `deny-wasm` | toolchain、runner 同梱の jq・python3 | wasm32 向けと `measure/` の別 workspace の確かめ、wasm32 の道具の回帰テスト |
| `test-hooks`・`test-hooks-macos` | bash + git、runner 同梱の python3（ubuntu・macOS）。`test-hooks` は `rust-toolchain.toml` の toolchain と runner 同梱の node も | `scripts/hooks/` と、macOS の上で直接実行する手順のスクリプトの回帰テスト。`test-hooks` は、検査本体を `deny` で流さない検査スクリプトの回帰テストのうち、依存の取得（`--offline` で前の step の取得に頼る形）に頼らないものも受け持つ。`test-hooks-macos` は最後に `rust-toolchain.toml` の toolchain を入れて `make build-profiles` の分担 1 を流す |
| `wasm-arm64` | toolchain、版固定・SHA256 検証済みの Node と wasm-bindgen の CLI（linux-arm64）、runner 同梱の jq・python3 | wasm32 のビルド・glue 込みの量・Node での照合（実物の道具が要るもの） |
| `verify-macos` | `rust-toolchain.toml` の toolchain（macOS arm64 の標準の runner）、runner 同梱の python3 | macOS でだけ有効になる Metal の背後実装（`backend-metal`）の workspace のビルド・lint・device の要らない試験、feature の組ごとの確かめ（分担 2）。device の要る試験（`#[ignore]`）とシェーダーのコンパイラ（`xcrun metal`）は流さない |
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

- [ci-device-free-jobs-make-targets](./ci-device-free-jobs-make-targets.md) を指す。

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
4. 「分類」の表で選んだ既存ジョブへ、検査と回帰テストのステップを足す。`ci.yml` 先頭のコメントの列挙と、規約の必須チェックの括弧書きを合わせる。[対応の頁](./ci-device-free-jobs-make-targets.md)の対応表も直す
5. ツールを足すなら版固定 + SHA256 検証（[github-actions](../.claude/rules/github-actions.md) のジョブ追加の 7）。外部依存の追加は承認フロー（[dependency-policy](../.claude/rules/dependency-policy.md)）
6. `lefthook` と重複させない（[git-hooks](../.claude/rules/git-hooks.md)）
7. PR の題・ブランチ名など PR 由来の文字列を `run` へ直接展開しない（`pr-title` の先例）

## 確かめ方

| コマンド | 確かめること |
| -------- | ------------ |
| `make ci-frame-check` | 実物の `ci.yml` が F1〜F6 を満たす（終了コード 0） |
| `make test-ci-frame-check` | 検査自体の回帰テスト（末尾に `passed: <件数>, failed: <件数>`） |
| `make check` | 整形・シェルの静的検査 |
| `grep -n "run: make " .github/workflows/ci.yml` | [対応表](./ci-device-free-jobs-make-targets.md)と `ci.yml` の突き合わせ |

`ci.yml`・`scripts/ci-frame-check.sh` を変えたら、`make ci-frame-check` と `make test-ci-frame-check` を通す。

## 今の値の補い

- [ci-device-free-jobs-notes](./ci-device-free-jobs-notes.md) の「今の値の補い」の節を指す。

## `verify-macos` の測定の別 workspace（TASK-1008）

- [ci-device-free-jobs-notes](./ci-device-free-jobs-notes.md) を指す。

## `verify-macos` の公開面の WebGPU の名前の検査（TASK-155）

- [ci-device-free-jobs-notes](./ci-device-free-jobs-notes.md) を指す。

## 関連

- 関連: TASK-18（[ci-job-split](./ci-job-split.md)。`verify-macos` は TASK-18 の記録と TASK-158 のポインタ）、TASK-23（[test-frame](./test-frame.md)）
- [unsafe-policy](./unsafe-policy.md)
- [github-actions](../.claude/rules/github-actions.md)・[makefile](../.claude/rules/makefile.md)・[git-hooks](../.claude/rules/git-hooks.md)
- [spec-confidentiality](../.claude/rules/spec-confidentiality.md)
