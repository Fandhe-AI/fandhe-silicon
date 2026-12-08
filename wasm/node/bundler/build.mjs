// entry.mjs を Rspack で束ねて <出力ディレクトリ>/bundle.cjs を作る（TASK-249 のポインタ）。
// 呼び出し元: scripts/wasm-bundler-load-check.sh（組ごとに 1 回）。
// 使い方: node build.mjs <wasm_glue.js の絶対パス> <出力ディレクトリの絶対パス>
// 終了コード: 0 は成功。1 は束ねの失敗（エラー・警告あり）。2 は引数の誤用。stats・エラーの文は出さない（パスを含むため）。
import path from "node:path";
import { fileURLToPath } from "node:url";
import { rspack } from "@rspack/core";

if (process.argv.length !== 4 || !path.isAbsolute(process.argv[2]) || !path.isAbsolute(process.argv[3])) {
  process.stderr.write("usage: build.mjs <abs-wasm_glue.js> <abs-out-dir>\n");
  process.exit(2);
}
const [glue, outDir] = process.argv.slice(2);
const here = path.dirname(fileURLToPath(import.meta.url));

const compiler = rspack({
  context: here,
  entry: path.join(here, "entry.mjs"),
  mode: "production",
  target: "node",
  experiments: { asyncWebAssembly: true },
  resolve: { alias: { "wasm-glue": glue } },
  output: { path: outDir, filename: "bundle.cjs" },
});

const failed = await new Promise((resolve) => {
  compiler.run((err, stats) => {
    const bad = Boolean(err) || !stats || stats.hasErrors() || stats.hasWarnings();
    compiler.close((closeErr) => resolve(bad || Boolean(closeErr)));
  });
});
process.exit(failed ? 1 : 0);
