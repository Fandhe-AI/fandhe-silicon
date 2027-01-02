# wasm32 の glue 込みの量の測定（TASK-247）の所在と本リポの現状

[wasm32-node-foundation](wasm32-node-foundation.md) から分けた頁。記録の正は private spec 側にある（ポインタのみ）。

## glue 込みの量の測定（`scripts/wasm-size.sh`）

TASK-22 の 3/6。測り方・閾値の根拠は private spec 側（ポインタ: T-12）。本リポにはコードとテストで示せる事実だけを置く。

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 所在 | 本体 `scripts/wasm-size.sh`（`make wasm-size`）、回帰テスト `scripts/test-wasm-size.sh`（`make test-wasm-size`）。bash から `python3 -I -`（標準ライブラリだけ・3.8 以上）に値の扱いを任せる | `make help` |
| 組 | profile（`release`・`wasm-size`）× 命令（`scalar`・`simd128`）× 出力先（`web`・`bundler`）の 8 組。置き方は `<dir>/<profile>-<命令>/<出力先>/` | `grep -n -e '^PROFILES' -e '^ISAS' -e '^TARGETS' scripts/wasm-size.sh` |
| 数えるファイル | `web` は `wasm_glue.js`・`wasm_glue_bg.wasm`、`bundler` はそれに `wasm_glue_bg.js`。`.d.ts`・`package.json` などは数えない。ファイルごとに gzip（level 9・mtime 0）した長さを組ごとに合計する | `grep -n -A4 '^TARGETS' scripts/wasm-size.sh` |
| 閾値 | `LIMIT_BYTES` の 1 か所だけで宣言する。合計が閾値以下なら `ok`、超えたら `ng`。引数・環境変数で変える口は無い | `grep -n LIMIT_BYTES scripts/wasm-size.sh` |
| 未実施 | 組のディレクトリ・数えるファイルが無い、数えるファイルが空、ビルドまたは glue の生成の失敗は `not-run`（reason 付き）。0 バイトや合格にしない | `scripts/test-wasm-size.sh` |
| 終了コード | 0 全部の組が `ok`、1 `ng` または `not-run` の組がある、2 誤用・前提の不足・読めない入力 | `sed -n 1,25p scripts/wasm-size.sh` |
| ビルドする経路の前提 | `wasm-bindgen` の CLI が `0.2.128` と厳密に一致（`wasm/Cargo.lock` の版とも突き合わせる）、wasm32 の target、依存が手元にある（`make wasm-verify` で取得。ビルドは `--locked --offline`）。外れたら cargo を呼ぶ前に終了コード 2。CLI の入手は試みない | `scripts/test-wasm-size.sh` |
| 子プロセスの環境 | `RUSTFLAGS` は渡さず、`CARGO_ENCODED_RUSTFLAGS` で命令の指定だけを渡す。命令ごとに target ディレクトリを分け、cargo の `target_directory` 直下の専用ディレクトリ（`glue-size`）に出す | `grep -n -e CARGO_ENCODED_RUSTFLAGS -e WORK_SUBDIR scripts/wasm-size.sh` |
| 内訳の出力（TASK-247 の 1/4） | 測れた組（`ok`・`ng`）の `size:` の行の末尾に `raw_bytes=`（生の合計）を足し、数えたファイルごとに `file: combo=… target=… name=… raw_bytes=… gzip_bytes=…` の行を出す（測れた組だけ。ファイル名だけでホストのパスは出さない） | `grep -n -e raw_bytes -e 'file:' scripts/wasm-size.sh` |
| 成果物の素性の出力（TASK-247 の 2/4） | `file:` の行の末尾に `sha256=`（数えたバイト列そのもののハッシュ）を足す。ビルドする経路だけ、締めの前に `tools: wasm_bindgen_version=… rustc_version=… cargo_lock_sha256=…` を 1 行出す（`--from-dir` の経路では出さない）。`rustc -V` が読めなければ cargo を呼ぶ前に終了コード 2。判定・閾値・終了コードは変わらない。ホストのパス・ホスト名・環境変数の値は出さない | `grep -n -e sha256 -e 'tools:' scripts/wasm-size.sh` |
| export の確かめ（`--require-exports`。直接実行のみ・make ターゲットは無い） | 期待する関数の export の名前は `REQUIRED_EXPORTS` の 1 か所で宣言する（引数・環境変数で変える口は無い）。各組の `wasm_glue_bg.wasm` の export セクションを境界付きで読み、全部あれば `exports=7/7`。足りない組は `not-run`（`missing-export`）、数える名前・`*.d.ts`・`package.json` 以外の項目が組にある組は `not-run`（`unexpected-output`）。読めない wasm は終了コード 2。指定しない既定の経路（`make wasm-size`）の判定と終了コードは変わらない | `grep -n -e REQUIRED_EXPORTS -e require_exports scripts/wasm-size.sh` |
| glue の export の現状 | `wasm/crates/glue/src/lib.rs` の export は `roundtrip_f32` だけ。`--require-exports` を付けると 8 組とも `not-run`（`missing-export`）になる。期待の export の実装は別タスク（TASK-1350・1351・1352・237 のポインタ） | `grep -n wasm_bindgen wasm/crates/glue/src/lib.rs`・テストのケース `exports-only-roundtrip` |
| CI | `deny` ジョブは `make test-wasm-size`（偽のコマンド）を呼ぶ。実物の `make wasm-size` は CLI を入れた `wasm-arm64` ジョブが呼ぶ | `grep -n wasm-size .github/workflows/ci.yml` |

補い: web の出力を Node で読み込んで export の有無を行ごとに出す検査は [wasm32-web-load-check.md](wasm32-web-load-check.md)。

流し方:

- `make wasm-verify` で依存を取得したあと `make wasm-size`。CLI が無ければ終了コード 2 と `error:` が出る
- 生成済みの出力だけを測るなら `scripts/wasm-size.sh --from-dir <dir>`（cargo も CLI も呼ばない）

振る舞いと回帰テスト（`scripts/test-wasm-size.sh`。判定は終了コード + 出力の部分一致）の対応:

| 振る舞い | テストのケース |
| -------- | -------------- |
| 8 組とも小さければ終了コード 0。`gzip_bytes` が Python で数えた値と一致 | `all-ok` |
| 合計がちょうど閾値は `ok`、閾値 + 1 は `ng` | `boundary-eq`・`boundary-over` |
| 1 組だけ超えたら終了コード 1 でその組だけ `ng` | `one-ng` |
| 組のディレクトリ・数えるファイルの欠落、空のファイルは `not-run` で終了コード 1 | `missing-dir`・`missing-file`・`empty-file` |
| `.d.ts`・`package.json` は量に入らない | `extra-files` |
| シンボリックリンク・通常でないファイル・組の一覧にない項目は終了コード 2 | `symlink`・`dir-as-file`・`unknown-entry` |
| 誤用（未知の引数・値の欠落・存在しない／ディレクトリでないパス） は終了コード 2 | `unknown-arg`・`from-dir-missing-value`・`no-such-dir`・`from-dir-is-file`・`from-dir-empty`・`positional` |
| CLI 無し・版違い・読めない版・target 無しは終了コード 2 で cargo を呼ばない | `no-bindgen`・`bad-version`・`no-target` |
| 偽のコマンドで 8 組を組み立て、profile・命令の指定が組ごとに正しく渡り、利用者の `RUSTFLAGS` は渡らない | `fake-all`・`fake-flags`・`fake-bindgen-calls` |
| ある設定のビルドが失敗したら、その 2 組が `not-run`（`build-failed`）で終了コード 1 | `fake-build-failed` |
| 内訳（`raw_bytes`・ファイルごとの `file:` の行）が数え方と一致する | `raw-and-file-lines` |
| `--require-exports` で期待の export が全部あれば終了コード 0・`exports=7/7`、他の export が混ざっても可 | `exports-all-present`・`exports-flag-after` |
| export が欠ける・関数でない・export セクションが無い組は `not-run`（`missing-export`）で終了コード 1。既定の経路は export を見ない | `exports-one-missing`・`exports-only-roundtrip`・`exports-not-function`・`exports-no-section`・`exports-ignored-by-default` |
| 読めない wasm（magic・版・長さ・LEB128・UTF-8・セクションの余り）は終了コード 2 で、入力の値を出さない | `wasm-unparseable(*)` |
| 余計な項目のある組は `not-run`（`unexpected-output`）。`.d.ts`・`package.json` は余計に数えない。既定の経路は従来どおり無視する | `unexpected-output`・`unexpected-output-default-ignored`・`dts-still-ignored`・`exports-symlink-entry` |
| `--require-exports` の誤用（値付き・2 回指定）は終了コード 2 | `require-exports-with-value`・`require-exports-twice` |
| 偽のコマンドの経路でも `--require-exports` が働く | `fake-require-exports-ok`・`fake-require-exports-missing`・`fake-default-no-export-check` |
| `file:` の行の `sha256=` が数えたバイト列のハッシュと一致し、`not-run` の組には出ない。`--from-dir` では `tools:` を出さない | `file-sha256`・`file-sha256-count`・`not-run-no-sha256`・`not-run-file-lines` |
| ビルドする経路で `tools:` の行が 1 行だけ出る。`rustc -V` が読めなければ終了コード 2 で cargo を呼ばない | `fake-tools-line`・`fake-tools-line-count`・`rustc-bad-version(*)` |
| 出力に一時ディレクトリの絶対パスが出ない | 全ケース |

## 量の測定の記録（TASK-247 の 3/4）

（注: 2026-11-30 に `wasm-macos`〔macos-latest〕は `wasm-arm64`〔ubuntu-24.04-arm〕に置き換えた。以下の記録の `wasm-macos`・check 名 `wasm32 build + size + node (macos-latest)` は当時のジョブ名）

3/4（#3968）で記録した。本リポで観測できる事実だけを書く（ポインタ: `docs/spec/05-tasks.md` の TASK-247。関連: TASK-28）。
量の測定の記録の実物（組ごと・ファイルごとの値）は本リポに置かない。記録の正は private spec 側の記録に従う（ポインタのみ）。

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 測った run | main の push の CI の run `39114444117`（head `59d03fa9ffb7584aaa63ebe21ce0d2b8a131a882`）。ジョブ `wasm32 build + size + node (macos-latest)` の step `make wasm-size` の conclusion は success | `gh run view 39114444117 -R Fandhe-AI/fandhe-silicon --json headSha,status,conclusion` |
| 締めの行 | ログの `record:` の行をそのまま写す: `record: combos=8 ok=8 ng=0 not_run=0 limit=60000` | 下の「記録の取り方」 |
| 素性の行 | ログに `tools:` の行が 1 行、`file:` の行が 20 行あり、`file:` の行はすべて `sha256=` を持つ（値は写さない） | 同上 |
| 測った成果物の位置づけ | glue の export が `roundtrip_f32` だけの時点の成果物。期待の export（`REQUIRED_EXPORTS`）を持つ成果物の量ではない。`--require-exports` を付けると 8 組とも `not-run`（`missing-export`）になる | テストのケース `exports-only-roundtrip` |
| 閾値との関係 | 上の成果物は期待の export を持たないため、閾値以内であることは期待の export を持つ成果物については何も示さない | 同上 |
| `docs/spec` の gitlink | `86641485a76d52552027eada422e38a5a9ca411d`（確かめた base は `59d03fa`） | main の `docs/spec` の tree 項目（`ls-tree`） |

### 記録の取り方

- 完了した run を選ぶ: `gh run list -R Fandhe-AI/fandhe-silicon --branch main --workflow ci.yml`
- ログから行を取る: `gh run view <run> -R Fandhe-AI/fandhe-silicon --log` を `grep -E '(size|file|tools|record):'` に通す。各行の先頭にジョブ名・step 名・時刻が付くので、`sed` で落としてから読む（ビルドする経路の `tools:` の行が無い run は 2/4 より前の版なので使わない）
- 手元で取る: `make wasm-verify` の後に `make wasm-size`（wasm-bindgen の CLI `0.2.128` が要る）。期待の export が入った後は `scripts/wasm-size.sh --require-exports`

### 再実行の契機

- `wasm/`・`scripts/wasm-size.sh`・`scripts/test-wasm-size.sh` を変えたとき
- glue に export を足したとき（TASK-1350・1351・1352・237 のポインタ）
- CI の `wasm-arm64` ジョブの手順・道具の版を変えたとき
- `docs/spec` の gitlink を進めたとき

## 完了の条件の確かめ（TASK-247 の 4/4）

4/4（#3969）で記録した。本リポで観測できる事実だけを書く（ポインタ: `docs/spec/05-tasks.md` の TASK-247。関連: T-12・TASK-28）。
結果は GPU の実機なしで、末尾の base で実行した値。件数は実測。

| 成果物 | 本書の節・スクリプト |
| ------ | -------------------- |
| 測定の手順のスクリプト（gzip の `mtime=0` を含む） | 本書の「glue 込みの量の測定」の節・`scripts/wasm-size.sh`・`scripts/test-wasm-size.sh`（1/4・2/4） |
| 量の測定の記録（8 組） | 本書の「量の測定の記録（TASK-247 の 3/4）」の節（記録の実物は本リポに置かない。private spec 側の記録に従う。ポインタのみ） |

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| A1 | 量の測定の回帰テスト | `make test-wasm-size` | 終了コード 0・`82 passed, 0 failed` |
| A2 | 8 組の宣言 | `grep -n -e '^PROFILES' -e '^ISAS' -e '^TARGETS' scripts/wasm-size.sh` | profile 2（`release`・`wasm-size`）× 命令 2（`scalar`・`simd128`）× 出力先 2（`web`・`bundler`） |
| A3 | gzip の条件 | `grep -n 'compresslevel=9, mtime=0' scripts/wasm-size.sh` | 1 か所 |
| A4 | 閾値の宣言 | `grep -n 'LIMIT_BYTES =' scripts/wasm-size.sh` | 1 か所・`60000` |
| A5 | 期待の export の宣言と確かめの口 | `grep -n -A3 '^REQUIRED_EXPORTS' scripts/wasm-size.sh`・`grep -n 'require-exports' scripts/wasm-size.sh` | `REQUIRED_EXPORTS` は 7 名・`--require-exports` あり |
| A6 | glue の export の現状 | `grep -n wasm_bindgen wasm/crates/glue/src/lib.rs`・テストのケース `exports-only-roundtrip` | 宣言は `roundtrip_f32` だけ。`--require-exports` を付けると 8 組とも `not-run`（`missing-export`） |
| A7 | main の CI の実物の測定 | main の push run `39115426926`（head `d7f6ffc4ae2b1034b8dad01de00d0272203c0f61`）の `wasm32 build + size + node (macos-latest)` ジョブ。`gh run view 39115426926 -R Fandhe-AI/fandhe-silicon --log` の行の件数 | step `make wasm-size` は success。`record: combos=8 ok=8 ng=0 not_run=0 limit=60000`・`tools:` の行 1 行・`file:` の行 20 行（20 行とも `sha256=` を持つ） |
| A8 | main の CI の `deny` ジョブ | 同じ run の `make deny (cargo-deny)` ジョブの step | `make test-wasm-size`・`make wasm-verify`・`make deps-check` とも conclusion は success |
| D | 品質ゲート | `make check`・`make verify`・`make deny`・`make deps-check`・`make wasm-verify` | すべて終了コード 0 |

実物の `make wasm-size` は wasm-bindgen の CLI `0.2.128` が要るため手元の表に含めず、A7 の CI のジョブで確かめた。
測った成果物は glue の export が `roundtrip_f32` だけの時点のもの（「量の測定の記録（TASK-247 の 3/4）」の「測った成果物の位置づけ」「閾値との関係」の行を参照）。期待の export を持つ成果物の測り直しは、export を足すタスクの範囲（TASK-1350・1351・1352・237 のポインタ）。

完了の条件の正は private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-247）。

### 再実行の契機

- `scripts/wasm-size.sh`・`scripts/test-wasm-size.sh`・`wasm/` を変えたとき
- glue に export を足したとき（TASK-1350・1351・1352・237 のポインタ）
- CI の `wasm-arm64` ジョブ・`deny` ジョブの手順、道具の版を変えたとき
- `docs/spec` の gitlink を進めたとき

確かめた base は `b5b5a54`、`docs/spec` の gitlink は `8664148`。

## `make wasm-size` の export の確かめ（TASK-247 の 5/6）

親 Issue の 5/6（#8153）で `make wasm-size` の呼び方を変えた。ポインタ: `docs/spec/05-tasks.md` の TASK-247。

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| recipe | `make wasm-size` は `scripts/wasm-size.sh --require-exports` を呼ぶ | `make -n wasm-size` |
| 確かめる名前 | `REQUIRED_EXPORTS` の 7 名（宣言は 1 か所。引数・環境変数で変える口は無い） | `grep -n -A3 '^REQUIRED_EXPORTS' scripts/wasm-size.sh` |
| 足りないときの動き | 期待の export が欠けた組は `not-run`（`missing-export`）、数えない余分の項目がある組は `not-run`（`unexpected-output`）で終了コード 1 | 回帰テストのケース `fake-require-exports-ok`・`fake-require-exports-missing`・`exports-one-missing`・`unexpected-output` |
| 既定の経路 | `scripts/wasm-size.sh` を引数なしで直に呼ぶと export を見ない（判定・終了コードは従来どおり） | ケース `exports-ignored-by-default`・`fake-default-no-export-check` |
| CI | `wasm-macos` ジョブの step `make wasm-size` がこの形で流れる。`ci.yml` は変えていない | `grep -n 'make wasm-size' .github/workflows/ci.yml` |

「glue 込みの量の測定」の表の「export の確かめ」の行の「直接実行のみ・make ターゲットは無い」と、「記録の取り方」の手元で取る行の `scripts/wasm-size.sh --require-exports` は、今は `make wasm-size` がこの形で呼ぶ。

## 量の測り直しの記録と完了の条件の確かめ（TASK-247 の 6/6）

親 Issue の 6/6（#8154）で、`make wasm-size` を `--require-exports` 付きで流した main の push の CI の実物の測定を記録した。ポインタ: `docs/spec/05-tasks.md` の TASK-247。

### 記録

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 測った run | run `42567143990`（event push）。head は `3317209690b30bfa34bb78a1e837f566536d3d95`。ジョブ `wasm32 build + size + node (macos-latest)` は success、その step `make wasm-size` も success | `gh run view 42567143990 -R Fandhe-AI/fandhe-silicon --json headSha,jobs` |
| 締めの行 | `record: combos=8 ok=8 ng=0 not_run=0 limit=60000` | ジョブのログを `grep 'record: combos='` |
| 素性の行 | `tools:` の行 1 行、`file:` の行 20 行（`file:` の行はすべて `sha256=` を持つ）。値は本リポに置かない | ジョブのログを `grep -E '(tools: \|file: )'` して件数を数える |
| 測った成果物 | `size:` の行 8 行。8 組とも `label=ok`・`exports=7/7` | ジョブのログを `grep 'size: combo='` |
| glue の `pub fn` | `REQUIRED_EXPORTS` の 7 名（`gemm_scalar`・`gemm_simd`・`topk_scalar`・`topk_simd`・`elementwise_scalar`・`elementwise_simd`・`detect_isa_bits`）と `roundtrip_f32` の 8 本 | `grep -n 'pub fn' wasm/crates/glue/src/lib.rs` |
| `docs/spec` の gitlink | `050073a33856cff4559718a8e760289ec3d5a65e` | `git ls-tree 3317209690b30bfa34bb78a1e837f566536d3d95 docs/spec` |

### 8 組の `size:` の行

| 組 | 出力先 | label | exports | files |
| -- | ------ | ----- | ------- | ----- |
| `release-scalar` | `web` | `ok` | `7/7` | 2 |
| `release-scalar` | `bundler` | `ok` | `7/7` | 3 |
| `release-simd128` | `web` | `ok` | `7/7` | 2 |
| `release-simd128` | `bundler` | `ok` | `7/7` | 3 |
| `wasm-size-scalar` | `web` | `ok` | `7/7` | 2 |
| `wasm-size-scalar` | `bundler` | `ok` | `7/7` | 3 |
| `wasm-size-simd128` | `web` | `ok` | `7/7` | 2 |
| `wasm-size-simd128` | `bundler` | `ok` | `7/7` | 3 |

組ごと・ファイルごとの値は本リポに置かない。記録の正は private spec 側の記録に従う（ポインタのみ）。

### 確かめ

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| A1 | 量の測定の回帰テスト | `make test-wasm-size` | 終了コード 0。最終行 `test-wasm-size: 82 passed, 0 failed` |
| A2 | `make wasm-size` の呼び方 | `make -n wasm-size` | `scripts/wasm-size.sh --require-exports`（1 行） |
| A3 | 期待の export の宣言と glue | `grep -n -A3 '^REQUIRED_EXPORTS' scripts/wasm-size.sh`・`grep -n 'pub fn' wasm/crates/glue/src/lib.rs` | `REQUIRED_EXPORTS` は 7 名。glue の `pub fn` は 8 本（7 名と `roundtrip_f32`） |
| A4 | main の CI の実物の測定 | run `42567143990` のジョブ `wasm32 build + size + node (macos-latest)` | step `make wasm-size` は success。`record: combos=8 ok=8 ng=0 not_run=0 limit=60000`。`exports=7/7` の `size:` の行 8 行。`tools:` の行 1 行・`file:` の行 20 行 |
| A5 | 同じ run の `deny` のジョブ | `gh run view 42567143990 -R Fandhe-AI/fandhe-silicon --json jobs` | step `make test-wasm-size`・`make wasm-verify`・`make deps-check` はすべて success |
| D | 品質ゲート | `make check`・`make verify`・`make deny`・`make deps-check`・`make build-profiles` | すべて終了コード 0 |

時点のコミットは base `3317209`、`docs/spec` の gitlink は `050073a`。
完了の条件の正は private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-247）。
