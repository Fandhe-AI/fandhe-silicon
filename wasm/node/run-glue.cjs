// wasm-bindgen が生成した glue（--target nodejs）を Node で読み込み、入力の各行について export を呼び、
// 観測した値のビット列を書き出すだけのスクリプト（TASK-22 の Node での照合の土台。生成の入力の行と 2 つのビルドは TASK-994）。
// 呼び出し元: scripts/wasm-node-check.sh
// （引数: scalar の glue の js または - ・入力の JSON・結果のファイル・simd128 の glue の js または - ・
//  host 側の道具の入力のディレクトリまたは - ・出力のディレクトリ）。
//
// 判定（一致・不一致・未実施）は持たない。判定は呼び出し元の bash 側（python3）にあり、
// 偽の node で差し替えた回帰テストが判定の全経路を機材なしで確かめられるようにするため。
// 固定の行の値は Number を経由せず、f32 のビット列（8 桁の 16 進）を Uint32Array と Float32Array の同じ
// ArrayBuffer のビューで受け渡す。NaN のペイロード・-0.0・±Inf を落とさないため。
// 固定の行 operand_check_words（TASK-427）は u32 の語の列（8 桁の 16 進）を Uint32Array で受けて 3 語を返す。
// 固定の行 reject_*（TASK-2460）は長さと寸法の語の列を受け、同じ名前の演算を呼んで、戻りの語と、番兵から変わった out の語の数の 2 語を返す。
// 生成の行（gemm_*・topk_*・elementwise_*。TASK-996・TASK-997）は入力の .bin を読み、出力を <出力のディレクトリ>/<行の id>.bin にバイト列のまま書く。
// 連鎖の行（TASK-1000）は gemm_simd（n=1）の出力を topk_simd へ渡し、topk の出力を書く。
// 使うのは Node の組み込み（node: 付き）と引数で渡された glue だけ。npm パッケージには依存しない。
"use strict";

const fs = require("node:fs");
const nodePath = require("node:path");

// out を埋める番兵の語。
const FILL_WORD = 0x7fc0dead;

function loadGlue(gluePath) {
  return require(gluePath);
}

function hexToF32(list) {
  const bits = new Uint32Array(list.length);
  for (let i = 0; i < list.length; i += 1) {
    bits[i] = Number.parseInt(list[i], 16) >>> 0;
  }
  return new Float32Array(bits.buffer);
}

function hexToU32(list) {
  const words = new Uint32Array(list.length);
  for (let i = 0; i < list.length; i += 1) {
    words[i] = Number.parseInt(list[i], 16) >>> 0;
  }
  return words;
}

function u32ToHex(arr) {
  return Array.from(arr, (w) => w.toString(16).padStart(8, "0"));
}

function f32ToHex(arr) {
  const bits = new Uint32Array(arr.buffer, arr.byteOffset, arr.length);
  return Array.from(bits, (b) => b.toString(16).padStart(8, "0"));
}

// .bin を新しい ArrayBuffer に写して Float32Array にする（Buffer の byteOffset に依らない）。
function readF32(file) {
  const buf = fs.readFileSync(file);
  const ab = new ArrayBuffer(buf.length);
  new Uint8Array(ab).set(buf);
  return new Float32Array(ab);
}

// 長さの合わない入力で演算を 1 回呼び、[戻りの語, 番兵から変わった out の語の数] を返す（TASK-2460）。
// 戻りが非 0 でも呼び出しの失敗にせず、値として返す。
function rejectWords(outLen, call) {
  const out = new Float32Array(outLen);
  const words = new Uint32Array(out.buffer).fill(FILL_WORD);
  const ret = call(out) >>> 0;
  return u32ToHex(Uint32Array.of(ret, words.filter((w) => w !== FILL_WORD).length));
}

// 入力の語: a の長さ・b の長さ・out の長さ・m・k・n。
function rejectGemm(gemm, row) {
  const [al, bl, ol, m, k, n] = hexToU32(row.input);
  const a = new Float32Array(al).fill(1.5);
  const b = new Float32Array(bl).fill(1.5);
  return rejectWords(ol, (out) => gemm(a, b, m, k, n, out));
}

// 入力の語: op_code・a の長さ・out の長さ。
function rejectElementwise(elementwise, row) {
  const [op, al, ol] = hexToU32(row.input);
  const a = new Float32Array(al).fill(1.5);
  return rejectWords(ol, (out) => elementwise(op, 2, a, out));
}

// 呼べる export の許可表。入力由来の名前でプロパティを引かない。
// 固定の行（kind "fixed"）は出力の 16 進の列を返し、生成の行（kind "gemm"・"topk"・"elementwise"）は戻りの語を返す。
const EXPORTS = {
  roundtrip_f32: { kind: "fixed", call: (glue, row) => f32ToHex(glue.roundtrip_f32(hexToF32(row.input))) },
  detect_isa_bits: { kind: "fixed", call: (glue) => [(glue.detect_isa_bits() >>> 0).toString(16).padStart(8, "0")] },
  stub_flow_f32: {
    kind: "fixed",
    call: (glue, row) => {
      const input = hexToF32(row.input);
      const out = new Float32Array(input.length);
      new Uint32Array(out.buffer).fill(FILL_WORD);
      if (glue.stub_flow_f32(input, out) >>> 0 !== 0) {
        throw new Error("nonzero return");
      }
      return f32ToHex(out);
    },
  },
  operand_check_words: {
    kind: "fixed",
    call: (glue, row) => {
      const input = hexToU32(row.input);
      const out = new Uint32Array(3).fill(FILL_WORD);
      if (glue.operand_check_words(input, out) >>> 0 !== 0) {
        throw new Error("nonzero return");
      }
      return u32ToHex(out);
    },
  },
  reject_gemm_scalar: { kind: "fixed", call: (glue, row) => rejectGemm(glue.gemm_scalar, row) },
  reject_gemm_simd: { kind: "fixed", call: (glue, row) => rejectGemm(glue.gemm_simd, row) },
  reject_elementwise_scalar: { kind: "fixed", call: (glue, row) => rejectElementwise(glue.elementwise_scalar, row) },
  reject_elementwise_simd: { kind: "fixed", call: (glue, row) => rejectElementwise(glue.elementwise_simd, row) },
  gemm_scalar: { kind: "gemm", call: (glue, a, b, m, k, n, out) => glue.gemm_scalar(a, b, m, k, n, out) },
  gemm_simd: { kind: "gemm", call: (glue, a, b, m, k, n, out) => glue.gemm_simd(a, b, m, k, n, out) },
  topk_scalar: { kind: "topk", call: (glue, scores, k, out) => glue.topk_scalar(scores, k, out) },
  topk_simd: { kind: "topk", call: (glue, scores, k, out) => glue.topk_simd(scores, k, out) },
  elementwise_scalar: { kind: "elementwise", call: (glue, opCode, c, a, out) => glue.elementwise_scalar(opCode, c, a, out) },
  elementwise_simd: { kind: "elementwise", call: (glue, opCode, c, a, out) => glue.elementwise_simd(opCode, c, a, out) },
  chain_gemm_simd_topk_simd: {
    kind: "chain",
    gemm: (glue, a, b, m, k, n, out) => glue.gemm_simd(a, b, m, k, n, out),
    topk: (glue, scores, k, out) => glue.topk_simd(scores, k, out),
  },
};

function runGemm(entry, glue, c, id, outputs) {
  const a = readF32(nodePath.join(c.inputs, c.a_file));
  const b = readF32(nodePath.join(c.inputs, c.b_file));
  const out = new Float32Array(c.m * c.n);
  new Uint32Array(out.buffer).fill(FILL_WORD);
  const r = entry.call(glue, a, b, c.m, c.k, c.n, out) >>> 0;
  if (r !== 0) {
    return { id, error: "nonzero return" };
  }
  const name = id + ".bin";
  fs.writeFileSync(nodePath.join(outputs, name), new Uint8Array(out.buffer, out.byteOffset, out.byteLength));
  return { id, output_file: name };
}

// 部分 Top-k（TASK-996）。out は k 件 × 8 バイト（スロット番号とスコアの 32 ビットを並べた 1 件）の Uint8Array で、
// 同じ buffer の Uint32Array で番兵を埋めて渡す。
function runTopk(entry, glue, c, id, outputs) {
  const scores = readF32(nodePath.join(c.inputs, c.scores_file));
  const buf = new ArrayBuffer(c.k * 8);
  new Uint32Array(buf).fill(FILL_WORD);
  const out = new Uint8Array(buf);
  const r = entry.call(glue, scores, c.k, out) >>> 0;
  if (r !== 0) {
    return { id, error: "nonzero return" };
  }
  const name = id + ".bin";
  fs.writeFileSync(nodePath.join(outputs, name), out);
  return { id, output_file: name };
}

// 要素ごとの演算（TASK-997）。op_code は整数、定数は c_bits（f32 のビット列の 16 進）から作る。
// out は入力と同じ長さの Float32Array で、同じ buffer の Uint32Array で番兵を埋めて渡す。
function runElementwise(entry, glue, c, id, outputs) {
  const a = readF32(nodePath.join(c.inputs, c.input_file));
  const out = new Float32Array(c.n);
  new Uint32Array(out.buffer).fill(FILL_WORD);
  const cv = hexToF32([c.c_bits])[0];
  const r = entry.call(glue, c.op_code, cv, a, out) >>> 0;
  if (r !== 0) {
    return { id, error: "nonzero return" };
  }
  const name = id + ".bin";
  fs.writeFileSync(nodePath.join(outputs, name), new Uint8Array(out.buffer, out.byteOffset, out.byteLength));
  return { id, output_file: name };
}

// 連鎖（TASK-1000）。query（k×1）との GEMM の出力 m 件を、部分 Top-k（top_k 件 × 8 バイト）へ渡す。
// どちらかの戻りが非 0 なら何も書かず error を返す（GEMM が失敗したら Top-k は呼ばない）。
function runChain(entry, glue, c, id, outputs) {
  const a = readF32(nodePath.join(c.inputs, c.a_file));
  const b = readF32(nodePath.join(c.inputs, c.b_file));
  const scores = new Float32Array(c.m);
  new Uint32Array(scores.buffer).fill(FILL_WORD);
  if (entry.gemm(glue, a, b, c.m, c.k, 1, scores) >>> 0 !== 0) {
    return { id, error: "nonzero return" };
  }
  const buf = new ArrayBuffer(c.top_k * 8);
  new Uint32Array(buf).fill(FILL_WORD);
  const out = new Uint8Array(buf);
  if (entry.topk(glue, scores, c.top_k, out) >>> 0 !== 0) {
    return { id, error: "nonzero return" };
  }
  const name = id + ".bin";
  fs.writeFileSync(nodePath.join(outputs, name), out);
  return { id, output_file: name };
}

// 生成の行の種類 → 実行する関数。入力由来の名前でプロパティを引かないよう Map で引く。
const RUNNERS = new Map([
  ["gemm", runGemm],
  ["topk", runTopk],
  ["elementwise", runElementwise],
  ["chain", runChain],
]);

function main(argv) {
  if (argv.length !== 6) {
    process.stderr.write(
      "usage: run-glue.cjs <scalar glue.js|-> <cases.json> <results> <simd128 glue.js|-> <inputs dir|-> <outputs dir>\n",
    );
    return 2;
  }
  const [scalarPath, casesPath, resultsPath, simdPath, inputsDir, outputsDir] = argv;
  const cases = JSON.parse(fs.readFileSync(casesPath, "utf8"));
  const glues = {
    scalar: scalarPath === "-" ? null : loadGlue(scalarPath),
    simd128: simdPath === "-" ? null : loadGlue(simdPath),
  };
  // manifest のケースは Map で引く（行の case でオブジェクトのプロパティを引かない）。
  const manifest = new Map();
  if (inputsDir !== "-") {
    const m = JSON.parse(fs.readFileSync(nodePath.join(inputsDir, "manifest.json"), "utf8"));
    for (const c of m.cases) {
      manifest.set(c.name, { ...c, inputs: inputsDir });
    }
  }
  const lines = [];
  for (const row of cases.rows) {
    const known = Object.prototype.hasOwnProperty.call(EXPORTS, row.export);
    if (!known) {
      lines.push(JSON.stringify({ id: row.id, error: "unknown export" }));
      continue;
    }
    const entry = EXPORTS[row.export];
    const glue = row.build === "simd128" ? glues.simd128 : glues.scalar;
    try {
      if (RUNNERS.has(entry.kind)) {
        lines.push(JSON.stringify(RUNNERS.get(entry.kind)(entry, glue, manifest.get(row.case), row.id, outputsDir)));
      } else {
        lines.push(JSON.stringify({ id: row.id, output: entry.call(glue, row) }));
      }
    } catch (e) {
      lines.push(JSON.stringify({ id: row.id, error: "call failed" }));
    }
  }
  fs.writeFileSync(resultsPath, lines.join("\n") + (lines.length > 0 ? "\n" : ""));
  return 0;
}

process.exitCode = main(process.argv.slice(2));
