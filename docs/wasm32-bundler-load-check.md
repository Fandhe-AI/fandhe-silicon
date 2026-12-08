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
