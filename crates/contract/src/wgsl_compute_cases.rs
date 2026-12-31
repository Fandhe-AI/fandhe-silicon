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

/// 束縛した範囲の外の添字で読み書きする。番号 2 の 1 組の `.x` が番号 0 と番号 1 の配列の添字で、`.y` が番号 3 の `list.rows` の添字。
/// 番号 0 は読みだけ、1 は書きだけ、3 は配列の前に欄がある構造体の読み書きで、4 が読めた値。
pub(crate) const OUTSIDE_ELEMENTS: Computation = Computation {
    entry_point: "outside_elements",
    source: "
struct List { head: vec2<u32>, rows: array<vec4<u32>> }
@group(0) @binding(0) var<storage, read> values: array<u32>;
@group(0) @binding(1) var<storage, read_write> written: array<u32>;
@group(0) @binding(2) var<storage, read> indices: array<vec2<i32>>;
@group(0) @binding(3) var<storage, read_write> list: List;
@group(0) @binding(4) var<storage, read_write> loaded: array<vec2<u32>>;
@compute @workgroup_size(1)
fn outside_elements(@builtin(global_invocation_id) id: vec3<u32>) {
    let element = indices[id.x].x;
    let row = indices[id.x].y;
    loaded[id.x] = vec2<u32>(values[element], list.rows[row].w);
    written[element] = id.x + 1u;
    list.rows[row] = vec4<u32>(id.x + 1u);
}
",
};

/// 個数の決まった配列・ベクトルと、関数の中の変数を、番号 2 の添字で読み書きする。
/// 番号 0 は読みだけ、1 は書きだけ、3 が 1 スレッドあたり 8 語の読めた値。
pub(crate) const OUTSIDE_FIXED: Computation = Computation {
    entry_point: "outside_fixed",
    source: "
struct Block { first: u32, items: array<u32, 4>, last: u32, grid: array<vec2<u32>, 2>, pair: vec2<u32> }
@group(0) @binding(0) var<storage, read> block: Block;
@group(0) @binding(1) var<storage, read_write> written: Block;
@group(0) @binding(2) var<storage, read> indices: array<i32>;
@group(0) @binding(3) var<storage, read_write> loaded: array<array<u32, 8>>;
var<private> kept: array<u32, 3> = array<u32, 3>(11u, 12u, 13u);
@compute @workgroup_size(1)
fn outside_fixed(@builtin(global_invocation_id) id: vec3<u32>) {
    let at = indices[id.x];
    var local = array<u32, 4>(21u, 22u, 23u, 24u);
    var parts = vec3<u32>(31u, 32u, 33u);
    local[at] = 5u;
    parts[at] = 6u;
    kept[at] = 7u;
    loaded[id.x][0] = block.items[at];
    loaded[id.x][1] = block.grid[at].y;
    loaded[id.x][2] = block.pair[at];
    loaded[id.x][3] = local[at] + parts[at] * 256u + kept[at] * 65536u;
    loaded[id.x][4] = local[0] + local[1] + local[2] + local[3];
    loaded[id.x][5] = parts.x + parts.y + parts.z;
    loaded[id.x][6] = kept[0] + kept[1] + kept[2];
    written.items[at] = id.x + 1u;
    written.grid[at].y = id.x + 1u;
    written.pair[at] = id.x + 1u;
}
",
};

/// 番号 2 の始まりから終わりの手前までを、`for`・`while`・`loop` が 1 回ずつ通る。範囲の外の添字は、終わる繰り返しの中にある。
/// 番号 0 は読みだけ、1 は読み書き、3 が 3 つの繰り返しの（和、0 が読めた回数）。
pub(crate) const OUTSIDE_LOOPS: Computation = Computation {
    entry_point: "outside_loops",
    source: "
@group(0) @binding(0) var<storage, read> values: array<u32>;
@group(0) @binding(1) var<storage, read_write> written: array<u32>;
@group(0) @binding(2) var<storage, read> limits: vec2<i32>;
@group(0) @binding(3) var<storage, read_write> totals: array<vec2<u32>, 3>;
@compute @workgroup_size(1)
fn outside_loops() {
    for (var i = limits.x; i < limits.y; i++) {
        let value = values[i];
        totals[0] += vec2<u32>(value, select(0u, 1u, value == 0u));
        written[i] = value + 1u;
    }
    var j = limits.y;
    while (j > limits.x) {
        j--;
        let value = written[j];
        totals[1] += vec2<u32>(value, select(0u, 1u, value == 0u));
        written[j] += 3u;
    }
    loop {
        if (j >= limits.y) { break; }
        let value = written[j];
        totals[2] += vec2<u32>(value, select(0u, 1u, value == 0u));
        written[j] = value * 2u + 1u;
        continuing { j++; }
    }
}
",
};

/// 関数の中のポインタを通して、番号 2 の 1 組の `.x` を `rows` と `values` の添字、`.y` を `cells` の添字にして読み書きする。
/// 組そのものも、ポインタに直接付けた swizzle で入れ替えて読む。
/// `at` は、ポインタを作った後で書き換える。番号 0 は読みだけ、1 は読み書き、3 が 1 スレッドあたり 4 語の読めた値。
pub(crate) const THROUGH_POINTERS: Computation = Computation {
    entry_point: "through_pointers",
    source: "
requires pointer_composite_access;
struct Row { tag: u32, cells: array<u32, 3> }
@group(0) @binding(0) var<storage, read> values: array<u32>;
@group(0) @binding(1) var<storage, read_write> rows: array<Row>;
@group(0) @binding(2) var<storage, read> indices: array<vec2<i32>>;
@group(0) @binding(3) var<storage, read_write> loaded: array<array<u32, 4>>;
var<private> kept: array<u32, 3> = array<u32, 3>(11u, 12u, 13u);
@compute @workgroup_size(1)
fn through_pointers(@builtin(global_invocation_id) id: vec3<u32>) {
    let pair = &indices[id.x];
    let swapped = pair.yx;
    var at = swapped.y;
    let cell = swapped.x;
    var local = array<u32, 4>(21u, 22u, 23u, 24u);
    let value = &values[at];
    let row = &rows[at];
    let slot = &local[at];
    let whole = &kept;
    let seen = &loaded[id.x];
    at = 0;
    seen[0] = *value;
    seen[1] = row.tag + row.cells[cell];
    row.tag += id.x + 1u;
    (*row).cells[cell] = id.x + 1u;
    *slot = 5u;
    (*slot)++;
    whole[cell] += 100u;
    (*seen)[2] = *slot * 256u + (*whole)[cell];
    seen[3] = local[0] + local[1] + local[2] + local[3] + kept[0] + kept[1] + kept[2];
}
",
};

/// 束縛の前後と、束縛しないバッファに置く語。計算の入力と参照には現れない。
#[cfg(feature = "test-support")]
pub(crate) const MARK: u32 = 0x4b4b_4b4b;

/// 範囲の外の添字が束縛の前へ出る距離の上限（語）。これ以上の印を束縛の前に置けば、検査の無いカーネルでも確保の中に収まる。
#[cfg(feature = "test-support")]
pub(crate) const REACH: usize = 64;

/// 投入 1 回分の入力・起動の形と、投入の後の中身の照らし。
#[cfg(feature = "test-support")]
pub(crate) mod cases {
    use super::{
        BUILTIN_VALUES, Computation, ELEMENTWISE, MARK, MATRIX_PRODUCT, OUTSIDE_ELEMENTS,
        OUTSIDE_FIXED, OUTSIDE_LOOPS, REACH, THROUGH_POINTERS, TOP_K,
    };
    use fandhe_silicon_core::parity::cpu_reference::reference_gemm_f32;
    use fandhe_silicon_core::parity::gemm_inputs::SplitMix64;
    use fandhe_silicon_core::parity::tolerance::{T1, compare_f32};
    use fandhe_silicon_core::parity::topk::reference_topk_f32;

    /// 入力を作る擬似乱数の seed。
    const SEED: u64 = 0x5EED_0C0D_0000_0001;

    /// 投入 1 回分。
    pub(crate) struct Case {
        pub(crate) computation: &'static Computation,
        /// 番号 0 から順の、投入の前のバッファの中身。出力の初めの値は投入ごとに決め、0 とは限らない。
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

    impl Case {
        /// 範囲の検査なしの投入の後の中身を照らす。範囲の中の値は決まらないので、出力は印の語が無いことだけを、
        /// ほかは投入の前と同じことを見る。
        pub(crate) fn check_contained(&self, after: &[Vec<u32>]) -> Result<(), String> {
            let entry_point = self.computation.entry_point;
            if after.len() != self.buffers.len() {
                return Err(format!("{entry_point}: the number of buffers differs"));
            }
            for (slot, (before, after)) in self.buffers.iter().zip(after).enumerate() {
                let output = self.expected.iter().any(|(n, _)| *n == slot);
                let kept = if output {
                    before.len() == after.len() && !after.contains(&MARK)
                } else {
                    before == after
                };
                if !kept {
                    return Err(format!("{entry_point}: buffer {slot} was reached"));
                }
            }
            Ok(())
        }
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

    /// 束縛した範囲の外の添字を持つ投入。この順に流し、合わなければ次を流さない。
    ///
    /// 前の 3 つは、バッファの添字の検査が無くても、束縛の前の `REACH` 語と確保の終わりの間に収まる。後の 2 つは確保の終わりを 256 バイトまで超える。
    pub(crate) fn outside() -> [Case; 5] {
        [
            outside_fixed(),
            outside_elements(0),
            outside_loops(0),
            outside_elements(64),
            outside_loops(64),
        ]
    }

    /// `outside` の添字を、同じ順で 1 回の投入に 1 スレッド分ずつ持たせた投入。繰り返しの投入は `outside` と同じ。
    ///
    /// 範囲の検査なしの投入に使う。寄せた添字は別のスレッドと同じ要素に当たり得るので、同じ投入に 2 つ以上のスレッドを置かない。
    pub(crate) fn outside_one_thread_at_a_time() -> Vec<Case> {
        let fixed = fixed_indices().into_iter().map(|at| fixed_case(&[at]));
        let elements = |beyond| {
            element_pairs(beyond)
                .into_iter()
                .map(|pair| elements_case(&[pair]))
        };
        fixed
            .chain(elements(0))
            .chain([outside_loops(0)])
            .chain(elements(64))
            .chain([outside_loops(64)])
            .collect()
    }

    /// 0 でなく `MARK` でもない語を `len` 個。
    fn words(len: usize) -> Vec<u32> {
        let mut rng = SplitMix64::new(SEED);
        inputs(&mut rng, u32::try_from(len).expect("len"))
            .iter()
            .map(|v| v.to_bits() & 0x00ff_ffff | 1)
            .collect()
    }

    /// 符号つきの添字 `at` が `len` の中なら、その位置。
    fn inside(at: i32, len: usize) -> Option<usize> {
        usize::try_from(at).ok().filter(|at| *at < len)
    }

    /// 1 スレッドが 1 つずつ持つ計算の起動の形。
    fn one_thread_per(indices: usize) -> [u32; 3] {
        [u32::try_from(indices).expect("indices"), 1, 1]
    }

    /// 長さを書かない配列。添字は、束縛の前の `REACH` 語の中と範囲の中と、終わりから `beyond` 語の中。
    ///
    /// 構造体の配列の最後の要素は、2 語だけが範囲に入る。`beyond` が 0 なら、この要素には触らない。
    fn outside_elements(beyond: u16) -> Case {
        elements_case(&element_pairs(beyond))
    }

    /// `outside_elements` の番号 2 の組。
    fn element_pairs(beyond: u16) -> Vec<[i32; 2]> {
        let mut pairs: Vec<[i32; 2]> = (-8..0).map(|at| [at, at]).collect();
        pairs.extend([[0, 0], [1, 1], [31, 3], [63, 5]]);
        pairs.extend((0..i32::from(beyond)).map(|k| [64 + k, 6 + k / 4]));
        pairs
    }

    /// `pairs` を 1 組ずつ持つスレッドで流す `outside_elements` の投入。
    fn elements_case(pairs: &[[i32; 2]]) -> Case {
        const ROWS: usize = 6;
        let values = words(64);
        let mut written = words(64);
        let mut list = words(4 + 4 * ROWS + 2);
        let mut loaded = Vec::new();
        for (thread, [element, row]) in (1..).zip(pairs) {
            let element = inside(*element, values.len());
            let row = inside(*row, ROWS).map(|row| 4 + 4 * row);
            loaded.push(element.map_or(0, |at| values[at]));
            loaded.push(row.map_or(0, |at| list[at + 3]));
            if let Some(at) = element {
                written[at] = thread;
            }
            if let Some(at) = row {
                list[at..at + 4].fill(thread);
            }
        }
        let indices = pairs.iter().flatten().map(|at| at.cast_unsigned());
        Case {
            computation: &OUTSIDE_ELEMENTS,
            buffers: vec![
                values.clone(),
                words(64),
                indices.collect(),
                words(list.len()),
                vec![0x5a5a_5a5a; loaded.len()],
            ],
            groups: one_thread_per(pairs.len()),
            threads: [1, 1, 1],
            expected: vec![
                (1, Expected::Same(written)),
                (3, Expected::Same(list)),
                (4, Expected::Same(loaded)),
            ],
        }
    }

    /// 個数の決まった配列とベクトル。どの添字も、束縛の前の `REACH` 語か、型より後ろの語までに収まる。
    fn outside_fixed() -> Case {
        fixed_case(&fixed_indices())
    }

    /// `outside_fixed` の番号 2 の添字。
    fn fixed_indices() -> Vec<i32> {
        (-8..24).collect()
    }

    /// `indices` を 1 つずつ持つスレッドで流す `outside_fixed` の投入。
    fn fixed_case(indices: &[i32]) -> Case {
        const LEN: usize = 12 + 64;
        // `items`・`grid`・`pair` の始まりの語。
        const ITEMS: usize = 1;
        const GRID: usize = 6;
        const PAIR: usize = 10;
        let block = words(LEN);
        let mut written = words(LEN);
        let mut loaded = Vec::new();
        for (thread, at) in (1..).zip(indices) {
            let (two, three, four) = (inside(*at, 2), inside(*at, 3), inside(*at, 4));
            let mut local = [21, 22, 23, 24];
            let mut parts = [31, 32, 33];
            let mut kept = [11, 12, 13];
            let mut taken = 0;
            if let Some(at) = four {
                local[at] = 5;
                taken += 5;
                written[ITEMS + at] = thread;
            }
            if let Some(at) = three {
                parts[at] = 6;
                kept[at] = 7;
                taken += 6 * 256 + 7 * 65536;
            }
            if let Some(at) = two {
                written[GRID + 2 * at + 1] = thread;
                written[PAIR + at] = thread;
            }
            loaded.extend([
                four.map_or(0, |at| block[ITEMS + at]),
                two.map_or(0, |at| block[GRID + 2 * at + 1]),
                two.map_or(0, |at| block[PAIR + at]),
                taken,
                local.iter().sum(),
                parts.iter().sum(),
                kept.iter().sum(),
                0x5a5a_5a5a,
            ]);
        }
        Case {
            computation: &OUTSIDE_FIXED,
            buffers: vec![
                block,
                words(LEN),
                indices.iter().map(|at| at.cast_unsigned()).collect(),
                vec![0x5a5a_5a5a; loaded.len()],
            ],
            groups: one_thread_per(indices.len()),
            threads: [1, 1, 1],
            expected: vec![(1, Expected::Same(written)), (3, Expected::Same(loaded))],
        }
    }

    /// 終わる 3 つの繰り返し。添字は、束縛の前の `REACH` 語から、終わりから `beyond` 語まで。
    fn outside_loops(beyond: u16) -> Case {
        let values = words(64);
        let (reach, beyond) = (i32::try_from(REACH).expect("REACH"), i32::from(beyond));
        let limits = [-reach, 64 + beyond].map(i32::cast_unsigned);
        let outside = (reach + beyond).cast_unsigned();
        let sum = |words: &[u32]| {
            words
                .iter()
                .fold(0_u32, |sum, word| sum.wrapping_add(*word))
        };
        let first: Vec<u32> = values.iter().map(|value| value + 1).collect();
        let second: Vec<u32> = first.iter().map(|value| value + 3).collect();
        let written = second.iter().map(|value| value * 2 + 1).collect();
        let totals = [&values, &first, &second].map(|words| [sum(words), outside]);
        Case {
            computation: &OUTSIDE_LOOPS,
            buffers: vec![
                values.clone(),
                vec![0; values.len()],
                limits.to_vec(),
                vec![0; 6],
            ],
            groups: [1, 1, 1],
            threads: [1, 1, 1],
            expected: vec![
                (1, Expected::Same(written)),
                (3, Expected::Same(totals.concat())),
            ],
        }
    }

    /// ポインタを通した読み書き。`at` と `cell` の中と外の組を、1 スレッドが 1 つずつ持つ。
    ///
    /// 中の `at` はどれも違うので、`rows` の書きは重ならない。外へ出る距離は `REACH` 語と確保の終わりから 256 バイトまで。
    pub(crate) fn through_pointers() -> Case {
        through_pointers_case(&pointer_pairs())
    }

    /// `through_pointers` の番号 2 の組。
    fn pointer_pairs() -> Vec<[i32; 2]> {
        (-8..12).map(|at: i32| [at, at.rem_euclid(5) - 1]).collect()
    }

    /// `pairs` を 1 組ずつ持つスレッドで流す `through_pointers` の投入と、その参照。
    fn through_pointers_case(pairs: &[[i32; 2]]) -> Case {
        const ROWS: usize = 8;
        // `Row` の語数。先頭が `tag` で、続きが `cells`。
        const ROW: usize = 4;
        let values = words(ROWS);
        let mut rows = words(ROWS * ROW);
        let initial = rows.clone();
        let mut loaded = Vec::new();
        for (thread, [at, cell]) in (1..).zip(pairs) {
            let row = inside(*at, ROWS).map(|at| ROW * at);
            let in_cells = inside(*cell, 3);
            let element = row.zip(in_cells).map(|(row, cell)| row + 1 + cell);
            let mut local: [u32; 4] = [21, 22, 23, 24];
            let mut kept: [u32; 3] = [11, 12, 13];
            let value = inside(*at, ROWS).map_or(0, |at| values[at]);
            let tag = row.map_or(0, |at| initial[at]);
            let taken = tag.wrapping_add(element.map_or(0, |at| initial[at]));
            if let Some(row) = row {
                rows[row] = rows[row].wrapping_add(thread);
            }
            if let Some(element) = element {
                rows[element] = thread;
            }
            let slot = inside(*at, local.len());
            if let Some(at) = slot {
                local[at] = 6;
            }
            if let Some(cell) = in_cells {
                kept[cell] += 100;
            }
            let read = slot.map_or(0, |at| local[at]) * 256 + in_cells.map_or(0, |cell| kept[cell]);
            let sum = local.iter().sum::<u32>() + kept.iter().sum::<u32>();
            loaded.extend([value, taken, read, sum]);
        }
        let indices = pairs.iter().flatten().map(|at| at.cast_unsigned());
        Case {
            computation: &THROUGH_POINTERS,
            buffers: vec![
                values,
                initial,
                indices.collect(),
                vec![0x5a5a_5a5a; loaded.len()],
            ],
            groups: one_thread_per(pairs.len()),
            threads: [1, 1, 1],
            expected: vec![(1, Expected::Same(rows)), (3, Expected::Same(loaded))],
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
        ]
        .into_iter()
        .chain(outside())
        .chain([through_pointers()])
        {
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

    /// 範囲の外の投入の中身と参照に `MARK` は無く、読めなかった値の 0 は入力の中身と区別できる。
    #[test]
    fn the_marks_and_zero_differ_from_the_bound_words() {
        for case in outside().into_iter().chain([through_pointers()]) {
            for words in &case.buffers {
                assert!(!words.contains(&MARK));
            }
            assert!(!case.buffers[0].contains(&0));
            for (_, expected) in &case.expected {
                assert!(matches!(expected, Expected::Same(words) if !words.contains(&MARK)));
            }
        }
        let Expected::Same(totals) = &outside_loops(64).expected[1].1 else {
            panic!("totals are words");
        };
        assert_eq!([totals[1], totals[3], totals[5]], [128; 3]);
        let Expected::Same(loaded) = &outside_elements(0).expected[2].1 else {
            panic!("loaded values are words");
        };
        assert_eq!(loaded[..16], [0; 16]);
        assert!(!loaded[16..].contains(&0));
    }

    /// 検査なしの照らしは、出力の値を問わず、印の語と、入力か長さの違いを断る。
    #[test]
    fn a_mark_or_a_changed_input_is_not_contained() {
        for case in outside() {
            let written = case.expected[0].0;
            let mut after = case.buffers.clone();
            after[written].fill(7);
            assert_eq!(case.check_contained(&after), Ok(()));
            after[written][0] = MARK;
            assert!(case.check_contained(&after).is_err());
            after[written].pop();
            after[written].fill(7);
            assert!(case.check_contained(&after).is_err());
            let mut after = case.buffers.clone();
            after[0][0] ^= 1;
            assert!(case.check_contained(&after).is_err());
            assert!(case.check_contained(&case.buffers[1..]).is_err());
        }
    }

    /// 検査なしの投入は、どれも 1 スレッドで、合わせた番号 2 の中身は `outside` と同じ。
    #[test]
    fn the_unchecked_dispatches_run_one_thread_each() {
        let split = outside_one_thread_at_a_time();
        for case in &split {
            assert_eq!((case.groups, case.threads), ([1; 3], [1; 3]));
        }
        let taken: Vec<u32> = split.iter().flat_map(|c| c.buffers[2].clone()).collect();
        let whole: Vec<u32> = outside()
            .iter()
            .flat_map(|c| c.buffers[2].clone())
            .collect();
        assert_eq!(taken, whole);
    }

    /// 番号 2 の組は `at` と `cell` の中と外の 4 通りを持ち、参照は手で求めた値と合う。
    #[test]
    fn the_pointer_case_has_indices_on_both_sides_and_the_expected_values() {
        let case = through_pointers();
        let mut sides: Vec<_> = case.buffers[2]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| {
                let [at, cell] = pair.map(u32::cast_signed);
                (inside(at, 8).is_some(), inside(cell, 3).is_some())
            })
            .collect();
        sides.sort_unstable();
        sides.dedup();
        assert_eq!(sides.len(), 4);
        let (values, rows) = (&case.buffers[0], &case.buffers[1]);
        let [(1, Expected::Same(written)), (3, Expected::Same(loaded))] = &case.expected[..] else {
            panic!("rows and loaded values are words");
        };
        assert_eq!(loaded[..4], [0, 0, 112, 226]);
        assert_eq!(loaded[32..36], [values[0], rows[0], 1536, 111]);
        let taken = rows[4].wrapping_add(rows[5]);
        assert_eq!(loaded[36..40], [values[1], taken, 1647, 210]);
        assert_eq!(written[4..6], [rows[4].wrapping_add(10), 10]);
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

/// 範囲の外の添字を持つソースを 2 つの変換に通し、出力の検査と、繰り返しの上限を見る。
#[cfg(test)]
mod translation_tests {
    use super::{Computation, OUTSIDE_ELEMENTS, OUTSIDE_FIXED, OUTSIDE_LOOPS, THROUGH_POINTERS};
    use fandhe_silicon_core::capability::{
        BackendKind, Capabilities, CapabilityEvidence, CapabilityLevel, FeatureId, LimitsTable,
    };
    use fandhe_silicon_core::limit_value::{
        LimitValue, LimitValueQuery, UNLISTED_LIMIT_VALUE_QUERY,
    };
    use fandhe_silicon_core::value_key::ValueKey;
    use fandhe_silicon_core::wgsl::{
        __backend_translate_cuda_c_with_thread_bounds, __backend_translate_msl,
        validate_compute_for_slots,
    };

    /// 上限の値に 1024 を返す能力。
    struct Caps;

    impl Capabilities for Caps {
        fn query(&self, _: FeatureId) -> CapabilityLevel {
            CapabilityLevel::S2
        }

        fn limits(&self) -> &LimitsTable {
            static LIMITS: LimitsTable = LimitsTable {
                max_buffer_bytes: u64::MAX,
                max_dispatch_dims: [u32::MAX; 3],
                max_texture_size: 0,
            };
            &LIMITS
        }

        fn query_value(&self, _: ValueKey) -> LimitValueQuery {
            LimitValueQuery::with_value(
                CapabilityLevel::S2,
                Some(CapabilityEvidence::RuntimeApi),
                LimitValue::Integer(1024),
            )
            .unwrap_or(UNLISTED_LIMIT_VALUE_QUERY)
        }
    }

    /// MSL と CUDA C の出力。
    fn outputs(computation: &Computation, slots: u32, bounds_checks: bool) -> [String; 2] {
        let slots: Vec<u32> = (0..slots).collect();
        let of = |backend| {
            validate_compute_for_slots(
                computation.source,
                computation.entry_point,
                &slots,
                &[],
                &Caps,
                backend,
            )
            .expect(computation.entry_point)
        };
        let (msl, ..) =
            __backend_translate_msl(&of(BackendKind::Metal), bounds_checks).expect("MSL");
        let cuda_c =
            __backend_translate_cuda_c_with_thread_bounds(&of(BackendKind::Cuda), bounds_checks)
                .expect("CUDA C");
        [msl, cuda_c.source]
    }

    /// 実行時の添字を使う行が、`bounds_checks` が `true` ならその添字を個数に照らす `if`（`&&` でつないだ条件を含む）の中にあり、`false` なら個数より小さい方へ
    /// 寄せた添字を使うことと、繰り返しの頭が残りの回数を確かめることを見る。添字を使う行の数と、繰り返しの数を返す。
    fn guarded_accesses_and_bounded_loops(output: &str, bounds_checks: bool) -> (usize, usize) {
        let lines: Vec<&str> = output.lines().map(str::trim).collect();
        let (mut open, mut accesses, mut loops) = (Vec::new(), 0, 0);
        for (at, line) in lines.iter().enumerate() {
            let indices: Vec<&str> = line
                .split([' ', '[', ']', '('])
                .collect::<Vec<_>>()
                .windows(3)
                .filter(|w| w[0] == "+" && w[2] == "*" || w[0].ends_with(".e") || w[1] == "==")
                .map(|w| if w[1] == "==" { w[0] } else { w[1] })
                .filter(|index| index.starts_with('t'))
                .collect();
            if !line.starts_with("if ") && !indices.is_empty() {
                accesses += 1;
                for index in indices {
                    let compared = format!("if ({index} < ");
                    let clamped = format!(" {index} = ");
                    let joined = format!(" && {index} < ");
                    let safe = if bounds_checks {
                        open.iter().any(|head: &&str| {
                            head.starts_with(&compared)
                                || head.starts_with("if (") && head.contains(&joined)
                        })
                    } else {
                        // 別のスコープの同名の行を取らないように、手前の代入が 1 つだけであることも見る。
                        let mut found = lines[..at].iter().filter(|l| l.contains(&clamped));
                        matches!((found.next(), found.next()), (Some(l), None) if is_clamp(l))
                    };
                    assert!(safe, "{index}: {line}\n{output}");
                }
            }
            if *line == "while (true) {" {
                loops += 1;
                let counter = lines[at - 1].split(' ').nth_back(2).expect("counter");
                assert!(
                    lines[at - 1].contains(" = 18446744073709551615u"),
                    "{output}"
                );
                assert!(
                    lines[at + 1].starts_with(&format!("if ({counter} == 0u")),
                    "{output}"
                );
                assert_eq!(lines[at + 2..at + 4], ["break;", "}"], "{output}");
                let less = format!("{counter} = {counter} - 1u");
                assert!(lines[at + 4].starts_with(&less), "{output}");
            } else {
                assert!(
                    !line.contains("while (") || *line == "} while (false);",
                    "{line}"
                );
                assert!(!line.starts_with("for "), "{line}");
            }
            if line.starts_with('}') {
                open.pop();
            }
            if line.ends_with('{') {
                open.push(line);
            }
        }
        (accesses, loops)
    }

    /// `<型> t3 = t1 < t2 ? t1 : t2 - 1ul;` か、個数が定数の `<型> t3 = t1 < 4ul ? t1 : 3ul;` の行か。
    fn is_clamp(line: &str) -> bool {
        let Some((_, value)) = line.trim_end_matches(';').split_once(" = ") else {
            return false;
        };
        let words: Vec<&str> = value.split(' ').collect();
        let number = |word: &str| word.trim_end_matches(['u', 'l']).parse::<u64>().ok();
        match words[..] {
            [index, "<", count, "?", taken, ":", last, "-", one] => {
                index == taken && count == last && number(one) == Some(1)
            }
            [index, "<", count, "?", taken, ":", last] => {
                index == taken
                    && number(count)
                        .is_some_and(|count| count > 0 && number(last) == Some(count - 1))
            }
            _ => false,
        }
    }

    /// 2 つの変換の出力は、実行時の添字を全部個数に照らし、終わる繰り返しにも残りの回数の上限を持つ。
    #[test]
    fn every_outside_access_is_compared_and_every_loop_is_bounded() {
        assert_accesses_and_loops(true);
    }

    /// 範囲の検査なしの出力も、実行時の添字を全部範囲の中へ寄せ、繰り返しの上限を残す。
    #[test]
    fn without_checks_every_outside_access_is_clamped_and_every_loop_is_bounded() {
        assert_accesses_and_loops(false);
    }

    fn assert_accesses_and_loops(bounds_checks: bool) {
        for (computation, slots, expected) in [
            (&OUTSIDE_ELEMENTS, 5, (11, 0)),
            (&OUTSIDE_FIXED, 4, (20, 0)),
            (&OUTSIDE_LOOPS, 4, (7, 3)),
            (&THROUGH_POINTERS, 4, (19, 0)),
        ] {
            for output in outputs(computation, slots, bounds_checks) {
                assert_eq!(
                    guarded_accesses_and_bounded_loops(&output, bounds_checks),
                    expected,
                    "{}",
                    computation.entry_point
                );
            }
        }
    }
}
