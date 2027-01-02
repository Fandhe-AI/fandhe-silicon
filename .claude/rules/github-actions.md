---
paths:
  - ".github/workflows/**"
description: >
  GitHub Actions ワークフローを編集する際の方針。runner 方針（public は GitHub ホステッド。軽量の job は `gha-light-public` 可）、必須チェックと
  集約ジョブ、発火条件、ジョブ追加チェックリスト、既存ジョブへ検査を足すときの枠、
  所要時間の計測方法を規定する。
---

# GitHub Actions 編集ルール

「キャッシュ方針」（前提（容量と課金）・入れる前に効果を測る・保存は main への push だけ・キーの設計・サイズを抑える・計測・PR のチェックリスト）は、`.github/workflows/ci.yml` の編集時だけ読み込まれる [github-actions-cache.md](./github-actions-cache.md) へ原文のまま移した。ほかのワークフローでキャッシュを使うときも、そのファイルを読む。

## runner 方針

- 本リポは **public**。runner は GitHub ホステッド（`ubuntu-latest`）を使う（軽量の job は下の `gha-light-public` の例外）
- 例外: `ci.yml` の `test-hooks-macos`（check 名 `hook script tests (macos-latest)`）は macOS の BSD 系挙動と標準 bash 3.2 を検証するため `macos-latest` の単独ジョブにする（最後に `make build-profiles-shard-1` も流す。分担 2 は `verify-macos`）。ubuntu 側の `test-hooks` も matrix から外し、`runs-on: ubuntu-latest` と `name: "hook script tests (ubuntu-latest)"` のリテラルの単独ジョブにする（check 名は 2 件とも不変。job 単位の `if` で skip するジョブは matrix にしない。「発火条件」）
- 例外: `ci.yml` の `wasm-arm64`（check 名 `wasm32 build + size + node (ubuntu-24.04-arm)`）は、wasm32 のビルド・glue 込みの量・Node での照合を、版固定の Node と wasm-bindgen の CLI を入れた arm64 の `ubuntu-24.04-arm`（public リポの標準の GitHub ホステッド runner）で流す。`wasm/node/cases.json` に wasm の出力をネイティブの NEON の参照と比べる行があり、その参照は aarch64 のビルドでだけ作られるため（Apple 固有の検証ではない）。キャッシュは使わない。macOS の runner の待ちを減らすため macOS から移した（2026-11-30。旧ジョブ `wasm-macos`・check 名 `wasm32 build + size + node (macos-latest)`）。`ubuntu-24.04-arm` は `scripts/ci-frame-check.sh` の `ALLOWED_LABELS`（runner のラベルの単一宣言点）と `scripts/test-ci-frame-check.sh` の fixture に足す（足すのはこの 1 件だけで、このジョブのため）。版固定の Node と wasm-bindgen の CLI の SHA256 は linux-arm64（`aarch64-unknown-linux-gnu`）の資産で取り直す（版と SHA256 の検証は省かない）
- 例外: `ci.yml` の `verify-macos`（check 名 `make verify + build-profiles (macos-latest)`）は、macOS でだけ有効になる Metal の背後実装をビルド・lint・device の要らない試験で確かめる。PR では job 単位の `if` で起動せず、main への push でだけ起動する（「発火条件」。2026-12-08）。PR で macOS 向けの lint を失わないよう、`verify` ジョブが `rustup target add aarch64-apple-darwin` の後に `make darwin-clippy`（型検査だけ）を流す。device の要る試験は流さない。`make profile-test-count-check`・`make public-api-webgpu-check`・`make measure-verify` も流す。標準の `macos-latest` だけを使い（larger runner のラベルは書かない）、キャッシュは使わない。`ci-complete` の `needs` に入れており、ruleset の必須チェックにも登録している
- 例外（組織承認済み。codex は 2026-08-07、antigravity は 2026-12-05、local LLM は 2026-12-06）: `ai-review.yml` が呼ぶ組織の reusable workflow（`Fandhe-AI/actions` の `ai-review-multi.yml`）の review ジョブ
  （provider: codex・antigravity・local LLM）は、provider ごとの self-hosted の専用 runner
  （非 root・sudo なし・docker.sock なし・PAT なし・1 ランナー 1 provider。ラベルは provider 名、local LLM は `llm`）で動く。
  fork PR では reusable workflow 側が fail-closed で実行を拒否する。適用条件・例外が及ばない範囲は
  Fandhe-AI/actions の `ai-review/docs/runner-exception.md` に従い、ここへ書き写さない。
  この provider 専用 runner の例外は review ジョブに閉じ、`preflight`・`post_feedback`・集約の `ai-review-gate` には及ばない。
  これらは既定では `ubuntu-latest`（wrapper の `post-feedback-runner` と `gate-runner` を明示しないときの既定値）で動く。
- 例外（上の review ジョブの例外とは**別枠の限定的な許可**。ユーザー承認済み: ai-review の `preflight`・`post_feedback`・`ai-review-gate` は 2026-12-09、軽量の job は 2026-12-10）:
  資格情報を持たない軽量の self-hosted runner の public 用（ラベル `gha-light-public`、ランナーグループ `light-public`）を、次の 2 つに限って使ってよい。
  - `ai-review.yml` の `preflight`・`post_feedback`・集約の `ai-review-gate`。wrapper に書く値は `post-feedback-runner: gha-light-public`（`preflight` と `post_feedback`）と
    `gate-runner: gha-light-public`（`ai-review-gate`）の 2 つだけで、`runs-on`・`runner`・`runner-label` など他の runner 宣言は従来どおり GitHub ホステッドだけ
    （review ジョブの runner を `gha-light-public` にしない）。
  - 軽量の job の `runs-on: gha-light-public`（GitHub ホステッドの同時実行の枠を空けるため。ビルド・テスト・Docker・sudo・`GITHUB_TOKEN` 以外の secrets を使わない job に限る。
    `ci.yml` では `ci-complete`・`pr-title`、`main-red-notify.yml` では `notify`。`check` は shellcheck が軽量ランナーのメモリ上限で落ちるため GitHub ホステッドのまま）。`runs-on` は**単独のラベル**で書き、`self-hosted` や配列
    （`[self-hosted, gha-light-public]`）は使わない（割り当たらない）。`ci-frame-check` の F3 は、`ci.yml` の `check`・`ci-complete`・`pr-title`（`LIGHT_PUBLIC_JOBS`）の 3 つにだけ許し、ほかの job・matrix の要素には許さない（`check` は今は ubuntu-latest）。ビルド・テストを回す job は GitHub ホステッドのままにする。
  条件・範囲・前提は Fandhe-AI/actions の `docs/runner-policy.md` §3（「本 org の public リポジトリでの任意の指定」）と
  `ai-review/docs/runner-exception.md` に従い、ここへ書き写さない。
- public で self-hosted を使うと fork PR 経由で任意コードが実行されるため、上の承認済みの例外（review ジョブの provider 専用 runner・`gha-light-public`）以外に self-hosted を追加しない。
  `self-hosted` ラベルの直書きや、`gha-light-public` 以外のセルフホストのラベルは使わない

## 必須チェックと集約ジョブ

- ruleset `main-protection` の required status checks（13 件。どれも GitHub Actions の integration に束縛）:
  - `ci.yml`: `ci-complete`・`make check (editorconfig-checker + shellcheck)`・`make verify (fmt + clippy + test)`〔`make verify` は試験の枠の記録から集計の表をジョブのログに出す。artifact・PR の Summary には出さない〕・
    `make build-profiles (shard 1/2)`〔ジョブ `build-profiles-1`〕・`make build-profiles (shard 2/2)`〔ジョブ `build-profiles-2`〕・`make wasm-verify + measure-verify`〔ジョブ `deny-wasm`〕（この 3 件は下の「分割で足した 3 件」）・
    `make deny (cargo-deny)`（`make deps-check` / `make test-deps-check` / `make test-perf-record-check` / `make ci-frame-check` / `make test-ci-frame-check` / `make public-api-check` / `make test-public-api-check` / `make public-name-check` / `make test-public-name-check` / `make public-api-sdk-check` / `make test-public-api-sdk-check` / `make core-deps-check` / `make test-core-deps-check` / `make exec-deps-check` / `make test-exec-deps-check` / `make exec-surface-check` / `make test-exec-surface-check` / `make doctest-error-code-check` / `make test-doctest-error-code-check` / `make public-api-webgpu-check` / `make test-public-api-webgpu-check` / `make test-dep-graph-wgpu-check` / `make baseline-positive-control` / `make test-baseline-positive-control` / `make baseline-verify` / `make upper-layer-check` / `make test-upper-layer-check` / `make upper-source-check` / `make test-upper-source-check` / `make publish-config-check` / `make test-publish-config-check` も含む。check 名は不変）・`PR title (Conventional Commits)`・`wasm32 build + size + node (ubuntu-24.04-arm)`〔ジョブ `wasm-arm64`〕・`make verify + build-profiles (macos-latest)`〔ジョブ `verify-macos`〕・`hook script tests (ubuntu-latest)`〔ジョブ `test-hooks`〕・`hook script tests (macos-latest)`〔ジョブ `test-hooks-macos`〕（`make test-hooks` に加えて `make test-session-record-check` / `make test-metal-session` も流し、ubuntu の `test-hooks` は `deny` から移した依存の取得に頼らない回帰テスト `make test-inventory-trace-check` / `make test-texture-format-key-check` / `make test-feature-key-check` / `make test-record-summary` / `make test-wasm-node-check` / `make test-public-api-diff` / `make test-rerun-compare` / `make test-spirv-repro-check` と、公開の前に流す照合の回帰テスト `make test-publish-check` も流す〔2026-12-05。toolchain は `rust-toolchain.toml`〕。macOS では `/bin/bash`〔標準の 3.2〕で直接実行する step もある。macOS では `scripts/test-record-summary.sh` も `/bin/bash` で直接実行する。check 名は不変）
  - `ai-review.yml`: `ai-review / ai-review-gate`（集約。ai-review の必須はこの 1 本だけ。下の「ai-review の必須は集約ジョブ 1 本」）
- 分割で足した 3 件（`build-profiles-1`・`build-profiles-2`・`deny-wasm`）は、PR の所要を縮めるために `verify` の `make build-profiles` と `deny` の wasm32・`measure/` の検査を移したジョブ。`ci-complete` の `needs` に入っているので、ruleset の登録前でも失敗はマージを止める。ruleset への登録は ci.yml を変える PR のマージの直後に行う（2026-12-27 ユーザー承認）。登録までは implement-issue-tree の G0 が止まる
- `wasm-arm64`（check 名 `wasm32 build + size + node (ubuntu-24.04-arm)`）は `ci-complete` の `needs` に入っており、ruleset にも登録している。旧名 `wasm32 build + size + node (macos-latest)` は、旧ジョブを消す PR のマージの前に ruleset から外し、新しい名前はその PR のマージの直後に足す（2026-11-30 ユーザー承認）
- `verify-macos`（check 名 `make verify + build-profiles (macos-latest)`）と `test-hooks-macos`（check 名 `hook script tests (macos-latest)`）は `ci-complete` の `needs` に入っており、ruleset にも登録している。PR では job 単位の `if` により常に skipped になる（skipped の check-run は必須チェックを満たす。`ci-complete` が許容する条件は「発火条件」）。ruleset から外すと、PR の head に出る required でない check-run として implement-issue-tree の自動マージの G0（client-only の不在）で止まるため、登録したままにする（2026-12-08）
- 個別ジョブまで登録するのは、implement-issue-tree の自動マージ前ゲート（G0）が PR 上の全 check を必須チェックに含めることを要求するため（例外は下の ai-review の provider 別チェックだけ）。
  PR で生成される check を増やす・減らす・改名するときは、ruleset 側も同時に更新する（ユーザー判断事項。
  登録漏れは自動マージの停止、登録した check が生成されないと pending のままマージ不能になる）
- **ai-review の必須は集約ジョブ `ai-review / ai-review-gate`（integration_id 15368）1 本だけ**（オーナー決定 2026-12-06・12-07）。
  provider ごとの `ai-review / codex / *`・`ai-review / antigravity / *`・`ai-review / local-llm / *` は必須に入れない
  （provider の追加・削除は `Fandhe-AI/actions` 側の変更だけで起き、列挙すると追随のたびに ruleset の PUT が要るため。gate は codex・antigravity を `needs` で集約し、local LLM は gate のステップが同じ run の結果を最大 30 分待って読み、完走して P0/P1 を出したときだけ落とす。時間切れ・接続不可・失敗・取り消し・skipped・結果が読めないなどの未実施は通す）。
  G0 は PR HEAD の全 check-run が必須であることを要求し、`ci.yml` の個別ジョブはそれを満たすが、例外はこの provider 別だけで、
  implement-issue-tree の args `coveredChecks` で「gate が代表するチェック」として宣言し G0 の判定から外す（Fandhe-AI/agent-cli-skills#1126）。
  それ以外のジョブを `coveredChecks` で外さない
  - autoMerge で実行するときの宣言: `"externalChecks": []` と `"coveredChecks": [{"gate": {"app": "github-actions", "context": "ai-review / ai-review-gate"}, "covers": ["ai-review / codex / *", "ai-review / antigravity / *", "ai-review / local-llm / *"]}]`
  - 除外が効く条件: gate が必須に App ID 束縛で載り、HEAD で success し、PR が `.github` を変えていないとき。どれかを満たさなければ従来どおり辞退する（fail-closed）。
    宣言の無い実行と、`coveredChecks` を持たない版の implement-issue-tree でも止まる（スキルは `update-external.yml` の「エージェントスキルを最新に更新」PR で入る）
  - 除外の根拠は人の判断: gate は codex・antigravity を `needs` で集約し、local LLM の結果は gate のステップが読んで P0/P1 のときだけ落とす（`needs` には入れない）。provider ごとの check は gate の判定に含まれるため、個別に必須へ足さない。
    gate の `needs` の中身は呼び出し先（`ai-review-multi.yml@latest`）の版で変わり G0 は検出できない。その変更は Fandhe-AI/actions 側のレビューと `multi-gate.test.mjs` で扱う
- `ci.yml` の集約ジョブ `ci-complete` が各ジョブの結果を検証する。**ジョブを追加したら必ず `needs` にも追加する**
- matrix を変えると check 名（`hook script tests (<os>)` 等）が変わる。push だけで生成される check は ruleset に登録しない
- job 単位の `if` で skip するジョブは matrix にしない（skip された matrix のジョブは check 名の式が展開されず、必須チェックの名前と合わないため）
- `main-red-notify.yml`（main の CI の赤を Issue で知らせる通知）は品質ゲートではないため、ruleset にも `ci-complete` の `needs` にも入れない。
  `workflow_run` で起動し、check-run は既定ブランチの commit に付くので PR の HEAD に check を出さない

## 発火条件

- `push` は `main` のみ、`pull_request` は全ブランチ（二重実行を作らない）
- `concurrency` は PR 単位で古い実行を中断する。main への push は中断しない（例外なし）。既定の形:
  `cancel-in-progress: ${{ github.event_name == 'pull_request' }}`
  - `ci.yml`（`CI`）は group を PR は PR 番号ごと・main への push は ref ごと・それ以外のイベントは run ごとにする:
    `group: ci-${{ github.workflow }}-${{ github.event_name == 'pull_request' && format('pr-{0}', github.event.pull_request.number) || github.event_name == 'push' && github.ref || format('run-{0}', github.run_id) }}`・
    `cancel-in-progress: ${{ github.event_name == 'pull_request' }}`。main への push は実行中の 1 本 + 待ちの最新の 1 本になる
  - 2026-11-28 から 2026-12-08 までは、`ci.yml` の main への push も新しい push で古い実行を中断してよい例外があった（オーナー判断 2026-11-28、組織の CI 方針 Fandhe-AI/actions#227）。
    2026-12-08 に終わった（利用者の決定。macOS の 2 ジョブを main への push でだけ流すため、実行中の run を取り消すとその commit の macOS の結果が残らない）
  - 待ちの run が新しい push の run に置き換えられたときは cancelled で終わる。`main-red-notify.yml` は最新の run だけで判定する
- 必須チェックを含む workflow に workflow 単位の `paths` / `paths-ignore` を付けない（スキップされると required が pending のままになる）。
  絞り込むなら、ジョブ内で変更検知し、`ci-complete` で skipped を許容する
- `ci.yml` の `test-hooks`・`verify`・`build-profiles-1`・`build-profiles-2`・`deny`・`deny-wasm`・`wasm-arm64` は、checkout（`fetch-depth: 2`）の直後の
  `Detect changed paths`（`Fandhe-AI/actions/changed-paths@latest`）で、main 向けの PR の変更がすべて検査の読まないパス
  （`ci.yml` の env `CHANGED_PATHS_SKIP_GLOBS` が単一宣言点）だけかを判定し、重い step に
  `if: github.base_ref != 'main' || steps.paths.outputs.run != 'false'` を付けて省く（`== 'true'` にしない。出力が欠けたときに省かないため）。
  base が main 以外の PR では省かない（skip の check-run は head の commit に付くため、別のブランチ向けの PR の skip の結果が
  main の必須チェックを満たさないように）。
  ジョブは success で終わるので check 名・`ci-complete` の判定は変わらない。push（main）・判定できないとき・
  `.github/**`・`.gitmodules`・`CHANGED_PATHS_ALWAYS_RUN_GLOBS` の変更は常に全体実行
  - macOS の 2 ジョブ（`test-hooks-macos`・`verify-macos`）は、PR（base を問わない）では **ジョブごと** 起動せず、main への push でだけ起動する
    （2026-12-08 の利用者の決定「PR の CI は全 repo で ubuntu だけにし、ubuntu 以外は main への push ごとに実行する」。public repo で macOS の待ちにより
    マージできない PR が多数出たため。PR で macOS 固有の検証が 0 になることは利用者が受容済み。main で落ちれば `main-red-notify.yml` が Issue にする）。
    2 ジョブは `needs: check` と `if: ${{ !cancelled() && github.event_name != 'pull_request' }}` を持つ（push では `check` が失敗しても起動する）。
    `always()` は `ci-complete` の 1 か所だけ（`ci-frame-check` の F6）なので使わない。この 2 ジョブには step 単位の `Detect changed paths` を置かない。
    `check` ジョブの `Detect changed paths` の出力 `run` は job の `outputs` に残すが、2026-12-08 から読み手は無い
    （2026-11-30 から 2026-12-08 までは、main 向けの PR の変更が検査の読まないパスだけのときに 2 ジョブを省く判定に使っていた）
  - `ci-complete` は、この 2 ジョブの skipped を `pull_request` のときだけ許容する（イベント名を env で渡して jq で判定する）
    （それ以外の skipped は失敗。`pr-title` の非 PR の skipped の許容は変えない）
  - skip-globs に足してよいのは、どのジョブの検査も読まないパスだけ。足す前に `git grep` で読み手が無いことを確かめる
    （`docs/*.example.json`・`README.md`・`crates/**` は読み手があるので入れない）
  - 省かない step: ツールの導入と版の確かめ、依存の監査（`make deny`・`make deps-check`、`deny-wasm` ジョブの `make measure-verify`〔`measure/` の
    deps-check と、`test-support` が通常の依存に入らないことの検査はこの中だけで流れる〕）、依存の向き・公開面の検査と
    `make doctest-error-code-check` の本体、CI の枠の検査（`make ci-frame-check`）、依存の監査・依存グラフの検査と CI の枠の検査の回帰テスト
    （`make test-deps-check`・`make test-dep-graph-wgpu-check`・`make test-core-deps-check`・`make test-exec-deps-check`・`make test-publish-config-check`・`make test-ci-frame-check`）。
    それ以外の回帰テストと、別 workspace のビルド・試験は省く。`make wasm-backend-check` と `make build-profiles-shard-check`・`make test-build-profiles-shard-check` も省かない。上の 7 ジョブに step を足すときは、
    この区分で `if` を付けるかを決める（迷ったら付けない）
  - ruleset の strict は無効なので、skip した PR の後で base に入った変更との組み合わせは PR では検査されない。
    main への push の全体実行（新しい push で置き換えられたときは main の先端の run）で拾う前提
- draft PR をスキップする場合は `ready_for_review` を `types` に含める
- `schedule` は日次（`update-external.yml`）。頻度を上げる場合は理由を記載する
- `workflow_run` は `main-red-notify.yml` だけ（`CI` の完了で起動し、main への push の run に限る `if` を持つ。
  checkout・secrets・`concurrency` は使わない。permissions は最上位 `{}`、ジョブに `actions: read`・`contents: read`・`issues: write`）。
  監視する workflow の ID（`if` と `workflow-id` の 2 か所）と名前（`workflows:` と `workflow-name`）で購読しているため、
  `ci.yml` の作り直し・`name:` の変更・`on.push` にタグを足す変更をするときは同じ PR で `main-red-notify.yml` も直す

## ジョブ・ワークフローを追加するとき

1. 新規ワークフローより既存ワークフローへのジョブ追加を優先する（ワークフロー数を増やさない）。例外は `ci.yml` の結果を受けて動く通知（`main-red-notify.yml`）で、`ci-complete` の結果を見るジョブは `ci-frame-check` の規則（`needs` の網羅・`always()` の場所）上 `ci.yml` に置けず、PR の HEAD に check を出さないために `workflow_run` の別ワークフローにする
2. `ci-complete` の `needs` へ追加する（`ci.yml` のジョブに限る。`main-red-notify.yml` のジョブは別のワークフローのため `needs` に入れられず、「必須チェックと集約ジョブ」の節のとおり対象外）
3. チェック内容は `scripts/` と `make` の共通コマンドを呼ぶ。CI 独自にロジックを書かない（[makefile.md](./makefile.md)）
4. `lefthook` と重複させない（[git-hooks.md](./git-hooks.md)。重い検査は CI 側）
5. 独立したジョブに不要な `needs` を作らない。セットアップが支配的な小ジョブは統合する
6. `actions/checkout` は `persist-credentials: false`。既存と同じ SHA 固定 + バージョンコメントでピン止めする
7. ツールは版固定 + SHA256 検証で導入し、`permissions` は最小にする
8. `timeout-minutes` を設定する
9. キャッシュを使う場合は `github-actions-cache.md` の「キャッシュ方針」に従う（保存は main への push のみ。確認結果を PR 本文に書く）

## 既存ジョブへ検査を足すとき（機材の要らないジョブの枠）

- GitHub ホステッドの runner で完結する検査は、原則として新しいジョブを作らず、要る道具を用意済みの既存ジョブへステップとして足す（check 名と `ci-complete` の `needs` を変えない。先例: `verify` の `make darwin-clippy`、`deny` の `make deps-check` ほか）
- どのジョブに足すかの表と手順は [ci-device-free-jobs](../../docs/ci-device-free-jobs.md) に従う（表は複製しない）
- 足すステップに `continue-on-error`・`|| true`・`if: always()` を付けない。ツール未導入・入力なしを成功扱いにしない。ジョブごと飛ばす条件を足すなら `ci-complete` で明示的に許容する。
  例外は「発火条件」の変更のパスによる skip の `if: github.base_ref != 'main' || steps.paths.outputs.run != 'false'` と、macOS の 2 ジョブの job 単位の `if`（PR では起動しない。`ci-complete` で許容する条件も同節）だけ（判定の `run` と `reason` は `Detect changed paths` の step のログと出力に残る）
- 検査スクリプトには合成 fixture の回帰テストを付け、同じジョブで流す
- 新しいジョブ・runner のラベル・matrix が要るときは、「ジョブ・ワークフローを追加するとき」の節（ジョブ追加チェックリスト）に従い、理由を PR 本文に書く。ruleset の更新はユーザー判断（「必須チェックと集約ジョブ」）

## 計測方法

```bash
gh run list --workflow ci.yml --limit 30 --json databaseId,conclusion,createdAt,updatedAt,event
gh run view <id> --json jobs --jq '.jobs[] | "\(.name) \((.completedAt|fromdate)-(.startedAt|fromdate))s"'
```

## 棚卸し結果（2026-10-11）

| ワークフロー | ジョブ数 | 実測（直近 30 件） |
| ------------ | -------- | ------------------ |
| `ci.yml` | 6（matrix 含め 7 実行） | 成功は 17〜50 秒が中心。各ジョブは 4〜18 秒 |
| `ai-review.yml` | 3（reusable） | 成功は 約 60 秒 |
| `update-external.yml` | reusable | 日次 約 150 秒 |

ジョブがすでに数秒のため、これ以上の分割・統合による短縮余地は小さい。
