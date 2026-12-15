//! 表示先の色空間の型と、形式ごとの色空間の集合を扱う純粋関数の置き場（TASK-2320）。
//!
//! `graphics` モジュールから再公開される（公開のパスは `fandhe_silicon_core::graphics::…`）。
//! 状態を持たない。

use crate::error::ContractError;
use crate::texture_format::TextureFormat;

/// 表示先の色空間。
///
/// 値の数字は公開しない。既定値は `Auto`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum SurfaceColorSpace {
    /// 形式と集合から [`auto_color_space`] で選ぶ値。既定値。
    #[default]
    Auto,
    /// 具体の値。
    Srgb,
    /// 具体の値。
    ExtendedSrgbLinear,
    /// 具体の値。
    DisplayP3,
    /// 具体の値。
    Bt2100Pq,
    /// 具体の値。
    Bt2100Hlg,
    /// 具体の値。
    ExtendedSrgb,
    /// 具体の値。
    ExtendedDisplayP3,
}

/// 7 つの bit の和。
const KNOWN: u8 = SurfaceColorSpaces::SRGB.bits
    | SurfaceColorSpaces::EXTENDED_SRGB_LINEAR.bits
    | SurfaceColorSpaces::DISPLAY_P3.bits
    | SurfaceColorSpaces::BT2100_PQ.bits
    | SurfaceColorSpaces::BT2100_HLG.bits
    | SurfaceColorSpaces::EXTENDED_SRGB.bits
    | SurfaceColorSpaces::EXTENDED_DISPLAY_P3.bits;

/// 形式ごとの色空間の集合。具体の 7 値に 1 bit ずつ当て、`Auto` に当たる bit は無い。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SurfaceColorSpaces {
    bits: u8,
}

impl SurfaceColorSpaces {
    /// `Srgb` だけの集合（bit 0）。
    pub const SRGB: Self = Self { bits: 1 << 0 };
    /// `ExtendedSrgbLinear` だけの集合（bit 1）。
    pub const EXTENDED_SRGB_LINEAR: Self = Self { bits: 1 << 1 };
    /// `DisplayP3` だけの集合（bit 2）。
    pub const DISPLAY_P3: Self = Self { bits: 1 << 2 };
    /// `Bt2100Pq` だけの集合（bit 3）。
    pub const BT2100_PQ: Self = Self { bits: 1 << 3 };
    /// `Bt2100Hlg` だけの集合（bit 4）。
    pub const BT2100_HLG: Self = Self { bits: 1 << 4 };
    /// `ExtendedSrgb` だけの集合（bit 5）。
    pub const EXTENDED_SRGB: Self = Self { bits: 1 << 5 };
    /// `ExtendedDisplayP3` だけの集合（bit 6）。
    pub const EXTENDED_DISPLAY_P3: Self = Self { bits: 1 << 6 };

    /// 7 つの全要素を持つ集合。
    ///
    /// ```
    /// use fandhe_silicon_core::graphics::SurfaceColorSpaces;
    /// assert_eq!(SurfaceColorSpaces::all().bits(), 0b111_1111);
    /// ```
    pub const fn all() -> Self {
        Self { bits: KNOWN }
    }

    /// 要素を持たない集合。
    ///
    /// ```
    /// use fandhe_silicon_core::graphics::SurfaceColorSpaces;
    /// assert_eq!(SurfaceColorSpaces::empty().bits(), 0);
    /// ```
    pub const fn empty() -> Self {
        Self { bits: 0 }
    }

    /// 持っている bit を返す。
    ///
    /// ```
    /// use fandhe_silicon_core::graphics::SurfaceColorSpaces;
    /// assert_eq!(SurfaceColorSpaces::DISPLAY_P3.bits(), 0b100);
    /// ```
    pub const fn bits(self) -> u8 {
        self.bits
    }

    /// bit から作る。7 つの外の bit が 1 つでもあれば `None`。
    ///
    /// ```
    /// use fandhe_silicon_core::graphics::SurfaceColorSpaces;
    /// assert_eq!(
    ///     SurfaceColorSpaces::from_bits(0b11),
    ///     Some(SurfaceColorSpaces::SRGB.union(SurfaceColorSpaces::EXTENDED_SRGB_LINEAR))
    /// );
    /// assert_eq!(SurfaceColorSpaces::from_bits(0x80), None);
    /// ```
    pub const fn from_bits(bits: u8) -> Option<Self> {
        if bits & !KNOWN == 0 {
            Some(Self { bits })
        } else {
            None
        }
    }

    /// `other` の要素をすべて持つなら真。`other` が空なら常に真。
    ///
    /// ```
    /// use fandhe_silicon_core::graphics::SurfaceColorSpaces;
    /// let s = SurfaceColorSpaces::SRGB.union(SurfaceColorSpaces::DISPLAY_P3);
    /// assert!(s.contains(SurfaceColorSpaces::SRGB));
    /// assert!(!s.contains(SurfaceColorSpaces::BT2100_PQ));
    /// ```
    pub const fn contains(self, other: Self) -> bool {
        self.bits & other.bits == other.bits
    }

    /// どちらかが持つ要素をすべて持つ集合。
    ///
    /// ```
    /// use fandhe_silicon_core::graphics::SurfaceColorSpaces;
    /// let s = SurfaceColorSpaces::SRGB.union(SurfaceColorSpaces::BT2100_HLG);
    /// assert_eq!(s.bits(), 0b1_0001);
    /// ```
    pub const fn union(self, other: Self) -> Self {
        Self {
            bits: self.bits | other.bits,
        }
    }

    /// 要素を持たないなら真。
    ///
    /// ```
    /// use fandhe_silicon_core::graphics::SurfaceColorSpaces;
    /// assert!(SurfaceColorSpaces::empty().is_empty());
    /// assert!(!SurfaceColorSpaces::SRGB.is_empty());
    /// ```
    pub const fn is_empty(self) -> bool {
        self.bits == 0
    }
}

impl SurfaceColorSpace {
    /// 対応する 1 要素の集合。`Auto` は `None`。
    ///
    /// ```
    /// use fandhe_silicon_core::graphics::{SurfaceColorSpace, SurfaceColorSpaces};
    /// assert_eq!(SurfaceColorSpace::Srgb.flag(), Some(SurfaceColorSpaces::SRGB));
    /// assert_eq!(SurfaceColorSpace::Auto.flag(), None);
    /// ```
    pub const fn flag(self) -> Option<SurfaceColorSpaces> {
        match self {
            Self::Auto => None,
            Self::Srgb => Some(SurfaceColorSpaces::SRGB),
            Self::ExtendedSrgbLinear => Some(SurfaceColorSpaces::EXTENDED_SRGB_LINEAR),
            Self::DisplayP3 => Some(SurfaceColorSpaces::DISPLAY_P3),
            Self::Bt2100Pq => Some(SurfaceColorSpaces::BT2100_PQ),
            Self::Bt2100Hlg => Some(SurfaceColorSpaces::BT2100_HLG),
            Self::ExtendedSrgb => Some(SurfaceColorSpaces::EXTENDED_SRGB),
            Self::ExtendedDisplayP3 => Some(SurfaceColorSpaces::EXTENDED_DISPLAY_P3),
        }
    }

    /// `ExtendedSrgbLinear`・`ExtendedSrgb`・`ExtendedDisplayP3`・`Bt2100Pq`・`Bt2100Hlg` で真、
    /// `Auto`・`Srgb`・`DisplayP3` で偽。
    ///
    /// ```
    /// use fandhe_silicon_core::graphics::SurfaceColorSpace;
    /// assert!(SurfaceColorSpace::Bt2100Pq.is_hdr());
    /// assert!(!SurfaceColorSpace::DisplayP3.is_hdr());
    /// ```
    pub const fn is_hdr(self) -> bool {
        match self {
            Self::Auto | Self::Srgb | Self::DisplayP3 => false,
            Self::ExtendedSrgbLinear
            | Self::ExtendedSrgb
            | Self::ExtendedDisplayP3
            | Self::Bt2100Pq
            | Self::Bt2100Hlg => true,
        }
    }
}

/// `Auto` の選び方。
///
/// 形式が `Rgba16Float` で `spaces` に `EXTENDED_SRGB_LINEAR` があれば `ExtendedSrgbLinear`。
/// そうでなく `spaces` に `SRGB` があれば `Srgb`。どちらも無ければ `None`。
/// ほかの値は選ばない。
///
/// ```
/// use fandhe_silicon_core::graphics::{SurfaceColorSpace, SurfaceColorSpaces, auto_color_space};
/// use fandhe_silicon_core::texture_format::TextureFormat;
///
/// let both = SurfaceColorSpaces::SRGB.union(SurfaceColorSpaces::EXTENDED_SRGB_LINEAR);
/// assert_eq!(
///     auto_color_space(TextureFormat::Rgba16Float, both),
///     Some(SurfaceColorSpace::ExtendedSrgbLinear)
/// );
/// assert_eq!(
///     auto_color_space(TextureFormat::Bgra8Unorm, both),
///     Some(SurfaceColorSpace::Srgb)
/// );
/// assert_eq!(
///     auto_color_space(TextureFormat::Rgba16Float, SurfaceColorSpaces::DISPLAY_P3),
///     None
/// );
/// ```
pub fn auto_color_space(
    format: TextureFormat,
    spaces: SurfaceColorSpaces,
) -> Option<SurfaceColorSpace> {
    if matches!(format, TextureFormat::Rgba16Float)
        && spaces.contains(SurfaceColorSpaces::EXTENDED_SRGB_LINEAR)
    {
        Some(SurfaceColorSpace::ExtendedSrgbLinear)
    } else if spaces.contains(SurfaceColorSpaces::SRGB) {
        Some(SurfaceColorSpace::Srgb)
    } else {
        None
    }
}

/// 要求された色空間を形式の集合で照らし、具体の値に解決する。
///
/// - 具体の値は、`spaces` にそのフラグがあればそのまま返し、無ければ拒む。
/// - `Auto` は、`format` が `formats` に無ければ拒む。あれば [`auto_color_space`] の結果を返し、
///   `None` なら拒む。
///
/// 引数は変えない。panic しない。
///
/// # Errors
///
/// 上の拒む場合に `ContractError::InvalidArgument`
/// （英語の文に操作の名前・形式・指定した色空間・集合または形式の一覧を載せる）。
///
/// ```
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::graphics::{SurfaceColorSpace, SurfaceColorSpaces, resolve_color_space};
/// use fandhe_silicon_core::texture_format::TextureFormat;
///
/// let formats = [TextureFormat::Bgra8Unorm];
/// let spaces = SurfaceColorSpaces::SRGB.union(SurfaceColorSpaces::DISPLAY_P3);
/// assert_eq!(
///     resolve_color_space(SurfaceColorSpace::DisplayP3, TextureFormat::Bgra8Unorm, &formats, spaces),
///     Ok(SurfaceColorSpace::DisplayP3)
/// );
/// assert_eq!(
///     resolve_color_space(SurfaceColorSpace::Auto, TextureFormat::Bgra8Unorm, &formats, spaces),
///     Ok(SurfaceColorSpace::Srgb)
/// );
/// assert!(matches!(
///     resolve_color_space(SurfaceColorSpace::Bt2100Pq, TextureFormat::Bgra8Unorm, &formats, spaces),
///     Err(ContractError::InvalidArgument(_))
/// ));
/// assert!(matches!(
///     resolve_color_space(SurfaceColorSpace::Auto, TextureFormat::Rgba16Float, &formats, spaces),
///     Err(ContractError::InvalidArgument(_))
/// ));
/// assert!(matches!(
///     resolve_color_space(
///         SurfaceColorSpace::Auto,
///         TextureFormat::Bgra8Unorm,
///         &formats,
///         SurfaceColorSpaces::empty()
///     ),
///     Err(ContractError::InvalidArgument(_))
/// ));
/// ```
pub fn resolve_color_space(
    requested: SurfaceColorSpace,
    format: TextureFormat,
    formats: &[TextureFormat],
    spaces: SurfaceColorSpaces,
) -> Result<SurfaceColorSpace, ContractError> {
    match requested.flag() {
        Some(flag) => {
            if spaces.contains(flag) {
                Ok(requested)
            } else {
                Err(ContractError::InvalidArgument(format!(
                    "resolve_color_space: color space {requested:?} is not in the set {spaces:?} for format {format:?}"
                )))
            }
        }
        None => {
            if !formats.contains(&format) {
                return Err(ContractError::InvalidArgument(format!(
                    "resolve_color_space: color space {requested:?} cannot be resolved because format {format:?} is not in the supported formats {formats:?}"
                )));
            }
            auto_color_space(format, spaces).ok_or_else(|| {
                ContractError::InvalidArgument(format!(
                    "resolve_color_space: color space {requested:?} cannot be resolved for format {format:?} with the set {spaces:?}"
                ))
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use SurfaceColorSpace::*;

    #[test]
    fn variant_count() {
        // `_` の腕を置かないので、値を足すと型検査で落ちる。
        let all = [
            Auto,
            Srgb,
            ExtendedSrgbLinear,
            DisplayP3,
            Bt2100Pq,
            Bt2100Hlg,
            ExtendedSrgb,
            ExtendedDisplayP3,
        ];
        assert_eq!(all.len(), 8);
        for space in all {
            let has_flag = match space {
                Auto => false,
                Srgb | ExtendedSrgbLinear | DisplayP3 | Bt2100Pq | Bt2100Hlg | ExtendedSrgb
                | ExtendedDisplayP3 => true,
            };
            assert_eq!(space.flag().is_some(), has_flag);
        }
    }

    #[test]
    fn flag_bit_positions() {
        assert_eq!(SurfaceColorSpaces::SRGB.bits(), 1 << 0);
        assert_eq!(SurfaceColorSpaces::EXTENDED_SRGB_LINEAR.bits(), 1 << 1);
        assert_eq!(SurfaceColorSpaces::DISPLAY_P3.bits(), 1 << 2);
        assert_eq!(SurfaceColorSpaces::BT2100_PQ.bits(), 1 << 3);
        assert_eq!(SurfaceColorSpaces::BT2100_HLG.bits(), 1 << 4);
        assert_eq!(SurfaceColorSpaces::EXTENDED_SRGB.bits(), 1 << 5);
        assert_eq!(SurfaceColorSpaces::EXTENDED_DISPLAY_P3.bits(), 1 << 6);
        assert_eq!(SurfaceColorSpaces::all().bits(), 0x7f);
    }

    #[test]
    fn from_bits_rejects_outside_bits() {
        assert_eq!(
            SurfaceColorSpaces::from_bits(0x7f),
            Some(SurfaceColorSpaces::all())
        );
        assert_eq!(
            SurfaceColorSpaces::from_bits(0),
            Some(SurfaceColorSpaces::empty())
        );
        assert_eq!(SurfaceColorSpaces::from_bits(1 << 7), None);
        assert_eq!(SurfaceColorSpaces::from_bits(0xff), None);
    }

    #[test]
    fn default_is_auto() {
        assert_eq!(SurfaceColorSpace::default(), Auto);
    }

    #[test]
    fn is_hdr_all_values() {
        let expected = [
            (Auto, false),
            (Srgb, false),
            (DisplayP3, false),
            (ExtendedSrgbLinear, true),
            (ExtendedSrgb, true),
            (ExtendedDisplayP3, true),
            (Bt2100Pq, true),
            (Bt2100Hlg, true),
        ];
        for (space, hdr) in expected {
            assert_eq!(space.is_hdr(), hdr, "{space:?}");
        }
    }

    #[test]
    fn auto_color_space_branches() {
        let both = SurfaceColorSpaces::SRGB.union(SurfaceColorSpaces::EXTENDED_SRGB_LINEAR);
        assert_eq!(
            auto_color_space(TextureFormat::Rgba16Float, both),
            Some(ExtendedSrgbLinear)
        );
        assert_eq!(
            auto_color_space(TextureFormat::Rgba16Float, SurfaceColorSpaces::SRGB),
            Some(Srgb)
        );
        assert_eq!(
            auto_color_space(TextureFormat::Bgra8Unorm, both),
            Some(Srgb)
        );
        assert_eq!(
            auto_color_space(
                TextureFormat::Bgra8Unorm,
                SurfaceColorSpaces::EXTENDED_SRGB_LINEAR
            ),
            None
        );
        assert_eq!(
            auto_color_space(TextureFormat::Rgba16Float, SurfaceColorSpaces::empty()),
            None
        );
    }

    #[test]
    fn resolve_color_space_branches() {
        let f16 = [TextureFormat::Rgba16Float];
        let both = SurfaceColorSpaces::SRGB.union(SurfaceColorSpaces::EXTENDED_SRGB_LINEAR);
        assert_eq!(
            resolve_color_space(Auto, TextureFormat::Rgba16Float, &f16, both),
            Ok(ExtendedSrgbLinear)
        );
        assert_eq!(
            resolve_color_space(
                Auto,
                TextureFormat::Rgba16Float,
                &f16,
                SurfaceColorSpaces::SRGB
            ),
            Ok(Srgb)
        );
        assert!(matches!(
            resolve_color_space(
                Auto,
                TextureFormat::Bgra8Unorm,
                &[TextureFormat::Bgra8Unorm],
                SurfaceColorSpaces::EXTENDED_SRGB_LINEAR
            ),
            Err(ContractError::InvalidArgument(_))
        ));
        assert_eq!(
            resolve_color_space(
                DisplayP3,
                TextureFormat::Rgba16Float,
                &f16,
                SurfaceColorSpaces::DISPLAY_P3
            ),
            Ok(DisplayP3)
        );
        let Err(ContractError::InvalidArgument(msg)) =
            resolve_color_space(Auto, TextureFormat::Bgra8Unorm, &f16, both)
        else {
            panic!("expected rejection");
        };
        assert!(msg.contains("Auto"), "{msg}");
        let Err(ContractError::InvalidArgument(msg)) =
            resolve_color_space(Bt2100Pq, TextureFormat::Rgba16Float, &f16, both)
        else {
            panic!("expected rejection");
        };
        assert!(msg.contains("Bt2100Pq"), "{msg}");
    }
}
