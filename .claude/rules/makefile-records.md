---
paths:
  - "scripts/test-inventory-trace-check.sh"
  - "scripts/inventory-trace-check.sh"
  - "scripts/test-texture-format-key-check.sh"
  - "scripts/texture-format-key-check.sh"
  - "scripts/feature-key-check.sh"
  - "scripts/test-feature-key-check.sh"
  - "scripts/test-session-record-check.sh"
  - "scripts/session-record-check.sh"
  - "scripts/test-perf-record-check.sh"
  - "scripts/perf-record-check.sh"
  - "scripts/test-metal-session.sh"
  - "scripts/metal-session.sh"
  - "scripts/test-record-summary.sh"
  - "scripts/record-summary.sh"
  - "scripts/ci-frame-check.sh"
  - "scripts/test-ci-frame-check.sh"
  - "scripts/test-rerun-compare.sh"
  - "scripts/rerun-compare.sh"
  - "scripts/test-spirv-repro-check.sh"
  - "scripts/spirv-repro-check.sh"
description: >
  Makefile のターゲットの契約のうち、試験の枠の記録・一覧・CI の枠の検査（session-record・perf-record・metal-session・record-summary・rerun-compare・spirv-repro・inventory-trace・texture-format-key・feature-key・ci-frame とその回帰テスト）。
  makefile.md の「既存ターゲットの契約」から分けた。
---

# Makefile / scripts 編集ルール: 記録・一覧・CI の枠のターゲットの契約

[makefile.md](./makefile.md) の「既存ターゲットの契約」から分けた表の行（原文のまま）。基本方針・ターゲットの追加と改名と削除の手順・新規スクリプトの規約と、表の後の注記は makefile.md にある。

| ターゲット | 契約 |
| ---------- | ---- |
| `test-inventory-trace-check` | `scripts/inventory-trace-check.sh` の回帰テスト。合成 fixture と一時ディレクトリだけを使い、リポジトリのファイルを変更しない・ネットワーク不要・`docs/spec` の取得は不要。判定は終了コード + 標準出力 + 標準エラーの部分一致 + 違反の件数。python3 未導入は失敗（skip しない）。CI の `test-hooks` ジョブが呼ぶ |
| `test-texture-format-key-check` | `scripts/texture-format-key-check.sh` の回帰テスト。合成の入力と一時ディレクトリだけを使い、リポジトリのファイルを変更しない・ネットワーク不要・`docs/spec` の取得は不要。cargo があれば example の実物の出力の形も確かめる（無ければその塊だけ飛ばし標準エラーに出す）。python3 未導入は失敗（skip しない）。検査本体は引数が要るので make ターゲットを持たず、直接実行する。CI の `test-hooks` ジョブが呼ぶ |
| `feature-key-check` | 機能の問合せの鍵の一覧（`--keys` 省略時は cargo で core の example を実行して得る）を、機能一覧の CSV（private の submodule の中。`--csv` で差し替え可）の `feature:` の行の鍵と突き合わせる検査（TASK-1114 のポインタ。bash + python3）。入力は読むだけ。終了コード 0 合格・1 違反（読めない・空の入力を含む）・2 誤用または前提の不足。`docs/spec` の取得が要るので CI は呼ばない |
| `test-feature-key-check` | `scripts/feature-key-check.sh` の回帰テスト。一時ディレクトリの合成の fixture だけを使い、`docs/spec` の取得は不要。判定は終了コード + 標準出力 + 標準エラーの部分一致 + 失敗の件数。cargo があれば example の実物の出力の形も確かめる（無ければその塊だけ飛ばし標準エラーに出す）。CI の `test-hooks` ジョブが呼ぶ |
| `test-session-record-check` | `scripts/session-record-check.sh` の回帰テスト。合成 fixture と一時ディレクトリだけを使い、リポジトリのファイルを変更しない・ネットワーク不要。python3 未導入は失敗（skip しない）。CI の `deny` ジョブと `test-hooks`・`test-hooks-macos` ジョブが呼ぶ。検査本体は引数（記録のパス）が要るため make ターゲットを持たない（漏れではない。直接実行する） |
| `test-perf-record-check` | `scripts/perf-record-check.sh` の回帰テスト。合成 fixture と一時ディレクトリだけを使い、リポジトリのファイルを変更しない・cargo もネットワークも不要。判定は終了コード + 標準出力の完全一致 + 標準エラーの部分一致。python3 未導入は失敗（skip しない）。CI の `deny` ジョブが呼ぶ。検査本体は引数（run の記録のパス）が要るため make ターゲットを持たない（漏れではない。直接実行する） |
| `test-metal-session` | `scripts/metal-session.sh` の回帰テスト。macOS のコマンド（`uname`・`date`・`pmset`・`sysctl`・`caffeinate`・`xcode-select`）は一時ディレクトリの偽のコマンドを `PATH` の先頭に入れて差し替えるので Linux でも全部流れる。リポジトリのファイルを変更しない・ネットワーク不要。判定は終了コード + 出力の部分一致（先頭が `!` の語は含まれないこと）。python3・git 未導入は失敗（skip しない）。本体はテストを動かしている bash で起動する（macOS の CI は `/bin/bash` で直接も実行する）。CI の `deny` ジョブと `test-hooks`・`test-hooks-macos` ジョブが呼ぶ。本体はサブコマンドと引数が要るため make ターゲットを持たない（漏れではない。直接実行する） |
| `test-record-summary` | `scripts/record-summary.sh`（試験の枠の記録の部品のディレクトリから、機材の組み合わせ × ラベルの件数の表を標準出力に出す）の回帰テスト。合成の部品と一時ディレクトリだけを使い、リポジトリのファイルを変更しない・ネットワーク不要。判定は終了コード + 標準出力の完全一致 + 標準エラーの部分一致 + 違反の件数。python3 未導入は失敗（skip しない）。本体はテストを動かしている bash で起動する。本体は引数（部品のディレクトリ）が要るため make ターゲットを持たない（漏れではない。直接実行する。終了コード 0 集計を出した・1 違反または部品が 0 件・2 誤用または前提の不足） |
| `ci-frame-check` | `.github/workflows/ci.yml`（`--workflow <path>` で差し替え可）が CI の枠の事実を保っているかの検査（集約ジョブの存在と `needs` の網羅・`runs-on` の許可ラベル・失敗の握りつぶしの綴りが無いこと・`always()` の場所）。入力は読むだけ・ネットワーク不要。終了コード 0 合格・1 違反・2 誤用または前提の不足。python3 未導入は失敗（skip しない）。CI の `deny` ジョブが呼ぶ |
| `test-ci-frame-check` | `scripts/ci-frame-check.sh` の回帰テスト。合成 fixture と一時ディレクトリだけを使い、リポジトリのファイルを変更しない・ネットワーク不要。python3 未導入は失敗（skip しない）。CI の `deny` ジョブが呼ぶ |
| `test-rerun-compare` | `scripts/rerun-compare.sh`（試験の枠の記録の部品の 2 つのディレクトリを (試験の ID, 組み合わせ) で突き合わせ、ラベルと理由の差を分類して出す。TASK-29 のポインタ）の回帰テスト。合成の部品だけを一時ディレクトリに作って渡し、リポジトリのファイルを変更しない・cargo もネットワークも不要。判定は終了コード + 出力の部分一致（並びは完全一致）。python3 未導入は失敗（skip しない）。CI の `test-hooks` ジョブが呼ぶ。本体は記録のパスが要るため make ターゲットを持たない（漏れではない。直接実行する。終了コード 0 差分なし・1 差分あり・2 誤用・前提の不足・読めない記録） |
| `test-spirv-repro-check` | `scripts/spirv-repro-check.sh`（GLSL を SPIR-V にコンパイルして出力の再現と検証器の報告の件数を見る。TASK-99 のポインタ）の回帰テスト。偽のコンパイラ・偽の検証器を絶対パスで渡し（本物のコマンドを PATH から引かない）、合成の入力だけを使い、リポジトリのファイルを変更しない・cargo もネットワークも不要。判定は終了コード + 出力の部分一致。python3 未導入は失敗（skip しない）。CI の `test-hooks` ジョブが呼ぶ。本体は GLSL の引数が要るため make ターゲットを持たない（漏れではない。直接実行する。終了コード 0 再現かつ報告なし・1 不一致または報告あり・2 誤用・前提の不足・コンパイルの失敗） |
| `inventory-trace-check` | 一覧の鍵が項目ファイルに現れるかの検査（既定はファイル単位。項目の行〔表のデータ行〕への帰属は直接実行で `--item-rows` を付けたときだけ。TASK-16 のポインタ。bash + python3）。`--list` で合格のときだけ対応の一覧を標準出力へ出す（保存しない）。入力は読むだけ・ネットワーク不要。終了コード 0 合格・1 違反・2 誤用または入力なし（`--item-id-column` が解決できない場合を含む）（入力が無ければ成功扱いにしない）。CI は呼ばない |
