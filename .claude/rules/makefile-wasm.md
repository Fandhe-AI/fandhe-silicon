---
paths:
  - "scripts/wasm-verify.sh"
  - "scripts/wasm-size.sh"
  - "scripts/test-wasm-size.sh"
  - "scripts/wasm-build-check.sh"
  - "scripts/test-wasm-build-check.sh"
  - "scripts/wasm-backend-check.sh"
  - "scripts/test-wasm-backend-check.sh"
  - "scripts/wasm-compile-probe-check.sh"
  - "scripts/test-wasm-compile-probe-check.sh"
  - "scripts/wasm-node-check.sh"
  - "scripts/test-wasm-node-check.sh"
  - "scripts/wasm-web-load-check.sh"
  - "scripts/test-wasm-web-load-check.sh"
  - "scripts/wasm-bundler-load-check.sh"
  - "scripts/test-wasm-bundler-load-check.sh"
  - "scripts/build-profiles.sh"
  - "scripts/deps-check.sh"
description: >
  Makefile のターゲットの契約のうち、wasm32 向けの検査（wasm-verify・wasm-size・wasm-build-check・wasm-backend-check・wasm-compile-probe-check・wasm-node-check・wasm-web-load-check・wasm-bundler-load-check とその回帰テスト）。
  makefile.md の「既存ターゲットの契約」から分けた。
---

# Makefile / scripts 編集ルール: wasm32 向けのターゲットの契約

[makefile.md](./makefile.md) の「既存ターゲットの契約」から分けた表の行（原文のまま）。基本方針・ターゲットの追加と改名と削除の手順・新規スクリプトの規約と、表の後の注記は makefile.md にある。

| ターゲット | 契約 |
| ---------- | ---- |
| `wasm-verify` | wasm32 向けの別 workspace（`wasm/`）の `cargo fmt --check` + clippy（`-D warnings`。ホストと wasm32）+ `crates/core` の試験の wasm32 型検査（既定と `--all-features`）+ `crates/exec`・`crates/upper` の試験の wasm32 型検査（既定と `native-blocking-wait`。exec は `fault-injection` 付きも、upper は `sync-request` だけ・`graphics` だけも）+ `crates/contract` の試験の wasm32 型検査（既定）+ `crates/contract` の試験の wasm32 の simd128 の構成の clippy（`-D warnings`） + `wasm-compile-probe-check.sh`（wasm32 のコンパイル試験の検査。contract の試験の wasm32 型検査の後で呼ぶ）+ `wasm-build-check.sh --cfg-only`（`crates/` の simd128 の cfg の検査。ビルドしない）+ test（ホスト）+ wasm32 の build（`--profile wasm-size`）と `.wasm` の存在確認 + `deps-check.sh --allow-path-root crates wasm/Cargo.toml`（TASK-22）。`wasm/` と型検査は `--locked`、コンパイル試験の検査は `--offline`。ソースを変更しない・初回は依存の取得が要る。wasm32 の target 未導入は失敗（skip しない）。CI の `deny-wasm`・`wasm-arm64` ジョブが呼ぶ。回帰テストは持たない（検査本体を持たず既存の道具を順に呼ぶ入口のため） |
| `wasm-size` | wasm-bindgen の glue を含めた成果物の量の測定（TASK-22・BUILD-42・T-12 のポインタ）。`wasm/` を 4 設定（profile × 命令）でビルドし CLI で web・bundler の glue を生成して、gzip 後の合計を閾値と比べる。`--require-exports` を付けて呼び（期待の export の 7 名が足りない組は not-run〔missing-export〕、数えない余分の項目がある組は not-run〔unexpected-output〕で終了コード 1）、`--from-dir <dir>` なら生成済みの出力だけを測る。専用の target ディレクトリに出力しソースは変更しない・ネットワーク不要。終了コード 0 全部の組が閾値以下・1 閾値超えまたは未実施の組がある・2 誤用または前提の不足（CLI 無し・版違い・target 無し・依存未取得を含む）または読めない入力。python3・cargo・CLI 未導入は失敗（skip しない）。CI は `wasm-arm64` ジョブが呼ぶ（CLI を入れる。`deny-wasm` ジョブは呼ばない） |
| `test-wasm-size` | `scripts/wasm-size.sh` の回帰テスト。合成の入力と、一時ディレクトリの偽の cargo / rustc / wasm-bindgen を `PATH` の先頭に入れた既定の経路だけを使い、CLI・Node・ネットワーク・`docs/spec` の取得は要らない。リポジトリのファイルを変更しない。判定は終了コード + 出力の部分一致。python3 未導入は失敗（skip しない）。CI の `deny-wasm` ジョブが呼ぶ |
| `wasm-build-check` | wasm32 向けの cdylib（`crates/wasm-abi`）の 2 版の成果物の判別・公開の型の存在・simd128 がビルド時の cfg で決まることを行ごとに match / mismatch / not-run で出す（TASK-237 のポインタ。bash + python3 + cargo + wasm32 の target）。`--require-type`・`--from-dir`・`--source-root`・`--rustdoc-json`・`--rustdoc-dir` を受ける（`type:` は wasm-abi の依存の crate の rustdoc JSON〔同じ target・feature の `cargo doc`〕も照らす。`--cfg-only` で `cfg:` の行だけを流す。ビルドしない。`--source-root` 以外との併用は誤用。`--cfg-only` は `make wasm-verify` が呼ぶ）。終了コード 0 全行 match・1 mismatch か not-run が 1 行以上・2 誤用・前提の不足・読めない入力。専用の target ディレクトリに出力しソースを変更しない・ネットワーク不要。前提の未導入は失敗（skip しない）。`make wasm-build-check` は共通の crate の型の名前を `--require-type` で渡す。CI の deny-wasm ジョブも実行する |
| `test-wasm-build-check` | `scripts/wasm-build-check.sh` の回帰テスト。合成の wasm・rustdoc JSON・ソースと `PATH` の先頭に置く偽の cargo で各行の判定を確かめ、最後に一時 workspace で実物の cargo のビルドと rustdoc（依存のダミー crate の型を含む）を通す。判定は終了コード + 標準出力 + 標準エラーの部分一致。リポジトリのファイルを変更しない・ネットワーク不要。python3・cargo・wasm32 の target 未導入は失敗（skip しない）。CI の `deny-wasm` ジョブが呼ぶ |
| `wasm-backend-check` | 背後実装の feature を付けた wasm32 向けの契約の crate の `cargo check`・Vulkan・CUDA・GL のモジュールが外れ Metal のモジュールが公開のアイテムを持たないこと・wasm32 の依存グラフのチップの SDK の件数を行ごとに出す（TASK-238 のポインタ。bash + python3 + cargo + git + wasm32 の target）。`--rustdoc-json`・`--tree-text`・`--native-tree-text` を 4 構成そろえて渡せば cargo・git を呼ばない（`check:` は not-run）。終了コード 0 全行 match・1 mismatch か not-run・2 誤用・前提の不足・読めない入力。ソースを変更しない。CI の `deny-wasm` ジョブが呼ぶ |
| `test-wasm-backend-check` | `scripts/wasm-backend-check.sh` の回帰テスト。合成の rustdoc JSON・tree と偽の cargo / rustup で判定を確かめ、最後に一時 workspace で実物の検査と陽性対照を通す。判定は終了コード + 標準出力 + 標準エラーの部分一致。リポジトリのファイルを変更しない・ネットワーク不要。前提の未導入は失敗（skip しない）。CI の `deny-wasm` ジョブが呼ぶ |
| `wasm-compile-probe-check` | `scripts/build-profiles.sh` の `WASM_SETS` の注記の行の組で、行ごとに一時の crate を `cargo check --offline --target wasm32-unknown-unknown` し、fail の行はエラーコードと識別子、pass の行は終了コード 0 を照らして、行ごとに `record:` の行と最終行を出す（TASK-239 のポインタ。bash + cargo + wasm32 の target）。`build-profiles.sh` は読むだけ。引数は `--build-profiles <path>`（回帰テスト用）だけ。終了コード 0 全行 ok・1 ng あり・2 誤用・前提の不足（cargo・target 無し）・読めない入力。出力は `target/` の下の専用のディレクトリだけで、ソースは変更しない・ネットワーク不要。`make wasm-verify` の中で CI の `deny-wasm`・`wasm-arm64` が流す |
| `test-wasm-compile-probe-check` | `scripts/wasm-compile-probe-check.sh` の回帰テスト。合成の `build-profiles.sh` と `PATH` の先頭に置く偽の cargo だけを使い、実物の cargo は流さない。判定は終了コード + 標準出力 + 標準エラーの部分一致。途中で止めず最後に件数を出す。bash 3.2 互換。リポジトリのファイルを変更しない・ネットワーク不要。CI の `deny-wasm` ジョブが呼ぶ |
| `wasm-node-check` | wasm32 の `.wasm` を wasm-bindgen の glue 越しに Node で呼び、結果をネイティブの参照と照合して行ごとに match / mismatch / not-run を出す土台（TASK-22）。Node は `v24.13.0`、wasm-bindgen の CLI は `wasm/crates/glue/Cargo.toml` の版と完全一致を要求し、無い・版違いは失敗。参照の無い行は一致にしない。終了コード 0 全行 match・1 mismatch か not-run か行 0 件・2 誤用・前提の不足・入力や結果が不正・Node の失敗。ネットワークは使わない・生成物は一時ディレクトリだけ。`--wasm-simd128 <path>` で simd128 の `.wasm` も渡せる。`--output-dir <dir>` で native-scalar の生成の行の保存の形を書き出し、`--recount <dir>` で保存の形だけから件数を数え直す（python3 だけ・ほかの口と併用不可）。`--record-dir <dir> --record-combination <name>` を組で渡したときだけ、行の結果を試験の枠の記録の部品として `<dir>` へ新しく書く（上書きしない・失敗は終了コード 2・選ばなければ出力と終了コードは不変）。実物の実行で、CI は `wasm-arm64` ジョブが呼ぶ |
| `test-wasm-node-check` | `scripts/wasm-node-check.sh` の回帰テスト。node・wasm-bindgen・cargo は一時ディレクトリの偽のコマンドを `PATH` の先頭に入れて差し替え、`run-glue.cjs` は本物の node で偽の glue を読ませる。リポジトリのファイルを変更しない・ネットワーク不要。判定は終了コード + 出力の部分一致（先頭が `!` の語は含まれないこと）。python3・node 未導入は失敗（skip しない）。CI の `test-hooks` ジョブが呼ぶ |
| `wasm-web-load-check` | wasm-bindgen の `--target web` の出力を Node で読み込み、7 名の export を固定の入力で 1 回ずつ呼んだ戻りから 4 組 × 11 項目の行を出す（TASK-248 のポインタ）。`--from-dir <dir>` なら生成済みの出力だけを読む。node は `v24.13.0` と厳密一致、ビルドの経路は wasm-bindgen の CLI が glue の版と一致することを要求。終了コード 0 は全組 init ok かつ全項目 ok・1 は ng か not-run・2 は誤用・前提の不足・読めない入力・不正な結果。生成物は一時ディレクトリと専用の target ディレクトリだけ・ネットワーク不要・ソースを変更しない。CI の `wasm-arm64` ジョブが呼ぶ |
| `test-wasm-web-load-check` | `scripts/wasm-web-load-check.sh` の回帰テスト。node・cargo・rustc・wasm-bindgen は一時ディレクトリの偽のコマンドを `PATH` の先頭に入れて差し替え、`load-web.mjs` は本物の node で偽の glue を読ませる。判定は終了コード + 出力の部分一致（先頭が `!` の語は含まれないこと）。リポジトリのファイルを変更しない・ネットワーク不要。python3・node 未導入は失敗（skip しない）。CI の `deny-wasm` ジョブが呼ぶ |
| `wasm-bundler-load-check` | wasm-bindgen の `--target bundler` の出力を Rspack で束ねて Node で読み込み、7 名の export を固定の入力で 1 回ずつ呼んだ戻りから 4 組 × 11 項目の行を出す（TASK-249 のポインタ）。先頭に `tool:` の行を出す。`--from-dir <dir>` なら生成済みの出力だけを読む。node は `v24.13.0` と厳密一致、`wasm/node/bundler` の `package.json`・`package-lock.json`・`node_modules` の `@rspack/core` の版の一致を照らし（外れは終了コード 2）、ビルドの経路は wasm-bindgen の CLI が glue の版と一致することを要求。終了コード 0 は全組 init ok かつ全項目 ok・1 は ng か not-run・2 は誤用・前提の不足・読めない入力・不正な結果。生成物は一時ディレクトリと専用の target ディレクトリだけ・ネットワーク不要・ソースを変更しない。CI の `wasm-arm64` ジョブが呼ぶ |
| `test-wasm-bundler-load-check` | `scripts/wasm-bundler-load-check.sh` の回帰テスト。本体を仮のリポジトリへ写し、node・cargo・rustc・wasm-bindgen は一時ディレクトリの偽のコマンドを `PATH` の先頭に入れて差し替え、`observe.mjs`・`entry.mjs` は本物の node で偽の glue を読ませて `load-web.mjs` の結果と比べる。判定規則を 1 つ壊した変異体が落ちることも確かめる。判定は終了コード + 出力の部分一致（先頭が `!` の語は含まれないこと）。リポジトリのファイルを変更しない・ネットワーク不要。python3・node 未導入は失敗（skip しない）。CI の `deny-wasm` ジョブが呼ぶ |
