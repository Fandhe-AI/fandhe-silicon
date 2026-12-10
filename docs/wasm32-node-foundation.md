# wasm32 のビルドと Node での照合の土台（TASK-22）の所在と本リポの現状

TASK-22（親 Issue #368）の記録の所在と、本リポのコードで確かめられる現状を案内する。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

- 記録の正は private spec 側にある（ポインタ: `docs/spec/05-tasks.md` の TASK-22）。本リポには内容・理由・経緯を置かない
- 前提のタスク（ポインタのみ）と、対応する本リポの物

| 前提 | 本リポの物 |
| ---- | ---------- |
| TASK-4 | ルート `Cargo.toml` の `members`・`exclude` と [workspace-boundary](workspace-boundary.md) |
| TASK-5 | `crates/contract/Cargo.toml` の `[features]`、`crates/contract/src/lib.rs` の `cfg`、`scripts/build-profiles.sh` |
| TASK-112 | [ci-device-free-jobs](ci-device-free-jobs.md)、`scripts/ci-frame-check.sh` |

- `docs/spec` は submodule（`update = none`）。指している版は `git ls-tree origin/main docs/spec` で確かめる

## 本リポの現状

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| wasm32 の target | `rust-toolchain.toml` の `targets` は `wasm32-unknown-unknown` | `grep -n targets rust-toolchain.toml` |
| wasm32 の check | `scripts/build-profiles.sh` の `WASM_SETS` は 4 組。`fandhe-silicon-contract` を `cargo check --target wasm32-unknown-unknown --no-default-features` で確かめるだけ（build・link・test はしない）。target が無ければ skip せず失敗する | `grep -n -e WASM_SETS -e 'cargo check' -e 'not installed' scripts/build-profiles.sh` |
| wasm32 の check の呼び出し元 | `make build-profiles`、CI の `verify` ジョブ | `grep -n build-profiles Makefile .github/workflows/ci.yml` |
| wasm32 での背後実装 | Vulkan・CUDA のモジュールは `not(target_arch = "wasm32")` で外れる。Metal は feature のみでゲートされる | `grep -n wasm32 crates/contract/src/lib.rs` |
| CPU 部分 | `cpu-isa`・`cpu-ops` の feature は `crates/contract/Cargo.toml` にあり `default` に入る。`cpu-ops` は `cpu_ops` を公開している（[cpu-ops](cpu-ops.md)）。`crates/contract/src` は `lib.rs`・`cpu_ops` と `backend_*` | `ls crates/contract/src`、`grep -n -B1 'pub mod' crates/contract/src/lib.rs` |
| cdylib | `crate-type` を持つ manifest は `wasm/crates/glue/Cargo.toml`（`["cdylib"]`）と製品の `crates/wasm-abi/Cargo.toml`（`["cdylib", "lib"]`。[wasm32-build](wasm32-build.md)）の 2 つ | `git grep -n crate-type -- '*.toml'` |
| 製品の workspace | `members` は 5 crate、`exclude` は `baseline-wgpu`・`measure`・`wasm` | `grep -n -e members -e exclude Cargo.toml` |
| 別 workspace の先例 | `measure/`・`baseline-wgpu/`・`wasm/` は自身の `Cargo.toml`・`Cargo.lock`・`deps-approved.toml` を持つ（`baseline-wgpu/` は自身の `deny.toml` も持つ） | `ls measure baseline-wgpu wasm`、[measurement-tool](measurement-tool.md)・[baseline-wgpu](baseline-wgpu.md) |
| path の検査 | `scripts/deny.sh` の `ALLOWED_ROOT` は `crates/`（製品の workspace の path が外を指さないことの検査） | `grep -n ALLOWED_ROOT scripts/deny.sh` |
| 別 workspace の依存の検査 | `scripts/deny.sh` が `measure/`・`baseline-wgpu/`・`wasm/` に cargo-deny をかけ、`baseline-wgpu/`・`wasm/` の deps-check も呼ぶ。`measure/` と `wasm/` の deps-check は、それぞれ `scripts/measure-verify.sh`・`scripts/wasm-verify.sh` も呼ぶ | `grep -n -e 'cargo deny' -e deps-check scripts/deny.sh scripts/measure-verify.sh scripts/wasm-verify.sh` |
| deps-check の対象 | `scripts/deps-check.sh` は manifest のパスを引数で受け、その workspace ルート直下の `deps-approved.toml` と突き合わせる。`--allow-path-root <dir>` を付けたときだけ、`<dir>` 配下への path 依存を免除する（`wasm/` の検査だけが `crates/` を渡す） | `sed -n 1,20p scripts/deps-check.sh` |
| deps-approved.toml の件数 | ルート 4 件（`crates/contract` の macOS 向け。`wasm/` の crate を `used_by` に持つ記録は無い）・`measure/` 0 件・`baseline-wgpu/` 1 件・`wasm/` 1 件 | `grep -c '^\[\[approval\]\]' deps-approved.toml measure/deps-approved.toml baseline-wgpu/deps-approved.toml wasm/deps-approved.toml` |
| CI のジョブ | `check`・`test-hooks`・`test-hooks-macos`・`verify`・`deny`・`wasm-arm64`・`verify-macos`・`pr-title`・`ci-complete` | `grep -n -E '^  [a-z-]+:$' .github/workflows/ci.yml` |
| CI の runner | `runs-on` は `ubuntu-latest`（軽量の job の `check`・`pr-title`・`ci-complete` は `gha-light-public`）と `wasm-arm64`（`ubuntu-24.04-arm`。Linux arm64）、`test-hooks-macos`・`verify-macos`（`macos-latest`）。`ci-frame-check.sh` の許可ラベルは `ubuntu-latest`・`macos-latest`・`ubuntu-24.04-arm`（加えて軽量の job 3 つの単独の `gha-light-public`） | `grep -n runs-on .github/workflows/ci.yml`、`grep -n ALLOWED_LABELS scripts/ci-frame-check.sh` |
| CI の Node | `wasm-arm64` ジョブが版固定・SHA256 検証済みの Node と wasm-bindgen の CLI を入れ、`make wasm-verify`・`make wasm-size`・`make wasm-node-check` を実物で流す。`deny` ジョブの `make test-wasm-size`・`make test-wasm-node-check` は偽のコマンドで流れる。`make build-profiles` は wasm32 の check（`verify` ジョブ） | `grep -n -i -e node -e wasm .github/workflows/ci.yml` |

補い: glue（`wasm/crates/glue`）は `cpu_ops` を呼ばず、契約の crate をリンクに入れるだけ。

## 別 workspace `wasm/` の所在と検査の入口

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 構成 | `wasm/Cargo.toml`（workspace）・`wasm/crates/glue/`（package `wasm-glue`。`crate-type = ["cdylib"]`）・`wasm/Cargo.lock`・`wasm/deps-approved.toml` | `ls wasm wasm/crates/glue` |
| 依存の向き | `wasm-glue` が `crates/contract` に path で依存し、試験用（dev-dependencies）に `crates/core` にも path で依存する。製品の crate は `wasm/` を参照しない（参照すると `make deny` の path の検査が落ちる） | `grep -n path wasm/crates/glue/Cargo.toml`（`contract` と、dev-dependencies の `core`） |
| 製品側の feature | `contract-core`・`cpu-isa`・`cpu-ops` だけを明示する（`default-features = false`）。Vulkan・CUDA は入れない | `grep -n features wasm/crates/glue/Cargo.toml` |
| 外部依存 | `wasm-bindgen = "=0.2.128"` を wasm32 の target 向けにだけ宣言する。承認の記録は `wasm/deps-approved.toml`（`approval_ref` は #368）。製品の 4 crate には無い | `grep -n -B1 wasm-bindgen wasm/crates/glue/Cargo.toml`、`make deps-check` |
| 推移的依存 | wasm32 の依存グラフにある外部の crate は 12 件（`bumpalo`・`cfg-if`・`once_cell`・`proc-macro2`・`quote`・`rustversion`・`syn`・`unicode-ident`・`wasm-bindgen` 本体と `-macro`・`-macro-support`・`-shared`）。ライセンスは `MIT OR Apache-2.0`（`unicode-ident` は加えて `Unicode-3.0`）。wgpu 系・naga は含まない | `cargo tree --manifest-path wasm/Cargo.toml --locked --target wasm32-unknown-unknown --prefix none -e normal,build`、`make deny` |
| export | `roundtrip_f32(&[f32]) -> Vec<f32>` の 1 つ。入力をビット列のまま写して返す。wasm32 のときだけ wasm-bindgen の export になる。手で書く unsafe は無い（workspace の lints は `unsafe_code = "forbid"`） | `grep -n -e roundtrip_f32 -e wasm_bindgen wasm/crates/glue/src/lib.rs` |
| 対応するテスト | `wasm/crates/glue/src/lib.rs` の単体テスト 3 件（空・有限値・非有限値と `-0.0`。ホストで流れる） | `cargo test --manifest-path wasm/Cargo.toml --workspace --locked` |
| 量の測定の profile | `wasm/Cargo.toml` の `[profile.wasm-size]`（`release` を継承。`opt-level = "z"`・`lto = true`・`codegen-units = 1`） | `grep -n -A5 'profile.wasm-size' wasm/Cargo.toml` |
| 検査の入口 | `make wasm-verify`（`scripts/wasm-verify.sh`）。順に fmt --check、clippy（ホスト・wasm32）、test、wasm32 の build と `.wasm` の存在確認、`crates/core` と `crates/contract` の試験の wasm32 型検査、deps-check（`--allow-path-root crates`）。target 未導入は失敗する | `sed -n 1,60p scripts/wasm-verify.sh` |
| make deny での監査 | `scripts/deny.sh` が `wasm/` にルートの `deny.toml` をそのまま当て（wgpu 系・naga の禁止は残る）、deps-check も呼ぶ | `grep -n 'wasm/' scripts/deny.sh` |
| CI | `deny` ジョブが `make wasm-verify` を呼ぶ。ジョブ・check 名は増えない | `grep -n -B1 -A2 wasm-verify .github/workflows/ci.yml` |

補い: 上の表の「検査の入口」の行は記録した時点の段の並びで、書き換えていない。いまの `scripts/wasm-verify.sh` の段は次の順（`log` の行）。

| 順 | 段 |
| -- | -- |
| 1 | `cargo fmt --all --check (wasm/)` |
| 2 | `cargo clippy (wasm/, host) -D warnings` |
| 3 | `cargo clippy (wasm/, wasm32-unknown-unknown) -D warnings` |
| 4 | `cargo check (crates/core tests, wasm32-unknown-unknown, default features)` |
| 5 | `cargo check (crates/core tests, wasm32-unknown-unknown, all features)` |
| 6 | `cargo check (crates/contract tests, wasm32-unknown-unknown, default features)` |
| 7 | `cargo clippy (crates/contract tests, wasm32-unknown-unknown, simd128) -D warnings` |
| 8 | `wasm-compile-probe-check (wasm32 compile probes)` |
| 9 | `cargo test (wasm/, host)` |
| 10 | `cargo build (wasm/, wasm32-unknown-unknown, profile wasm-size)` |
| 11 | `artifact: wasm_glue.wasm exists and is not empty` |
| 12 | `deps-check (wasm/)` |

確かめ方: `grep -n 'log "' scripts/wasm-verify.sh`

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

## Node での照合の土台

glue を Node で読み込み、最小の export を呼んで結果をネイティブの参照と照合し、行ごとに `match`・`mismatch`・`not-run` を出す枠。照合の中身（再現する行）はここに入れない。`crates/core` の `test_frame`（記録の部品・集計）や `parity`（許容誤差のある比べ方）とは役割を重ねない（比べるのはビット列の完全一致だけ）。

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 入口 | `make wasm-node-check`（`scripts/wasm-node-check.sh [--wasm <path>] [--cases <path>] [--record-dir <dir> --record-combination <name>]`）。前提の確認、`.wasm` のビルド（`--wasm` なら cargo を呼ばない）、`wasm-bindgen --target nodejs` で glue を一時ディレクトリへ生成、Node の実行、判定の順。実物の実行で、CI は `wasm-arm64` ジョブが呼ぶ | `sed -n 1,20p scripts/wasm-node-check.sh` |
| 記録の書き出し | `--record-dir` と `--record-combination` を組で渡したときだけ、行の結果を試験の枠の記録の部品（`<行の id>.<組み合わせ>.json`）として `<dir>` へ書く。既定は無く、片方だけは誤用（終了コード 2）。書き出し先は既存のディレクトリ（絶対パス・`..` 無し・シンボリックリンクでない）で、`.wasm` のビルドより前に検査する。新しいファイルだけを作り（上書きしない・同名のリンクを辿らない）、失敗したらこの実行で作ったものを消して終了コード 2。選ばなければ標準出力と終了コードは変わらない。形と比較の説明は [rerun-frame](rerun-frame.md) | `bash scripts/test-wasm-node-check.sh`（項目 28〜36） |
| Node のスクリプト | `wasm/node/run-glue.cjs`。glue を呼んで f32 のビット列（8 桁の 16 進）を書き出すだけで、判定は持たない。`require` は `node:` の組み込みと引数の glue だけ。呼べる export は許可表の `roundtrip_f32` だけ。`package.json`・npm パッケージは無い | `grep -n require wasm/node/run-glue.cjs` |
| 入力 | `wasm/node/cases.json`。`roundtrip_f32` の 3 行（空・有限値と `-0.0`・非有限値）。参照は `wasm/crates/glue/src/lib.rs` の単体テストが固定する振る舞いと同じ値。各行は参照の出どころの欄 `reference_source` が必須で、値は `fixed`・`native-neon` の 2 つだけ（欠け・未知の値は入力の不正）。同梱の 3 行はどれも `fixed`。`reference` が無い・`null` の行は照合の相手が無い行 | `cat wasm/node/cases.json` |
| 前提の版 | Node は `scripts/wasm-node-check.sh` 先頭の定数 `v24.13.0` と完全一致。wasm-bindgen の CLI は `wasm/crates/glue/Cargo.toml` の版と `wasm-bindgen --version` の完全一致（宣言点を増やさない）。無い・版違いは終了コード 2。版の宣言は `ci.yml` の `env`（導入用）とスクリプト側（`NODE_EXPECTED` など）の二つ。一致は `wasm-arm64` ジョブの中で二重に確かめる（導入した物と `env` を比べ、各 make が自分の定数と比べる）ので、ずれれば終了コード 2 で失敗する | `grep -n NODE_EXPECTED scripts/wasm-node-check.sh` |
| 判定 | 参照があり長さも全要素のビット列も一致なら `match`、違えば（Node 側の呼び出しの失敗を含む）`mismatch`、出どころがこの環境で参照を作れないもの（今は `native-neon` の全行。参照の値があっても比べない）は `not-run (reference-unavailable)`、作れる出どころで参照が無ければ `not-run (reference-missing)`（どちらも一致扱いにしない。出どころを先に見る）。標準出力は `row: <id> <状態>`（`not-run` は括弧で理由）と `summary: rows=N match=N mismatch=N not-run=N` | `bash scripts/test-wasm-node-check.sh`（項目 5〜11） |
| 終了コード | 0 は 1 行以上あり全行 `match` のときだけ。1 は `mismatch`・`not-run`・行が 0 件。2 は誤用・前提の不足・版違い・入力や結果の不正（未知の id・重複・欠け・形の不正）・Node の実行の失敗 | 同上 |
| 入力の扱い | 入力の値はシェルに展開しない（`python3 -I` の固定のコードにパスだけを引数で渡す）。`id` は `[a-z0-9-]` の文字種、ビット列は 8 桁の小文字 16 進、`export` は許可表のみ。生成物は一時ディレクトリだけに出して終了時に消す | `bash scripts/test-wasm-node-check.sh`（項目 14・17） |
| 回帰テスト | `make test-wasm-node-check`（`scripts/test-wasm-node-check.sh`）。偽の node・wasm-bindgen・cargo と合成の結果で判定の全経路を確かめる。`run-glue.cjs` は本物の node で偽の glue を読ませて確かめる。CI の `deny` ジョブが呼ぶ | `make test-wasm-node-check` |

### 振る舞いとテストの対応

| 振る舞い | 回帰テストの項目 |
| -------- | ---------------- |
| node が無い・版違い（前方一致や rc 付きを含む）は失敗で、Node の本体を起動しない | 1・2 |
| wasm-bindgen が無い・版違いは失敗 | 3・4 |
| 全行一致で 0 | 5・22 |
| ビット列が 1 つでも違えば `mismatch`（`-0.0` と `+0.0`、NaN のペイロード違い、長さ違い、Node 側のエラーを含む） | 6〜8・11 |
| 参照の無い行は `not-run (reference-missing)` で、成功にしない | 9・26 |
| 出どころの欄の欠け・未知の値は 2 で、Node の本体を起動しない | 25 |
| 作れない出どころ（`native-neon`）の行は参照の値があっても `not-run (reference-unavailable)`。出どころが先 | 26 |
| 出どころ・理由・ラベルの綴りが core のソースに在る | 27 |
| 記録の部品の書き出し（名前・中身・`record-summary.sh` の通過・7 つの組み合わせ） | 28・29 |
| 書き出しを選ばないときの出力と終了コードは不変 | 30 |
| 書いた部品を `rerun-compare.sh` にかけると、同じなら差なし、変われば分類が出る | 31 |
| 書き出しの誤用・不正な書き出し先は 2 で、Node の本体を起動しない | 32・33 |
| 上書きしない・リンクを辿らない・失敗したら作ったものを消す・失敗時は何も書かない | 34・35 |
| `mismatch` の詳細を部品に入れない | 36 |
| 行が 0 件は成功にしない | 10 |
| Node の失敗・結果の欠け・不正・未知の id・重複は 2 | 12・13 |
| 入力の不正・誤用・存在しない `.wasm`・glue が生成されない場合は 2 | 14〜16 |
| 入力の値をシェルに展開しない | 17 |
| Node と CLI に渡す引数の形・既定の経路の cargo の呼び方 | 18・19・`cargo` で始まる項目 |
| 版の宣言点が増えていない | 20 |
| npm パッケージが無く、`require` が組み込みと glue だけ | 21 |
| `run-glue.cjs` がビット列（NaN・`-0.0`・±Inf）を保ち、許可表外の export を拒否する | 23 |

## arm64 のジョブ（TASK-22 の 5/6）

`ci.yml` の `wasm-arm64`（check 名 `wasm32 build + size + node (ubuntu-24.04-arm)`。GitHub ホステッドの `ubuntu-24.04-arm`）。中身は make ターゲットを呼ぶだけで、CI 独自の判定は持たない。

| 項目 | 現状 | 確かめ方 |
| ---- | ---- | -------- |
| 流れる物 | `make wasm-verify`、`make wasm-size`、`make wasm-node-check` の順（先頭が依存を取得し、後の 2 つは `--offline` で動く） | `grep -n -A60 '^  wasm-arm64:' .github/workflows/ci.yml` |
| 道具の入れ方 | Node と wasm-bindgen の CLI を、版固定のうえ SHA256 を確かめてから入れる。版と SHA256 は `ci.yml` 先頭の `env`。入れたあとに版が宣言と一致しなければ失敗する。aarch64 でなければ失敗する | `grep -n -E 'NODE_|WASM_BINDGEN_CLI_' .github/workflows/ci.yml` |
| 作りの制約 | キャッシュを使わない。`continue-on-error` も `\|\| true` も無い。`permissions` は `contents: read`、checkout は `persist-credentials: false` | `grep -n -E 'continue-on-error|cache' .github/workflows/ci.yml`（0 件） |
| 集約 | `ci-complete` の `needs` に入っている。ruleset の required status checks にも登録している（check 名 `wasm32 build + size + node (ubuntu-24.04-arm)`） | `sed -n '/^  ci-complete:/,$p' .github/workflows/ci.yml` |
| 枠の検査 | `make ci-frame-check`・`make test-ci-frame-check` が通る | `make ci-frame-check` |

## 完了の条件の確かめ（6/6）

6/6（#3419）で記録した。本リポで観測できる事実だけを書く（ポインタ: `docs/spec/05-tasks.md` の TASK-22）。
結果は GPU の実機なしで、末尾の base で実行した値。件数は実測。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| A1 | 別 workspace の検査の入口（2/6） | `make wasm-verify` | 終了コード 0・glue の単体テストは `3 passed; 0 failed` |
| A2 | glue 込みの量の測定の回帰テスト（3/6） | `make test-wasm-size` | 終了コード 0・`36 passed, 0 failed` |
| A3 | Node での照合の土台の回帰テスト（4/6） | `make test-wasm-node-check` | 終了コード 0・`passed: 65, failed: 0` |
| A4 | main の CI の `deny` ジョブ | main の CI（`c801677` の push run）の `make deny (cargo-deny)` ジョブの step | `make deny`・`make wasm-verify`・`make deps-check`・`make test-wasm-size`・`make test-wasm-node-check` とも conclusion は success |
| A5 | main の CI の新しいジョブ（5/6） | 同じ run の `wasm32 build + size + node (macos-latest)` ジョブの step | `Install pinned Node and wasm-bindgen CLI`・`make wasm-verify`・`make wasm-size`・`make wasm-node-check` とも conclusion は success |
| D | 品質ゲート | `make check`・`make verify`・`make deny`・`make deps-check`・`make build-profiles`・`make ci-frame-check`・`make test-ci-frame-check` | すべて終了コード 0 |

実物の `make wasm-size`・`make wasm-node-check` は、wasm-bindgen の CLI と版固定の Node が要るため手元の表に含めず、A5 の CI のジョブで確かめた。
照合の中身は TASK-237・247・248・252・994〜997 の範囲で、この表に含めない（ID のポインタのみ）。

完了の条件の正は private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-22）。

### 再実行の契機

- `wasm/`・`scripts/wasm-verify.sh`・`scripts/wasm-size.sh`・`scripts/test-wasm-size.sh`・`scripts/wasm-node-check.sh`・`scripts/test-wasm-node-check.sh`・`wasm/node/` を変えたとき
- CI の `deny` ジョブ・`wasm-arm64` ジョブの手順を変えたとき
- `docs/spec` の gitlink を進めたとき

確かめた base は `c801677`、`docs/spec` の gitlink は `3c83ea3`。

## 本リポでの反映の方針

- spec への進み具合の記録は spec 側の作業で、本リポからは書き換えない（private spec 側の記録に従う。ポインタのみ）
- 本書は現状の事実だけを置く。形の具体は、受け持つ段のコードと公開テストの PR で入れ、その PR で本書に節を足す
- 製品の workspace の外に置く物は [workspace-boundary](workspace-boundary.md)・[poc-carry-over](../.claude/rules/poc-carry-over.md)、依存は [dependency-policy](../.claude/rules/dependency-policy.md)、CI に足す扱いは [ci-device-free-jobs](ci-device-free-jobs.md)・[github-actions](../.claude/rules/github-actions.md) に従う

## 関連

- [spec-confidentiality](../.claude/rules/spec-confidentiality.md)・[implementation-scope](implementation-scope.md)・[ci-job-split](ci-job-split.md)・[test-frame](test-frame.md)

## 今の値の補い（base 801a89d）

上の節の表と文は記録時点の値で、書き換えていない。今の値は次のとおり（実行環境は GPU なしの Linux。wasm-bindgen の CLI は PATH に無いので `make wasm-size`・`make wasm-node-check` は流していない）。

glue の 7 つの export は TASK-2957 の範囲（量の測定の再測定は TASK-247）。上の節で export の持ち主を TASK-1350・1351・1352・237 のポインタで書いた箇所は、この向きに読み替える。

| 節 | 記録の値 → 今の値 | 測ったコマンド |
| -- | ----------------- | -------------- |
| 別 workspace の表の「export」の行 | `roundtrip_f32` の 1 つ → `roundtrip_f32` に加え `gemm_scalar`・`gemm_simd`・`topk_scalar`・`topk_simd`・`elementwise_scalar`・`elementwise_simd`・`detect_isa_bits` の 7 つ（`wasm_bindgen` の属性は 8 行、`pub fn` は 8 本）。`scripts/wasm-size.sh` の `REQUIRED_EXPORTS` の 7 名と同じ | `grep -c wasm_bindgen wasm/crates/glue/src/lib.rs`、`grep -n 'pub fn' wasm/crates/glue/src/lib.rs`、`grep -n -A3 '^REQUIRED_EXPORTS' scripts/wasm-size.sh` |
| 同・「対応するテスト」の行と完了の条件の確かめ（6/6）の A1 | 単体テスト 3 件、`3 passed; 0 failed` → `15 passed; 0 failed`（`#[test]` は 16 行）。終了コード 0 | `make wasm-verify` |
| 「glue の export の現状」の行（93 行付近）・「測った成果物の位置づけ」「閾値との関係」の行（138・139 行付近）・完了の条件の確かめの A6（172 行付近）・178 行付近の文 | export が `roundtrip_f32` だけ → ソースには `REQUIRED_EXPORTS` の 7 名が揃っている。`--require-exports` を付けた実物の成果物での 8 組の結果は流していない。量の表と A7 の CI の測定は `roundtrip_f32` だけの時点の成果物のまま（測り直しは TASK-247） | 上の `grep`。合成の入力のケース `exports-only-roundtrip` は今も合成の「`roundtrip_f32` だけの成果物」を作って確かめる（`grep -n 'exports-only-roundtrip' scripts/test-wasm-size.sh`） |
| 量の測定の側の確かめの A1（回帰テスト） | `82 passed, 0 failed` → 同じ。終了コード 0 | `make test-wasm-size` |
| 「Node のスクリプト」の行と「入力」の行 | Node から呼べる export は許可表の `roundtrip_f32` だけ、`wasm/node/cases.json` は 3 行 → 同じ（7 つの export は Node の照合の入力に無い） | `grep -n 'roundtrip_f32' wasm/node/run-glue.cjs`、`jq '.rows \| length' wasm/node/cases.json` |
| 完了の条件の確かめ（6/6）の A3 | `passed: 65, failed: 0` → `passed: 141, failed: 0`。終了コード 0 | `make test-wasm-node-check` |

## 今の値の補い（base 5ea11ff）

記録時点の表と既存の節は書き換えない。以下は base `5ea11ff` で観測した今の値（実行環境は GPU なしの Linux。node・wasm-bindgen の CLI は入れていないので `make wasm-node-check` の実物の実行は流していない）。

| 節 | 記録の値 → 今の値 | 測ったコマンド |
| -- | ----------------- | -------------- |
| 「入口」の行 | `scripts/wasm-node-check.sh [--wasm <path>] [--cases <path>] [--record-dir <dir> --record-combination <name>]` → 口に `--wasm-simd128 <path>`・`--output-dir <dir>` が加わり、`--recount <dir>` の単独の形も加わった | `sed -n 6,12p scripts/wasm-node-check.sh` |
| 「Node のスクリプト」の行 | 呼べる export は許可表の `roundtrip_f32` の 1 つ → `roundtrip_f32`（引数 1 つ）・`detect_isa_bits`（引数 0）・`gemm_scalar`・`gemm_simd`（どちらも引数 6 つ）の 4 つ | `grep -n 'call:' wasm/node/run-glue.cjs` |
| 「入力」の行 | `wasm/node/cases.json` は 3 行 → 14 行（`roundtrip_f32` 3・`detect_isa_bits` 2・`gemm_scalar`・`gemm_simd` 9）。`reference_source` の値は `fixed`・`native-neon` の 2 つ → `native-scalar` が加わった 3 つ。同梱の行は `fixed` と `native-scalar` | `jq '.rows \| length' wasm/node/cases.json` |
| 「`roundtrip_f32` と Node の入力」の行（上の「Node のスクリプト」「入力」の今の値の行）の「7 つの export は Node の照合の入力に無い」 | glue の export のうち Node の照合の入力に無いものは `topk_scalar`・`topk_simd`・`elementwise_scalar`・`elementwise_simd` の 4 つ（残りの 4 つは入る） | `grep -n 'pub fn' wasm/crates/glue/src/lib.rs`、`jq -r '.rows[].export' wasm/node/cases.json \| sort -u` |
| 完了の条件の確かめ（6/6）の A3、「`passed: 141, failed: 0`」 | `passed: 141, failed: 0` → `passed: 342, failed: 0`。終了コード 0 | `make test-wasm-node-check` |

## 今の値の補い（base 42731d8）

記録時点の表と既存の節は書き換えない。以下は base `42731d8` で観測した今の値（実行環境は GPU なしの Linux。node・wasm-bindgen の CLI は入れていないので `make wasm-node-check` の実物の実行は流していない）。

| 節 | 記録の値 → 今の値 | 測ったコマンド |
| -- | ----------------- | -------------- |
| 「Node のスクリプト」の行（`:305`）の呼べる export | `roundtrip_f32`・`detect_isa_bits`・`gemm_scalar`・`gemm_simd` の 4 つ → `topk_scalar`・`topk_simd`（kind `topk`）・`elementwise_scalar`・`elementwise_simd`（kind `elementwise`）が加わった 8 つ | `grep -n 'call:' wasm/node/run-glue.cjs` |
| 「入力」の行（`:306`）の `wasm/node/cases.json` | 14 行 → 32 行（`roundtrip_f32` 3・`detect_isa_bits` 2・`gemm_scalar` 6・`gemm_simd` 3・`topk_scalar` 5・`topk_simd` 5・`elementwise_scalar` 4・`elementwise_simd` 4） | `jq '.rows \| length' wasm/node/cases.json`、`jq -r '.rows[].export' wasm/node/cases.json \| sort \| uniq -c` |
| 「入力に無い export」の行（`:307`） | 入力に無い glue の export は 4 つ → 0（glue の 8 つの `pub fn` は全部が入力の行に現れる） | `grep -n 'pub fn' wasm/crates/glue/src/lib.rs`、上の `jq` |
| 回帰テストの最終行（`:308`） | `passed: 342, failed: 0` → `passed: 505, failed: 0` | `make test-wasm-node-check` |

## 今の値の補い（base e416527）

記録時点の表と既存の節は書き換えない。以下は base `e416527` で観測した今の値（実行環境は GPU なしの Linux。node・wasm-bindgen の CLI は入れていないので `make wasm-node-check` の実物の実行は流していない）。

| 節 | 記録の値 → 今の値 | 測ったコマンド |
| -- | ----------------- | -------------- |
| 「Node での照合の土台」の冒頭の文（`:193`）と「判定」の行（`:202`）の比べ方 | 比べるのはビット列の完全一致だけ → `gemm` の `gemm_simd`・`simd128` の行は閾値で語ごとに比べる（`t1:` の行も出す）。ほかの行はビットの完全一致のまま。所在は [wasm32-native-parity](wasm32-native-parity.md) の「Node での照合の閾値の比べ（1/4）」 | `grep -n 't1\|T1' scripts/wasm-node-check.sh` |
| 「入力」の行の `wasm/node/cases.json`（`:317` の今の値の行） | 32 行 → 55 行（`gemm_scalar` 6・`gemm_simd` 6・`topk_scalar` 15・`topk_simd` 15・`roundtrip_f32` 3・`detect_isa_bits` 2・`elementwise_scalar` 4・`elementwise_simd` 4） | `jq '.rows \| length' wasm/node/cases.json`、`jq -r '.rows[].export' wasm/node/cases.json \| sort \| uniq -c` |
| 回帰テストの最終行（`:319` の今の値の行） | `passed: 505, failed: 0` → `passed: 544, failed: 0` | `make test-wasm-node-check` |

## 今の値の補い（base 0f8b01c）

記録時点の表と既存の節は書き換えない。以下は base `0f8b01c` で観測した今の値（実行環境は GPU なしの Linux x86_64。node・wasm-bindgen の CLI は入れていないので `make wasm-node-check` の実物の実行は流していない）。

| 節 | 記録の値 → 今の値 | 測ったコマンド |
| -- | ----------------- | -------------- |
| 「今の値の補い（base e416527）」の比べ方（`:327`） | `gemm` の `gemm_simd`・`simd128` の行だけ閾値で語ごとに比べる → 特殊値の入力の 2 種類（`gemm-special`・`elementwise-special`）の 4 組も閾値で比べ（`t1:` の行を出す）、CPU 参照の欄を持つ種類は CPU 参照とも比べる。所在は [wasm32-native-parity](wasm32-native-parity.md) | `sed -n 28,40p scripts/wasm-node-check.sh` |
| `wasm/node/cases.json`（`:328`） | 55 行 → 123 行（`gemm_scalar` 34・`gemm_simd` 34・`topk_scalar` 17・`topk_simd` 17・`roundtrip_f32` 3・`detect_isa_bits` 2・`elementwise_scalar` 8・`elementwise_simd` 8） | `jq '.rows \| length' wasm/node/cases.json`、`jq -r '.rows[].export' wasm/node/cases.json \| sort \| uniq -c` |
| 回帰テストの最終行（`:329`） | `passed: 544, failed: 0` → `passed: 642, failed: 0` | `make test-wasm-node-check` |

## 今の値の補い（base 2f35b9e）

記録時点の表と既存の節は書き換えない。以下は base `2f35b9e` で観測した今の値（`summary:`・`recount-summary:` の行は main の push の CI の run 42255828793 の `wasm32 build + size + node (macos-latest)` のログ。ほかの値の実行環境は GPU なしの Linux x86_64 で、node・wasm-bindgen の CLI は入れていないので `make wasm-node-check` の実物の実行は流していない）。

| 節 | 記録の値 → 今の値 | 測ったコマンド |
| -- | ----------------- | -------------- |
| 「判定」の行と対応の表（`:202`・`:217`） | `native-neon` の全行が `not-run (reference-unavailable)` → 固定の行の `native-neon` と、manifest のケースに `native_neon_file` が無い生成の行の `native-neon` が `not-run (reference-unavailable)`。鍵があるケースの生成の行は比べる（[wasm32-native-parity](wasm32-native-parity.md) の 2 つの 5/5 の節） | `grep -n 'native_neon_file' scripts/wasm-node-check.sh` |
| `wasm/node/cases.json`（`:338`） | 123 行 → 141 行（`gemm_scalar` 34・`gemm_simd` 37・`topk_scalar` 21・`topk_simd` 21・`roundtrip_f32` 3・`detect_isa_bits` 2・`elementwise_scalar` 10・`elementwise_simd` 13） | `jq '.rows \| length' wasm/node/cases.json`、`jq -r '.rows[].export' wasm/node/cases.json \| sort \| uniq -c` |
| 回帰テストの最終行（`:339`） | `passed: 642, failed: 0` → `passed: 702, failed: 0` | `make test-wasm-node-check` |

## 今の値の補い（base 3e32680）

記録時点の表と既存の節は書き換えない。以下は base `3e32680` で観測した今の値（実行環境は GPU なしの Linux）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 冒頭の表の「deps-approved.toml の件数」の行（`:34`） | ルート 4 件（`crates/contract` の macOS 向け）→ ルート 5 件（macOS 向けの `objc2` 系 4 件と、wasm32 以外向けの `cudarc` 1 件。どれも `crates/contract`）。`wasm/` の crate を `used_by` に持つ記録は無いまま・`measure/` 0 件・`baseline-wgpu/` 1 件・`wasm/` 1 件のまま | `grep -c '^\[\[approval\]\]' deps-approved.toml measure/deps-approved.toml baseline-wgpu/deps-approved.toml wasm/deps-approved.toml`（5・0・1・1）、`grep -c '^used_by = .*wasm' deps-approved.toml`（0 が返る） |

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

## 今の値の補い（base 3c5c6d1）

記録時点の表と既存の節は書き換えない。以下は base `3c5c6d1` に本 PR の変更を当てた今の値。

| 表の行 | 前の値 → 今の値 | 確かめ方 |
| ------ | --------------- | -------- |
| `wasm-macos` ジョブが流す make | `make wasm-verify`・`make wasm-size`・`make wasm-node-check` の 3 つ → 続けて `make wasm-web-load-check` の step があり 4 つ | `grep -n 'run: make wasm-' .github/workflows/ci.yml`（`wasm-macos` ジョブの 4 件の最後が `make wasm-web-load-check`） |

## 今の値の補い（base f38e148）

記録時点の表と既存の節は書き換えない。以下は base `f38e148` に本 PR の変更を当てた今の値。

| 表の行 | 前の値 → 今の値 | 確かめ方 |
| ------ | --------------- | -------- |
| check 21 の npm パッケージのファイルの検査 | pathspec に除外なし → `wasm/node/bundler` を除く（同じ置き場は別の 5 行で照らす） | `grep -n '21 no npm package files' scripts/test-wasm-node-check.sh` |

## 今の値の補い（base b40f25f）

記録時点の表と既存の節は書き換えない。以下は base `b40f25f` に本 PR の変更を当てた今の値。

| 表の行 | 前の値 → 今の値 | 確かめ方 |
| ------ | --------------- | -------- |
| `wasm-arm64` ジョブが流す make | `make wasm-verify`・`make wasm-size`・`make wasm-node-check`・`make wasm-web-load-check` の 4 つ → 続けて `make wasm-bundler-load-check` があり 5 つ | `grep -n 'run: make wasm-\|run: npm ci' .github/workflows/ci.yml` |
| `wasm-arm64` ジョブの npm の step | なし → `make wasm-web-load-check` の後に `npm ci --ignore-scripts --no-audit --no-fund`（`working-directory: wasm/node/bundler`）があり、その次が `make wasm-bundler-load-check` | 同上 |
