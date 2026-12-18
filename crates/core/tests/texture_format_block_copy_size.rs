//! `TextureFormat::block_copy_size` の返り値を、形式と aspect ごとの期待値の表と照らす公開テスト（TASK-1947）。
//!
//! 色の形式は `All` だけが値を持ち、深度・ステンシル・複数平面の形式は面ごとに値を持つ。
//! 値の無い組は `None` を返す。

use fandhe_silicon_core::texture::TextureAspect;
use fandhe_silicon_core::texture_format::{AstcBlock, AstcChannel, TextureFormat};

const ASPECTS: [TextureAspect; 6] = [
    TextureAspect::All,
    TextureAspect::StencilOnly,
    TextureAspect::DepthOnly,
    TextureAspect::Plane0,
    TextureAspect::Plane1,
    TextureAspect::Plane2,
];

/// `All` だけが値を持つ形式の表（形式・バイト数）。
fn all_only_table() -> Vec<(TextureFormat, u32)> {
    use TextureFormat as F;
    let mut t = vec![
        (F::R8Unorm, 1),
        (F::R8Sint, 1),
        (F::R16Uint, 2),
        (F::R16Float, 2),
        (F::Rg8Unorm, 2),
        (F::R32Float, 4),
        (F::Rg16Unorm, 4),
        (F::Rgba8UnormSrgb, 4),
        (F::Bgra8Unorm, 4),
        (F::Rgb9e5Ufloat, 4),
        (F::Rgb10a2Unorm, 4),
        (F::Rg11b10Ufloat, 4),
        (F::R64Uint, 8),
        (F::Rg32Uint, 8),
        (F::Rgba16Float, 8),
        (F::Rgba32Uint, 16),
        (F::Rgba32Float, 16),
        (F::Bc1RgbaUnorm, 8),
        (F::Bc4RSnorm, 8),
        (F::Etc2Rgb8Unorm, 8),
        (F::Etc2Rgb8A1UnormSrgb, 8),
        (F::EacR11Unorm, 8),
        (F::Bc2RgbaUnorm, 16),
        (F::Bc3RgbaUnormSrgb, 16),
        (F::Bc5RgUnorm, 16),
        (F::Bc6hRgbUfloat, 16),
        (F::Bc7RgbaUnorm, 16),
        (F::Etc2Rgba8Unorm, 16),
        (F::EacRg11Snorm, 16),
    ];
    for block in [AstcBlock::B4x4, AstcBlock::B8x5] {
        for channel in [AstcChannel::Unorm, AstcChannel::UnormSrgb, AstcChannel::Hdr] {
            t.push((F::Astc { block, channel }, 16));
        }
    }
    t
}

#[test]
fn all_only_formats_have_a_size_only_for_all() {
    for (format, size) in all_only_table() {
        for aspect in ASPECTS {
            let expected = (aspect == TextureAspect::All).then_some(size);
            assert_eq!(
                format.block_copy_size(aspect),
                expected,
                "{format:?} {aspect:?}"
            );
        }
    }
}

#[test]
fn per_aspect_formats_match_the_table() {
    use TextureAspect as A;
    use TextureFormat as F;
    // (形式, All, StencilOnly, DepthOnly, Plane0, Plane1, Plane2)
    type Row = (TextureFormat, [Option<u32>; 6]);
    let table: [Row; 8] = [
        (F::Stencil8, [Some(1), Some(1), None, None, None, None]),
        (F::Depth16Unorm, [Some(2), None, Some(2), None, None, None]),
        (F::Depth32Float, [Some(4), None, Some(4), None, None, None]),
        (F::Depth24Plus, [None; 6]),
        (
            F::Depth24PlusStencil8,
            [None, Some(1), None, None, None, None],
        ),
        (
            F::Depth32FloatStencil8,
            [None, Some(1), Some(4), None, None, None],
        ),
        (F::NV12, [None, None, None, Some(1), Some(2), None]),
        (F::P010, [None, None, None, Some(2), Some(4), None]),
    ];
    let order: [TextureAspect; 6] = [
        A::All,
        A::StencilOnly,
        A::DepthOnly,
        A::Plane0,
        A::Plane1,
        A::Plane2,
    ];
    for (format, expected) in table {
        for (aspect, want) in order.into_iter().zip(expected) {
            assert_eq!(
                format.block_copy_size(aspect),
                want,
                "{format:?} {aspect:?}"
            );
        }
    }
}
