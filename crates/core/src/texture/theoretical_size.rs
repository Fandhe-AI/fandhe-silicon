//! テクスチャの記述子の値から、理論上のバイト数を求める純粋関数と結果の型（TASK-1949）。
//!
//! `texture` モジュールの一部で、公開のパスは `fandhe_silicon_core::texture::…`。
//! 背後実装の API は呼ばず、エラーの文字列のほかは確保しない。

use super::{TextureAspect, TextureDimension, TextureExtent};
use crate::error::ContractError;
use crate::texture_format::TextureFormat;

/// この段から後は、縮む軸の大きさがすべて 1 になる。
const LAST_SHRINKING_LEVEL: u32 = 31;

/// テクスチャの理論上のバイト数。目安の値で、確保の長さには使わない。
///
/// 整数への暗黙の変換は持たず、値は [`TheoreticalTextureSize::bytes`] で取り出す。
/// [`theoretical_texture_size`] だけが作る。
///
/// ```compile_fail,E0451
/// use fandhe_silicon_core::texture::TheoreticalTextureSize;
///
/// let _ = TheoreticalTextureSize { bytes: 4 };
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[must_use]
pub struct TheoreticalTextureSize {
    bytes: u64,
}

impl TheoreticalTextureSize {
    /// 理論上のバイト数を返す。確保の長さには使わない。
    #[must_use]
    pub const fn bytes(self) -> u64 {
        self.bytes
    }
}

/// テクスチャの理論上の大きさ（全ての mip の段・層・サンプルの合計）を求める。
///
/// - 目安の値で、実際の使用量はこれより大きくなりうる。確保の長さに使わない
/// - 記述子の検査を兼ねないので、値が返っても作れるとは限らない
/// - 辺（幅・高さ・3 次元の奥行き）の 0 は 1 と同じに扱う
/// - 段数・サンプル数が 0、1・2 次元で層数が 0 のときは 0
/// - `Depth24Plus`・`Depth24PlusStencil8`・`Depth32FloatStencil8`・`NV12`・`P010` は目安の値を使う
///
/// # Errors
///
/// 計算があふれるとき、または形式の 1 ブロックの大きさが決まらないときは
/// [`ContractError::InvalidArgument`]。
///
/// ```
/// use fandhe_silicon_core::texture::{TextureDimension, TextureExtent, theoretical_texture_size};
/// use fandhe_silicon_core::texture_format::TextureFormat;
///
/// let size = TextureExtent { width: 100, height: 60, depth_or_array_layers: 1 };
/// let s = theoretical_texture_size(TextureDimension::D2, size, TextureFormat::Rgba8Unorm, 7, 1)?;
/// assert_eq!(s.bytes(), 31_924);
/// # Ok::<(), fandhe_silicon_core::error::ContractError>(())
/// ```
pub fn theoretical_texture_size(
    dimension: TextureDimension,
    size: TextureExtent,
    format: TextureFormat,
    mip_level_count: u32,
    sample_count: u32,
) -> Result<TheoreticalTextureSize, ContractError> {
    let block = block_bytes(
        format,
        format.block_copy_size(TextureAspect::All),
        approximate_block_bytes(format),
    )?;
    let no_layers = dimension != TextureDimension::D3 && size.depth_or_array_layers == 0;
    if mip_level_count == 0 || sample_count == 0 || no_layers {
        return Ok(TheoreticalTextureSize { bytes: 0 });
    }

    let level = |l| level_bytes(dimension, size, format.block_dimensions(), block, l);
    let looped = mip_level_count.min(LAST_SHRINKING_LEVEL);
    let mut total = 0u64;
    for l in 0..looped {
        total = total.checked_add(level(l)?).ok_or_else(overflow)?;
    }
    // 残りの段は同じ大きさなので掛けて足し、繰り返しを段数に比例させない。
    let rest = mip_level_count - looped;
    if rest > 0 {
        total = level(LAST_SHRINKING_LEVEL)?
            .checked_mul(u64::from(rest))
            .and_then(|v| total.checked_add(v))
            .ok_or_else(overflow)?;
    }
    let bytes = total
        .checked_mul(u64::from(sample_count))
        .ok_or_else(overflow)?;
    Ok(TheoreticalTextureSize { bytes })
}

fn overflow() -> ContractError {
    ContractError::InvalidArgument("texture theoretical size overflow".to_string())
}

/// 面全体の 1 ブロックの値、無ければ目安の値。どちらも無ければ断る。
fn block_bytes(
    format: TextureFormat,
    copy_size: Option<u32>,
    approximate: Option<u32>,
) -> Result<u64, ContractError> {
    copy_size.or(approximate).map(u64::from).ok_or_else(|| {
        ContractError::InvalidArgument(format!("texture theoretical size unknown for {format:?}"))
    })
}

/// 面全体の 1 ブロックの値を持たない形式の目安の値。
fn approximate_block_bytes(format: TextureFormat) -> Option<u32> {
    match format {
        TextureFormat::Depth24Plus | TextureFormat::Depth24PlusStencil8 => Some(4),
        TextureFormat::Depth32FloatStencil8 => Some(8),
        TextureFormat::NV12 => Some(3),
        TextureFormat::P010 => Some(6),
        _ => None,
    }
}

/// 1 つの段のバイト数（1 サンプル分）。層は段で縮まない。
fn level_bytes(
    dimension: TextureDimension,
    size: TextureExtent,
    (block_width, block_height): (u32, u32),
    block: u64,
    level: u32,
) -> Result<u64, ContractError> {
    let shrink = |v: u32| v.checked_shr(level).unwrap_or(0).max(1);
    let depth = match dimension {
        TextureDimension::D3 => shrink(size.depth_or_array_layers),
        TextureDimension::D1 | TextureDimension::D2 => size.depth_or_array_layers,
    };
    let columns = shrink(size.width).div_ceil(block_width);
    let rows = shrink(size.height).div_ceil(block_height);
    u64::from(columns)
        .checked_mul(u64::from(rows))
        .and_then(|v| v.checked_mul(u64::from(depth)))
        .and_then(|v| v.checked_mul(block))
        .ok_or_else(overflow)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_bytes_prefers_copy_size_then_approximate() {
        let f = TextureFormat::Depth24Plus;
        assert_eq!(block_bytes(f, Some(1), Some(2)), Ok(1));
        assert_eq!(block_bytes(f, None, Some(2)), Ok(2));
        assert!(matches!(
            block_bytes(f, None, None),
            Err(ContractError::InvalidArgument(_))
        ));
    }
}
