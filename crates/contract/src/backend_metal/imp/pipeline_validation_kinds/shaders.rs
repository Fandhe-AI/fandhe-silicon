//! Metal Performance Primitives の誤った使い方と、番地の空間の不正なキャストの種類（TASK-1571 のポインタ）。
//!
//! 候補ごとに MSL のソースと子プロセスを分ける。ソースには正しい形と不正な形の 2 つの入口があり、両方の
//! パイプラインを作れて、正しい形が通った後にだけ、
//! 不正な形を投入する。

use super::*;

/// 1 つの候補。`valid` と `invalid` は `source` の入口の名前。
struct Candidate {
    source: String,
    valid: &'static str,
    invalid: &'static str,
    /// 1 つの threadgroup のスレッド数。
    threads: u32,
}

/// 1 つの SIMD グループのスレッド数。
const SIMD_WIDTH: u32 = 32;

/// 入力の 16 個の数。先頭の 4 つが左の行列、8 番目からの 4 つが単位行列。
const INPUT: [f32; 16] = [
    1.0, 2.0, 3.0, 4.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0,
];

/// 2 行 2 列の積を求めるソース。`SCOPE` は積を分担するスレッドの範囲、`LEFT` は不正な形の左の行列の宣言に
/// 置き換える。範囲の全部のスレッドが同じ `run` を呼ぶ。
///
/// 外すのは読むだけの左の行列だけで、書き先はいつも正しい。
const MATMUL: &str = "#include <metal_stdlib>\n\
    #include <metal_tensor>\n\
    #include <MetalPerformancePrimitives/MetalPerformancePrimitives.h>\n\
    using namespace metal;\n\
    using namespace mpp;\n\
    typedef dextents<int, 2> Shape;\n\
    typedef tensor<device float, Shape, tensor_inline> Matrix;\n\
    void multiply(thread Matrix& left, device float* src, device float* dst) {\n\
        Matrix right(src + 8, Shape(2, 2));\n\
        Matrix product(dst, Shape(2, 2));\n\
        constexpr auto shape = tensor_ops::matmul2d_descriptor(2, 2);\n\
        tensor_ops::matmul2d<shape, SCOPE> operation;\n\
        operation.run(left, right, product);\n\
    }\n\
    kernel void matmul_valid(device float* src [[buffer(0)]], device float* dst [[buffer(1)]]) {\n\
        Matrix left(src, Shape(2, 2));\n\
        multiply(left, src, dst);\n\
    }\n\
    kernel void matmul_invalid(device float* src [[buffer(0)]], device float* dst [[buffer(1)]]) {\n\
        LEFT\n\
        multiply(left, src, dst);\n\
    }\n";

/// 総称の番地の空間のポインタを、関数を越えて受けてから特定の空間へ変換するソース。
///
/// 実体はいつも `thread` にある。変換したポインタは null と比べるだけで、読み書きしない。
/// `POINTER` は総称のポインタの型の書き方に置き換える。
const CAST: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    __attribute__((noinline)) bool as_thread(POINTER from) {\n\
        return static_cast<thread uint*>(from) != nullptr;\n\
    }\n\
    __attribute__((noinline)) bool as_device(POINTER from) {\n\
        return static_cast<device uint*>(from) != nullptr;\n\
    }\n\
    kernel void cast_valid(device const uint* src [[buffer(0)]], device uint* dst [[buffer(1)]]) {\n\
        uint value = src[0];\n\
        dst[0] = as_thread(&value) ? 1 : 2;\n\
    }\n\
    kernel void cast_invalid(device const uint* src [[buffer(0)]], device uint* dst [[buffer(1)]]) {\n\
        uint value = src[0];\n\
        dst[0] = as_device(&value) ? 1 : 2;\n\
    }\n";

/// メンバー関数の `this` を特定の空間へ変換するソース。変換したポインタは null と比べるだけ。
const CAST_THIS: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    struct Cell {\n\
        uint value;\n\
        __attribute__((noinline)) bool as_thread() {\n\
            return static_cast<thread Cell*>(this) != nullptr;\n\
        }\n\
        __attribute__((noinline)) bool as_device() {\n\
            return static_cast<device Cell*>(this) != nullptr;\n\
        }\n\
    };\n\
    kernel void cast_valid(device const uint* src [[buffer(0)]], device uint* dst [[buffer(1)]]) {\n\
        Cell cell = { src[0] };\n\
        dst[0] = cell.as_thread() ? 1 : 2;\n\
    }\n\
    kernel void cast_invalid(device const uint* src [[buffer(0)]], device uint* dst [[buffer(1)]]) {\n\
        Cell cell = { src[0] };\n\
        dst[0] = cell.as_device() ? 1 : 2;\n\
    }\n";

/// 行の間隔が行の長さより短い左の行列。
const SHORT_STRIDE: &str =
    "array<int, 2> strides = { 1, 1 }; Matrix left(src, Shape(2, 2), strides);";

/// 名前の候補。無ければ `None`。
fn candidate(kind: &str) -> Option<Candidate> {
    let matmul_in = |scope: &str, threads, left: &str| Candidate {
        source: MATMUL.replace("SCOPE", scope).replace("LEFT", left),
        valid: "matmul_valid",
        invalid: "matmul_invalid",
        threads,
    };
    let matmul = |left: &str| matmul_in("execution_thread", 1, left);
    let cast = |source: String| Candidate {
        source,
        valid: "cast_valid",
        invalid: "cast_invalid",
        threads: 1,
    };
    Some(match kind {
        // 行の間隔が行の長さより短い。`src` の範囲の中。
        "mpp/row-stride" => matmul(SHORT_STRIDE),
        // 同じ形を、1 つの SIMD グループの全部のスレッドで分担する。
        "mpp/simdgroup-row-stride" => matmul_in("execution_simdgroup", SIMD_WIDTH, SHORT_STRIDE),
        // 要素の境目に揃わない先頭。`src` の範囲の中。
        "mpp/alignment" => {
            matmul("Matrix left((device float*)((device uchar*)src + 1), Shape(2, 2));")
        }
        // 右の行列の行の数と合わない列の数。左も、余分に読まれうる右の 1 行も、`src` の範囲の中。
        "mpp/inner-extent" => matmul("Matrix left(src, Shape(3, 2));"),
        // 4 つの要素のうち後ろの 2 つ（8 バイト）が、`src` の終わりを越える。
        "mpp/past-end" => matmul("Matrix left(src + 14, Shape(2, 2));"),
        "cast/keyword" => cast(CAST.replace("POINTER", "__metal_generic uint*")),
        "cast/unqualified" => cast(CAST.replace("POINTER", "uint*")),
        "cast/this" => cast(CAST_THIS.to_owned()),
        _ => return None,
    })
}

/// 候補 `kind` の不正な形を流す。知らない名前なら `None`。
pub(super) fn observe(kind: &str, armed: &Armed<'_>) -> Option<Observation> {
    let candidate = candidate(kind)?;
    // 単位行列との積なので、左の行列の先頭の 2 つ。
    let product = [1.0f32, 2.0].map(f32::to_bits);
    let expected = if kind.starts_with("mpp/") {
        product
    } else {
        [1, 0]
    };
    Some(observe_candidate(&candidate, expected, armed).unwrap_or_else(|stopped| stopped))
}

/// 両方のパイプラインを作れて、正しい形が `expected` を書いた後にだけ、不正な形を投入する。
/// そうでなければ、投入せずに止まった結果を `Err` で返す。
fn observe_candidate(
    candidate: &Candidate,
    expected: [u32; 2],
    armed: &Armed<'_>,
) -> Result<Observation, Observation> {
    let bench = armed.bench;
    let create = |entry| bench.pipeline(&candidate.source, entry, &[0, 1]);
    let (valid, invalid) = (create(candidate.valid)?, create(candidate.invalid)?);
    let bytes: Vec<u8> = INPUT.iter().flat_map(|v| v.to_le_bytes()).collect();
    let src = buffer(&bench.device, &bytes);
    let dst = buffer(&bench.device, &[0; 16]);
    let bindings = [(0, &src), (1, &dst)];
    let submission = |pipeline| Submission {
        threads: candidate.threads,
        ..Submission::new(pipeline, &bindings)
    };
    bench.control(submission(&valid), &dst, |written| written == expected)?;
    Ok(armed.submit_invalid(true, submission(&invalid)))
}
