//! 描画の入力（TASK-164）。
//!
//! 頂点のバイト列・行列のバイト列・描画先の大きさ・消去の値を返す。描画はしない。
//! 数値はすべて `f32`、バイト順は実行機のもの。

use super::cpu_reference::ReferenceError;

/// 頂点の数。
pub const DRAW_VERTEX_COUNT: usize = 65_536;
/// 1 頂点のバイト数。並びは position（`f32` 3 個）・normal（同 3 個）・uv（同 2 個）で詰め物なし。
pub const DRAW_VERTEX_STRIDE: usize = 32;
/// 1 頂点の中の normal の開始位置（position は 0）。
pub const DRAW_NORMAL_OFFSET: usize = 12;
/// 1 頂点の中の uv の開始位置。
pub const DRAW_UV_OFFSET: usize = 24;
/// 頂点のバイト列の全体の長さ。
pub const DRAW_VERTEX_BYTES: usize = DRAW_VERTEX_COUNT * DRAW_VERTEX_STRIDE;
/// 行列のバイト列の長さ（`f32` 16 個）。
pub const DRAW_MATRIX_BYTES: usize = 64;

/// 描画先の幅（画素）。
pub const DRAW_TARGET_WIDTH: u32 = 1280;
/// 描画先の高さ（画素）。
pub const DRAW_TARGET_HEIGHT: u32 = 720;
/// 色の消去の値（RGBA）。
pub const DRAW_CLEAR_COLOR: [f32; 4] = [0.02, 0.02, 0.03, 1.0];
/// 深度の消去の値。
pub const DRAW_CLEAR_DEPTH: f32 = 1.0;

const SEED: u64 = 0x6d1a_3c1f;

/// 法線の揺らぎに使う決まった乱数列（xorshift）。
struct DrawRng(u64);

impl DrawRng {
    /// 状態を 1 回進め、上位 24 ビットを返す。
    fn next_bits(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x >> 40
    }

    /// `[0, 1)` の値。24 ビットの整数は `f32` で誤差なく表せる。
    fn next_unit(&mut self) -> f32 {
        self.next_bits() as f32 / (1u32 << 24) as f32
    }
}

/// 頂点 [`DRAW_VERTEX_COUNT`] 個のバイト列を返す。何度呼んでも同じ値。
///
/// - position は単位球の上に、z の降順でらせん状に並ぶ。
/// - normal は position に小さい揺らぎを足して長さ 1 にしたもの。uv は `[0, 1]`。
/// - sin・cos を通る成分の最後の桁は、OS の数学関数によって違いうる。
/// - エラー: 出力の確保に失敗したら [`ReferenceError::AllocationFailed`]。
pub fn draw_vertex_bytes() -> Result<Vec<u8>, ReferenceError> {
    let mut out = Vec::new();
    out.try_reserve_exact(DRAW_VERTEX_BYTES)?;
    let mut rng = DrawRng(SEED);
    let golden_angle = std::f32::consts::PI * (3.0 - 5.0_f32.sqrt());
    // 演算の順と、乱数を引く順（x・y・z）が値を決める。
    for i in 0..DRAW_VERTEX_COUNT {
        let t = (i as f32 + 0.5) / DRAW_VERTEX_COUNT as f32;
        let z = 1.0 - 2.0 * t;
        let r = (1.0 - z * z).max(0.0).sqrt();
        let angle = golden_angle * i as f32;
        let position = [r * angle.cos(), r * angle.sin(), z];
        let mut normal = position;
        for c in &mut normal {
            *c += (rng.next_unit() - 0.5) * 0.01;
        }
        let length = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2])
            .sqrt()
            .max(1e-6);
        let normal = normal.map(|c| c / length);
        let uv = [t, (i % 1024) as f32 / 1024.0];
        for value in position.iter().chain(&normal).chain(&uv) {
            out.extend_from_slice(&value.to_ne_bytes());
        }
    }
    Ok(out)
}

/// 列優先の `射影 × 視点` の行列（`f32` 16 個）のバイト列を返す。
pub fn draw_matrix_bytes() -> [u8; DRAW_MATRIX_BYTES] {
    let (near, far, eye_z) = (0.1_f32, 100.0_f32, 3.0_f32);
    let aspect = DRAW_TARGET_WIDTH as f32 / DRAW_TARGET_HEIGHT as f32;
    let f = 1.0 / std::f32::consts::FRAC_PI_6.tan();
    let depth_scale = far / (near - far);
    let depth_offset = far * near / (near - far);
    // 視点は平行移動だけなので、射影と違うのは最後の列だけになる。
    #[rustfmt::skip]
    let columns: [f32; 16] = [
        f / aspect, 0.0, 0.0, 0.0,
        0.0, f, 0.0, 0.0,
        0.0, 0.0, depth_scale, -1.0,
        0.0, 0.0, depth_scale * -eye_z + depth_offset, eye_z,
    ];
    let mut out = [0; DRAW_MATRIX_BYTES];
    for (dst, value) in out.as_chunks_mut::<4>().0.iter_mut().zip(columns) {
        *dst = value.to_ne_bytes();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rng_first_integers() {
        let mut rng = DrawRng(SEED);
        let got: [u64; 6] = std::array::from_fn(|_| rng.next_bits());
        assert_eq!(
            got,
            [
                1_798_356, 1_498_512, 11_582_920, 4_660_147, 7_491_880, 13_225_240
            ]
        );
    }

    #[test]
    fn rng_unit_is_bits_over_2_pow_24() {
        assert_eq!(DrawRng(SEED).next_unit(), 1_798_356.0 / 16_777_216.0);
    }
}
