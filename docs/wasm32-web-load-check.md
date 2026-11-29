# web の出力の Node での読み込みの検査（TASK-248）の所在と本リポの現状

wasm-bindgen の `--target web` の出力を Node の ESM で読み込み、決まった 7 名の export の有無と
`detect_isa_bits` の戻り値を行で出す検査の所在と、本リポの現状の事実をまとめる。

## 記録の所在

記録の正は private spec 側（`docs/spec/05-tasks.md` の TASK-248。ポインタのみ）。本文は転記しない
（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## web の出力の読み込みの検査

### 読み込みの枠と判定（1/4）

#### 所在

| 物 | 場所 |
| -- | ---- |
| 読み込みと観測（判定なし） | `wasm/node/load-web.mjs` |
| 検査の本体（判定） | `scripts/wasm-web-load-check.sh` |
| 回帰テスト | `scripts/test-wasm-web-load-check.sh` |

本体は `--from-dir <dir>` を付けると生成済みの出力だけを読む（省いた経路は「ビルドの経路（2/4）」）。
node は `v24.13.0` と厳密に一致しなければ、組を読む前に終了コード 2 になる。

#### 組

組の綴りと入力の置き方は `scripts/wasm-size.sh` の `--from-dir` に揃えている（TASK-247 のポインタ）。
読むのは `<dir>/<組>/web/wasm_glue.js` と `wasm_glue_bg.wasm` の 2 名だけで、`--from-dir` 直下の 4 組以外の項目や
`web` 以外の項目は見ない。

| 組 | 入力の置き方 | `detect-isa-bits` の期待の値 |
| -- | ------------ | ---------------------------- |
| `release-scalar` | `<dir>/release-scalar/web/` | 0 |
| `release-simd128` | `<dir>/release-simd128/web/` | 1 |
| `wasm-size-scalar` | `<dir>/wasm-size-scalar/web/` | 0 |
| `wasm-size-simd128` | `<dir>/wasm-size-simd128/web/` | 1 |

#### 11 項目

| 項目 | export | いまの判定の規則 |
| ---- | ------ | ---------------- |
| `gemm-scalar-1`・`gemm-scalar-2` | `gemm_scalar` | export が無ければ `not-run`（`missing-export`）、在っても呼ばず `not-run`（`no-call-rule`） |
| `gemm-simd-1`・`gemm-simd-2` | `gemm_simd` | 同上 |
| `topk-scalar` | `topk_scalar` | 同上 |
| `topk-simd` | `topk_simd` | 同上 |
| `elementwise-scalar-relu`・`elementwise-scalar-add` | `elementwise_scalar` | 同上 |
| `elementwise-simd-relu`・`elementwise-simd-add` | `elementwise_simd` | 同上 |
| `detect-isa-bits` | `detect_isa_bits` | export が無ければ `not-run`（`missing-export`）。在れば引数なしで 1 回呼び、値が組の期待と同じなら `ok`、違えば `ng`、呼び出しが失敗すれば `ng`（`call-failed`） |

`ok` は呼んで確かめた項目にだけ付く。`detect_isa_bits` 以外の 6 名は呼ばない。

#### `load-web.mjs` の結果

結果は 1 行の JSON で、形は次の 3 つだけ。例外の文・パスは書き出さない。

| 形 | 条件 |
| -- | ---- |
| `{"init":"failed"}` | 読み込み・`initSync` の欠け・`initSync` の例外のどれか |
| `{"init":"ok","exports":[...]}` | 初期化でき、`detect_isa_bits` が無い |
| `{"init":"ok","exports":[...,"detect_isa_bits"],"detect_isa_bits":<0〜4294967295 の整数 or "call-failed">}` | 初期化でき、`detect_isa_bits` が在る（戻りが number でなければ `call-failed`） |

引数が 2 つでなければ終了コード 2、それ以外は 0。

#### 行の形

| 行 | 形 |
| -- | -- |
| 組 | `init: combo=<組> target=web result=ok\|ng\|not-run[ reason=<理由>]` |
| 項目 | `item: combo=<組> item=<名前> export=<名前> label=ok\|ng\|not-run[ reason=<理由>][ value=<値>]` |
| 締め | `summary: combos=4 items=44 ok=<n> ng=<n> not-run=<n>` |

| 理由 | 出る場面 |
| ---- | -------- |
| `missing-directory` | 組または `web` のディレクトリが無い |
| `missing-file` | `wasm_glue.js` か `wasm_glue_bg.wasm` が無い |
| `empty-file` | 2 名のどちらかが 0 バイト |
| `init-failed` | `{"init":"failed"}`（組の行は `ng`、11 項目は `not-run`） |
| `missing-export` | 初期化できた組で、項目の export が無い |
| `no-call-rule` | 計算の 10 項目で export が在る |
| `call-failed` | `detect_isa_bits` の呼び出しが失敗した |

#### 終了コード

| コード | 意味 |
| ------ | ---- |
| 0 | 4 組とも `init` が `ok` で 44 項目とも `ok` |
| 1 | `ng` か `not-run` が 1 つ以上（標準エラーに `FAILED:`） |
| 2 | 誤用・前提の不足（node の版違いを含む）・読めない入力（シンボリックリンクなど）・不正な結果（標準エラーに `error:`。このとき `init:`・`item:`・`summary:` は出さない） |

#### glue の export

glue の側の `wasm_bindgen` の付いた関数は、次の確かめのとおり 1 件（`roundtrip_f32`）で、7 名の export は無い。

```text
$ grep -n wasm_bindgen wasm/crates/glue/src/lib.rs
18:#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
```

#### 確かめ方

```text
$ bash scripts/test-wasm-web-load-check.sh
...
test-wasm-web-load-check: 67 passed, 0 failed
```

記録時点のコミットは `d4ed11c`。偽の node による判定の全経路と、本物の node で `load-web.mjs` を偽の glue に直接当てる試験を含む。

補い: マージ時の `c01f972` では 73 passed。`detect_isa_bits` の戻りが 3・2 の場面（下の「戻りの値の場面」）を足した後は 125 passed。

#### 戻りの値の場面

`detect-isa-bits` の判定は、戻りが期待（scalar の組は 0、simd128 の組は 1）と完全に一致することを求める。回帰テストの場面 `3b` は、simd128 の組が 3 または 2 を返す入力と scalar の組が 2 を返す入力で、その行が `label=ng` と `value=<戻り>` になることを確かめる。比べを最下位ビットだけにすると 3 を返す場面が落ちる。

### ビルドの経路（2/4）

`--from-dir` を省くと、`wasm/` の glue を 4 組でビルドし、wasm-bindgen の CLI で `--target web` の出力を一時ディレクトリの
`<組>/web/` に作ってから、1/4 と同じ判定にかける。`--from-dir` の経路の振る舞いは変わらない（cargo も CLI も呼ばない）。

#### 前提

外れたら cargo を呼ぶ前に終了コード 2 になる。CLI の入手は試みない。

| 前提 | 確かめ方 |
| ---- | -------- |
| python3 3.8 以上 | 本体の python3 の版の確認 |
| node `v24.13.0` | `node --version` の厳密一致（`--from-dir` の経路と共通） |
| cargo・rustc・`wasm-bindgen` が PATH にある | 無ければ `required command not found on PATH` |
| `wasm-bindgen --version` が `wasm/crates/glue/Cargo.toml` の版と一致 | 1 行目が `wasm-bindgen <版>` と厳密一致 |
| `wasm32-unknown-unknown` の target | `rustc --print sysroot` の `lib/rustlib/wasm32-unknown-unknown` |
| 依存が手元にある | `cargo metadata --locked --offline` が成功する（取得は `make wasm-verify`） |

#### 組ごとのビルド

成果物は cargo の `target_directory` の下の専用のディレクトリ `glue-web-load` に出す（`wasm-size.sh` の `glue-size` と
製品のビルドとは共有しない）。開始時にこのディレクトリだけを作り直す。`RUSTFLAGS` は子に渡さない。

| 組 | `--profile` | `CARGO_ENCODED_RUSTFLAGS` | wasm-bindgen |
| -- | ----------- | ------------------------- | ------------ |
| `release-scalar` | `release` | 空 | `wasm-bindgen --target web --out-dir <一時>/out/release-scalar/web <wasm>` |
| `release-simd128` | `release` | `-C\x1ftarget-feature=+simd128` | 同上（組の名前だけ違う） |
| `wasm-size-scalar` | `wasm-size` | 空 | 同上 |
| `wasm-size-simd128` | `wasm-size` | `-C\x1ftarget-feature=+simd128` | 同上 |

cargo は共通で `build --manifest-path wasm/Cargo.toml -p wasm-glue --target wasm32-unknown-unknown --locked --offline`。

#### `not-run` の理由（ビルドの経路）

組の `init:` 行と 11 項目の `item:` 行が同じ理由の `not-run` になる（終了コードは 1。2 にはしない）。その組の node は流さない。

| 理由 | 出る場面 |
| ---- | -------- |
| `build-failed` | cargo の失敗、または成果物 `wasm_glue.wasm` が無い |
| `bindgen-failed` | wasm-bindgen の失敗 |

#### 手元で流す方法

`make wasm-verify` の後に `scripts/wasm-web-load-check.sh` を流す（Node v24.13.0 と wasm-bindgen の CLI が要る）。

#### 確かめ方

```text
$ bash scripts/test-wasm-web-load-check.sh
...
test-wasm-web-load-check: 122 passed, 0 failed
```

記録時点のコミットは `6f71964`。偽の cargo・rustc・wasm-bindgen・node によるビルドの経路の場面（組ごとの引数、
`RUSTFLAGS` が渡らないこと、ビルドと生成の失敗、前提の不足）を含む。

### make ターゲットと CI（3/4）

| ターゲット | スクリプト | CI で呼ぶジョブ |
| ---------- | ---------- | --------------- |
| `make wasm-web-load-check` | `scripts/wasm-web-load-check.sh` | 呼ばない（手元の実行） |
| `make test-wasm-web-load-check` | `scripts/test-wasm-web-load-check.sh` | `deny` |

`make -n` の出力。

```text
$ make -n wasm-web-load-check
scripts/wasm-web-load-check.sh
$ make -n test-wasm-web-load-check
scripts/test-wasm-web-load-check.sh
```

`make ci-frame-check` と `make test-wasm-web-load-check` の最終行。

```text
ok: ci workflow frame (8 jobs, rules F1-F6)
test-wasm-web-load-check: 122 passed, 0 failed
```

記録時点のコミットは `573a2e5`。CI の step は `.github/workflows/ci.yml` の `deny` ジョブにあり、
`grep -n "test-wasm-web-load-check" .github/workflows/ci.yml` で確かめる。

### 完了の条件の確かめ（4/4）

1/4〜3/4 の検査・ビルドの経路・回帰テスト・make ターゲットと CI への組み込みを、手元の実行と `main` の push の CI の出力で確かめた。結果の欄は出力をそのまま写している。

手元の実行は `origin/main` の `708a34a` の上の作業ツリー。CI は run `41548609028`（headSha `b83c546ca9a637a6c675b5e19bc3f08cb499925c`、conclusion `success`）のジョブ `make deny (cargo-deny)`（job `125630247457`）。

| 確かめ | コマンド | 結果 |
| ------ | -------- | ---- |
| (1) 4 組の綴りと web の出力の置き方 | `grep -n '^COMBOS = \|^TARGET_DIR = \|^JS_FILE = \|^WASM_FILE = ' scripts/wasm-web-load-check.sh` | 下の (1) のブロック |
| (2) 11 項目と export の対応 | `grep -n -A12 '^ITEMS = (' scripts/wasm-web-load-check.sh` | 下の (2) のブロック |
| (3) `detect-isa-bits` の組ごとの期待の値 | `grep -n -A1 'def expected_isa' scripts/wasm-web-load-check.sh` | 下の (3) のブロック |
| (4) glue の export の現状 | `grep -n wasm_bindgen wasm/crates/glue/src/lib.rs` | 下の (4) のブロック |
| (5) 回帰テスト（手元と CI） | `make test-wasm-web-load-check` と、`gh run view --job 125630247457 -R Fandhe-AI/fandhe-silicon --log` を `test-wasm-web-load-check: ` で絞る | 下の (5) のブロック |
| (6) export が無いときの出力の形の試験 | `grep -n '1 no exports\|1 44 missing-export' scripts/test-wasm-web-load-check.sh` | 下の (6) のブロック |
| (7) 1/4〜3/4 の各コミットでの `crates`・`wasm/crates`・依存の変更 | コミットごとに `git diff --stat <c>^..<c> -- crates wasm/crates wasm/Cargo.toml wasm/Cargo.lock wasm/deps-approved.toml Cargo.lock deps-approved.toml`（`c01f972`・`573a2e5`・`b83c546`） | 下の (7) のブロック（diff の出力なし） |

(1)

```text
72:COMBOS = ("release-scalar", "release-simd128", "wasm-size-scalar", "wasm-size-simd128")
73:TARGET_DIR = "web"
86:JS_FILE = "wasm_glue.js"
87:WASM_FILE = "wasm_glue_bg.wasm"
```

(2)

```text
99:ITEMS = (
100-    ("gemm-scalar-1", "gemm_scalar"),
101-    ("gemm-scalar-2", "gemm_scalar"),
102-    ("gemm-simd-1", "gemm_simd"),
103-    ("gemm-simd-2", "gemm_simd"),
104-    ("topk-scalar", "topk_scalar"),
105-    ("topk-simd", "topk_simd"),
106-    ("elementwise-scalar-relu", "elementwise_scalar"),
107-    ("elementwise-scalar-add", "elementwise_scalar"),
108-    ("elementwise-simd-relu", "elementwise_simd"),
109-    ("elementwise-simd-add", "elementwise_simd"),
110-    ("detect-isa-bits", "detect_isa_bits"),
111-)
```

(3)

```text
140:def expected_isa(combo):
141-    return 0 if combo.endswith("-scalar") else 1
```

(4)

```text
18:#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen)]
```

(5)

手元の最終行。

```text
test-wasm-web-load-check: 122 passed, 0 failed
```

CI のログ。

```text
make deny (cargo-deny)	make test-wasm-web-load-check	2026-11-02T23:54:15.9395478Z test-wasm-web-load-check: 122 passed, 0 failed
```

(6)

```text
163:expect "1 no exports" 1 "summary: combos=4 items=44 ok=0 ng=0 not-run=44" "reason=missing-export" "FAILED:"
164:check "1 44 missing-export rows" "$([ "$(grep -c 'reason=missing-export' "${OUT_F}")" = 44 ] && echo 0 || echo 1)"
```

(7)

```text
== c01f972
== 573a2e5
== b83c546
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/4 | web の出力を Node で読み込む枠と回帰テスト | #3970 |
| 2/4 | web の 4 組をビルドする経路 | #3971 |
| 3/4 | make ターゲットと回帰テストの CI への組み込み | #3972 |
| 4/4 | 完了の条件の確かめ | #3973 |

親 Issue は #468。

## 今の値の補い（base 801a89d）

上の節の表と文は記録時点の値で、書き換えていない。今の値は次のとおり（実行環境は GPU なしの Linux。wasm-bindgen の CLI は PATH に無いので `make wasm-web-load-check` は流していない）。

| 節 | 記録の値 → 今の値 | 測ったコマンド |
| -- | ----------------- | -------------- |
| 「glue の export」の節（93 行付近）と完了の条件の確かめの (4) | `wasm_bindgen` の付いた関数は 1 件（`roundtrip_f32`）、`18:` の 1 行 → 8 件（`roundtrip_f32` と 7 名の export。属性の行は 25・34・47・58・79・95・137・147）。7 名の export は TASK-2957 の範囲 | `grep -n wasm_bindgen wasm/crates/glue/src/lib.rs` |
| 回帰テスト | 偽の node・cargo・wasm-bindgen と本物の node で偽の glue を読む試験は、合成の出力を読むので glue の実物の export の数に依らない。`125 passed, 0 failed`、終了コード 0 | `make test-wasm-web-load-check` |

## 計算の 10 項目の呼び出しと戻りの判定（5/7）

`wasm/node/load-web.mjs` は、在る export のうち計算の 6 名を固定の入力で呼び、戻りの値を結果のキー `"calls"` に書く。本体 `scripts/wasm-web-load-check.sh` は戻りが 0 なら `ok` にする。上の節の「11 項目」「`load-web.mjs` の結果」「行の形」の表と食い違う今の値は、この節の表が示す。

### 10 項目の呼び出しと固定の入力

呼ぶのは、その export が在るときだけ。各項目を別の `try` で 1 回ずつ呼ぶ（1 つの例外で残りを止めない）。scalar と simd は同じ入力で、呼ぶたびに入力と `out` を新しく作る。

| 項目 | 呼び出し | 固定の入力 |
| ---- | -------- | ---------- |
| `gemm-scalar-1`・`gemm-simd-1` | `gemm_scalar`・`gemm_simd(a, b, m, k, n, out)` | `m=2`・`k=3`・`n=2`。`a` は `Float32Array` `[1, 2, 3, 4, 5, 6]`、`b` は `Float32Array` `[1, 0, -1, 2, 0, 1]`、`out` は長さ 4 の `Float32Array` |
| `gemm-scalar-2`・`gemm-simd-2` | 同上 | `m=5`・`k=6`・`n=7`。`a` は長さ 30 の `Float32Array`（`a[i] = (i % 7) - 3`）、`b` は長さ 42 の `Float32Array`（`b[j] = (j % 5) - 2`）、`out` は長さ 35 の `Float32Array` |
| `topk-scalar`・`topk-simd` | `topk_scalar`・`topk_simd(scores, k, out)` | `scores` は `Float32Array` `[3, -1, 4, 1, -5, 9, 2, 6, -3, 7]`、`k=4`、`out` は長さ 32 の `Uint8Array` |
| `elementwise-scalar-relu`・`elementwise-simd-relu` | `elementwise_scalar`・`elementwise_simd(op_code, c, a, out)` | `op_code=0`・`c=0`、`a` は `Float32Array` `[-3, -1.5, 0, 1, 2.5, 4]`、`out` は長さ 6 の `Float32Array` |
| `elementwise-scalar-add`・`elementwise-simd-add` | 同上 | `op_code=1`・`c=2`、`a`・`out` は上と同じ形 |

戻りが 0 以上 4294967295 以下の整数ならその値を書き、整数でない・範囲の外・例外は `"call-failed"` を書く。`out` の中身は読まない・書き出さない。

### `load-web.mjs` の結果の形

計算の export が 1 つでも在るときだけ `"calls"` を置く。

| 場合 | 結果 |
| ---- | ---- |
| 初期化の失敗 | `{"init":"failed"}` |
| 計算の export も `detect_isa_bits` も無い | `{"init":"ok","exports":[...]}` |
| 計算の export が在り `detect_isa_bits` が無い | `{"init":"ok","exports":[...],"calls":{"<項目>":<u32 または "call-failed">,...}}` |
| `detect_isa_bits` だけが在る | `{"init":"ok","exports":[...,"detect_isa_bits"],"detect_isa_bits":<u32 または "call-failed">}` |
| 計算の export と `detect_isa_bits` が在る | 上の 2 つのキーを両方持つ |

`"calls"` のキーの集合は、在る計算の export に対応する項目の名前とぴったり同じでなければならない。外れ（欠け・余り・知らない名前・object でない・負・`true`・小数・4294967296・文字列・`null`）は終了コード 2 になる。

### 判定

| 場合 | ラベル | 行の末尾 |
| ---- | ------ | -------- |
| export が無い | `not-run` | `reason=missing-export` |
| 戻りが 0 | `ok` | `value=0` |
| 戻りが 0 でない整数 | `ng` | `value=<戻り>` |
| `"call-failed"` | `ng` | `reason=call-failed` |

`no-call-rule` の理由は出なくなった。出力の値は読まない・比べない。7 名がそろい戻りがすべて 0 で `detect_isa_bits` が組に合うと、4 組とも `summary: combos=4 items=44 ok=44 ng=0 not-run=0` で終了コード 0 になる。

### 確かめ方

`make test-wasm-web-load-check` の最終行は `test-wasm-web-load-check: 154 passed, 0 failed`（記録時点のコミット a268473）。本体の実物（`make wasm-web-load-check`）は CI から呼ばないので、この節では流していない。

## `wasm-macos` ジョブでの本体の実行（6/7）

（注: 2026-11-30 に `wasm-macos`〔macos-latest〕は `wasm-arm64`〔ubuntu-24.04-arm〕に置き換えた。以下の記録の `wasm-macos`・check 名 `wasm32 build + size + node (macos-latest)` は当時のジョブ名）

`.github/workflows/ci.yml` の `wasm-macos` ジョブ（check 名 `wasm32 build + size + node (macos-latest)`。macOS arm64、版固定・SHA256 検証済みの Node v24.13.0 と wasm-bindgen の CLI）に、`make wasm-node-check` の次の step として `make wasm-web-load-check` を足した。3/4 の節の表の「呼ばない（手元の実行）」は記録時点の値で、今の値は `wasm-macos` ジョブが呼ぶ。

| 項目 | 値 |
| ---- | -- |
| step の名前 | `make wasm-web-load-check` |
| step の `if` | `github.base_ref != 'main' \|\| steps.paths.outputs.run != 'false'` |
| step の `run` | `make wasm-web-load-check` |
| 流れる順 | `make wasm-verify` → `make wasm-size` → `make wasm-node-check` → `make wasm-web-load-check` |
| 終了コード | 0 以外はジョブの失敗（`continue-on-error`・`\|\| true` は付けない） |

| make ターゲット | 呼ぶジョブ |
| --------------- | ---------- |
| `make wasm-web-load-check` | `wasm-macos` |
| `make test-wasm-web-load-check` | `deny` |

`make -n wasm-web-load-check` の出力:

```text
scripts/wasm-web-load-check.sh
```

`grep -n 'make wasm-web-load-check' .github/workflows/ci.yml` の出力:

```text
6:# 実物の `make wasm-verify` / `make wasm-size` / `make wasm-node-check` / `make wasm-web-load-check` は macOS arm64 の `wasm-macos` ジョブでも流す（TASK-22 のポインタ）。
271:  # web の出力の Node での読み込みの検査（`scripts/wasm-web-load-check.sh`）の回帰テスト（`make test-wasm-web-load-check`。偽の node・cargo・wasm-bindgen と、本物の node で偽の glue を読む）も同様に追加実行する。本体の `make wasm-web-load-check` は `wasm-macos` ジョブが流す。
598:      - name: make wasm-web-load-check
600:        run: make wasm-web-load-check
```

## 完了の条件の確かめ（7/7）

5/7〜6/7 の計算の 10 項目の呼び出しと `wasm-macos` ジョブでの本体の実行を、`main` の push の CI の出力と手元の実行で確かめた。結果の欄は出力をそのまま写している。

手元の実行は `origin/main` の `8e50f6f` の上の作業ツリー（`docs/spec` の gitlink は `c5d9a205aa7efcae51f49c325a41a5dbe0c6d3de`）。CI は run `46129155584`（headSha `ead3f2210ad0e7acae4c0c17f54c00eb6c07ae90`、conclusion `success`）。ジョブ `wasm32 build + size + node (macos-latest)` は job `140930395814`（conclusion `success`）、ジョブ `make deny (cargo-deny)` は job `140930395736`（conclusion `success`）。head は 6/7 のマージの commit `8e50f6f` を含む。

| 確かめ | コマンド | 結果 |
| ------ | -------- | ---- |
| (1) run と job | `gh run view 46129155584 --json status,conclusion,headSha,jobs` と `git merge-base --is-ancestor 8e50f6f ead3f22` | 下の (1) のブロック |
| (2) 本体の `summary:` の行 | `gh run view --job 140930395814 --log` を `summary: combos=` で絞る | 下の (2) のブロック |
| (3) 行の件数 | 同じログを `init: combo=.*result=ok`・`label=ok`・`label=ng`・`label=not-run` で絞って数える | 下の (3) のブロック |
| (4) 回帰テスト | `gh run view --job 140930395736 --log` を `test-wasm-web-load-check: ` で絞る | 下の (4) のブロック |
| (5) 本体の step の所在 | `grep -n` で `Makefile`・`scripts/help.sh`・`.github/workflows/ci.yml` を引く（`Makefile`・`scripts/help.sh` は `-o` で行頭の名前だけを出す） | 下の (5) のブロック |
| (6) 5/7〜6/7 の各コミットでの `crates`・`wasm/crates`・依存の変更 | コミットごとに `git diff --stat <c>^..<c> -- crates wasm/crates wasm/Cargo.toml wasm/Cargo.lock wasm/deps-approved.toml Cargo.lock deps-approved.toml`（`3c5c6d1`・`8e50f6f`） | 下の (6) のブロック |

(1)

```text
run 46129155584	completed	success	ead3f2210ad0e7acae4c0c17f54c00eb6c07ae90
140930395814	wasm32 build + size + node (macos-latest)	completed	success
140930395736	make deny (cargo-deny)	completed	success
$ git merge-base --is-ancestor 8e50f6f0c70255fc2b352d6ea7435abde1cc1360 ead3f2210ad0e7acae4c0c17f54c00eb6c07ae90 && echo ancestor
ancestor
```

(2)

```text
wasm32 build + size + node (macos-latest)	make wasm-web-load-check	2026-11-28T09:46:09.3686440Z summary: combos=4 items=44 ok=44 ng=0 not-run=0
```

(3)

```text
# job 140930395814 のログを job.log に保存して数えた
$ grep -c 'init: combo=.*result=ok' job.log
4
$ grep 'item: combo=' job.log | grep -c 'label=ok'
44
$ grep 'item: combo=' job.log | grep -c 'label=ng'
0
$ grep 'item: combo=' job.log | grep -c 'label=not-run'
0
```

(4)

```text
make deny (cargo-deny)	make test-wasm-web-load-check	2026-11-28T09:17:20.7623048Z test-wasm-web-load-check: 154 passed, 0 failed
```

(5)

```text
$ grep -n -o '^wasm-web-load-check:' Makefile
89:wasm-web-load-check:
$ grep -n -o '^  wasm-web-load-check scripts/wasm-web-load-check.sh' scripts/help.sh
80:  wasm-web-load-check scripts/wasm-web-load-check.sh
$ grep -n 'run: make wasm-web-load-check' .github/workflows/ci.yml
604:        run: make wasm-web-load-check
```

(6)

```text
== 3c5c6d1
== 8e50f6f
```

完了の条件の正は private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-248）。

## 段（5/7〜7/7）

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 5/7 | 計算の 10 項目の呼び出しと戻りの判定 | #8552 |
| 6/7 | 本体の wasm-macos ジョブへの組み込み | #8553 |
| 7/7 | 完了の条件の確かめ | #8554 |

親 Issue は #468。
