// wasm-bindgen の `--target web` の出力（wasm_glue.js と wasm_glue_bg.wasm）を Node の ESM で読み込み、
// 決まった 7 名の export の有無と、在る export を固定の入力で 1 回ずつ呼んだ戻りを 1 行の JSON で書き出す（TASK-248 のポインタ）。
// 呼び出し元: scripts/wasm-web-load-check.sh（組ごとに別のプロセスで 1 回ずつ流す）。判定は持たない（判定は呼び出し元の python3）。
//
// 使い方: node load-web.mjs <組のディレクトリ> <結果のファイル>
// 終了コード: 2 は引数の誤用だけ。それ以外は常に 0（結果のファイルを書けないときだけ未捕捉で非 0）。
// 結果の形は次の 5 つだけ。例外の文・パスは書き出さない。"calls" は計算の export が 1 つでも在るときだけ置く。
//   {"init":"failed"}
//   {"init":"ok","exports":[...]}
//   {"init":"ok","exports":[...],"calls":{"<項目>":<u32 | "call-failed">,...}}
//   {"init":"ok","exports":[...,"detect_isa_bits"],"detect_isa_bits":<u32 | "call-failed">}
//   {"init":"ok","exports":[...,"detect_isa_bits"],"detect_isa_bits":<u32 | "call-failed">,"calls":{...}}
// 読むのは固定の 2 名だけで、同じディレクトリのほかの項目は見ない。計算の 10 項目は表の固定の入力で呼び、
// 戻りの値だけを書く（出力の配列 out の中身は読まない・書き出さない）。
import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";

// 許可表（宣言点はここ 1 か所）。入力由来の名前でプロパティを引かない。
const EXPORTS = [
  "gemm_scalar",
  "gemm_simd",
  "topk_scalar",
  "topk_simd",
  "elementwise_scalar",
  "elementwise_simd",
  "detect_isa_bits",
];

// 計算の 10 項目の表（宣言点はここ 1 か所。項目の名前と export の対応は呼び出し元の ITEMS と同じ）。
// 入力と out は呼ぶたびに新しく作る。呼び出しは固定のプロパティで書き、入力由来の名前でプロパティを引かない。
const gemmInputs = (m, k, n, a, b) => () => [a(), b(), m, k, n, new Float32Array(m * n)];
const gemm1 = gemmInputs(
  2, 3, 2,
  () => new Float32Array([1, 2, 3, 4, 5, 6]),
  () => new Float32Array([1, 0, -1, 2, 0, 1]),
);
const gemm2 = gemmInputs(
  5, 6, 7,
  () => Float32Array.from({ length: 30 }, (_, i) => (i % 7) - 3),
  () => Float32Array.from({ length: 42 }, (_, j) => (j % 5) - 2),
);
const topkInputs = () => [
  new Float32Array([3, -1, 4, 1, -5, 9, 2, 6, -3, 7]),
  4,
  new Uint8Array(32),
];
const elemInputs = (op, c) => () => [
  op,
  c,
  new Float32Array([-3, -1.5, 0, 1, 2.5, 4]),
  new Float32Array(6),
];
const CALLS = [
  ["gemm-scalar-1", "gemm_scalar", (ns) => ns.gemm_scalar(...gemm1())],
  ["gemm-scalar-2", "gemm_scalar", (ns) => ns.gemm_scalar(...gemm2())],
  ["gemm-simd-1", "gemm_simd", (ns) => ns.gemm_simd(...gemm1())],
  ["gemm-simd-2", "gemm_simd", (ns) => ns.gemm_simd(...gemm2())],
  ["topk-scalar", "topk_scalar", (ns) => ns.topk_scalar(...topkInputs())],
  ["topk-simd", "topk_simd", (ns) => ns.topk_simd(...topkInputs())],
  ["elementwise-scalar-relu", "elementwise_scalar", (ns) => ns.elementwise_scalar(...elemInputs(0, 0)())],
  ["elementwise-scalar-add", "elementwise_scalar", (ns) => ns.elementwise_scalar(...elemInputs(1, 2)())],
  ["elementwise-simd-relu", "elementwise_simd", (ns) => ns.elementwise_simd(...elemInputs(0, 0)())],
  ["elementwise-simd-add", "elementwise_simd", (ns) => ns.elementwise_simd(...elemInputs(1, 2)())],
];

// 戻りが 0..=u32::MAX の整数ならその値、それ以外は "call-failed"。
const asU32 = (v) => (Number.isInteger(v) && v >= 0 && v <= 0xffffffff ? v : "call-failed");

async function observe(dir) {
  let ns;
  try {
    ns = await import(pathToFileURL(path.join(dir, "wasm_glue.js")).href);
    const bytes = fs.readFileSync(path.join(dir, "wasm_glue_bg.wasm"));
    if (typeof ns.initSync !== "function") {
      return { init: "failed" };
    }
    ns.initSync({ module: bytes });
  } catch {
    return { init: "failed" };
  }
  const found = EXPORTS.filter((name) => typeof ns[name] === "function");
  const result = { init: "ok", exports: found };
  if (found.includes("detect_isa_bits")) {
    try {
      result.detect_isa_bits = asU32(ns.detect_isa_bits());
    } catch {
      result.detect_isa_bits = "call-failed";
    }
  }
  const calls = {};
  for (const [name, exp, call] of CALLS) {
    if (!found.includes(exp)) continue;
    try {
      calls[name] = asU32(call(ns));
    } catch {
      calls[name] = "call-failed";
    }
  }
  if (Object.keys(calls).length > 0) {
    result.calls = calls;
  }
  return result;
}

if (process.argv.length !== 4) {
  process.stderr.write("usage: load-web.mjs <combo-dir> <result-file>\n");
  process.exit(2);
}
const [dir, out] = process.argv.slice(2);
const result = await observe(dir);
fs.writeFileSync(out, JSON.stringify(result) + "\n");
