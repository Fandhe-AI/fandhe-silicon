---
paths:
  - "scripts/public-api-check.sh"
  - "scripts/public-name-check.sh"
  - "scripts/public-api-webgpu-check.sh"
  - "scripts/test-public-api-check.sh"
  - "scripts/public-api-sdk-check.sh"
  - "scripts/test-public-api-sdk-check.sh"
  - "scripts/doctest-error-code-check.sh"
  - "scripts/test-doctest-error-code-check.sh"
  - "scripts/test-public-api-webgpu-check.sh"
  - "scripts/test-public-name-check.sh"
  - "scripts/test-public-api-diff.sh"
  - "scripts/public-api-diff.sh"
  - "scripts/publish-check.sh"
  - "scripts/test-publish-check.sh"
description: >
  Makefile のターゲットの契約のうち、公開 API・公開名の検査（public-api-check・public-name-check・public-api-webgpu-check・public-api-sdk-check・doctest-error-code-check・public-api-diff の回帰テスト）と、公開の前に流す照合の回帰テスト（publish-check）。
  makefile.md の「既存ターゲットの契約」から分けた。
---

# Makefile / scripts 編集ルール: 公開 API・公開名のターゲットの契約

[makefile.md](./makefile.md) の「既存ターゲットの契約」から分けた表の行（原文のまま）。基本方針・ターゲットの追加と改名と削除の手順・新規スクリプトの規約と、表の後の注記は makefile.md にある。

| ターゲット | 契約 |
| ---------- | ---- |
| `public-api-check` | 4 crate の公開 API に wgpu 系（`wgpu*`・`naga`）の crate の型・経路が出ていないことの検査（TASK-10 のポインタ）。crate ごとに 2 組の feature で rustdoc の JSON を作って参照を数える（`--json <path>...` なら渡した JSON だけを検査し cargo を呼ばない。`--emit-json <dir>` なら JSON を作って写すだけで検査しない。`--emit-json` と組の `--without-feature <名前>` なら契約の production の feature 列から名前を除いた 1 組だけを作る）。JSON を作る段は `cargo target_directory` 配下の専用の target ディレクトリを使い、ソースを変更しない。標準出力は組ごとの `scanned:` の行と、全部の文書を検査し終えたとき（終了コード 0・1）だけ出す締めの `record:` の行（件数の合計とコミット）。JSON を作る経路は git で HEAD のコミットを取り、取れなければ終了コード 2。終了コード 0 参照なし・1 参照あり・2 誤用または前提の不足または読み切れない JSON。python3・cargo 未導入は失敗（skip しない）。CI の deny ジョブも実行する |
| `public-name-check` | 製品の crate の公開アイテムの名前に語の一覧（`public-name-check.conf`）の語が出ていないことの検査（TASK-113 のポインタ）。`public-api-check.sh --emit-json` で作った rustdoc の JSON の公開アイテムの名前を数える（`--json <path>...` なら渡した JSON だけで cargo を呼ばない。`--source <path>...` を渡したときだけソースの単語・呼び出しの形も数える）。専用の target ディレクトリを使いソースを変更しない・ネットワーク不要。標準出力は `scanned:`・`scanned-source:` の行と締めの `record:`。終了コード 0 一致なし・1 一致あり・2 誤用または前提の不足または読み切れない入力。python3・cargo 未導入は失敗（skip しない）。CI の deny ジョブも実行する |
| `public-api-webgpu-check` | feature `native-blocking-wait` を外した構成で、契約のコア（`crates/core`・`crates/contract`）の公開面に、語の一覧（`public-api-webgpu-check.conf`）の語を `_` 区切りの語として含む関数・メソッド・再公開が無いこと（内容の (1)）と、パイプライン生成の入力の形〔core の公開の `PipelineInput` が 1 つで `non_exhaustive`・`Wgsl` の variant を持つこと、名前に pipeline と生成の語を含む関数が `PipelineInput` を取ること〕（内容の (2)）と、feature `ext-interop` を外した構成で `ExternalInterop` と拡張の 4 操作の名前が公開面に出ないこと・`ImportedSemaphoreHandle` の定義が core の `execution` にあること・名前に `submit` を含む関数の `wait` 引数が `&[ImportedSemaphoreHandle]` であること（内容の (3)）と、WebGPU の語（`[webgpu-words]`）を名前に含む公開の操作・型が無いこと（内容の (4)。TASK-155 のポインタ）と、`SubmitToken` を受ける公開の関数・メソッドの名前が `[submit-token-ops]` の名前の一覧に完全一致で入っていること（内容の (5)。TASK-313 のポインタ。`--without-feature` なしの all-features の JSON を読む）の検査（TASK-241 のポインタ）。JSON は `public-api-check.sh --emit-json <dir>` で 3 回作る（`--without-feature native-blocking-wait` と `--without-feature ext-interop` の各 1 回と、(5) 用に `--without-feature` なしの 1 回）。作った rustdoc の JSON を数える（`--json <path>...` なら渡した JSON だけで cargo・git を呼ばない）。標準出力は `scanned:` の行と締めの `record:`。終了コード 0 一致なし・1 一致あり・2 誤用または前提の不足または読み切れない入力（core と contract の文書がそろわない場合を含む）。ソースを変更しない・ネットワーク不要。python3・cargo・git 未導入は失敗（skip しない）。CI の deny ジョブも実行する |
| `test-public-api-check` | `scripts/public-api-check.sh` の回帰テスト。合成 JSON の節と、実行時に一時ディレクトリへ作る wgpu 系の名前の合成 path crate の一時 workspace で実物の `cargo rustdoc` の JSON を通す節（比較基準の `baseline-wgpu/` ではない）。リポジトリのファイルを変更しない・ネットワーク不要。判定は終了コード + 出力の部分一致。python3・cargo・git 未導入は失敗（skip しない）。CI の deny ジョブも実行する |
| `public-api-sdk-check` | 製品の 4 crate の公開 API と共通の crate（`crates/core`）の依存宣言にチップの SDK の crate が無いことの検査（TASK-13 のポインタ）。rustdoc の JSON の参照と cargo metadata の依存宣言の 2 側を数える（`--json <path>...` / `--metadata-json <path>` なら渡した側だけで cargo・git を呼ばない）。JSON を作る段は `public-api-check.sh --emit-json` を共有する。専用の target ディレクトリを使いソースを変更しない・ネットワーク不要。標準出力は `scanned:` の行と締めの `record:`。終了コード 0 一致なし・1 一致あり・2 誤用または前提の不足または読み切れない入力。python3・cargo・git 未導入は失敗（skip しない）。CI の deny ジョブも実行する |
| `test-public-api-sdk-check` | `scripts/public-api-sdk-check.sh`（公開 API と共通の crate の依存にチップの SDK の crate が無いことの検査。TASK-13 のポインタ）の回帰テスト。合成 rustdoc JSON・合成 cargo metadata の節（完全一致の陰性・違反・誤用・複数本）、偽の git / cargo / JSON を作る段と PATH を絞った環境の節、実行時に一時ディレクトリへ作る合成 path crate の一時 workspace で実物の rustdoc の JSON と cargo metadata を通す節。リポジトリのファイルを変更しない・ネットワーク不要。判定は終了コード + 出力の部分一致。python3・cargo・git 未導入は失敗（skip しない）。CI の deny ジョブも実行する |
| `doctest-error-code-check` | doctest の `compile_fail,E…` のエラーコードを、`RUSTC_BOOTSTRAP=1` を doctest の cargo にだけ付けた `cargo test --doc` で照合する（stable の rustdoc は照合しないため）。core を feature なし・`test-support`・`graphics`・両方で、続けて `--workspace --all-features`。`--manifest-path <Cargo.toml>` で単独の crate だけ流せる。ソースを変更しない・ネットワーク不要。終了コード 0 全部通った・2 誤用または cargo 無し・他の非 0 は doctest の失敗。CI の `deny` ジョブが呼ぶ |
| `test-doctest-error-code-check` | `scripts/doctest-error-code-check.sh` の回帰テスト。依存の無い一時 crate で、正しいコードは通り誤ったコードは落ちること、素の stable では誤りが通る対照、誤用の終了コード 2 を確かめる。リポジトリのファイルは変更しない・ネットワーク不要。CI の `deny` ジョブが呼ぶ |
| `test-public-api-webgpu-check` | `scripts/public-api-webgpu-check.sh`（TASK-241 のポインタ。内容の (4) は TASK-155、(5) は TASK-313）の回帰テスト。ダミーの語・名前の一覧と合成 JSON を一時ディレクトリに作って渡し、package 名が `fandhe-silicon-core`・`fandhe-silicon-contract` の依存なしの一時 workspace の実物の rustdoc の JSON でも既定の経路を流す。リポジトリのファイルを変更しない・ネットワーク不要。判定は終了コード + 出力の部分一致（終了コード 2 は `ok:`・`record:` が無いことも見る）。python3・cargo・git 未導入は失敗（skip しない）。CI の deny ジョブも実行する |
| `test-public-name-check` | `scripts/public-name-check.sh` の回帰テスト。ダミーの語の一覧と合成 JSON・合成ソースを一時ディレクトリに作って渡し、一時 workspace の実物の rustdoc の JSON でも既定の経路を流す。リポジトリのファイルを変更しない・ネットワーク不要。判定は終了コード + 出力の部分一致。python3・cargo・git 未導入は失敗（skip しない）。CI の deny ジョブも実行する |
| `test-public-api-diff` | `scripts/public-api-diff.sh`（同じ crate の 2 つの版の rustdoc の JSON から公開 API の差分を出す。TASK-17 のポインタ）の回帰テスト。合成 JSON だけを一時ディレクトリに作って渡し、リポジトリのファイルを変更しない・cargo もネットワークも不要。判定は終了コード + 出力の部分一致。python3 未導入は失敗（skip しない）。CI の `test-hooks` ジョブが呼ぶ。本体は比べる JSON のパスが要るため make ターゲットを持たない（漏れではない。直接実行する。終了コード 0 差分なし・1 差分あり・2 誤用または前提の不足または読み切れない JSON） |
| `test-publish-check` | `scripts/publish-check.sh`（crate を公開する前に流す照合。TASK-1519 のポインタ）の回帰テスト。一時ディレクトリに作る 4 crate の合成の workspace・git のリポジトリ・合成の spec の文書だけを使い、リポジトリのファイルを変更しない・ネットワーク不要・`docs/spec` の取得は不要。判定は終了コード + 出力の部分一致（終了コード 2 は `ok:`・`record:` が無いことも見る）。python3・cargo・git 未導入は失敗（skip しない）。CI の `test-hooks` ジョブが呼ぶ。本体はサブコマンドと引数が要るため make ターゲットを持たない（漏れではない。直接実行する。終了コード 0 当たりなし・1 当たりあり・2 誤用・前提の不足・読み切れない入力） |
