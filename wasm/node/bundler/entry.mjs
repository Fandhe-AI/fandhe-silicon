// 束ねの入口。別名 `wasm-glue`（build.mjs が生成物の wasm_glue.js に張る）の名前空間を観測し、
// 結果を 1 行の JSON にして引数のパスへ書く（TASK-249 のポインタ）。判定は持たない。
// 使い方: node bundle.cjs <結果のファイル>。終了コード: 2 は引数の誤用だけ。例外の文・パスは書き出さない。
import fs from "node:fs";
import * as ns from "wasm-glue";
import { observeNamespace } from "./observe.mjs";

if (process.argv.length !== 3) {
  process.stderr.write("usage: bundle.cjs <result-file>\n");
  process.exit(2);
}
fs.writeFileSync(process.argv[2], JSON.stringify(observeNamespace(ns)) + "\n");
