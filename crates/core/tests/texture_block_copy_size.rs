//! `TextureFormat::block_copy_size` を、`TextureFormat::all()` の全形式と 6 つの aspect のすべての組で照らす公開テスト（TASK-1947）。
//!
//! 期待値は試験の中の定数。値の無い組は `None`。

use std::collections::HashSet;

use fandhe_silicon_core::texture::TextureAspect;
use fandhe_silicon_core::texture_format::{AstcBlock, AstcChannel, TextureFormat};

/// 期待値の列の並び（`EXPECTED` の各行の 6 つの値と同じ順）。
const ASPECTS: [TextureAspect; 6] = [
    TextureAspect::All,
    TextureAspect::StencilOnly,
    TextureAspect::DepthOnly,
    TextureAspect::Plane0,
    TextureAspect::Plane1,
    TextureAspect::Plane2,
];

/// 形式の数（ASTC の 42 件を含む）。
const FORMAT_COUNT: usize = 118;

/// `All` だけが `bytes` を持つ行の値の列。
const fn all_only(bytes: u32) -> [Option<u32>; 6] {
    [Some(bytes), None, None, None, None, None]
}

const fn astc(block: AstcBlock, channel: AstcChannel) -> TextureFormat {
    TextureFormat::Astc { block, channel }
}

/// 形式ごとの期待値。列は `ASPECTS` の順。
const EXPECTED: [(TextureFormat, [Option<u32>; 6]); FORMAT_COUNT] = [
    (TextureFormat::R8Unorm, all_only(1)),
    (TextureFormat::R8Snorm, all_only(1)),
    (TextureFormat::R8Uint, all_only(1)),
    (TextureFormat::R8Sint, all_only(1)),
    (TextureFormat::R16Uint, all_only(2)),
    (TextureFormat::R16Sint, all_only(2)),
    (TextureFormat::R16Unorm, all_only(2)),
    (TextureFormat::R16Snorm, all_only(2)),
    (TextureFormat::R16Float, all_only(2)),
    (TextureFormat::Rg8Unorm, all_only(2)),
    (TextureFormat::Rg8Snorm, all_only(2)),
    (TextureFormat::Rg8Uint, all_only(2)),
    (TextureFormat::Rg8Sint, all_only(2)),
    (TextureFormat::R32Uint, all_only(4)),
    (TextureFormat::R32Sint, all_only(4)),
    (TextureFormat::R32Float, all_only(4)),
    (TextureFormat::Rg16Uint, all_only(4)),
    (TextureFormat::Rg16Sint, all_only(4)),
    (TextureFormat::Rg16Unorm, all_only(4)),
    (TextureFormat::Rg16Snorm, all_only(4)),
    (TextureFormat::Rg16Float, all_only(4)),
    (TextureFormat::Rgba8Unorm, all_only(4)),
    (TextureFormat::Rgba8UnormSrgb, all_only(4)),
    (TextureFormat::Rgba8Snorm, all_only(4)),
    (TextureFormat::Rgba8Uint, all_only(4)),
    (TextureFormat::Rgba8Sint, all_only(4)),
    (TextureFormat::Bgra8Unorm, all_only(4)),
    (TextureFormat::Bgra8UnormSrgb, all_only(4)),
    (TextureFormat::Rgb9e5Ufloat, all_only(4)),
    (TextureFormat::Rgb10a2Uint, all_only(4)),
    (TextureFormat::Rgb10a2Unorm, all_only(4)),
    (TextureFormat::Rg11b10Ufloat, all_only(4)),
    (TextureFormat::R64Uint, all_only(8)),
    (TextureFormat::Rg32Uint, all_only(8)),
    (TextureFormat::Rg32Sint, all_only(8)),
    (TextureFormat::Rg32Float, all_only(8)),
    (TextureFormat::Rgba16Uint, all_only(8)),
    (TextureFormat::Rgba16Sint, all_only(8)),
    (TextureFormat::Rgba16Unorm, all_only(8)),
    (TextureFormat::Rgba16Snorm, all_only(8)),
    (TextureFormat::Rgba16Float, all_only(8)),
    (TextureFormat::Rgba32Uint, all_only(16)),
    (TextureFormat::Rgba32Sint, all_only(16)),
    (TextureFormat::Rgba32Float, all_only(16)),
    (TextureFormat::Bc1RgbaUnorm, all_only(8)),
    (TextureFormat::Bc1RgbaUnormSrgb, all_only(8)),
    (TextureFormat::Bc4RUnorm, all_only(8)),
    (TextureFormat::Bc4RSnorm, all_only(8)),
    (TextureFormat::Etc2Rgb8Unorm, all_only(8)),
    (TextureFormat::Etc2Rgb8UnormSrgb, all_only(8)),
    (TextureFormat::Etc2Rgb8A1Unorm, all_only(8)),
    (TextureFormat::Etc2Rgb8A1UnormSrgb, all_only(8)),
    (TextureFormat::EacR11Unorm, all_only(8)),
    (TextureFormat::EacR11Snorm, all_only(8)),
    (TextureFormat::Bc2RgbaUnorm, all_only(16)),
    (TextureFormat::Bc2RgbaUnormSrgb, all_only(16)),
    (TextureFormat::Bc3RgbaUnorm, all_only(16)),
    (TextureFormat::Bc3RgbaUnormSrgb, all_only(16)),
    (TextureFormat::Bc5RgUnorm, all_only(16)),
    (TextureFormat::Bc5RgSnorm, all_only(16)),
    (TextureFormat::Bc6hRgbUfloat, all_only(16)),
    (TextureFormat::Bc6hRgbFloat, all_only(16)),
    (TextureFormat::Bc7RgbaUnorm, all_only(16)),
    (TextureFormat::Bc7RgbaUnormSrgb, all_only(16)),
    (TextureFormat::Etc2Rgba8Unorm, all_only(16)),
    (TextureFormat::Etc2Rgba8UnormSrgb, all_only(16)),
    (TextureFormat::EacRg11Unorm, all_only(16)),
    (TextureFormat::EacRg11Snorm, all_only(16)),
    (
        TextureFormat::Stencil8,
        [Some(1), Some(1), None, None, None, None],
    ),
    (
        TextureFormat::Depth16Unorm,
        [Some(2), None, Some(2), None, None, None],
    ),
    (
        TextureFormat::Depth32Float,
        [Some(4), None, Some(4), None, None, None],
    ),
    (TextureFormat::Depth24Plus, [None; 6]),
    (
        TextureFormat::Depth24PlusStencil8,
        [None, Some(1), None, None, None, None],
    ),
    (
        TextureFormat::Depth32FloatStencil8,
        [None, Some(1), Some(4), None, None, None],
    ),
    (
        TextureFormat::NV12,
        [None, None, None, Some(1), Some(2), None],
    ),
    (
        TextureFormat::P010,
        [None, None, None, Some(2), Some(4), None],
    ),
    (astc(AstcBlock::B4x4, AstcChannel::Unorm), all_only(16)),
    (astc(AstcBlock::B4x4, AstcChannel::UnormSrgb), all_only(16)),
    (astc(AstcBlock::B4x4, AstcChannel::Hdr), all_only(16)),
    (astc(AstcBlock::B5x4, AstcChannel::Unorm), all_only(16)),
    (astc(AstcBlock::B5x4, AstcChannel::UnormSrgb), all_only(16)),
    (astc(AstcBlock::B5x4, AstcChannel::Hdr), all_only(16)),
    (astc(AstcBlock::B5x5, AstcChannel::Unorm), all_only(16)),
    (astc(AstcBlock::B5x5, AstcChannel::UnormSrgb), all_only(16)),
    (astc(AstcBlock::B5x5, AstcChannel::Hdr), all_only(16)),
    (astc(AstcBlock::B6x5, AstcChannel::Unorm), all_only(16)),
    (astc(AstcBlock::B6x5, AstcChannel::UnormSrgb), all_only(16)),
    (astc(AstcBlock::B6x5, AstcChannel::Hdr), all_only(16)),
    (astc(AstcBlock::B6x6, AstcChannel::Unorm), all_only(16)),
    (astc(AstcBlock::B6x6, AstcChannel::UnormSrgb), all_only(16)),
    (astc(AstcBlock::B6x6, AstcChannel::Hdr), all_only(16)),
    (astc(AstcBlock::B8x5, AstcChannel::Unorm), all_only(16)),
    (astc(AstcBlock::B8x5, AstcChannel::UnormSrgb), all_only(16)),
    (astc(AstcBlock::B8x5, AstcChannel::Hdr), all_only(16)),
    (astc(AstcBlock::B8x6, AstcChannel::Unorm), all_only(16)),
    (astc(AstcBlock::B8x6, AstcChannel::UnormSrgb), all_only(16)),
    (astc(AstcBlock::B8x6, AstcChannel::Hdr), all_only(16)),
    (astc(AstcBlock::B8x8, AstcChannel::Unorm), all_only(16)),
    (astc(AstcBlock::B8x8, AstcChannel::UnormSrgb), all_only(16)),
    (astc(AstcBlock::B8x8, AstcChannel::Hdr), all_only(16)),
    (astc(AstcBlock::B10x5, AstcChannel::Unorm), all_only(16)),
    (astc(AstcBlock::B10x5, AstcChannel::UnormSrgb), all_only(16)),
    (astc(AstcBlock::B10x5, AstcChannel::Hdr), all_only(16)),
    (astc(AstcBlock::B10x6, AstcChannel::Unorm), all_only(16)),
    (astc(AstcBlock::B10x6, AstcChannel::UnormSrgb), all_only(16)),
    (astc(AstcBlock::B10x6, AstcChannel::Hdr), all_only(16)),
    (astc(AstcBlock::B10x8, AstcChannel::Unorm), all_only(16)),
    (astc(AstcBlock::B10x8, AstcChannel::UnormSrgb), all_only(16)),
    (astc(AstcBlock::B10x8, AstcChannel::Hdr), all_only(16)),
    (astc(AstcBlock::B10x10, AstcChannel::Unorm), all_only(16)),
    (
        astc(AstcBlock::B10x10, AstcChannel::UnormSrgb),
        all_only(16),
    ),
    (astc(AstcBlock::B10x10, AstcChannel::Hdr), all_only(16)),
    (astc(AstcBlock::B12x10, AstcChannel::Unorm), all_only(16)),
    (
        astc(AstcBlock::B12x10, AstcChannel::UnormSrgb),
        all_only(16),
    ),
    (astc(AstcBlock::B12x10, AstcChannel::Hdr), all_only(16)),
    (astc(AstcBlock::B12x12, AstcChannel::Unorm), all_only(16)),
    (
        astc(AstcBlock::B12x12, AstcChannel::UnormSrgb),
        all_only(16),
    ),
    (astc(AstcBlock::B12x12, AstcChannel::Hdr), all_only(16)),
];

#[test]
fn block_copy_size_table_has_one_row_per_format() {
    assert_eq!(TextureFormat::all().len(), FORMAT_COUNT);
    assert_eq!(EXPECTED.len(), 118);
    let unique: HashSet<TextureFormat> = EXPECTED.iter().map(|(f, _)| *f).collect();
    assert_eq!(unique.len(), 118, "表の形式に重なりがある");
    for format in TextureFormat::all() {
        let rows = EXPECTED.iter().filter(|(f, _)| f == format).count();
        assert_eq!(rows, 1, "{format:?} の行の数");
    }
}

#[test]
fn block_copy_size_matches_every_format_and_aspect() {
    let mut checked = 0usize;
    let mut some = 0usize;
    let mut none = 0usize;
    for format in TextureFormat::all() {
        let (_, row) = EXPECTED
            .iter()
            .find(|(f, _)| f == format)
            .unwrap_or_else(|| panic!("{format:?} の行が表に無い"));
        for (aspect, want) in ASPECTS.iter().zip(row.iter()) {
            assert_eq!(
                format.block_copy_size(*aspect),
                *want,
                "{format:?} {aspect:?}"
            );
            checked += 1;
            if want.is_some() {
                some += 1;
            } else {
                none += 1;
            }
        }
    }
    assert_eq!(checked, 708);
    assert_eq!(some, 123);
    assert_eq!(none, 585);
}

#[test]
fn block_copy_size_astc_rows_cover_all_blocks_and_channels() {
    let mut covered = HashSet::new();
    for (format, _) in EXPECTED.iter() {
        if let TextureFormat::Astc { block, channel } = format {
            assert!(covered.insert((*block, *channel)), "{format:?} が重なる");
        }
    }
    assert_eq!(covered.len(), 42);
    for block in AstcBlock::all() {
        for channel in AstcChannel::all() {
            assert!(
                covered.contains(&(*block, *channel)),
                "{block:?} {channel:?}"
            );
        }
    }
}
