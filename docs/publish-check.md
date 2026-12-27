# crate を公開する前に流す照合（TASK-1519）の所在と使い方

crate を公開する前に流す照合のスクリプト `scripts/publish-check.sh` の使い方と、回帰テストで確かめている振る舞いを書く。
記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1519。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 照合 | `scripts/publish-check.sh <サブコマンド>`（bash + `python3 -I`、Python 3.8 以上の標準ライブラリのみ）。引数が要るので make ターゲットは持たない | `scripts/publish-check.sh` |
| 回帰テスト | `scripts/test-publish-check.sh`。入口は `make test-publish-check`（CI の `test-hooks` ジョブも呼ぶ）。一時ディレクトリの git のリポジトリと合成の文書だけで動き、ネットワークと `docs/spec` の取得は要らない（bash + python3 + cargo + git） | `scripts/test-publish-check.sh` |
| 秘密情報の型 | `scripts/hooks/secret-scan.sh --files <path>...` の判定を使う。型の定義は `secret-scan.sh` の 1 か所だけ | `make test-hooks` の `secret-scan --files:` の行 |
| 語と IPv4・UUID の形 | `scripts/metal-session.sh scan` の判定を使う（[metal-run-procedure](metal-run-procedure.md)） | `make test-metal-session` |

どのサブコマンドも照らすだけで、公開・tag の作成・ネットワークの利用はしない。残すファイルは、cargo のビルドの出力のほかは `api-record` の記録のディレクトリだけ。

終了コードは共通:

| コード | 意味 |
| ------ | ---- |
| 0 | 当たりなし |
| 1 | 当たりあり（`tag` は食い違いあり、`api-diff` は差分あり） |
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
| 公開する側の文書 | `docs/contract/` の下の全部の `.md`（隠しファイル・隠しディレクトリを含み、拡張子の大文字小文字は問わない）、リポジトリの根の `README.md`、在れば根の `CHANGELOG.md` |
| ファイルの名前 | 上の 2 つのファイルの、リポジトリの根からの相対パス。`words`・`shapes`・`secrets` で照らし、出力では `file=(names)` と出る |

作業ツリーに変更か追跡外のファイルがあれば 2 で止まる（submodule の差は見ない）。照らしたのがどのコミットかは `record:` の行に出る。

次も 2 で止まる（照らしたものとコミットの中身が食い違うか、読み切れないため）:

- 照らし終えたときに、始めとコミットが違うか、作業ツリーに変更か追跡外のファイルがある
- index に `assume-unchanged`・`skip-worktree` の付いたファイルがある
- 照らすファイルがシンボリックリンクを通る、または `docs/contract/`・spec の `04-behavior/` にディレクトリへのリンクがある
- 照らすファイルか spec の文書が UTF-8 でない、または NUL を含む
- git の追跡するファイルか照らすファイルの名前に改行がある

種類:

| 種類 | 当たるもの |
| ---- | ---------- |
| `words` | 語の一覧の語。固定の文字列で、大文字小文字を区別する |
| `shapes` | IPv4・IPv6 のアドレスと UUID の形、ホームのパスの形（`/home/<名前>`・`/Users/<名前>`・`\Users\<名前>`。名前は非 ASCII の字も含む）。0〜255 の数が 4 つドットでつながっていれば、節の番号や版の番号でも IPv4 として当たる。IPv6 の当て方は下の節 |
| `secrets` | 秘密情報の型（pre-commit の検査と同じ） |
| `spec` | private spec の `04-behavior/*.md`・`05-tasks*.md` の行との、漢字・仮名の 60 字以上の一致。間の記号・英数字・空白と、対象の側の行の折り返しは見ない |

出力は、種類とファイルごとの件数と行番号（先頭の 20 行まで）で、当たった値は出さない。例:

```text
finding: kind=shapes file=crates/core/src/lib.rs count=1 lines=12
record: commit=<コミット> files=981 words=0 shapes=1 secrets=0 spec=0
```

- 当たりを外す指定・一覧・印は持たない。当たったら、対象の側の字句を直して流し直す
- 名前に当たりのあるファイルは、中身の当たりの行でも名前を出さず `file=(withheld-<番号>)` と出す（番号は `file=(names)` の行番号）
- 拾わないもの: 一覧に無い語、行をまたぐ語、60 字に満たない写し、言い換え、英語の文の写し。符号化した形（`%3A` でつないだアドレス、`\u0041` のように字を番号で書いた語など）と全角の字で書いた値。IPv6 の拾わない形は下の節。人のレビュー（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）の代わりにはならない
- リポジトリのほかの文書（`docs/` の直下など）は、package にも公開する側の文書にも入らないので見ない

### IPv6 の当て方

16 進数・`:`・`.` の並びのうち、両隣が英数字と下線でなく IPv6 として読める部分があれば当てる（1 つの並びは 1 件）。
元の行に加え、次を空白にした行も照らすので、これらの直後・直前の形も当たる: `\` と 1 字のエスケープ、数値のエスケープ、
ANSI の色指定、`%` と 2 桁の 16 進、語の端の下線。

| 形 | 扱い |
| -- | ---- |
| 単独の `:` の区切りを持つ、または数字で始まる組を持つ（`2001:db8::1`・`fe80::1`） | 前後がほかの区切りでも当てる（`label:` の直後、`:::` が続く形など） |
| どちらも持たない（`fe80::`・`fd00::`） | 数字を含み、直前が `::` でなく、直後に `::` とパス（識別子・`<`・`{`・`*`・`(`）が続かないときだけ当てる |

拾わない形:

- `::` だけの形と、数字を含まない形のうち単独の `:` を持たないもの（`dead::beef` など）
- 英数字が直接付く形と、語の中の下線でつながる形（`IPfe80::1`・`IP_fe80::1` など。語の端の下線は空白にして照らすので当たる）

Rust のパスでも、16 進の字と数字だけの区切りが上の表に当たれば当たる（`use a32::{…}` の `a32::` など。`u32::` は 16 進でない字を含むので当たらない）。

## tag と `.crate` を照らす（`tag`）

```bash
scripts/publish-check.sh tag <.crate のファイル>...
```

`cargo package` が作った `.crate` ごとに、次の 3 つを確かめる。1 つでも外れれば 1。

| 確かめること | 外れたときの `result=` |
| ------------ | ---------------------- |
| `<package の名前>-v<版>` の tag が在る（同じ名前のブランチは数えない。軽量の tag と注釈つきの tag のどちらでもよい） | `tag-missing` |
| tag の指すコミットが、`.crate` の `.cargo_vcs_info.json` の `git.sha1` と同じ | `commit-differs` |
| `git.dirty` が立っていない（変更の無い作業ツリーから作った `.crate` には、この欄が無い） | `dirty` |

- 名前と版は、`.crate` の中の根のディレクトリの名前から取る。製品の 4 crate のほかの `.crate` は 2
- `.cargo_vcs_info.json` の無い `.crate`（git の外で作ったもの）と、コミットを指さない tag は 2
- index に `assume-unchanged`・`skip-worktree` の付いたファイルがあれば 2。呼び出し側の `GIT_DIR` などは使わず、このリポジトリの tag を見る
- 見るのは手元のリポジトリの tag だけ。リモートの tag は、先に `git fetch --tags` で取る
- 渡した `.crate` だけを見る。4 つ渡したかどうかは `record:` の `crates=` で見る

出力の例:

```text
tag: name=fandhe-silicon-core-v<版> crate_commit=<コミット> tag_commit=<コミット> result=match
record: crates=4 mismatched=0
ok: 4 crate(s) match their tag
```

## 公開 API の抽出を残し、版の間で比べる（`api-record`・`api-diff`）

```bash
scripts/publish-check.sh api-record <記録のディレクトリ>
scripts/publish-check.sh api-diff <直前の版の記録> <新しい版の記録>
```

`api-record` は、製品の 4 crate の rustdoc の JSON を 2 組の feature（`production`・`all-features`。`scripts/public-api-check.sh --emit-json` と同じ組）で作り、記録のディレクトリ（無いか空のもの）に置く。

- JSON は `external_crates` の `path`（ホストの絶対パス）を除いて置く。sha256 は置いたファイルのもの
- 抽出の子には `CARGO_NET_OFFLINE=true` を渡す。依存が手元に無ければ、取得せずに失敗する
- 書き込みの途中で失敗したら、書いたファイルを消す

`record.json` に残すもの:

| 欄 | 中身 |
| -- | ---- |
| `commit`・`versions` | 抽出したコミットと、4 crate の版 |
| `rustc` | `rustc -vV` の `release`・`commit-hash`・`host` |
| `format_version` | rustdoc の JSON の形の版 |
| `files` | JSON の 8 ファイルの sha256 |

`api-diff` は、2 つの記録の同じ名前の JSON どうしを `scripts/public-api-diff.sh --signatures` で比べる（何を差分に数えるかは [public-api-diff](public-api-diff.md)）。差分の行の後に、組ごとの合計を出す:

```text
total: features=production removed=<n> changed=<n> added=<n>
total: features=all-features removed=<n> changed=<n> added=<n>
```

| コード | `api-diff` での意味 |
| ------ | ------------------- |
| 0 | 差分なし |
| 1 | 差分あり。版の番号の上げ方と照らす材料で、それだけでは誤りではない |
| 2 | 記録が壊れている・`format_version` か host が違う・比べられない JSON |

- 2 つの記録に同じディレクトリを渡すと 2（書き方やリンクが違っても同じ場所なら同じ。別の場所に写した記録は、中身が同じでも比べる）
- `format_version` が違うときは、直前の版のコミットを今の toolchain で抽出し直してから比べる
- JSON に出るのは、流した host の target の公開 API だけ。macOS でだけ出る公開 API は、macOS で作った記録どうしで比べる
- `production` の差分は、多くが `all-features` にも出る。2 つの組の合計を足さない
- 作業ツリーに変更があるか、index に `assume-unchanged`・`skip-worktree` の付いたファイルがあれば、記録は作らない。呼び出し側の `GIT_DIR` などは使わない

## 公開の前に流す順

公開するコミットを checkout した、変更の無い作業ツリーで、上から順に流す。どの段も飛ばさない。

| 順 | 流すもの | 進んでよい条件 |
| -- | -------- | -------------- |
| 1 | `make check`・`make verify`・`make deny` | すべて 0 |
| 2 | `scripts/publish-check.sh api-record <新しい版の記録>` | 0 |
| 3 | `scripts/publish-check.sh api-diff <直前の版の記録> <新しい版の記録>` | 0 か 1。1 のときは、`removed:`・`changed:`・`added:` の行を 1 行ずつ読み、版の番号の上げ方と変更履歴に合っていることを確かめる |
| 4 | `scripts/publish-check.sh text --words <語の一覧> --spec <private spec の作業ツリー>` | 0 だけ |
| 5 | `cargo package` で 4 crate の `.crate` を作る | 0。`--allow-dirty` は付けない |
| 6 | `scripts/publish-check.sh tag <4 つの .crate>` | 0 だけ。`record:` の `crates=4` も見る |

- 2 で終わる段（読み切れない・前提が無い）は、どの段でも進まない。原因を直して、その段から流し直す
- 途中でコミットが変わったら、1 から流し直す。`api-record` と `text` の `record:` の `commit` と、4 crate それぞれの `tag:` の `crate_commit`・`tag_commit` が、すべて同じであることを見る
- 最初の版には直前の版が無いので、3 は流さない。2 の記録のうち、残すのは `record.json` だけでよい
- 次の版の 3 の前に、直前の版のコミットを checkout した作業ツリーで 2 を流し、直前の版の記録を丸ごと作り直す。残した `record.json` は、作り直すコミットと toolchain を知るために使い、作り直した JSON とは組み合わせない（JSON の sha256 が `record.json` と違えば `api-diff` は 2 で終わる）。そのコミットに `api-record` が無ければ作れない
- 6 の tag を付けることと、公開そのもの（`cargo publish`）は、この手順に含めない

## 振る舞いとテストの対応

テストは `make test-publish-check` の行の名前（`scripts/test-publish-check.sh`）。

| 振る舞い | テスト |
| -------- | ------ |
| 当たりが無ければ 0 | `text: clean` |
| 語は、package のソース・試験・manifest と公開する側の文書で当たり、ほかの文書は見ない | `words: …` の行 |
| アドレス・ホームのパス・UUID の形で当たり、Rust のパス・時刻・3 つ組の版では当たらない | `shapes: …` の行 |
| IPv6 の形は、前後の文脈（ラベル・エスケープ・区切り）によらず当たる | `shapes: IPv6 forms in every context`（形 × 前 × 後ろの総当たり） |
| 隠しファイル・ファイルの名前・spec の隠しディレクトリも照らし、当たりのある名前は出さない | `collect: …` の行 |
| リンク・NUL・index の印のあるファイルは 2 | `collect: …`・`a file with NUL` の行 |
| 秘密情報の型で当たる | `secrets: token` |
| spec の行の写しは、コメントで折り返しても当たる。1 字短い写しと、型や関数の名前の並びでは当たらない | `spec: …` の行 |
| 種類ごとに分けて数え、値を出さない | `all kinds are counted separately`・各行の値が出ないことの確かめ |
| 語の一覧・spec・package・文書を読み切れないとき、作業ツリーに変更があるときは 2 | `words file …`・`spec without …`・`changed work tree` などの行 |
| 照らす間にコミットか作業ツリーが変わったときは 2 | `a commit made during the check`・`a work tree changed during the check` |
| tag が無い・別のコミットを指す・変更のある作業ツリーから作った `.crate` は 1、そろえば 0 | `tag: no tag`・`tag: all match, lightweight and annotated`・`tag: packaged from …` などの行 |
| 読めない `.crate`・vcs の情報の無い `.crate`・コミットを指さない tag は 2 | `tag: unusable .crate …`・`tag: the tag points to a tree` などの行 |
| index の印があれば 2・呼び出し側の git の変数は使わない | `tag: the index hides changes …`・`tag: git variables of the caller are ignored` |
| 記録は 8 ファイルと `record.json` で、sha256 が合う。失敗したときは何も残さない | `api-record: …` の行 |
| 記録にホストの絶対パスが残らない | `api-record: no host path in the record` |
| 抽出の子は cargo をオフラインで流す | `api-record: the extraction runs with cargo offline` |
| 書き込みの途中で失敗したら、書いたファイルと作ったディレクトリ（親を含む）を消す | `api-record: a write fails (…)`・`api-record: partial files are removed` |
| 抽出の間にコミットが変わったときは 2 で、記録を書かない | `api-record: a commit made during the extraction`・`api-record: no record of a moved commit` |
| 削除・変更・追加を数え、API の変わらないコミットの間は 0 | `api-diff: removed, changed and added are counted`・`api-diff: no difference between commits with the same API` |
| 欠けた記録・書き換えた JSON・形の版か host の違い・比べられない JSON は 2 | `api-diff: edited-file`・`api-diff: other-format`・`api-diff: uncomparable-json` などの行 |
| 変更のある作業ツリー・index の印では記録を作らず、呼び出し側の git の変数は使わない | `api-record: changed work tree`・`api-record: … hidden by …`・`api-record: git variables of the caller are ignored` |
| 誤用は 2 | `no subcommand`・`text with an unknown option` などの行 |

## 確かめ方

```bash
make test-publish-check
make test-hooks
make check
```

`make test-publish-check` の最後の行は `passed=<件数> failed=0` の形になる。
