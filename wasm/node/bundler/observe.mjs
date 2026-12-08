// glue の名前空間から、決まった 7 名の export の有無と、在る export を固定の入力で 1 回ずつ呼んだ戻りを集める（TASK-249 のポインタ）。
// 呼び出し元: wasm/node/bundler/entry.mjs。判定は持たない（判定は scripts/wasm-bundler-load-check.sh の python3）。
// 戻りは次のキーを、この順に在るときだけ置いた object。"calls" は計算の export が 1 つでも在るときだけ置く。
//   {"init":"ok","exports":[...],"detect_isa_bits":<u32 | "call-failed">,"calls":{"<項目>":<u32 | "call-failed">,...}}
// 計算の 10 項目は表の固定の入力で呼び、戻りの値だけを置く（出力の配列 out の中身は読まない）。

// 許可表（宣言点はここ 1 か所）。入力由来の名前でプロパティを引かない。
export const EXPORTS = [
  "gemm_scalar",
  "gemm_simd",
  "topk_scalar",
  "topk_simd",
  "elementwise_scalar",
  "elementwise_simd",
  "detect_isa_bits",
];

// 計算の 10 項目の表。入力と out は呼ぶたびに新しく作る。呼び出しは固定のプロパティで書く。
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
export const CALLS = [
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
export const asU32 = (v) => (Number.isInteger(v) && v >= 0 && v <= 0xffffffff ? v : "call-failed");

// `ns` は glue の名前空間。在る export を許可表の順に並べ、`detect_isa_bits` と計算の項目を別の try で 1 回ずつ呼ぶ。
export function observeNamespace(ns) {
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
