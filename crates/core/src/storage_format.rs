//! storage texture の格納形式の型 [`StorageFormat`] と、[`TextureFormat`] との写し（TASK-2401 のポインタ）。
//!
//! 値の名前は [`TextureFormat`] と同じ。逆向きの写しは [`TextureFormat::to_storage_format`]。
//! 値は形式の名前を表すだけで、その device で格納に使えるかは形式の問合せの側の持ち分。

use crate::texture_format::TextureFormat;

/// storage texture の格納形式。41 値。
///
/// この型の値があっても、その device で格納に使えるとは限らない。使えるかは形式の問合せで見る。
/// `#[repr]` は付けず、判別子の数値は公開しない。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum StorageFormat {
    /// 赤・8 ビット/チャネルの符号なし正規化。
    R8Unorm,
    /// 赤・8 ビット/チャネルの符号付き正規化。
    R8Snorm,
    /// 赤・8 ビット/チャネルの符号なし整数。
    R8Uint,
    /// 赤・8 ビット/チャネルの符号付き整数。
    R8Sint,
    /// 赤・16 ビット/チャネルの符号なし整数。
    R16Uint,
    /// 赤・16 ビット/チャネルの符号付き整数。
    R16Sint,
    /// 赤・16 ビット/チャネルの符号なし正規化。
    R16Unorm,
    /// 赤・16 ビット/チャネルの符号付き正規化。
    R16Snorm,
    /// 赤・16 ビット/チャネルの浮動小数点。
    R16Float,
    /// 赤緑・8 ビット/チャネルの符号なし正規化。
    Rg8Unorm,
    /// 赤緑・8 ビット/チャネルの符号付き正規化。
    Rg8Snorm,
    /// 赤緑・8 ビット/チャネルの符号なし整数。
    Rg8Uint,
    /// 赤緑・8 ビット/チャネルの符号付き整数。
    Rg8Sint,
    /// 赤・32 ビット/チャネルの符号なし整数。
    R32Uint,
    /// 赤・32 ビット/チャネルの符号付き整数。
    R32Sint,
    /// 赤・32 ビット/チャネルの浮動小数点。
    R32Float,
    /// 赤緑・16 ビット/チャネルの符号なし整数。
    Rg16Uint,
    /// 赤緑・16 ビット/チャネルの符号付き整数。
    Rg16Sint,
    /// 赤緑・16 ビット/チャネルの符号なし正規化。
    Rg16Unorm,
    /// 赤緑・16 ビット/チャネルの符号付き正規化。
    Rg16Snorm,
    /// 赤緑・16 ビット/チャネルの浮動小数点。
    Rg16Float,
    /// 赤緑青アルファ・8 ビット/チャネルの符号なし正規化。
    Rgba8Unorm,
    /// 赤緑青アルファ・8 ビット/チャネルの符号付き正規化。
    Rgba8Snorm,
    /// 赤緑青アルファ・8 ビット/チャネルの符号なし整数。
    Rgba8Uint,
    /// 赤緑青アルファ・8 ビット/チャネルの符号付き整数。
    Rgba8Sint,
    /// 青緑赤アルファ・8 ビット/チャネルの符号なし正規化。
    Bgra8Unorm,
    /// 赤緑青 10 ビット・アルファ 2 ビットの符号なし整数。
    Rgb10a2Uint,
    /// 赤緑青 10 ビット・アルファ 2 ビットの符号なし正規化。
    Rgb10a2Unorm,
    /// 赤緑 11 ビット・青 10 ビットの符号なし浮動小数点。
    Rg11b10Ufloat,
    /// 赤・64 ビット/チャネルの符号なし整数。
    R64Uint,
    /// 赤緑・32 ビット/チャネルの符号なし整数。
    Rg32Uint,
    /// 赤緑・32 ビット/チャネルの符号付き整数。
    Rg32Sint,
    /// 赤緑・32 ビット/チャネルの浮動小数点。
    Rg32Float,
    /// 赤緑青アルファ・16 ビット/チャネルの符号なし整数。
    Rgba16Uint,
    /// 赤緑青アルファ・16 ビット/チャネルの符号付き整数。
    Rgba16Sint,
    /// 赤緑青アルファ・16 ビット/チャネルの符号なし正規化。
    Rgba16Unorm,
    /// 赤緑青アルファ・16 ビット/チャネルの符号付き正規化。
    Rgba16Snorm,
    /// 赤緑青アルファ・16 ビット/チャネルの浮動小数点。
    Rgba16Float,
    /// 赤緑青アルファ・32 ビット/チャネルの符号なし整数。
    Rgba32Uint,
    /// 赤緑青アルファ・32 ビット/チャネルの符号付き整数。
    Rgba32Sint,
    /// 赤緑青アルファ・32 ビット/チャネルの浮動小数点。
    Rgba32Float,
}

impl From<StorageFormat> for TextureFormat {
    fn from(format: StorageFormat) -> Self {
        match format {
            StorageFormat::R8Unorm => TextureFormat::R8Unorm,
            StorageFormat::R8Snorm => TextureFormat::R8Snorm,
            StorageFormat::R8Uint => TextureFormat::R8Uint,
            StorageFormat::R8Sint => TextureFormat::R8Sint,
            StorageFormat::R16Uint => TextureFormat::R16Uint,
            StorageFormat::R16Sint => TextureFormat::R16Sint,
            StorageFormat::R16Unorm => TextureFormat::R16Unorm,
            StorageFormat::R16Snorm => TextureFormat::R16Snorm,
            StorageFormat::R16Float => TextureFormat::R16Float,
            StorageFormat::Rg8Unorm => TextureFormat::Rg8Unorm,
            StorageFormat::Rg8Snorm => TextureFormat::Rg8Snorm,
            StorageFormat::Rg8Uint => TextureFormat::Rg8Uint,
            StorageFormat::Rg8Sint => TextureFormat::Rg8Sint,
            StorageFormat::R32Uint => TextureFormat::R32Uint,
            StorageFormat::R32Sint => TextureFormat::R32Sint,
            StorageFormat::R32Float => TextureFormat::R32Float,
            StorageFormat::Rg16Uint => TextureFormat::Rg16Uint,
            StorageFormat::Rg16Sint => TextureFormat::Rg16Sint,
            StorageFormat::Rg16Unorm => TextureFormat::Rg16Unorm,
            StorageFormat::Rg16Snorm => TextureFormat::Rg16Snorm,
            StorageFormat::Rg16Float => TextureFormat::Rg16Float,
            StorageFormat::Rgba8Unorm => TextureFormat::Rgba8Unorm,
            StorageFormat::Rgba8Snorm => TextureFormat::Rgba8Snorm,
            StorageFormat::Rgba8Uint => TextureFormat::Rgba8Uint,
            StorageFormat::Rgba8Sint => TextureFormat::Rgba8Sint,
            StorageFormat::Bgra8Unorm => TextureFormat::Bgra8Unorm,
            StorageFormat::Rgb10a2Uint => TextureFormat::Rgb10a2Uint,
            StorageFormat::Rgb10a2Unorm => TextureFormat::Rgb10a2Unorm,
            StorageFormat::Rg11b10Ufloat => TextureFormat::Rg11b10Ufloat,
            StorageFormat::R64Uint => TextureFormat::R64Uint,
            StorageFormat::Rg32Uint => TextureFormat::Rg32Uint,
            StorageFormat::Rg32Sint => TextureFormat::Rg32Sint,
            StorageFormat::Rg32Float => TextureFormat::Rg32Float,
            StorageFormat::Rgba16Uint => TextureFormat::Rgba16Uint,
            StorageFormat::Rgba16Sint => TextureFormat::Rgba16Sint,
            StorageFormat::Rgba16Unorm => TextureFormat::Rgba16Unorm,
            StorageFormat::Rgba16Snorm => TextureFormat::Rgba16Snorm,
            StorageFormat::Rgba16Float => TextureFormat::Rgba16Float,
            StorageFormat::Rgba32Uint => TextureFormat::Rgba32Uint,
            StorageFormat::Rgba32Sint => TextureFormat::Rgba32Sint,
            StorageFormat::Rgba32Float => TextureFormat::Rgba32Float,
        }
    }
}
