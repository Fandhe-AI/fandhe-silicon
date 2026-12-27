//! WGSL からパイプラインを作る試験が、背後実装をまたいで使う計算（TASK-1627・TASK-1629 のポインタ）。
//!
//! 契約の crate の単体試験のビルドの中にだけ置く。device に触らない。CPU の参照は feature `test-support` の `parity` を使う。

/// WGSL のソースと、その入口点の名前。
pub(crate) struct Computation {
    pub(crate) source: &'static str,
    pub(crate) entry_point: &'static str,
}

/// 行列積。番号 0・1 が左右の行列、2 が出力、3 が（行の数、内側の数、列の数）。
pub(crate) const MATRIX_PRODUCT: Computation = Computation {
    entry_point: "matrix_product",
    source: "
@group(0) @binding(0) var<storage, read> a: array<f32>;
@group(0) @binding(1) var<storage, read> b: array<f32>;
@group(0) @binding(2) var<storage, read_write> c: array<f32>;
@group(0) @binding(3) var<storage, read> size: vec3<u32>;
@compute @workgroup_size(4, 4, 1)
fn matrix_product(@builtin(global_invocation_id) id: vec3<u32>) {
    let row = id.y;
    let column = id.x;
    if (row >= size.x || column >= size.z) { return; }
    var sum = 0.0;
    for (var k = 0u; k < size.y; k++) {
        sum = fma(a[row * size.y + k], b[k * size.z + column], sum);
    }
    c[row * size.z + column] = sum;
}
",
};

/// 要素ごとの計算。番号 0・1 が入力、2 が出力、3 が要素の数。
pub(crate) const ELEMENTWISE: Computation = Computation {
    entry_point: "elementwise",
    source: "
@group(0) @binding(0) var<storage, read> x: array<f32>;
@group(0) @binding(1) var<storage, read> y: array<f32>;
@group(0) @binding(2) var<storage, read_write> z: array<f32>;
@group(0) @binding(3) var<storage, read> count: u32;
@compute @workgroup_size(8)
fn elementwise(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if (i >= count) { return; }
    let p = x[i];
    let q = y[i];
    z[i] = select(fma(p, q, 1.0), tanh(p) + sqrt(abs(q)), p < q);
}
",
};

/// 行ごとの上位 k 個。1 スレッドが 1 行を持つ。番号 0 が入力、1 が値、2 が列の番号、3 が（行の数、列の数、k）。k は 8 まで。
/// 値の降順で、同じ値は列の番号の小さい方が先。
pub(crate) const TOP_K: Computation = Computation {
    entry_point: "top_k",
    source: "
const MAX_K = 8u;
@group(0) @binding(0) var<storage, read> values: array<f32>;
@group(0) @binding(1) var<storage, read_write> top_values: array<f32>;
@group(0) @binding(2) var<storage, read_write> top_indices: array<u32>;
@group(0) @binding(3) var<storage, read> size: vec3<u32>;
@compute @workgroup_size(1)
fn top_k(@builtin(global_invocation_id) id: vec3<u32>) {
    let row = id.x;
    if (row >= size.x) { return; }
    let k = min(size.z, MAX_K);
    var best: array<f32, MAX_K>;
    var place: array<u32, MAX_K>;
    var count = 0u;
    for (var column = 0u; column < size.y; column++) {
        let value = values[row * size.y + column];
        var slot = count;
        while (slot > 0u && best[slot - 1u] < value) {
            if (slot < k) {
                best[slot] = best[slot - 1u];
                place[slot] = place[slot - 1u];
            }
            slot--;
        }
        if (slot < k) {
            best[slot] = value;
            place[slot] = column;
            count = min(count + 1u, k);
        }
    }
    for (var rank = 0u; rank < count; rank++) {
        top_values[row * size.z + rank] = best[rank];
        top_indices[row * size.z + rank] = place[rank];
    }
}
",
};

/// 組み込み値の 5 つを、スレッドごとの 13 語に書く。番号 0 が出力。添字の式は `groups` が `[2, 1, 2]` の投入を前提にする。
pub(crate) const BUILTIN_VALUES: Computation = Computation {
    entry_point: "builtin_values",
    source: "
@group(0) @binding(0) var<storage, read_write> out: array<u32>;
@compute @workgroup_size(2, 3, 1)
fn builtin_values(@builtin(global_invocation_id) id: vec3u, @builtin(workgroup_id) at: vec3u,
    @builtin(local_invocation_id) inner: vec3u, @builtin(num_workgroups) all_groups: vec3u,
    @builtin(local_invocation_index) flat: u32) {
    let start = (id.x + 4u * (id.y + 3u * id.z)) * 13u;
    out[start] = id.x;
    out[start + 1u] = id.y;
    out[start + 2u] = id.z;
    out[start + 3u] = at.x;
    out[start + 4u] = at.y;
    out[start + 5u] = at.z;
    out[start + 6u] = inner.x;
    out[start + 7u] = inner.y;
    out[start + 8u] = inner.z;
    out[start + 9u] = all_groups.x;
    out[start + 10u] = all_groups.y;
    out[start + 11u] = all_groups.z;
    out[start + 12u] = flat;
}
",
};

/// 出力の綴りを広く使うソース。パイプラインの作成だけに使い、投入しない。
pub(crate) const SPELLINGS: Computation = Computation {
    entry_point: "main",
    source: "
struct Pair { x: vec2f, y: i32 }
struct Tail { head: vec4u, rest: array<vec3f> }
@group(0) @binding(0) var<storage, read_write> f: array<f32>;
@group(0) @binding(1) var<storage, read_write> i: array<i32>;
@group(0) @binding(2) var<storage, read_write> u: array<u32>;
@group(0) @binding(3) var<storage, read_write> pairs: array<Pair>;
@group(0) @binding(4) var<storage, read_write> tail: Tail;
var<private> kept: vec3f = vec3f(1.0, 2.0, 3.0);
fn mixed(a: f32, n: i32) -> vec3f { kept.x += a; pairs[n].y = n; return kept * a; }
@compute @workgroup_size(2, 3, 1)
fn main(@builtin(global_invocation_id) id: vec3u, @builtin(workgroup_id) at: vec3u,
    @builtin(num_workgroups) all_groups: vec3u, @builtin(local_invocation_id) inner: vec3u,
    @builtin(local_invocation_index) flat: u32) {
    let v = f[flat];
    let n = i[flat];
    let k = u[flat];
    u[0] = id.x + at.y * all_groups.z + inner[1] + flat;
    f[0] = abs(v) + floor(v) + ceil(v) + trunc(v) + round(v) + fract(v) + fma(v, v, v) + mix(v, 2.0, v);
    f[1] = min(v, 1.0) + max(v, 2.0) + clamp(v, 0.0, 1.0) + saturate(v) + sign(v) + step(1.0, v);
    f[2] = sqrt(v) + inverseSqrt(v) + exp(v) + exp2(v) + log(v) + log2(v) + pow(v, v);
    f[3] = sin(v) + cos(v) + tan(v) + tanh(v);
    f[4] = mixed(v, n).y + tail.rest[n].z;
    tail.rest[k] = kept;
    tail.head = vec4u(k, 1u, 2u, 3u);
    pairs[k].x[n] = v;
    i[0] = n / 3 + n % 5 - (n << k) + (n >> 2u);
    u[1] = k / k + k % 7u;
    i[1] = i32(v);
    u[2] = u32(v);
    f[5] = f32(n) + f32(k) + select(0.0, 1.0, v < 2.0);
    u[3] = bitcast<u32>(v);
    i[2] = bitcast<i32>(v);
    f[6] = bitcast<f32>(k) + bitcast<f32>(n);
    let m = mat2x3f(v, 1.0, 2.0, 3.0, 4.0, 5.0);
    f[7] = dot(m * vec2f(v, 1.0), kept) + m[k].x;
    var list: array<vec2i, 3>;
    list[k].y = n;
    var copied = list;
    copied[1][k] = 4;
    i[3] = copied[n].x + list[0].y;
    for (var c = 0u; c < k; c++) { if (c == 3u) { continue; } else if (c > 9u) { break; } f[8] += 1.0; }
    var c = 0;
    loop { if (c > 4) { break; } continuing { c++; break if c < -1; } }
    switch (n) { case 1, 2: { f[9] = 1.0; } case 3: { return; } default: { f[9] = 2.0; } }
    while ((f[9] < 3.0 && k != 0u) || n == 1) { f[9] = f[9] * 2.0; }
}
",
};

/// 段の違う入口点を持つソース。compute の入口点は `k`。
pub(crate) const STAGES: Computation = Computation {
    entry_point: "k",
    source: "
@vertex fn place() -> @builtin(position) vec4f { return vec4f(); }
@fragment fn shade() {}
@compute @workgroup_size(1) fn k() {}
",
};

/// `STAGES` で断る入口点の名前と、理由の末尾の句。
pub(crate) const REJECTED_STAGES: [(&str, &str); 3] = [
    ("missing", "entry point not found"),
    ("place", "entry point is a vertex stage, not compute"),
    ("shade", "entry point is a fragment stage, not compute"),
];

/// 投入 1 回分の入力・起動の形と、投入の後の中身の照らし。
#[cfg(feature = "test-support")]
pub(crate) mod cases {
    use super::{BUILTIN_VALUES, Computation, ELEMENTWISE, MATRIX_PRODUCT, TOP_K};
    use fandhe_silicon_core::parity::cpu_reference::reference_gemm_f32;
    use fandhe_silicon_core::parity::gemm_inputs::SplitMix64;
    use fandhe_silicon_core::parity::tolerance::{T1, compare_f32};
    use fandhe_silicon_core::parity::topk::reference_topk_f32;

    /// 入力を作る擬似乱数の seed。
    const SEED: u64 = 0x5EED_0C0D_0000_0001;

    /// 投入 1 回分。
    pub(crate) struct Case {
        pub(crate) computation: &'static Computation,
        /// 番号 0 から順の、投入の前のバッファの中身。出力は 0。
        pub(crate) buffers: Vec<Vec<u32>>,
        pub(crate) groups: [u32; 3],
        pub(crate) threads: [u32; 3],
        /// 出力の番号と参照。
        expected: Vec<(usize, Expected)>,
    }

    /// 出力 1 つの参照。
    enum Expected {
        /// 許容 `T1` の中の `f32`。
        Near(Vec<f32>),
        /// ビットで同じ語。
        Same(Vec<u32>),
    }

    fn bits(values: &[f32]) -> Vec<u32> {
        values.iter().map(|v| v.to_bits()).collect()
    }

    /// `[-1, 1)` の値を `len` 個。
    fn inputs(rng: &mut SplitMix64, len: u32) -> Vec<f32> {
        (0..len).map(|_| rng.next_signed_unit_f32()).collect()
    }

    impl Case {
        /// 番号 0 から順の、投入の後のバッファの中身を照らす。出力は参照と、ほかは投入の前と比べる。
        pub(crate) fn check(&self, after: &[Vec<u32>]) -> Result<(), String> {
            let entry_point = self.computation.entry_point;
            if after.len() != self.buffers.len() {
                return Err(format!("{entry_point}: the number of buffers differs"));
            }
            for (slot, (before, after)) in self.buffers.iter().zip(after).enumerate() {
                let expected = self.expected.iter().find(|(n, _)| *n == slot);
                let matched = match expected {
                    Some((_, Expected::Near(reference))) => {
                        let actual: Vec<f32> = after.iter().map(|w| f32::from_bits(*w)).collect();
                        compare_f32(reference, &actual, T1).is_ok_and(|c| c.is_match())
                    }
                    Some((_, Expected::Same(reference))) => reference == after,
                    None => before == after,
                };
                if !matched {
                    return Err(format!("{entry_point}: buffer {slot} differs"));
                }
            }
            Ok(())
        }
    }

    /// `rows` × `inner` と `inner` × `columns` の積。
    pub(crate) fn matrix_product(rows: u32, inner: u32, columns: u32) -> Case {
        let mut rng = SplitMix64::new(SEED);
        let a = inputs(&mut rng, rows * inner);
        let b = inputs(&mut rng, inner * columns);
        let [m, k, n] = [rows, inner, columns].map(|v| v as usize);
        let product = reference_gemm_f32(&a, &b, m, k, n).expect("reference");
        Case {
            computation: &MATRIX_PRODUCT,
            buffers: vec![
                bits(&a),
                bits(&b),
                vec![0; product.len()],
                vec![rows, inner, columns],
            ],
            groups: [columns.div_ceil(4), rows.div_ceil(4), 1],
            threads: [4, 4, 1],
            expected: vec![(2, Expected::Near(product))],
        }
    }

    /// `count` 個の要素ごとの計算。
    pub(crate) fn elementwise(count: u32) -> Case {
        let mut rng = SplitMix64::new(SEED);
        let x = inputs(&mut rng, count);
        let y = inputs(&mut rng, count);
        let z = x.iter().zip(&y).map(|(p, q)| {
            if p < q {
                p.tanh() + q.abs().sqrt()
            } else {
                p.mul_add(*q, 1.0)
            }
        });
        let z = z.collect();
        Case {
            computation: &ELEMENTWISE,
            buffers: vec![bits(&x), bits(&y), vec![0; x.len()], vec![count]],
            groups: [count.div_ceil(8), 1, 1],
            threads: [8, 1, 1],
            expected: vec![(2, Expected::Near(z))],
        }
    }

    /// `rows` 行 `columns` 列の、行ごとの上位 `k` 個。`k` は 8 と `columns` を超えない。行の最も大きい値は 2 か所にある。
    pub(crate) fn top_k(rows: u32, columns: u32, k: u32) -> Case {
        assert!(k <= 8 && k <= columns && columns >= 2);
        let mut rng = SplitMix64::new(SEED);
        let mut values = inputs(&mut rng, rows * columns);
        let (mut top_values, mut top_indices) = (Vec::new(), Vec::new());
        for row in values.chunks_exact_mut(columns as usize) {
            row[1] = 2.0;
            row[columns as usize - 1] = 2.0;
            for entry in reference_topk_f32(row, k as usize).expect("reference") {
                top_values.push(entry.score_bits());
                top_indices.push(entry.slot());
            }
        }
        let zeros = vec![0; top_values.len()];
        Case {
            computation: &TOP_K,
            buffers: vec![bits(&values), zeros.clone(), zeros, vec![rows, columns, k]],
            groups: [rows, 1, 1],
            threads: [1, 1, 1],
            expected: vec![
                (1, Expected::Same(top_values)),
                (2, Expected::Same(top_indices)),
            ],
        }
    }

    /// 組み込み値の 5 つ。
    pub(crate) fn builtin_values() -> Case {
        let (groups, threads) = ([2, 1, 2], [2, 3, 1]);
        let mut words = Vec::new();
        for z in 0..2 {
            for y in 0..3 {
                for x in 0..4 {
                    let (at, inner) = ([x / 2, 0, z], [x % 2, y, 0]);
                    for value in [[x, y, z], at, inner, groups] {
                        words.extend(value);
                    }
                    words.push(inner[0] + 2 * inner[1]);
                }
            }
        }
        Case {
            computation: &BUILTIN_VALUES,
            buffers: vec![vec![0; words.len()]],
            groups,
            threads,
            expected: vec![(0, Expected::Same(words))],
        }
    }

    /// 参照と同じ中身は通り、出力か入力の 1 語が変わるか、長さか数が違えば断る。
    #[test]
    fn only_the_reference_is_accepted() {
        for case in [
            matrix_product(5, 7, 9),
            elementwise(37),
            top_k(3, 40, 5),
            builtin_values(),
        ] {
            let mut done = case.buffers.clone();
            assert!(case.check(&done).is_err());
            for (slot, expected) in &case.expected {
                done[*slot] = match expected {
                    Expected::Near(values) => bits(values),
                    Expected::Same(words) => words.clone(),
                };
            }
            assert_eq!(case.check(&done), Ok(()));
            for slot in 0..done.len() {
                let mut changed = done.clone();
                changed[slot][0] ^= 0x0080_0000;
                assert!(case.check(&changed).is_err(), "{slot}");
                let mut short = done.clone();
                short[slot].pop();
                assert!(case.check(&short).is_err(), "{slot}");
            }
            assert!(case.check(&done[1..]).is_err());
        }
    }

    /// 参照の値の並びを、手で求めた値と照らす。
    #[test]
    fn the_references_have_the_expected_shape() {
        let case = top_k(2, 9, 3);
        let Expected::Same(indices) = &case.expected[1].1 else {
            panic!("indices are words");
        };
        assert_eq!([indices[0], indices[1]], [1, 8]);
        assert_eq!([indices[3], indices[4]], [1, 8]);
        let case = builtin_values();
        let Expected::Same(words) = &case.expected[0].1 else {
            panic!("builtin values are words");
        };
        assert_eq!(words.len(), 24 * 13);
        assert_eq!(words[13..26], [1, 0, 0, 0, 0, 0, 1, 0, 0, 2, 1, 2, 1]);
        assert_eq!(words[23 * 13..], [3, 2, 1, 1, 0, 1, 1, 2, 0, 2, 1, 2, 5]);
        for case in [matrix_product(5, 7, 9), elementwise(37)] {
            let covered = [0, 1].map(|axis| case.groups[axis] * case.threads[axis]);
            let needed = if case.threads[1] == 4 {
                [9, 5]
            } else {
                [37, 1]
            };
            assert!((0..2).all(|axis| covered[axis] >= needed[axis]));
        }
    }
}
