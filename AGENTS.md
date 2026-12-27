# AGENTS.md

## 文書の位置づけ

本リポジトリで作業するすべての AI エージェント・開発者、および ai-review（codex・antigravity
ほか）による PR 自動レビュー（`.github/workflows/ai-review.yml` wrapper → Fandhe-AI/actions
の ai-review reusable workflow）が共通で用いるレビュー観点集。各 provider は PR の **base コミット**の
本ファイルを読むため、本ファイルの変更はマージ後の次の PR から有効になる。

`crates/`・`deny.toml`・`make verify` / `make deny` 等の Rust 関連の資産は導入中のものを含む。
本ファイルは観点整理の正であり、個別基準の詳細は一次情報源（`CLAUDE.md`・`.claude/rules/`・
`README.md`）を正とする。内容が食い違う場合は一次情報源を正とし、本ファイルを追随させる。

## 優先度の定義

| 優先度 | 意味 | CI ゲート |
|--------|------|-----------|
| P0 | マージ不可。脆弱性・未定義動作・秘密情報 / private spec の漏えい・ガードレール迂回に直結 | ジョブ失敗 |
| P1 | 修正必須。設計原則・依存規約・CI 規約・運用規約への違反 | ジョブ失敗 |
| P2 | 修正推奨。可読性・保守性・テスト網羅・ドキュメントの改善 | 通過（コメントのみ） |

P0 と P1 はいずれも ai-review のレビュージョブを失敗させる（マージ前に解消が必要）。P2 は指摘のみで通過する。

## 1. セキュリティ観点

`.claude/rules/security.md`・`.claude/rules/spec-confidentiality.md`・
`.claude/rules/dependency-policy.md` を正とする。

- **private spec の漏えい（P0）**: 本リポは public、仕様・フェーズ文書は private の
  `docs/spec` submodule にある。spec 本文の長文引用・ファイルコピー・非公開の内部判断の転記・
  spec の構成や内容を実質的に復元できる要約を、コード・コメント・ドキュメント・Issue・PR 本文・
  コミットメッセージへ持ち込むことは P0。許可されるのはタスク / ビヘイビア ID・spec 内パス・
  README で公開済みの範囲の 1〜2 行要約などのポインタ表記のみ。PR の base..head の全中間
  コミットメッセージも対象とする。本リポのコードと公開テストが示す振る舞いを公開 API の rustdoc・
  契約の文書に書くことは転記に当たらない（`spec-confidentiality.md` の「公開 API の振る舞いの契約の
  書き方」節の条件をすべて満たす場合に限る。満たさない記述は P0）
- **シークレットの混入（P0）**: API キー・トークン・パスワード・秘密鍵・`.env` をコード・
  テスト・hooks・`.claude/settings.json`・`.mcp.json`・CI 設定へ含めない
  （`.mcp.json` は `"${VAR:-}"` の環境変数参照とする）
- **メモリ安全性（P0）**: safe API から未定義動作（解放後使用・二重解放・範囲外アクセス・
  データ競合・未同期のデバイスメモリ読み書き）へ到達できる経路は P0。FFI から受け取る
  ポインタ・長さ・ハンドルの検証省略、サイズ・オフセット計算の未検査オーバーフローを含む
- **unsafe の配置と根拠（P0/P1）**: `unsafe` は `crates/contract` の backend モジュール
  （FFI 境界）と、`cpu_ops` の aarch64 の NEON の module（組み込み関数を呼ぶ橋）と、`baseline-wgpu/crates/`・`measure/crates/` の比較の腕の crate（下位の API を呼ぶ橋。TASK-1008〜1011 のポインタ）に限る。`core`・`exec`・`upper` の `#![forbid(unsafe_code)]` の除去・緩和は P0。
  腕の crate がある `baseline-wgpu/`・`measure/` は製品の workspace の外の別 workspace（ルート `Cargo.toml` の `exclude`）で、腕の crate は `publish = false`。製品の crate は腕の crate に依存せず（向きは測定・比較 → 製品の一方向）、製品の守りは変わらない。
  腕の crate では、実行時に受けたカーネル・シェーダーを走らせる入口を橋の module の中の `unsafe fn`（`/// # Safety` に呼び出し側の条件）として公開してよく、それを呼ぶ `#[ignore]` 付きの device の試験ファイルの先頭の `#![allow(unsafe_code)]` は、`docs/unsafe-policy.md` の小節「承認」の PR ごとの承認があるときだけ置ける。
  `contract` の背後実装で、利用者のシェーダーからパイプラインを作る `unsafe fn` は、既定で無効の feature `unchecked-shaders` の裏だけに置ける。feature を既定にすること・safe な口から同じ経路へ通すことは P0。
  `// SAFETY:`（`unsafe fn` は `/// # Safety`。`unsafe extern` ブロックは直前の `// SAFETY:` に宣言の署名とリンクの根拠。書式は `docs/unsafe-policy.md` の「不変条件の書式」）の欠落・根拠不十分、workspace lints
  （`undocumented_unsafe_blocks`・`missing_safety_doc`・`unsafe_op_in_unsafe_fn`）の緩和は P1
- **依存とサプライチェーン（P0/P1）**: wgpu・wgpu-core・wgpu-hal・wgpu-types・naga の
  （推移的依存を含む）混入、`deny.toml` の `[bans] deny`・`[sources]` の緩和は P0。
  ユーザー承認の記録（`deps-approved.toml`。`approval_ref` の先に明示の承認があるかをレビューで確かめる）が無い依存追加・`=x.y.z` 完全固定でないバージョン指定・
  コピーレフトライセンスの許可追加・`[advisories] ignore` への理由なき追加は P1
- **CI の権限・トリガー（P0/P1）**: `pull_request_target` 等の fork PR へ secrets を露出する
  トリガー追加は P0。`permissions` の過剰付与、第三者 action の SHA 固定除去、
  CI で導入するツールのバージョン固定・SHA256 検証の省略は P1
- **PR での重い step の省略の例外（上の「CI の権限・トリガー」の対象外）**: 2026-11-28・オーナー判断・組織の CI 方針
  Fandhe-AI/actions#227。`ci.yml` の `test-hooks`・`verify`・`build-profiles-1`・`build-profiles-2`・`deny`・`deny-wasm`・`wasm-arm64` は、`main` 向けの PR の変更が
  すべて env の `CHANGED_PATHS_SKIP_GLOBS`（`.agents/**`・`.claude/**`・`skills-lock.json`・`CLAUDE.md`・`AGENTS.md`・
  `docs/**/*.md`・`docs/spec`・`docs/spec/**`）に一致するときに限り、`Fandhe-AI/actions/changed-paths@latest` の
  `run=false` で重い step を省く（step の `if: github.base_ref != 'main' || steps.paths.outputs.run != 'false'`）。
  （`build-profiles-1`・`build-profiles-2`・`deny-wasm` は 2026-12-27 に `verify`・`deny` の step を移した分割のジョブで、分割はオーナー承認済み。移した step の省く・省かないは移す前と同じ）
  ジョブは success で終わり、check 名と `ci-complete` の判定は変わらない。`CHANGED_PATHS_ALWAYS_RUN_GLOBS`
  （`.claude/hooks/**`・`.claude/settings*.json`）は常に全体を検査する。skip-globs を広げる・常に全体を検査するパスを狭める・
  `if` を `== 'true'` 等の出力の欠落で省く側の条件にする・次の条件を外す変更は、この例外に当たらず **P1**。
  - macOS の 2 ジョブ（`test-hooks-macos`・`verify-macos`）は PR ではジョブごと起動せず、main への push でだけ起動する（2026-12-08 の利用者の決定。
    PR で macOS 固有の検証が 0 になることは受容済み）。job の `if` は `${{ !cancelled() && github.event_name != 'pull_request' }}` の形に限る。
    `ci-complete` が skipped を許容するのは `pull_request` のときだけ。この形から外れる `if`（main への push で起動しない形を含む）・許容の条件を広げる変更は **P1**
  - `wasm-macos` は `ubuntu-24.04-arm` の `wasm-arm64` に置き換える（2026-11-30。NEON の参照との照合に arm64 が要る）。
    `scripts/ci-frame-check.sh` の `ALLOWED_LABELS` に足してよいのは、このジョブのための `ubuntu-24.04-arm` だけ（ほかのラベルの追加は **P1**）。
    別枠として、軽量の job（`ci.yml` の `check`・`ci-complete`・`pr-title` と、`main-red-notify.yml` の `notify`）の `runs-on` にだけ、単独の `gha-light-public` を許す（`ci.yml` の 3 つは `LIGHT_PUBLIC_LABEL` / `LIGHT_PUBLIC_JOBS` で検査する。`main-red-notify.yml` は検査の対象外）
    （org の public 用の軽量ランナー。承認済み 2026-12-10。条件は Fandhe-AI/actions の `docs/runner-policy.md` §3。`ALLOWED_LABELS` には足さない）。
    対象の job を広げる・`self-hosted` や配列・matrix の要素を許す・ほかのセルフホストのラベルを足す変更は **P1**
  - （変更のパスによる step の省略は）省くのは `main` 向けの PR だけ。base が `main` 以外の PR と、`main` への push（`github.base_ref` が空）は全体を実行する
    （上の macOS の 2 ジョブは別で、base を問わず PR では起動しない）。
    `main` の失敗は revert を含めて直ちに是正する（`main-red-notify.yml` が Issue で知らせる）
  - 差分を判定できないとき（差分の取得失敗・作業ツリーの汚れ・symlink の変更・不正な glob 等）は `changed-paths` が
    全体実行に倒す。出力が欠けたときも省かない
  - `.github/**`（CI 定義・検証スクリプト）と `.gitmodules` は `changed-paths` の組み込みで常に全体を実行する。
    `scripts/`・`Makefile`・`Cargo.toml`・`Cargo.lock`・`rust-toolchain.toml`・`deny.toml`・`deps-approved.toml` は
    skip-globs に含まれない。`docs/*.example.json`（試験が読む）・`README.md`・`crates/**` も含まれない
  - `skills-lock.json` は Agent Skill の lock であり、ビルド・テストの依存の lock ではない。省く step は
    `.agents/`・`.claude/`・`skills-lock.json`・`CLAUDE.md`・`AGENTS.md`・`docs/**/*.md` を読まない（2026-11-28 に
    `git grep` で確認。`make check` の editorconfig-checker・shellcheck は常に実行する）。読むようにするときは、同じ PR で
    skip-globs から外す
  - ツールの導入と版の確かめ（SHA256 検証を含む）、依存の監査（`make deny`・`make deps-check`・`make measure-verify`）、
    依存の向き・公開面の検査と `make doctest-error-code-check` の本体、CI の枠の検査（`make ci-frame-check`）と、依存の監査・
    依存グラフ・CI の枠の検査の回帰テストは PR でも省かない。`check`・`pr-title`・`ci-complete`、チェックサム検証・署名・
    権限の判定、シンボル検査、SHA 固定検査、シークレット・fork 経路に関する検査も省かず、弱めない
  - 検査を別のジョブへ置き換えるときは、置き換え前の job 名と検査項目の一覧を PR に示す

## 2. アーキテクチャ・設計整合の観点

`CLAUDE.md`・`.claude/rules/coding-rust.md`・`README.md` を正とする。

- **crate の責務と依存の向き（P1）**: `core`（共通型）/ `contract`（下-1: チップごとの薄い
  呼び出し）/ `exec`（下-2: 共通操作・代わりの実行）/ `upper`（上: wgpu 風の層）。
  依存は contract → core / exec → core / upper → core, exec のみ。逆向き・循環の依存、
  `core` からチップ crate（Metal / Vulkan / CUDA バインディング）への依存は P1
- **backend 固有型の漏出（P1）**: `upper`・`exec`・`core` の公開面に backend 固有の型・
  ハンドルを出すことは P1。backend の選択は `contract` の feature（`backend-*`）/ `cfg` で行う
- **feature の規約（P1）**: 既定 feature は `contract-core`・`cpu-isa`・`cpu-ops` のみ。
  `backend-*`・`graphics`・`ext-interop`・`native-blocking-wait` を既定に入れる変更、
  テスト・診断専用 feature（`test-support`・`fault-injection`・`artifact-inspection`）を
  本番経路で必須にする変更は P1。対象外プラットフォームでビルドが壊れる変更も P1
- **エラー処理（P1）**: ライブラリコードの `unwrap` / `expect` / panic 経路（テストと
  不変条件が自明な箇所を除く）、backend のエラーコードの握りつぶし、能力が無い場合の
  暗黙のフォールバックは P1。明示的なエラーまたは能力問合せの結果として返す。ただし、
  ビルド時の `cfg` で版を選び、どのビルドでも同じ口が計算する形（SIMD の命令が無い
  ビルドの版が scalar と同じ計算をするなど）は暗黙のフォールバックに当たらない
- **コマンド契約（P1）**: 処理の実体は `scripts/`、`Makefile` は 1 行の呼び出しのみ。
  ローカル（`make check` / `make verify` / `make deny` / `make deps-check`）・Git hooks・CI が同じコマンドを
  共有する。CI に独自のチェック定義を持ち込む・`Makefile` に処理を直書きする・
  中身の無いターゲット（`@true` 等）を置く・ターゲット変更時に `scripts/help.sh` を
  更新しないことは P1
- **CI 集約（P1）**: ジョブを追加したら `ci.yml` の `ci-complete` の `needs` に追加する。
  `ci-complete` の fail-closed 判定（skipped の許容は条件付きジョブの明示リストのみ）を
  緩める変更は P1
- **テストの弱体化禁止（P1）**: テストの削除・理由なき `#[ignore]`・アサーションの弱体化で
  CI を通すことは P1。実機 GPU が必要なテストは理由付きの feature / `#[ignore]` で分離する

## 3. 再利用・アセット化の観点

本リポは fandhe-ai・vector-db・fandhe-3d が共用する基盤であり、変更は全上位へ波及する。

- **上位から見た API の安定性（P1/P2）**: `upper` の公開 API の破壊的変更は
  Conventional Commits の `!` と `BREAKING CHANGE:` を必須とする（欠落は P1）。
  公開 API の doc comment（`///`）欠落、crate 入口の `//!` 欠落は P2
- **汎用実装の分離（P2）**: backend 非依存のロジックは `core` / `exec` に置き、特定 backend の
  前提を共通層へ持ち込まない。backend 間で重複する処理は共通化を検討する
- **ハードコード回避（P2）**: デバイス名・パス・閾値・上限値のロジックへの直書きを避け、
  能力問合せ・定数・設定へ集約する
- **ドキュメント整備（P2）**: crate・feature・コマンド・依存の変更は `README.md`・
  `CLAUDE.md`・`.claude/rules/` の該当箇所への追随とセットで行う。コメントは
  `.claude/rules/code-comment-style.md` に従い、役割・呼び出し文脈・同期点・所有権を
  ファイル単体で読める形で残す

## 4. リポジトリ固有の観点

- **spec 正本の不可侵（P1）**: `docs/spec`（private submodule）の実体の書き換えは禁止。
  仕様変更は spec リポジトリ側で行う（submodule ポインタの前進自体は通常の更新）
- **外部取得物の直接編集（P1）**: `.agents/skills/`・`.claude/skills/` は `skills-lock.json` で
  管理する外部取得物であり、直接編集しない（更新は update-external の追従 PR か固定版の
  `skills` CLI で行う）
- **コミット・承認フロー（P1/P2）**: 日本語 Conventional Commits（`scripts/hooks/commit-msg-check.sh`
  が許容する type のみ）。`--no-verify` によるフック回避の痕跡は P1。依存の追加・更新、
  スコープ外の変更の混入は P1（別 Issue・別 PR で扱う）
- **測定・比較の道具の想定範囲（P2 に留める）**: 対象は、`measure/`・`baseline-wgpu/` の crate の
  bin と、測定・比較の回のためだけに実行者が手元や測定機で起動する `scripts/` の道具
  （`scripts/metal-session.sh` など）に限る。CI・Git hooks・`make check`・`make verify`・`make deny`・
  `make deps-check` などの検証の経路が呼ぶスクリプトと検査は対象に含めない（対象の道具の回帰テストを
  CI が流すことは、道具を検証の経路に変えない）。これらの道具は製品の公開 API ではなく、実行者自身が
  起動する。これらでは、実行者自身が設定する環境変数・シェルの設定（`CDPATH`・`TMPDIR`・`PATH`・
  `GIT_*`・`CARGO_*` など）や Git・Cargo の利用者設定と、実行者自身が引数で指定する・自分で作るパス
  （出力先・作業ディレクトリなど）に改行だけの名前のような通常の運用で作らない名前を付けたことによる
  誤動作のうち、起動の失敗・誤った拒否・誤った出力に留まるものを、攻撃者の入力として扱わない。
  指摘する場合は P2 とする。前提は各道具の文書に事実として書く。
  ただし、次はこの節の対象の外で、上の優先度に従う: 第三者が制御できる入力（PR のチェックアウトの
  中身、受け取った成果物・記録、測定機の上で他者が置いたファイルなど）による誤動作、実行者が消す・
  書き換える先として指定していないファイル・ディレクトリの削除・上書きなどの破壊的な副作用、
  秘匿化と公開・持ち帰りの前の検査（`scripts/metal-session.sh` の `redact`・`scan` など）の
  誤判定・誤合格（手動で流す場合も、原因が実行者の設定する環境・パスの場合も含む）、
  文書の前提どおりの使い方で起きる誤り、秘密情報・private spec の漏えい、`unsafe` の規約違反、
  製品の workspace に及ぶ変更

## Fandhe-AI/actions の参照方式（@latest）

2026-10-09・オーナー判断。`Fandhe-AI/actions`（組織内の上流リポジトリ）への `uses:` 参照は、
組織の現行標準として可変タグ `@latest` を使う（兄弟リポジトリ fandhe-db / rust-ai-library と同一。
`latest` は上流の `move-latest-tag.yml` が main への push ごとに付け替える）。本書の
「SHA 固定」に関する観点は**第三者 action にのみ**適用し、`Fandhe-AI/actions` への
`@latest` 参照・SHA pin の除去を指摘しない。
