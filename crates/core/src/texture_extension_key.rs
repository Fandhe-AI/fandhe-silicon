//! テクスチャまわりの拡張の能力を問い合わせる鍵の定数と一覧（TASK-1950）。
//!
//! 鍵は静的な定数（`FeatureId`）で、能力問合せの口（`capability` モジュール）へ渡して使う。
//! 記述子の欄と背後実装の行は、この module が持たない。

use crate::capability::FeatureId;

/// 標本の最小・最大を取るフィルタを使えるかを問う鍵。
pub const SAMPLER_EXTENDED_REDUCTION_MIN_MAX: FeatureId =
    FeatureId("cap:SAMPLER_EXTENDED_REDUCTION_MIN_MAX");

/// サンプラーの LOD bias を指定できるかを問う鍵。
pub const SAMPLER_EXTENDED_LOD_BIAS: FeatureId = FeatureId("cap:SAMPLER_EXTENDED_LOD_BIAS");

/// 1 回だけ折り返して端に固定する座標の扱いを使えるかを問う鍵。
pub const SAMPLER_EXTENDED_MIRROR_CLAMP_TO_EDGE: FeatureId =
    FeatureId("cap:SAMPLER_EXTENDED_MIRROR_CLAMP_TO_EDGE");

/// 任意の値の境界色を使えるかを問う鍵。
pub const SAMPLER_EXTENDED_CUSTOM_BORDER_COLOR: FeatureId =
    FeatureId("cap:SAMPLER_EXTENDED_CUSTOM_BORDER_COLOR");

/// 3 次のフィルタを使えるかを問う鍵。
pub const SAMPLER_EXTENDED_CUBIC_FILTER: FeatureId = FeatureId("cap:SAMPLER_EXTENDED_CUBIC_FILTER");

/// view ごとの最小の LOD を指定できるかを問う鍵。
pub const SAMPLER_EXTENDED_VIEW_MIN_LOD: FeatureId = FeatureId("cap:SAMPLER_EXTENDED_VIEW_MIN_LOD");

/// 境界色と view の成分の入れ替えを併用できるかを問う鍵。
pub const BORDER_COLOR_VIEW_SWIZZLE: FeatureId = FeatureId("cap:BORDER_COLOR_VIEW_SWIZZLE");

/// 標本化の LOD を問う命令を使えるかを問う鍵。
pub const SAMPLING_INSTRUCTIONS_QUERY_LOD: FeatureId =
    FeatureId("cap:SAMPLING_INSTRUCTIONS_QUERY_LOD");

/// 深度の比較で bias と勾配を使えるかを問う鍵。
pub const SAMPLING_INSTRUCTIONS_COMPARE_BIAS_GRADIENT: FeatureId =
    FeatureId("cap:SAMPLING_INSTRUCTIONS_COMPARE_BIAS_GRADIENT");

/// 読み出しで端への固定・整数のオフセット・2×1 と 1×2 のブロックを使えるかを問う鍵。
pub const SAMPLING_INSTRUCTIONS_READ_EXTENDED: FeatureId =
    FeatureId("cap:SAMPLING_INSTRUCTIONS_READ_EXTENDED");

/// 16 ビットの符号なし整数の座標を使えるかを問う鍵。
pub const SAMPLING_INSTRUCTIONS_U16_COORDINATES: FeatureId =
    FeatureId("cap:SAMPLING_INSTRUCTIONS_U16_COORDINATES");

/// 標本化の時の YCbCr から RGB への変換を使えるかを問う鍵。
pub const SAMPLER_YCBCR_TO_RGB: FeatureId = FeatureId("cap:SAMPLER_YCBCR_TO_RGB");

/// サンプラーの拡張の能力の鍵の一覧（長さ 12・宣言の順）。
///
/// ```
/// use fandhe_silicon_core::texture_extension_key::{SAMPLER_EXTENSION_KEYS, SAMPLER_YCBCR_TO_RGB};
///
/// assert_eq!(SAMPLER_EXTENSION_KEYS.len(), 12);
/// assert_eq!(SAMPLER_YCBCR_TO_RGB.0, "cap:SAMPLER_YCBCR_TO_RGB");
/// ```
pub const SAMPLER_EXTENSION_KEYS: &[FeatureId] = &[
    SAMPLER_EXTENDED_REDUCTION_MIN_MAX,
    SAMPLER_EXTENDED_LOD_BIAS,
    SAMPLER_EXTENDED_MIRROR_CLAMP_TO_EDGE,
    SAMPLER_EXTENDED_CUSTOM_BORDER_COLOR,
    SAMPLER_EXTENDED_CUBIC_FILTER,
    SAMPLER_EXTENDED_VIEW_MIN_LOD,
    BORDER_COLOR_VIEW_SWIZZLE,
    SAMPLING_INSTRUCTIONS_QUERY_LOD,
    SAMPLING_INSTRUCTIONS_COMPARE_BIAS_GRADIENT,
    SAMPLING_INSTRUCTIONS_READ_EXTENDED,
    SAMPLING_INSTRUCTIONS_U16_COORDINATES,
    SAMPLER_YCBCR_TO_RGB,
];

/// マルチサンプルの画像を転送元にして拡大・縮小のコピーができるかを問う鍵。
pub const MULTISAMPLE_SOURCE_BLIT: FeatureId = FeatureId("cap:MULTISAMPLE_SOURCE_BLIT");

/// 立方体の面の継ぎ目をまたがない標本化を使えるかを問う鍵。
pub const CUBE_NON_SEAMLESS_SAMPLING: FeatureId = FeatureId("cap:CUBE_NON_SEAMLESS_SAMPLING");

/// 非可逆のメモリの圧縮を使えるかを問う鍵。
pub const TEXTURE_MEMORY_COMPRESSION_LOSSY: FeatureId =
    FeatureId("cap:TEXTURE_MEMORY_COMPRESSION_LOSSY");

/// universal の種類のメモリの圧縮を使えるかを問う鍵。非可逆の圧縮の鍵とは別の鍵。
pub const TEXTURE_MEMORY_COMPRESSION_UNIVERSAL: FeatureId =
    FeatureId("cap:TEXTURE_MEMORY_COMPRESSION_UNIVERSAL");

/// 作成の時に圧縮の有無と方式を指定できるかを問う鍵。
pub const TEXTURE_MEMORY_COMPRESSION_CONTROL: FeatureId =
    FeatureId("cap:TEXTURE_MEMORY_COMPRESSION_CONTROL");

/// タイリングを制御できるかを問う鍵。
pub const TEXTURE_MEMORY_COMPRESSION_TILING: FeatureId =
    FeatureId("cap:TEXTURE_MEMORY_COMPRESSION_TILING");

/// 線形の並びの画像を色の描画先にできるかを問う鍵。
pub const LINEAR_TILING_COLOR_ATTACHMENT: FeatureId =
    FeatureId("cap:LINEAR_TILING_COLOR_ATTACHMENT");

/// 3 次元の画像の 1 枚を 2 次元の view で標本化できるかを問う鍵。
pub const TEXTURE_3D_SLICE_VIEW_2D_SAMPLED: FeatureId =
    FeatureId("cap:TEXTURE_3D_SLICE_VIEW_2D_SAMPLED");

/// 3 次元の画像の 1 枚を 2 次元の view で storage として読み書きできるかを問う鍵。
pub const TEXTURE_3D_SLICE_VIEW_2D_STORAGE: FeatureId =
    FeatureId("cap:TEXTURE_3D_SLICE_VIEW_2D_STORAGE");

/// 3 次元の画像の奥行きの範囲を限った view を使えるかを問う鍵。
pub const TEXTURE_3D_SLICED_VIEW: FeatureId = FeatureId("cap:TEXTURE_3D_SLICED_VIEW");

/// 深度・ステンシルの画像をホストから見えるメモリに置けるかを問う鍵。
pub const DEPTH_STENCIL_HOST_VISIBLE_STORAGE: FeatureId =
    FeatureId("cap:DEPTH_STENCIL_HOST_VISIBLE_STORAGE");

/// mip の生成を使えるかを問う鍵。
pub const MIPMAP_GENERATION: FeatureId = FeatureId("cap:MIPMAP_GENERATION");

/// 深度の解決を使えるかを問う鍵。
pub const DEPTH_RESOLVE: FeatureId = FeatureId("cap:DEPTH_RESOLVE");

/// ステンシルの解決を使えるかを問う鍵。
pub const STENCIL_RESOLVE: FeatureId = FeatureId("cap:STENCIL_RESOLVE");

/// view・画像・メモリの拡張の能力の鍵の一覧（長さ 14・宣言の順）。
///
/// ```
/// use fandhe_silicon_core::texture_extension_key::{STENCIL_RESOLVE, TEXTURE_EXTENSION_KEYS};
///
/// assert_eq!(TEXTURE_EXTENSION_KEYS.len(), 14);
/// assert_eq!(STENCIL_RESOLVE.0, "cap:STENCIL_RESOLVE");
/// ```
pub const TEXTURE_EXTENSION_KEYS: &[FeatureId] = &[
    MULTISAMPLE_SOURCE_BLIT,
    CUBE_NON_SEAMLESS_SAMPLING,
    TEXTURE_MEMORY_COMPRESSION_LOSSY,
    TEXTURE_MEMORY_COMPRESSION_UNIVERSAL,
    TEXTURE_MEMORY_COMPRESSION_CONTROL,
    TEXTURE_MEMORY_COMPRESSION_TILING,
    LINEAR_TILING_COLOR_ATTACHMENT,
    TEXTURE_3D_SLICE_VIEW_2D_SAMPLED,
    TEXTURE_3D_SLICE_VIEW_2D_STORAGE,
    TEXTURE_3D_SLICED_VIEW,
    DEPTH_STENCIL_HOST_VISIBLE_STORAGE,
    MIPMAP_GENERATION,
    DEPTH_RESOLVE,
    STENCIL_RESOLVE,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sampler_key_strings_match_literals() {
        assert_eq!(
            SAMPLER_EXTENDED_REDUCTION_MIN_MAX.0,
            "cap:SAMPLER_EXTENDED_REDUCTION_MIN_MAX"
        );
        assert_eq!(SAMPLER_EXTENDED_LOD_BIAS.0, "cap:SAMPLER_EXTENDED_LOD_BIAS");
        assert_eq!(
            SAMPLER_EXTENDED_MIRROR_CLAMP_TO_EDGE.0,
            "cap:SAMPLER_EXTENDED_MIRROR_CLAMP_TO_EDGE"
        );
        assert_eq!(
            SAMPLER_EXTENDED_CUSTOM_BORDER_COLOR.0,
            "cap:SAMPLER_EXTENDED_CUSTOM_BORDER_COLOR"
        );
        assert_eq!(
            SAMPLER_EXTENDED_CUBIC_FILTER.0,
            "cap:SAMPLER_EXTENDED_CUBIC_FILTER"
        );
        assert_eq!(
            SAMPLER_EXTENDED_VIEW_MIN_LOD.0,
            "cap:SAMPLER_EXTENDED_VIEW_MIN_LOD"
        );
        assert_eq!(BORDER_COLOR_VIEW_SWIZZLE.0, "cap:BORDER_COLOR_VIEW_SWIZZLE");
        assert_eq!(
            SAMPLING_INSTRUCTIONS_QUERY_LOD.0,
            "cap:SAMPLING_INSTRUCTIONS_QUERY_LOD"
        );
        assert_eq!(
            SAMPLING_INSTRUCTIONS_COMPARE_BIAS_GRADIENT.0,
            "cap:SAMPLING_INSTRUCTIONS_COMPARE_BIAS_GRADIENT"
        );
        assert_eq!(
            SAMPLING_INSTRUCTIONS_READ_EXTENDED.0,
            "cap:SAMPLING_INSTRUCTIONS_READ_EXTENDED"
        );
        assert_eq!(
            SAMPLING_INSTRUCTIONS_U16_COORDINATES.0,
            "cap:SAMPLING_INSTRUCTIONS_U16_COORDINATES"
        );
        assert_eq!(SAMPLER_YCBCR_TO_RGB.0, "cap:SAMPLER_YCBCR_TO_RGB");
    }

    #[test]
    fn sampler_extension_keys_are_unique_and_well_formed() {
        assert_eq!(SAMPLER_EXTENSION_KEYS.len(), 12);
        for (i, key) in SAMPLER_EXTENSION_KEYS.iter().enumerate() {
            let name = key.0.strip_prefix("cap:").expect("cap: prefix");
            assert!(!name.is_empty());
            assert!(
                name.bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_'),
                "unexpected character in {}",
                key.0
            );
            for other in &SAMPLER_EXTENSION_KEYS[i + 1..] {
                assert_ne!(key.0, other.0);
            }
        }
    }

    #[test]
    fn texture_key_strings_match_literals() {
        assert_eq!(MULTISAMPLE_SOURCE_BLIT.0, "cap:MULTISAMPLE_SOURCE_BLIT");
        assert_eq!(
            CUBE_NON_SEAMLESS_SAMPLING.0,
            "cap:CUBE_NON_SEAMLESS_SAMPLING"
        );
        assert_eq!(
            TEXTURE_MEMORY_COMPRESSION_LOSSY.0,
            "cap:TEXTURE_MEMORY_COMPRESSION_LOSSY"
        );
        assert_eq!(
            TEXTURE_MEMORY_COMPRESSION_UNIVERSAL.0,
            "cap:TEXTURE_MEMORY_COMPRESSION_UNIVERSAL"
        );
        assert_eq!(
            TEXTURE_MEMORY_COMPRESSION_CONTROL.0,
            "cap:TEXTURE_MEMORY_COMPRESSION_CONTROL"
        );
        assert_eq!(
            TEXTURE_MEMORY_COMPRESSION_TILING.0,
            "cap:TEXTURE_MEMORY_COMPRESSION_TILING"
        );
        assert_eq!(
            LINEAR_TILING_COLOR_ATTACHMENT.0,
            "cap:LINEAR_TILING_COLOR_ATTACHMENT"
        );
        assert_eq!(
            TEXTURE_3D_SLICE_VIEW_2D_SAMPLED.0,
            "cap:TEXTURE_3D_SLICE_VIEW_2D_SAMPLED"
        );
        assert_eq!(
            TEXTURE_3D_SLICE_VIEW_2D_STORAGE.0,
            "cap:TEXTURE_3D_SLICE_VIEW_2D_STORAGE"
        );
        assert_eq!(TEXTURE_3D_SLICED_VIEW.0, "cap:TEXTURE_3D_SLICED_VIEW");
        assert_eq!(
            DEPTH_STENCIL_HOST_VISIBLE_STORAGE.0,
            "cap:DEPTH_STENCIL_HOST_VISIBLE_STORAGE"
        );
        assert_eq!(MIPMAP_GENERATION.0, "cap:MIPMAP_GENERATION");
        assert_eq!(DEPTH_RESOLVE.0, "cap:DEPTH_RESOLVE");
        assert_eq!(STENCIL_RESOLVE.0, "cap:STENCIL_RESOLVE");
    }

    #[test]
    fn texture_extension_keys_are_unique_and_well_formed() {
        assert_eq!(TEXTURE_EXTENSION_KEYS.len(), 14);
        for (i, key) in TEXTURE_EXTENSION_KEYS.iter().enumerate() {
            let name = key.0.strip_prefix("cap:").expect("cap: prefix");
            assert!(!name.is_empty());
            assert!(
                name.bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_'),
                "unexpected character in {}",
                key.0
            );
            for other in &TEXTURE_EXTENSION_KEYS[i + 1..] {
                assert_ne!(key.0, other.0);
            }
        }
    }
}
