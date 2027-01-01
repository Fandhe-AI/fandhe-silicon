//! 描画の入力の確認（spec TASK-164 の 2/6）。
//! feature `test-support` の裏にだけ存在する検証用の道具を対象にする。
//!
//! 定義の値を照らす。
//! sin・cos・tan を通る値は、OS で最後の桁が変わりうるので幅を持たせる。

use fandhe_silicon_core::parity::scene_inputs::{
    DRAW_CLEAR_COLOR, DRAW_CLEAR_DEPTH, DRAW_MATRIX_BYTES, DRAW_NORMAL_OFFSET, DRAW_TARGET_HEIGHT,
    DRAW_TARGET_WIDTH, DRAW_UV_OFFSET, DRAW_VERTEX_BYTES, DRAW_VERTEX_COUNT, DRAW_VERTEX_STRIDE,
    draw_matrix_bytes, draw_vertex_bytes,
};

struct Vertex {
    position: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
}

fn floats(bytes: &[u8]) -> Vec<f32> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&c| f32::from_ne_bytes(c))
        .collect()
}

fn vertices() -> Vec<Vertex> {
    let bytes = draw_vertex_bytes().unwrap();
    bytes
        .as_chunks::<32>()
        .0
        .iter()
        .map(|v| {
            let f = floats(v);
            Vertex {
                position: [f[0], f[1], f[2]],
                normal: [f[3], f[4], f[5]],
                uv: [f[6], f[7]],
            }
        })
        .collect()
}

fn length(v: [f32; 3]) -> f64 {
    v.iter()
        .map(|&c| f64::from(c) * f64::from(c))
        .sum::<f64>()
        .sqrt()
}

/// 頂点 `i` の position を `f64` で独立に求める。
fn position_f64(i: usize) -> [f64; 3] {
    let z = 1.0 - 2.0 * (i as f64 + 0.5) / 65_536.0;
    let r = (1.0 - z * z).sqrt();
    let angle = std::f64::consts::PI * (3.0 - 5.0_f64.sqrt()) * i as f64;
    [r * angle.cos(), r * angle.sin(), z]
}

#[test]
fn sizes_and_offsets_are_fixed() {
    assert_eq!(DRAW_VERTEX_COUNT, 65_536);
    assert_eq!(DRAW_VERTEX_STRIDE, 32);
    assert_eq!(DRAW_NORMAL_OFFSET, 12);
    assert_eq!(DRAW_UV_OFFSET, 24);
    assert_eq!(DRAW_VERTEX_BYTES, 2_097_152);
    assert_eq!(DRAW_MATRIX_BYTES, 64);
    assert_eq!(draw_vertex_bytes().unwrap().len(), 2_097_152);
    assert_eq!(draw_matrix_bytes().len(), 64);
}

#[test]
fn target_and_clear_values_are_fixed() {
    assert_eq!((DRAW_TARGET_WIDTH, DRAW_TARGET_HEIGHT), (1280, 720));
    assert_eq!(DRAW_CLEAR_COLOR, [0.02, 0.02, 0.03, 1.0]);
    assert_eq!(DRAW_CLEAR_DEPTH, 1.0);
}

#[test]
fn repeated_calls_return_the_same_bytes() {
    assert_eq!(draw_vertex_bytes().unwrap(), draw_vertex_bytes().unwrap());
    assert_eq!(draw_matrix_bytes(), draw_matrix_bytes());
}

#[test]
fn position_z_and_uv_are_exact() {
    for (i, v) in vertices().iter().enumerate() {
        // どれも三角関数を通らず、`f32` で誤差なく表せる。
        let odd = 2 * i as i32 + 1;
        assert_eq!(v.position[2], (65_536 - odd) as f32 / 65_536.0, "z {i}");
        assert_eq!(v.uv[0], odd as f32 / 131_072.0, "u {i}");
        assert_eq!(v.uv[1], (i % 1024) as f32 / 1024.0, "v {i}");
    }
}

#[test]
fn positions_and_normals_have_unit_length() {
    let all = vertices();
    assert_eq!(all.len(), 65_536);
    for (i, v) in all.iter().enumerate() {
        assert!((length(v.position) - 1.0).abs() < 1e-5, "position {i}");
        assert!((length(v.normal) - 1.0).abs() < 1e-5, "normal {i}");
    }
}

#[test]
fn leading_positions_follow_the_spiral() {
    for (i, v) in vertices().iter().take(64).enumerate() {
        let expected = position_f64(i);
        for axis in 0..2 {
            let diff = f64::from(v.position[axis]) - expected[axis];
            assert!(diff.abs() < 1e-5, "vertex {i} axis {axis}: {diff}");
        }
    }
}

#[test]
fn leading_normals_are_jittered_in_xyz_order() {
    // 乱数の先頭 6 個の整数（上位 24 ビット）。
    let bits: [u32; 6] = [
        1_798_356, 1_498_512, 11_582_920, 4_660_147, 7_491_880, 13_225_240,
    ];
    for (i, v) in vertices().iter().take(2).enumerate() {
        let mut n = position_f64(i);
        for (axis, c) in n.iter_mut().enumerate() {
            *c += (f64::from(bits[i * 3 + axis]) / 16_777_216.0 - 0.5) * 0.01;
        }
        let len = n.iter().map(|c| c * c).sum::<f64>().sqrt();
        for (axis, c) in n.iter().enumerate() {
            let diff = f64::from(v.normal[axis]) - c / len;
            assert!(diff.abs() < 1e-6, "vertex {i} axis {axis}: {diff}");
        }
    }
}

/// 列優先の行列を点 `(0, 0, z, 1)` に掛けて、`w` で割った深度を返す。
fn depth_at(m: &[f32], z: f64) -> f64 {
    let row = |r: usize| f64::from(m[8 + r]) * z + f64::from(m[12 + r]);
    row(2) / row(3)
}

#[test]
fn matrix_is_column_major_projection_times_view() {
    let m = floats(&draw_matrix_bytes());
    for i in [1, 2, 3, 4, 6, 7, 8, 9, 12, 13] {
        assert_eq!(m[i], 0.0, "element {i}");
    }
    assert_eq!(m[11], -1.0);
    assert_eq!(m[15], 3.0);

    // 縦の画角 60 度と、描画先の縦横比。
    let f = 1.0 / (std::f64::consts::PI / 6.0).tan();
    assert!((f64::from(m[5]) - f).abs() < 1e-5);
    assert!((f64::from(m[0]) * 1280.0 / 720.0 - f64::from(m[5])).abs() < 1e-5);

    // 視点は z = 3 にあるので、near の面は z = 2.9、far の面は z = -97。
    assert!(depth_at(&m, 2.9).abs() < 1e-4);
    assert!((depth_at(&m, -97.0) - 1.0).abs() < 1e-4);
}
