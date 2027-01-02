//! テクスチャの理論上の大きさの試験（TASK-1949）。公開のパスだけを使う。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::texture::{
    TextureAspect, TextureDimension, TextureExtent, theoretical_texture_size,
};
use fandhe_silicon_core::texture_format::{AstcBlock, AstcChannel, TextureFormat};

const MAX: u32 = u32::MAX;

fn bytes(
    dimension: TextureDimension,
    (width, height, depth_or_array_layers): (u32, u32, u32),
    format: TextureFormat,
    mips: u32,
    samples: u32,
) -> Result<u64, ContractError> {
    let size = TextureExtent {
        width,
        height,
        depth_or_array_layers,
    };
    theoretical_texture_size(dimension, size, format, mips, samples).map(|s| s.bytes())
}

fn d2(size: (u32, u32, u32), format: TextureFormat, mips: u32) -> Result<u64, ContractError> {
    bytes(TextureDimension::D2, size, format, mips, 1)
}

fn assert_overflow(result: Result<u64, ContractError>) {
    assert!(
        matches!(result, Err(ContractError::InvalidArgument(_))),
        "{result:?}"
    );
}

#[test]
fn sums_all_mip_levels() {
    assert_eq!(d2((100, 60, 1), TextureFormat::Rgba8Unorm, 7), Ok(31_924));
}

#[test]
fn depth_shrinks_only_in_3d() {
    let f = TextureFormat::Rgba8Unorm;
    assert_eq!(bytes(TextureDimension::D3, (8, 8, 4), f, 4, 1), Ok(1_172));
    assert_eq!(bytes(TextureDimension::D2, (8, 8, 4), f, 4, 1), Ok(1_360));
}

#[test]
fn compressed_extents_round_up_to_blocks() {
    assert_eq!(d2((5, 5, 1), TextureFormat::Bc7RgbaUnorm, 1), Ok(64));
    assert_eq!(d2((10, 6, 1), TextureFormat::Bc1RgbaUnorm, 4), Ok(80));
    let astc = TextureFormat::Astc {
        block: AstcBlock::B8x5,
        channel: AstcChannel::Unorm,
    };
    assert_eq!(d2((12, 12, 1), astc, 4), Ok(160));
}

#[test]
fn multiplies_sample_count() {
    let f = TextureFormat::Rgba8Unorm;
    assert_eq!(
        bytes(TextureDimension::D2, (64, 64, 1), f, 1, 4),
        Ok(65_536)
    );
}

#[test]
fn huge_mip_counts_use_one_texel_levels() {
    assert_eq!(
        d2((4, 4, 1), TextureFormat::Rgba8Unorm, MAX),
        Ok(17_179_869_252)
    );
    assert_eq!(
        d2((MAX, 1, 1), TextureFormat::R8Unorm, 33),
        Ok(8_589_934_559)
    );
}

#[test]
fn large_values_below_the_limit_are_exact() {
    assert_eq!(
        d2((MAX, MAX, 1), TextureFormat::R8Unorm, 1),
        Ok(18_446_744_065_119_617_025)
    );
}

#[test]
fn zero_counts_yield_zero_before_any_multiplication() {
    let f = TextureFormat::Rgba8Unorm;
    assert_eq!(d2((MAX, MAX, MAX), f, 0), Ok(0));
    assert_eq!(bytes(TextureDimension::D2, (MAX, MAX, MAX), f, 1, 0), Ok(0));
    assert_eq!(d2((MAX, MAX, 0), f, MAX), Ok(0));
    assert_eq!(bytes(TextureDimension::D1, (MAX, MAX, 0), f, 1, 1), Ok(0));
}

#[test]
fn zero_extent_counts_as_one() {
    let f = TextureFormat::Rgba8Unorm;
    assert_eq!(d2((0, 0, 1), f, 1), Ok(4));
    assert_eq!(bytes(TextureDimension::D3, (0, 0, 0), f, 1, 1), Ok(4));
}

#[test]
fn overflow_is_rejected_at_each_step() {
    let r8 = TextureFormat::R8Unorm;
    let rgba32 = TextureFormat::Rgba32Float;
    // 段の中の掛け算
    assert_overflow(d2((MAX, MAX, 1), TextureFormat::Rgba8Unorm, 1));
    // 段の足し算
    assert_overflow(d2((MAX, MAX, 1), r8, 2));
    // 残りの段の掛け算
    assert!(d2((1, 1, MAX), rgba32, 31).is_ok());
    assert_overflow(d2((1, 1, MAX), rgba32, MAX));
    // サンプル数の掛け算
    let d = TextureDimension::D2;
    assert!(bytes(d, (65_536, 65_536, 1), rgba32, 1, 1).is_ok());
    assert_overflow(bytes(d, (65_536, 65_536, 1), rgba32, 1, MAX));
}

#[test]
fn every_format_has_a_size() {
    let approximate = [
        (TextureFormat::Depth24Plus, 4),
        (TextureFormat::Depth24PlusStencil8, 4),
        (TextureFormat::Depth32FloatStencil8, 8),
        (TextureFormat::NV12, 3),
        (TextureFormat::P010, 6),
    ];
    let mut without_copy_size = Vec::new();
    for &format in TextureFormat::all() {
        let (width, height) = format.block_dimensions();
        let one_block = d2((width, height, 1), format, 1);
        match format.block_copy_size(TextureAspect::All) {
            Some(size) => assert_eq!(one_block, Ok(u64::from(size)), "{format:?}"),
            None => {
                let expected = approximate.iter().find(|(f, _)| *f == format);
                assert_eq!(one_block.ok(), expected.map(|&(_, n)| n), "{format:?}");
                without_copy_size.push(format);
            }
        }
    }
    assert_eq!(without_copy_size.len(), approximate.len());
    assert!(
        approximate
            .iter()
            .all(|(f, _)| without_copy_size.contains(f))
    );
}
