//! WGSL からパイプラインを作る試験が、背後実装をまたいで使う計算（TASK-1627・TASK-1629 のポインタ）。
//!
//! 契約の crate の単体試験のビルドの中にだけ置く。device に触らない。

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
