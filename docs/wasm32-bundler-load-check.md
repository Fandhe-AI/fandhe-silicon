# `bundler` の出力を実際の bundler で読み込む検査の所在と本リポの現状

wasm-bindgen の `--target bundler` の出力を bundler で束ねて Node で読み込む検査の、道具と npm の置き場の
所在と、本リポの現状の事実をまとめる。

記録の正は private spec 側（`docs/spec/05-tasks.md` の TASK-249。ポインタのみ）。本文は転記しない
（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

| 物 | 所在 |
| -- | ---- |
| npm の置き場 | `wasm/node/bundler/` |
| 依存の宣言 | `wasm/node/bundler/package.json` |
| 依存の固定 | `wasm/node/bundler/package-lock.json` |
| 置き場の検査 | `scripts/test-wasm-node-check.sh` の check 21 |
| 規約 | `.claude/rules/dependency-policy.md` の節「npm の依存（bundler の道具）」 |

## 道具の導入

| 項目 | 値 |
| ---- | -- |
| 名前 | `@rspack/core` |
| 版 | 2.3.6 |
| 取得元 | `https://registry.npmjs.org/` |
| ライセンス | MIT |
| 導入先 | `wasm/node/bundler/` |
| 導入の手順 | `npm ci --ignore-scripts` |
| Node | v24.13.0 |
| 目的 | wasm-bindgen の `--target bundler` の出力を束ねて Node で読み込む検査の道具 |
| 承認日 | 2026-12-08 |
| 承認参照 | #21821 |

`package.json` の `dependencies` は上の 1 件だけで、版は `^`・`~`・範囲を使わない完全固定。
`package-lock.json` は lockfileVersion 3 で、全 package に `resolved`（`https://registry.npmjs.org/` 始まり）と
`integrity`（`sha512-` 始まり）がある。linux の x64・arm64 の gnu と darwin の arm64 の binding を含む。

| package（版 2.3.6） | integrity |
| ------------------- | --------- |
| `@rspack/core` | `sha512-R9LKYXj+MgnIJtQ291c/C5d5g8P49yvqx4GFoL3JbsYQ/IhwILT9nmsJ/LGB/FUMq2Suz2nlmOzP7i+9piT1xg==` |
| `@rspack/binding` | `sha512-pcchxwXZsDy+p0USEqNusOjAESGF52r8Jc5vZRuXQVdvfsxV9N42KTCzkUZhkOW+vWjLMyx4JsuiA7Lm2hKMDw==` |
| `@rspack/binding-linux-x64-gnu` | `sha512-yRC5YFn+upPZAN9Uy+F/+9mNWL+9MeSSDfqPWhp/qmuT/1QqhwU7aEhgLP8zMhEZ1oI+TF58uTTWE12n8t46Ng==` |
| `@rspack/binding-linux-arm64-gnu` | `sha512-vDy9qrdnvRco45nay7atfcVJpnVtOItpxOKxAcSOsxH/fYWcZ7ia5/UCsm4hioXN1KmHBGCFteIkNH1QhyxgGQ==` |
| `@rspack/binding-darwin-arm64` | `sha512-8IRUGkXoVQrSgSwhmnvSD/DLHzF1h2h+rC6I4UrojdJxHAzVi/mHcDAK8/SDB8dO96YUx+y0HdsoqK5SyrQs9w==` |

`node_modules` は追跡しない（`.gitignore` の `/wasm/node/bundler/node_modules/`）。
`make deps-check` は Cargo の依存だけを見て npm を見ない。npm の依存の記録は、`package.json` の完全固定・
`package-lock.json`・上の表・`.claude/rules/dependency-policy.md` の節に置く。

### 確かめ

```text
$ git ls-files -- wasm scripts package.json package-lock.json node_modules ':(exclude)wasm/node/bundler' | grep -cE '(^|/)(package\.json|package-lock\.json|node_modules/)'
0
$ git ls-files wasm/node/bundler
wasm/node/bundler/package-lock.json
wasm/node/bundler/package.json
$ git check-ignore -q wasm/node/bundler/node_modules/x; echo $?
0
$ grep -n '21 bundler' scripts/test-wasm-node-check.sh | cut -c1-80
```

最後のコマンドは check 21 の 5 行（追跡するファイルの集合・`node_modules` の無視・依存の完全固定・`overrides` などの禁止・lockfile と `package.json` の整合）を出す。

## `bundler` の出力の読み込みの検査（2/4）

`wasm-bindgen --target bundler` の出力を Rspack で束ね、束ねた出力を Node で流して 7 名の export を固定の入力で 1 回ずつ呼ぶ。
入力は `web` の検査と同じ固定の値。4 組 × 11 項目の行を出す。

### 所在

| 物 | 所在 |
| -- | ---- |
| 本体 | `scripts/wasm-bundler-load-check.sh` |
| 回帰テスト | `scripts/test-wasm-bundler-load-check.sh` |
| 名前空間の観測 | `wasm/node/bundler/observe.mjs` |
| 束ねの入口 | `wasm/node/bundler/entry.mjs` |
| Rspack の呼び出し | `wasm/node/bundler/build.mjs` |

### 出力の行

| 行 | 形 |
| -- | -- |
| `tool:` | `tool: bundler=@rspack/core version=<版> node=<node の版>`（先頭に 1 行） |
| `init:` | `init: combo=<組> target=bundler result=ok\|ng\|not-run [reason=<理由>]` |
| `item:` | `item: combo=<組> item=<項目> export=<名> label=ok\|ng\|not-run [reason=<理由>] [value=<値>]` |
| `summary:` | `summary: combos=4 items=44 ok=<n> ng=<n> not-run=<n>` |

終了コードは 0（4 組とも init が ok で 44 項目とも ok）・1（ng か not-run がある。標準エラーに `FAILED:`）・2（誤用・前提の不足・読めない入力・不正な結果。標準出力は空で、標準エラーに `error:`）。

| 場面 | 行 |
| ---- | -- |
| ビルドの失敗 | `init` が `not-run reason=build-failed` |
| `wasm-bindgen` の失敗 | `init` が `not-run reason=bindgen-failed` |
| 束ねの失敗（`build.mjs` が非 0、または `bundle.cjs` が無い） | `init` が `not-run reason=bundle-failed`、項目は `not-run reason=bundle-failed` |
| 流した node が非 0・結果が無い・結果が `{"init":"failed"}` | `init` が `ng`、項目は `not-run reason=init-failed` |
| export が無い | 項目が `not-run reason=missing-export` |

### 前提の照らし

どれも判定と cargo の前に行い、外れると終了コード 2。ネットワークと npm は使わない。

| 照らす物 | 外れの例 |
| -------- | -------- |
| node の版が `v24.13.0` と厳密に一致 | 版違い |
| `wasm/node/bundler/package.json` の `dependencies` が `@rspack/core` の 1 件で、値が `x.y.z` の完全固定 | 範囲・2 件 |
| `node_modules/@rspack/core/package.json` の版が `package.json` と一致 | 未導入・版違い |
| `package-lock.json` の `lockfileVersion` が 3 | 3 以外 |
| root の依存が `package.json` と同じ 1 件 | 2 件・範囲 |
| `@rspack/core`・`@rspack/binding-linux-x64-gnu`・`@rspack/binding-linux-arm64-gnu`・`@rspack/binding-darwin-arm64` が同じ版で載る | 欠け・版違い |
| root 以外の全 package が `https://registry.npmjs.org/` 始まりの `resolved` と `sha512-` 始まりの `integrity` を持つ | 欠け・registry の外 |
| `wasm/node/bundler/` の `build.mjs`・`entry.mjs`・`observe.mjs` がすべて通常のファイル | 欠け |
| ビルドの経路は wasm-bindgen の CLI が `wasm/crates/glue/Cargo.toml` の版と一致 | 版違い |

### 11 項目と export

| 項目 | export |
| ---- | ------ |
| `gemm-scalar-1`・`gemm-scalar-2` | `gemm_scalar` |
| `gemm-simd-1`・`gemm-simd-2` | `gemm_simd` |
| `topk-scalar` | `topk_scalar` |
| `topk-simd` | `topk_simd` |
| `elementwise-scalar-relu`・`elementwise-scalar-add` | `elementwise_scalar` |
| `elementwise-simd-relu`・`elementwise-simd-add` | `elementwise_simd` |
| `detect-isa-bits` | `detect_isa_bits` |

`ok` は、計算の 10 項目は戻りが 0、`detect-isa-bits` は組の命令に合う値（`-scalar` の組は 0、`-simd128` の組は 1）。
出力の配列の中身は読まない。

### make ターゲット

| ターゲット | 中身 |
| ---------- | ---- |
| `make wasm-bundler-load-check` | 4 組をビルドして bundler の出力を作り、束ねて Node で呼ぶ。`--from-dir <dir>`（置き方は `<dir>/<組>/bundler/` の下の `wasm_glue.js`・`wasm_glue_bg.js`・`wasm_glue_bg.wasm`）なら生成済みの出力だけを読む |
| `make test-wasm-bundler-load-check` | 偽の node・cargo・rustc・wasm-bindgen と、本物の node で偽の glue を読む回帰テスト。ネットワーク不要 |

### 確かめ

```text
$ make -n wasm-bundler-load-check
scripts/wasm-bundler-load-check.sh
$ make -n test-wasm-bundler-load-check
scripts/test-wasm-bundler-load-check.sh
```

## `wasm-arm64` ジョブでの本体の実行（3/4）

`wasm-arm64` ジョブ（Linux arm64）が本体を流し、`deny` ジョブが回帰テストを流す。

| step の名前 | `if` | `working-directory` | `run` |
| ----------- | ---- | ------------------- | ----- |
| `npm ci (bundler tool)` | `github.base_ref != 'main' \|\| steps.paths.outputs.run != 'false'` | `wasm/node/bundler` | `npm ci --ignore-scripts --no-audit --no-fund` |
| `make wasm-bundler-load-check` | 同上 | なし | `make wasm-bundler-load-check` |

- 流れる順: `make wasm-verify` → `make wasm-size` → `make wasm-node-check` → `make wasm-web-load-check` → `npm ci --ignore-scripts --no-audit --no-fund` → `make wasm-bundler-load-check`
- 終了コードが 0 以外ならジョブは失敗する（`continue-on-error`・`|| true` なし）。
- npm の取り出し元は、SHA256 を照らした Node v24.13.0 の linux-arm64 のアーカイブの `lib/node_modules/npm`。`${RUNNER_TEMP}/wasm-tools/lib/node_modules/npm` に置き、`${RUNNER_TEMP}/wasm-tools/bin/npm` を相対の symlink にする。step `Show tool versions` が `command -v npm` が `${RUNNER_TEMP}/wasm-tools/` の下であることを照らし、`npm --version` を出す。

| make ターゲット | CI で呼ぶジョブ |
| --------------- | --------------- |
| `make wasm-bundler-load-check` | `wasm-arm64` |
| `make test-wasm-bundler-load-check` | `deny` |

```text
$ make -n wasm-bundler-load-check
scripts/wasm-bundler-load-check.sh
$ make -n test-wasm-bundler-load-check
scripts/test-wasm-bundler-load-check.sh
$ grep -n 'run: make wasm-\|run: npm ci\|test-wasm-bundler-load-check' .github/workflows/ci.yml
443:        run: make wasm-verify
448:        run: make wasm-build-check
478:      - name: make test-wasm-bundler-load-check
481:        run: make test-wasm-bundler-load-check
565:        run: make wasm-backend-check
664:        run: make wasm-verify
668:        run: make wasm-size
672:        run: make wasm-node-check
676:        run: make wasm-web-load-check
681:        run: npm ci --ignore-scripts --no-audit --no-fund
685:        run: make wasm-bundler-load-check
```

## 完了の条件の確かめ（4/4）

1/4〜3/4 の道具の導入・`bundler` の出力の読み込みの検査・`wasm-arm64` ジョブでの本体の実行を、`main` の push の CI の出力と手元の実行で確かめた。結果の欄は出力をそのまま写している。

手元の実行は `origin/main` の `e000e46d` の上の作業ツリー（`docs/spec` の gitlink は `c4ee3ed818c59c8c453ffd15c8642bbc4910c2cb`）。CI は run `48050744296`（headSha `6dd3161ff28fb30183f734d81f7d4dfa7d93ef1a`、conclusion `success`）。ジョブ `wasm32 build + size + node (ubuntu-24.04-arm)` は job `147423803832`（conclusion `success`）、ジョブ `make deny (cargo-deny)` は job `147423803996`（conclusion `success`）。head は 3/4 のマージの commit `1928182c` を含む。

| 確かめ | コマンド | 結果 |
| ------ | -------- | ---- |
| (1) run と job | `gh run view 48050744296 --json status,conclusion,headSha,jobs` と `git merge-base --is-ancestor 1928182c 6dd3161ff2` | 下の (1) のブロック |
| (2) 本体の `tool:`・`summary:` の行 | `gh run view --job 147423803832 --log` の step `make wasm-bundler-load-check` の行を `tool:`・`summary:` で絞る | 下の (2) のブロック |
| (3) 行の件数 | 同じ step の行を `init: combo=.*result=ok`・`label=ok`・`label=ng`・`label=not-run` で絞って数える | 下の (3) のブロック |
| (4) 回帰テスト | `gh run view --job 147423803996 --log` を `test-wasm-bundler-load-check: ` で絞る | 下の (4) のブロック |
| (5) 本体の step の所在 | `grep -n` で `Makefile`・`scripts/help.sh`・`.github/workflows/ci.yml` を引く（`Makefile`・`scripts/help.sh` は `-o` で行頭の名前だけを出す） | 下の (5) のブロック |
| (6) 1/4〜3/4 の各コミットでの `crates`・`wasm/crates`・依存の変更 | コミットごとに `git diff --stat <c>^..<c> -- crates wasm/crates wasm/Cargo.toml wasm/Cargo.lock wasm/deps-approved.toml Cargo.lock deps-approved.toml`、続けて `git diff --numstat <c>^..<c> -- wasm/node/bundler/package.json wasm/node/bundler/package-lock.json`（`3b1100f3`・`1f3445be`・`1928182c`） | 下の (6) のブロック |

(1)

```text
run 48050744296	completed	success	6dd3161ff28fb30183f734d81f7d4dfa7d93ef1a
147423803832	wasm32 build + size + node (ubuntu-24.04-arm)	completed	success
147423803996	make deny (cargo-deny)	completed	success
$ git merge-base --is-ancestor 1928182c8ffa00147ef2ec065923472edf29ca03 6dd3161ff28fb30183f734d81f7d4dfa7d93ef1a && echo ancestor
ancestor
```

(2)

```text
wasm32 build + size + node (ubuntu-24.04-arm)	make wasm-bundler-load-check	2026-12-08T11:37:43.1431514Z tool: bundler=@rspack/core version=2.3.6 node=v24.13.0
wasm32 build + size + node (ubuntu-24.04-arm)	make wasm-bundler-load-check	2026-12-08T11:37:43.1461711Z summary: combos=4 items=44 ok=44 ng=0 not-run=0
```

(3)

```text
# job 147423803832 のログを保存し、step make wasm-bundler-load-check の行だけを step.log に絞って数えた
$ grep -c 'init: combo=.*result=ok' step.log
4
$ grep 'item: combo=' step.log | grep -c 'label=ok'
44
$ grep 'item: combo=' step.log | grep -c 'label=ng'
0
$ grep 'item: combo=' step.log | grep -c 'label=not-run'
0
```

(4)

```text
make deny (cargo-deny)	make test-wasm-bundler-load-check	2026-12-08T11:41:18.3393903Z test-wasm-bundler-load-check: 243 passed, 0 failed
```

(5)

```text
$ grep -n -o '^wasm-bundler-load-check:' Makefile
95:wasm-bundler-load-check:
$ grep -n -o '^  wasm-bundler-load-check scripts/wasm-bundler-load-check.sh' scripts/help.sh
83:  wasm-bundler-load-check scripts/wasm-bundler-load-check.sh
$ grep -n 'run: npm ci --ignore-scripts\|run: make wasm-bundler-load-check' .github/workflows/ci.yml
680:        run: npm ci --ignore-scripts --no-audit --no-fund
684:        run: make wasm-bundler-load-check
```

(6)

```text
== 3b1100f3
== 1f3445be
== 1928182c
$ git diff --numstat <c>^..<c> -- wasm/node/bundler/package.json wasm/node/bundler/package-lock.json
== 3b1100f3
336	0	wasm/node/bundler/package-lock.json
8	0	wasm/node/bundler/package.json
== 1f3445be
== 1928182c
```

完了の条件の正は private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-249）。

## 段（1/4〜4/4）

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/4 | bundler の道具の導入と npm の置き場 | #13803 |
| 2/4 | bundler の出力の読み込みと 11 項目の判定 | #13804 |
| 3/4 | 本体の wasm-arm64 ジョブへの組み込み | #13805 |
| 4/4 | 完了の条件の確かめ | #13806 |

親 Issue は #1160。
