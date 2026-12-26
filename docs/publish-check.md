# crate を公開する前に流す照合（TASK-1519）の所在と使い方

crate を公開する前に流す照合のスクリプト `scripts/publish-check.sh` の使い方と、回帰テストで確かめている振る舞いを書く。
記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1519。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 照合 | `scripts/publish-check.sh <サブコマンド>`（bash + `python3 -I`、Python 3.8 以上の標準ライブラリのみ）。引数が要るので make ターゲットは持たない | `scripts/publish-check.sh` |
| 回帰テスト | `scripts/test-publish-check.sh`。入口は `make test-publish-check`。一時ディレクトリの git のリポジトリと合成の文書だけで動き、ネットワークと `docs/spec` の取得は要らない（bash + python3 + cargo + git） | `scripts/test-publish-check.sh` |
| 秘密情報の型 | `scripts/hooks/secret-scan.sh --files <path>...` の判定を使う。型の定義は `secret-scan.sh` の 1 か所だけ | `make test-hooks` の `secret-scan --files:` の行 |
| 語と IPv4・UUID の形 | `scripts/metal-session.sh scan` の判定を使う（[metal-run-procedure](metal-run-procedure.md)） | `make test-metal-session` |

どのサブコマンドも照らすだけで、公開・tag の作成・ネットワークの利用・ファイルの変更はしない。

終了コードは共通:

| コード | 意味 |
| ------ | ---- |
| 0 | 当たりなし |
| 1 | 当たりあり |
| 2 | 誤用・前提の不足・読み切れない入力・想定外の失敗（成功扱いにしない。`ok:` と `record:` は出さない） |

## 出す中身と公開する側の文書を照らす（`text`）

```bash
scripts/publish-check.sh text --words <語の一覧> [--spec <private spec の作業ツリー>]
```

- `--words`: 出してはならない語の一覧。書式と置き場の決まりは `scripts/metal-session.sh scan` と同じで、1 行に「語 TAB 印」、git の作業ツリーの外に置く
- `--spec`: 省くと `docs/spec`。取得していなければ 2

照らすもの:

| 対象 | 中身 |
| ---- | ---- |
| 製品の 4 crate の package | `cargo package --list` が挙げるファイル（ソース・試験・`Cargo.toml` など）。cargo が作る `Cargo.toml`・`Cargo.lock` は、元になるリポジトリの根の同じ名前のファイルを見る。`.cargo_vcs_info.json` は見ない |
| 公開する側の文書 | `docs/contract/` の下の全部の `.md`、リポジトリの根の `README.md`、在れば根の `CHANGELOG.md` |

作業ツリーに変更か追跡外のファイルがあれば 2 で止まる（submodule の差は見ない）。照らしたのがどのコミットかは `record:` の行に出る。

種類:

| 種類 | 当たるもの |
| ---- | ---------- |
| `words` | 語の一覧の語。固定の文字列で、大文字小文字を区別する |
| `shapes` | IPv4・IPv6 のアドレスと UUID の形、ホームのパスの形（`/home/<名前>`・`/Users/<名前>`）。0〜255 の数が 4 つドットでつながっていれば、節の番号や版の番号でも IPv4 として当たる |
| `secrets` | 秘密情報の型（pre-commit の検査と同じ） |
| `spec` | private spec の `04-behavior/*.md`・`05-tasks*.md` の行との、漢字・仮名の 60 字以上の一致。間の記号・英数字・空白と、対象の側の行の折り返しは見ない |

出力は、種類とファイルごとの件数と行番号（先頭の 20 行まで）で、当たった値は出さない。例:

```text
finding: kind=shapes file=crates/core/src/lib.rs count=1 lines=12
record: commit=<コミット> files=981 words=0 shapes=1 secrets=0 spec=0
```

- 当たりを外す指定・一覧・印は持たない。当たったら、対象の側の字句を直して流し直す
- 拾わないもの: 一覧に無い語、60 字に満たない写し、言い換え、英語の文の写し、`::` だけの形、数字も単独の `:` も持たない IPv6 の形（`dead::beef` など）。人のレビュー（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）の代わりにはならない
- リポジトリのほかの文書（`docs/` の直下など）は、package にも公開する側の文書にも入らないので見ない

## 振る舞いとテストの対応

テストは `make test-publish-check` の行の名前（`scripts/test-publish-check.sh`）。

| 振る舞い | テスト |
| -------- | ------ |
| 当たりが無ければ 0 | `text: clean` |
| 語は、package のソース・試験・manifest と公開する側の文書で当たり、ほかの文書は見ない | `words: …` の行 |
| アドレス・ホームのパス・UUID の形で当たり、Rust のパス・時刻・3 つ組の版では当たらない | `shapes: …` の行 |
| 秘密情報の型で当たる | `secrets: token` |
| spec の行の写しは、コメントで折り返しても当たる。1 字短い写しと、型や関数の名前の並びでは当たらない | `spec: …` の行 |
| 種類ごとに分けて数え、値を出さない | `all kinds are counted separately`・各行の値が出ないことの確かめ |
| 語の一覧・spec・package・文書を読み切れないとき、作業ツリーに変更があるときは 2 | `words file …`・`spec without …`・`changed work tree` などの行 |
| 誤用は 2 | `no subcommand`・`text with an unknown option` などの行 |

## 確かめ方

```bash
make test-publish-check
make test-hooks
make check
```

`make test-publish-check` の最後の行は `passed=<件数> failed=0` の形になる。
