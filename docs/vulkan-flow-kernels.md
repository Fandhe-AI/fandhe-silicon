# Vulkan の 2 つのフローの試験とカーネル（TASK-507）

単体試験のビルドだけが門の表に足すカーネルのうち、フローの試験のために作った 3 つのソースと変換の手順、
フローの試験の内容を置く頁。private spec 側の記録に従う（ポインタのみ）。

## 試験

`crates/contract/src/vulkan_flow_device_tests.rs` は、行列の積 → 加算 → Relu と、得点 → 部分 Top-k の 2 つのフローを、
`create_pipeline` と `dispatch_ex` で 1 回の投入にして流す。入力・CPU の参照・判定は、CUDA と Metal のフローの試験と同じ
共通の部品（`dispatch_flow`・`dispatch_flow_cases`）を使う。得点と 3 段の出力は T-1、部分 Top-k の併合は T-2 で照らす。
行列の積と Relu には、`test_kernels.rs` の行列の積と Relu のカーネルを使う。
加算と Relu は、組の数が `limits()` の `max_dispatch_dims` の x を超えるとき、束縛の `offset` をずらした dispatch に分ける
（投入は 1 回のまま）。加算と Relu の組は 64 スレッドで、上限が 65535 の device では 2048×2048 要素が 2 つに分かれる。

device の要る試験は `mod device` にあり、`#[ignore = "requires a Vulkan device"]` が付く。

| 試験 | 確かめること |
| ---- | ------------ |
| `vulkan_gemm_add_relu_odd_matches_reference`・`vulkan_gemm_add_relu_sq512_matches_reference`・`vulkan_gemm_add_relu_sq2048_matches_reference` | 37×41×53・512×512×512・2048×2048×2048 の 3 段の出力 |
| `vulkan_gemm_add_relu_in_parts_matches_reference` | 37×41×53 で、加算と Relu を 2 組ずつの切れに分けた 3 段の出力 |
| `vulkan_scores_and_topk_small_match_reference`・`vulkan_scores_and_topk_large_match_reference` | 文書 20000 と 100000（次元 128・クエリ 64）の得点と部分 Top-k |
| `flow_kernels_refuse_a_short_binding_before_recording` | 下の 3 つのカーネルの束縛を 1 つずつ 1 要素短くすると、`dispatch_ex` が断り、バッファは変わらない |

フローの 6 本は、試験の枠の判定を通すので、環境変数 `FANDHE_SILICON_TEST_MACHINE_COMBINATION` の指定が要る。
指定が無いと実行せずに失敗する。

```sh
FANDHE_SILICON_TEST_MACHINE_COMBINATION=vulkan-node-a \
    cargo test -p fandhe-silicon-contract --features backend-vulkan,native-blocking-wait,test-support \
    --lib vulkan_flow_device_tests -- --ignored --test-threads=1 --nocapture
```

## 語の列の作り方

道具は `glslangValidator` 11:16.2.0 と SPIRV-Tools v2026.1。下のソースをそれぞれ `<名前>.comp` に置いて、次で変換する。

```sh
glslangValidator -V --target-env vulkan1.3 -o <名前>.spv <名前>.comp
spirv-val --target-env vulkan1.3 <名前>.spv
```

語の列は `.spv` を 4 バイトずつリトルエンディアンの `u32` として並べた物。SPIR-V の版は 1.6、能力は `Shader` だけ。

| 定数（`test_kernels.rs`） | ソース | バイト数 | SHA-256 |
| ------------------------- | ------ | -------- | ------- |
| `EW_ADD_WORDS` | `ew_add.comp` | 2136 | `23050503255cfd31bd7fb9768831f3776979c2a01b44fc276a5f651c3f5da2b6` |
| `BATCH_SCORES_WORDS` | `batch_scores.comp` | 3312 | `ed4a1a0c1e27dd701338e1706095f27f023e92efdbc3d8c757bba56d5c5dc632` |
| `BATCH_TOPK_WORDS` | `batch_topk.comp` | 5860 | `caf1b4cfbe159bbbaf62557124676ec9c5f3bcad650b17bf5fac47138bbceb80` |

### `ew_add.comp`

```glsl
#version 450
// 束縛 0 と束縛 1 の要素ごとの和を束縛 2 へ書く。どの束縛の長さも超えない。
layout(local_size_x = 64) in;
layout(std430, binding = 0) readonly buffer A { float a[]; };
layout(std430, binding = 1) readonly buffer B { float b[]; };
layout(std430, binding = 2) writeonly buffer C { float c[]; };
layout(push_constant) uniform Dims { uint numel; } p;

void main() {
    uint i = gl_GlobalInvocationID.x;
    if (i < p.numel && i < uint(a.length()) && i < uint(b.length()) && i < uint(c.length())) {
        c[i] = a[i] + b[i];
    }
}
```

### `batch_scores.comp`

```glsl
#version 450
// scores[q * n_docs + doc] は、クエリ q と文書 doc の内積。0 から dim の昇順に fma で積む。
layout(local_size_x = 16, local_size_y = 16) in;
layout(std430, binding = 0) readonly buffer Queries { float queries[]; };
layout(std430, binding = 1) readonly buffer Docs { float docs[]; };
layout(std430, binding = 2) writeonly buffer Scores { float scores[]; };
layout(push_constant) uniform Dims { uint n_docs; uint dim; uint n_queries; } p;

void main() {
    uint doc = gl_GlobalInvocationID.x;
    uint q = gl_GlobalInvocationID.y;
    if (doc >= p.n_docs || q >= p.n_queries) {
        return;
    }
    float acc = 0.0;
    for (uint d = 0u; d < p.dim; ++d) {
        uint i = q * p.dim + d;
        uint j = doc * p.dim + d;
        if (i >= uint(queries.length()) || j >= uint(docs.length())) {
            return;
        }
        acc = fma(queries[i], docs[j], acc);
    }
    uint at = q * p.n_docs + doc;
    if (at < uint(scores.length())) {
        scores[at] = acc;
    }
}
```

### `batch_topk.comp`

```glsl
#version 450
// 組 q がクエリ q の得点の行を持ち、スレッド t は文書 t, t + 256, … のうち有限の得点から、
// 全順序の降順・同点は番号の昇順に k 件を選んで (q * 256 + t) * k から書く。
// 足りない枠は、得点が -inf、番号が 0xffffffff。得点はビットのまま読み書きする。
layout(local_size_x = 256) in;
layout(std430, binding = 0) readonly buffer Scores { uint scores[]; };
layout(std430, binding = 1) writeonly buffer CandVals { uint cand_vals[]; };
layout(std430, binding = 2) writeonly buffer CandIdx { uint cand_idx[]; };
layout(push_constant) uniform Dims { uint n_docs; uint k; } p;

const uint MAX_K = 16u;

uint order_key(uint u) {
    return (u & 0x80000000u) != 0u ? ~u : (u | 0x80000000u);
}

void main() {
    uint q = gl_WorkGroupID.x;
    uint t = gl_LocalInvocationID.x;
    uint k = min(p.k, MAX_K);
    if (k == 0u) {
        return;
    }
    uint vals[16];
    uint idxs[16];
    uint count = 0u;
    for (uint doc = t; doc < p.n_docs; doc += 256u) {
        uint at = q * p.n_docs + doc;
        if (at >= uint(scores.length())) {
            return;
        }
        uint v = scores[at];
        if ((v & 0x7f800000u) == 0x7f800000u) {
            continue;
        }
        uint key = order_key(v);
        uint pos = count;
        if (count == k) {
            if (key <= order_key(vals[k - 1u])) {
                continue;
            }
            pos = k - 1u;
        } else {
            count += 1u;
        }
        while (pos > 0u && key > order_key(vals[pos - 1u])) {
            vals[pos] = vals[pos - 1u];
            idxs[pos] = idxs[pos - 1u];
            pos -= 1u;
        }
        vals[pos] = v;
        idxs[pos] = doc;
    }
    uint base = (q * 256u + t) * k;
    for (uint j = 0u; j < k; ++j) {
        uint at = base + j;
        if (at >= uint(cand_vals.length()) || at >= uint(cand_idx.length())) {
            return;
        }
        cand_vals[at] = j < count ? vals[j] : 0xff800000u;
        cand_idx[at] = j < count ? idxs[j] : 0xffffffffu;
    }
}
```
