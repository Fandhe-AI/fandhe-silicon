//! 頂点形式の値の型と、形式ごとのバイト長・頂点シェーダーが受ける成分の型と数を返す表の置き場（TASK-2210）。
//!
//! `graphics` モジュールから再公開される（公開のパスは `fandhe_silicon_core::graphics::…`）。
//! 背後実装の API は呼ばず、状態を持たない。

/// 頂点バッファの 1 属性が取る形式。`ALL` に全 45 値を宣言の順に並べる。
///
/// `#[non_exhaustive]` なので、外の crate の `match` は `_` の腕が要る。
///
/// ```compile_fail,E0004
/// use fandhe_silicon_core::graphics::VertexFormat as F;
/// fn f(v: F) {
///     match v {
///         F::Uint8 => {}
///         F::Uint8x2 => {}
///         F::Uint8x4 => {}
///         F::Sint8 => {}
///         F::Sint8x2 => {}
///         F::Sint8x4 => {}
///         F::Unorm8 => {}
///         F::Unorm8x2 => {}
///         F::Unorm8x4 => {}
///         F::Snorm8 => {}
///         F::Snorm8x2 => {}
///         F::Snorm8x4 => {}
///         F::Uint16 => {}
///         F::Uint16x2 => {}
///         F::Uint16x4 => {}
///         F::Sint16 => {}
///         F::Sint16x2 => {}
///         F::Sint16x4 => {}
///         F::Unorm16 => {}
///         F::Unorm16x2 => {}
///         F::Unorm16x4 => {}
///         F::Snorm16 => {}
///         F::Snorm16x2 => {}
///         F::Snorm16x4 => {}
///         F::Float16 => {}
///         F::Float16x2 => {}
///         F::Float16x4 => {}
///         F::Float32 => {}
///         F::Float32x2 => {}
///         F::Float32x3 => {}
///         F::Float32x4 => {}
///         F::Uint32 => {}
///         F::Uint32x2 => {}
///         F::Uint32x3 => {}
///         F::Uint32x4 => {}
///         F::Sint32 => {}
///         F::Sint32x2 => {}
///         F::Sint32x3 => {}
///         F::Sint32x4 => {}
///         F::Float64 => {}
///         F::Float64x2 => {}
///         F::Float64x3 => {}
///         F::Float64x4 => {}
///         F::Unorm10_10_10_2 => {}
///         F::Unorm8x4Bgra => {}
///     }
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum VertexFormat {
    /// 8 ビットの成分 1 個。
    Uint8,
    /// 8 ビットの成分 2 個。
    Uint8x2,
    /// 8 ビットの成分 4 個。
    Uint8x4,
    /// 8 ビットの成分 1 個。
    Sint8,
    /// 8 ビットの成分 2 個。
    Sint8x2,
    /// 8 ビットの成分 4 個。
    Sint8x4,
    /// 8 ビットの成分 1 個。
    Unorm8,
    /// 8 ビットの成分 2 個。
    Unorm8x2,
    /// 8 ビットの成分 4 個。
    Unorm8x4,
    /// 8 ビットの成分 1 個。
    Snorm8,
    /// 8 ビットの成分 2 個。
    Snorm8x2,
    /// 8 ビットの成分 4 個。
    Snorm8x4,
    /// 16 ビットの成分 1 個。
    Uint16,
    /// 16 ビットの成分 2 個。
    Uint16x2,
    /// 16 ビットの成分 4 個。
    Uint16x4,
    /// 16 ビットの成分 1 個。
    Sint16,
    /// 16 ビットの成分 2 個。
    Sint16x2,
    /// 16 ビットの成分 4 個。
    Sint16x4,
    /// 16 ビットの成分 1 個。
    Unorm16,
    /// 16 ビットの成分 2 個。
    Unorm16x2,
    /// 16 ビットの成分 4 個。
    Unorm16x4,
    /// 16 ビットの成分 1 個。
    Snorm16,
    /// 16 ビットの成分 2 個。
    Snorm16x2,
    /// 16 ビットの成分 4 個。
    Snorm16x4,
    /// 16 ビットの成分 1 個。
    Float16,
    /// 16 ビットの成分 2 個。
    Float16x2,
    /// 16 ビットの成分 4 個。
    Float16x4,
    /// 32 ビットの成分 1 個。
    Float32,
    /// 32 ビットの成分 2 個。
    Float32x2,
    /// 32 ビットの成分 3 個。
    Float32x3,
    /// 32 ビットの成分 4 個。
    Float32x4,
    /// 32 ビットの成分 1 個。
    Uint32,
    /// 32 ビットの成分 2 個。
    Uint32x2,
    /// 32 ビットの成分 3 個。
    Uint32x3,
    /// 32 ビットの成分 4 個。
    Uint32x4,
    /// 32 ビットの成分 1 個。
    Sint32,
    /// 32 ビットの成分 2 個。
    Sint32x2,
    /// 32 ビットの成分 3 個。
    Sint32x3,
    /// 32 ビットの成分 4 個。
    Sint32x4,
    /// 64 ビットの成分 1 個。
    Float64,
    /// 64 ビットの成分 2 個。
    Float64x2,
    /// 64 ビットの成分 3 個。
    Float64x3,
    /// 64 ビットの成分 4 個。
    Float64x4,
    /// 10・10・10・2 ビットの 4 成分を 32 ビットに詰めた形式。
    Unorm10_10_10_2,
    /// 8 ビットの 4 成分を B・G・R・A の順に並べた形式。
    Unorm8x4Bgra,
}

impl VertexFormat {
    /// 全 45 値（宣言の順）。
    ///
    /// ```
    /// use fandhe_silicon_core::graphics::VertexFormat;
    /// assert_eq!(VertexFormat::ALL.len(), 45);
    /// assert_eq!(VertexFormat::ALL[0], VertexFormat::Uint8);
    /// ```
    pub const ALL: &'static [Self] = &[
        Self::Uint8,
        Self::Uint8x2,
        Self::Uint8x4,
        Self::Sint8,
        Self::Sint8x2,
        Self::Sint8x4,
        Self::Unorm8,
        Self::Unorm8x2,
        Self::Unorm8x4,
        Self::Snorm8,
        Self::Snorm8x2,
        Self::Snorm8x4,
        Self::Uint16,
        Self::Uint16x2,
        Self::Uint16x4,
        Self::Sint16,
        Self::Sint16x2,
        Self::Sint16x4,
        Self::Unorm16,
        Self::Unorm16x2,
        Self::Unorm16x4,
        Self::Snorm16,
        Self::Snorm16x2,
        Self::Snorm16x4,
        Self::Float16,
        Self::Float16x2,
        Self::Float16x4,
        Self::Float32,
        Self::Float32x2,
        Self::Float32x3,
        Self::Float32x4,
        Self::Uint32,
        Self::Uint32x2,
        Self::Uint32x3,
        Self::Uint32x4,
        Self::Sint32,
        Self::Sint32x2,
        Self::Sint32x3,
        Self::Sint32x4,
        Self::Float64,
        Self::Float64x2,
        Self::Float64x3,
        Self::Float64x4,
        Self::Unorm10_10_10_2,
        Self::Unorm8x4Bgra,
    ];

    /// 1 頂点ぶんのバイト長。
    ///
    /// ```
    /// use fandhe_silicon_core::graphics::VertexFormat;
    /// assert_eq!(VertexFormat::Uint8x4.byte_size(), 4);
    /// assert_eq!(VertexFormat::Float32x3.byte_size(), 12);
    /// assert_eq!(VertexFormat::Float64x4.byte_size(), 32);
    /// ```
    #[must_use]
    pub const fn byte_size(self) -> u64 {
        match self {
            Self::Uint8 => 1,
            Self::Uint8x2 => 2,
            Self::Uint8x4 => 4,
            Self::Sint8 => 1,
            Self::Sint8x2 => 2,
            Self::Sint8x4 => 4,
            Self::Unorm8 => 1,
            Self::Unorm8x2 => 2,
            Self::Unorm8x4 => 4,
            Self::Snorm8 => 1,
            Self::Snorm8x2 => 2,
            Self::Snorm8x4 => 4,
            Self::Uint16 => 2,
            Self::Uint16x2 => 4,
            Self::Uint16x4 => 8,
            Self::Sint16 => 2,
            Self::Sint16x2 => 4,
            Self::Sint16x4 => 8,
            Self::Unorm16 => 2,
            Self::Unorm16x2 => 4,
            Self::Unorm16x4 => 8,
            Self::Snorm16 => 2,
            Self::Snorm16x2 => 4,
            Self::Snorm16x4 => 8,
            Self::Float16 => 2,
            Self::Float16x2 => 4,
            Self::Float16x4 => 8,
            Self::Float32 => 4,
            Self::Float32x2 => 8,
            Self::Float32x3 => 12,
            Self::Float32x4 => 16,
            Self::Uint32 => 4,
            Self::Uint32x2 => 8,
            Self::Uint32x3 => 12,
            Self::Uint32x4 => 16,
            Self::Sint32 => 4,
            Self::Sint32x2 => 8,
            Self::Sint32x3 => 12,
            Self::Sint32x4 => 16,
            Self::Float64 => 8,
            Self::Float64x2 => 16,
            Self::Float64x3 => 24,
            Self::Float64x4 => 32,
            Self::Unorm10_10_10_2 => 4,
            Self::Unorm8x4Bgra => 4,
        }
    }

    /// 頂点シェーダーが受ける成分の型と数。64 ビットの 4 値（`Float64` 系）は `None`。
    ///
    /// ```
    /// use fandhe_silicon_core::graphics::{VertexFormat, VertexShaderScalar};
    /// let i = VertexFormat::Sint16x2.shader_input().unwrap();
    /// assert_eq!((i.scalar(), i.components()), (VertexShaderScalar::I32, 2));
    /// assert!(VertexFormat::Float64.shader_input().is_none());
    /// ```
    #[must_use]
    pub const fn shader_input(self) -> Option<VertexShaderInput> {
        match self {
            Self::Uint8 => Some(VertexShaderInput::new(VertexShaderScalar::U32, 1)),
            Self::Uint8x2 => Some(VertexShaderInput::new(VertexShaderScalar::U32, 2)),
            Self::Uint8x4 => Some(VertexShaderInput::new(VertexShaderScalar::U32, 4)),
            Self::Sint8 => Some(VertexShaderInput::new(VertexShaderScalar::I32, 1)),
            Self::Sint8x2 => Some(VertexShaderInput::new(VertexShaderScalar::I32, 2)),
            Self::Sint8x4 => Some(VertexShaderInput::new(VertexShaderScalar::I32, 4)),
            Self::Unorm8 => Some(VertexShaderInput::new(VertexShaderScalar::F32, 1)),
            Self::Unorm8x2 => Some(VertexShaderInput::new(VertexShaderScalar::F32, 2)),
            Self::Unorm8x4 => Some(VertexShaderInput::new(VertexShaderScalar::F32, 4)),
            Self::Snorm8 => Some(VertexShaderInput::new(VertexShaderScalar::F32, 1)),
            Self::Snorm8x2 => Some(VertexShaderInput::new(VertexShaderScalar::F32, 2)),
            Self::Snorm8x4 => Some(VertexShaderInput::new(VertexShaderScalar::F32, 4)),
            Self::Uint16 => Some(VertexShaderInput::new(VertexShaderScalar::U32, 1)),
            Self::Uint16x2 => Some(VertexShaderInput::new(VertexShaderScalar::U32, 2)),
            Self::Uint16x4 => Some(VertexShaderInput::new(VertexShaderScalar::U32, 4)),
            Self::Sint16 => Some(VertexShaderInput::new(VertexShaderScalar::I32, 1)),
            Self::Sint16x2 => Some(VertexShaderInput::new(VertexShaderScalar::I32, 2)),
            Self::Sint16x4 => Some(VertexShaderInput::new(VertexShaderScalar::I32, 4)),
            Self::Unorm16 => Some(VertexShaderInput::new(VertexShaderScalar::F32, 1)),
            Self::Unorm16x2 => Some(VertexShaderInput::new(VertexShaderScalar::F32, 2)),
            Self::Unorm16x4 => Some(VertexShaderInput::new(VertexShaderScalar::F32, 4)),
            Self::Snorm16 => Some(VertexShaderInput::new(VertexShaderScalar::F32, 1)),
            Self::Snorm16x2 => Some(VertexShaderInput::new(VertexShaderScalar::F32, 2)),
            Self::Snorm16x4 => Some(VertexShaderInput::new(VertexShaderScalar::F32, 4)),
            Self::Float16 => Some(VertexShaderInput::new(VertexShaderScalar::F32, 1)),
            Self::Float16x2 => Some(VertexShaderInput::new(VertexShaderScalar::F32, 2)),
            Self::Float16x4 => Some(VertexShaderInput::new(VertexShaderScalar::F32, 4)),
            Self::Float32 => Some(VertexShaderInput::new(VertexShaderScalar::F32, 1)),
            Self::Float32x2 => Some(VertexShaderInput::new(VertexShaderScalar::F32, 2)),
            Self::Float32x3 => Some(VertexShaderInput::new(VertexShaderScalar::F32, 3)),
            Self::Float32x4 => Some(VertexShaderInput::new(VertexShaderScalar::F32, 4)),
            Self::Uint32 => Some(VertexShaderInput::new(VertexShaderScalar::U32, 1)),
            Self::Uint32x2 => Some(VertexShaderInput::new(VertexShaderScalar::U32, 2)),
            Self::Uint32x3 => Some(VertexShaderInput::new(VertexShaderScalar::U32, 3)),
            Self::Uint32x4 => Some(VertexShaderInput::new(VertexShaderScalar::U32, 4)),
            Self::Sint32 => Some(VertexShaderInput::new(VertexShaderScalar::I32, 1)),
            Self::Sint32x2 => Some(VertexShaderInput::new(VertexShaderScalar::I32, 2)),
            Self::Sint32x3 => Some(VertexShaderInput::new(VertexShaderScalar::I32, 3)),
            Self::Sint32x4 => Some(VertexShaderInput::new(VertexShaderScalar::I32, 4)),
            Self::Float64 => None,
            Self::Float64x2 => None,
            Self::Float64x3 => None,
            Self::Float64x4 => None,
            Self::Unorm10_10_10_2 => Some(VertexShaderInput::new(VertexShaderScalar::F32, 4)),
            Self::Unorm8x4Bgra => Some(VertexShaderInput::new(VertexShaderScalar::F32, 4)),
        }
    }

    /// 64 ビットの成分を持つ形式（`Float64` 系の 4 値）なら `true`。
    ///
    /// ```
    /// use fandhe_silicon_core::graphics::VertexFormat;
    /// assert!(VertexFormat::Float64x2.is_64bit());
    /// assert!(!VertexFormat::Float32x2.is_64bit());
    /// ```
    #[must_use]
    pub const fn is_64bit(self) -> bool {
        match self {
            Self::Float64 | Self::Float64x2 | Self::Float64x3 | Self::Float64x4 => true,
            Self::Uint8
            | Self::Uint8x2
            | Self::Uint8x4
            | Self::Sint8
            | Self::Sint8x2
            | Self::Sint8x4
            | Self::Unorm8
            | Self::Unorm8x2
            | Self::Unorm8x4
            | Self::Snorm8
            | Self::Snorm8x2
            | Self::Snorm8x4
            | Self::Uint16
            | Self::Uint16x2
            | Self::Uint16x4
            | Self::Sint16
            | Self::Sint16x2
            | Self::Sint16x4
            | Self::Unorm16
            | Self::Unorm16x2
            | Self::Unorm16x4
            | Self::Snorm16
            | Self::Snorm16x2
            | Self::Snorm16x4
            | Self::Float16
            | Self::Float16x2
            | Self::Float16x4
            | Self::Float32
            | Self::Float32x2
            | Self::Float32x3
            | Self::Float32x4
            | Self::Uint32
            | Self::Uint32x2
            | Self::Uint32x3
            | Self::Uint32x4
            | Self::Sint32
            | Self::Sint32x2
            | Self::Sint32x3
            | Self::Sint32x4
            | Self::Unorm10_10_10_2
            | Self::Unorm8x4Bgra => false,
        }
    }
}

/// 頂点シェーダーが受ける成分の型。
///
/// ```compile_fail,E0004
/// use fandhe_silicon_core::graphics::VertexShaderScalar as S;
/// fn f(v: S) {
///     match v {
///         S::U32 => {}
///         S::I32 => {}
///         S::F32 => {}
///     }
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum VertexShaderScalar {
    /// 符号なし 32 ビット整数。
    U32,
    /// 符号つき 32 ビット整数。
    I32,
    /// 32 ビット浮動小数。
    F32,
}

/// 頂点シェーダーが受ける成分の型と数（1〜4）。欄は非公開で、外の crate からは作れない。
///
/// ```compile_fail,E0451
/// use fandhe_silicon_core::graphics::{VertexShaderInput, VertexShaderScalar};
/// let _ = VertexShaderInput { scalar: VertexShaderScalar::F32, components: 4 };
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct VertexShaderInput {
    scalar: VertexShaderScalar,
    components: u32,
}

impl VertexShaderInput {
    const fn new(scalar: VertexShaderScalar, components: u32) -> Self {
        Self { scalar, components }
    }

    /// 成分の型。
    ///
    /// ```
    /// use fandhe_silicon_core::graphics::{VertexFormat, VertexShaderScalar};
    /// let i = VertexFormat::Uint32x3.shader_input().unwrap();
    /// assert_eq!(i.scalar(), VertexShaderScalar::U32);
    /// ```
    #[must_use]
    pub const fn scalar(self) -> VertexShaderScalar {
        self.scalar
    }

    /// 成分の数（1〜4）。
    #[must_use]
    pub const fn components(self) -> u32 {
        self.components
    }
}

/// 番号を返す `match` は `_` の腕を持たないので、値を足すとコンパイルが落ちて番号を足させる。
#[cfg(test)]
mod tests {
    use super::*;

    fn format_index(f: VertexFormat) -> usize {
        match f {
            VertexFormat::Uint8 => 0,
            VertexFormat::Uint8x2 => 1,
            VertexFormat::Uint8x4 => 2,
            VertexFormat::Sint8 => 3,
            VertexFormat::Sint8x2 => 4,
            VertexFormat::Sint8x4 => 5,
            VertexFormat::Unorm8 => 6,
            VertexFormat::Unorm8x2 => 7,
            VertexFormat::Unorm8x4 => 8,
            VertexFormat::Snorm8 => 9,
            VertexFormat::Snorm8x2 => 10,
            VertexFormat::Snorm8x4 => 11,
            VertexFormat::Uint16 => 12,
            VertexFormat::Uint16x2 => 13,
            VertexFormat::Uint16x4 => 14,
            VertexFormat::Sint16 => 15,
            VertexFormat::Sint16x2 => 16,
            VertexFormat::Sint16x4 => 17,
            VertexFormat::Unorm16 => 18,
            VertexFormat::Unorm16x2 => 19,
            VertexFormat::Unorm16x4 => 20,
            VertexFormat::Snorm16 => 21,
            VertexFormat::Snorm16x2 => 22,
            VertexFormat::Snorm16x4 => 23,
            VertexFormat::Float16 => 24,
            VertexFormat::Float16x2 => 25,
            VertexFormat::Float16x4 => 26,
            VertexFormat::Float32 => 27,
            VertexFormat::Float32x2 => 28,
            VertexFormat::Float32x3 => 29,
            VertexFormat::Float32x4 => 30,
            VertexFormat::Uint32 => 31,
            VertexFormat::Uint32x2 => 32,
            VertexFormat::Uint32x3 => 33,
            VertexFormat::Uint32x4 => 34,
            VertexFormat::Sint32 => 35,
            VertexFormat::Sint32x2 => 36,
            VertexFormat::Sint32x3 => 37,
            VertexFormat::Sint32x4 => 38,
            VertexFormat::Float64 => 39,
            VertexFormat::Float64x2 => 40,
            VertexFormat::Float64x3 => 41,
            VertexFormat::Float64x4 => 42,
            VertexFormat::Unorm10_10_10_2 => 43,
            VertexFormat::Unorm8x4Bgra => 44,
        }
    }

    fn scalar_index(s: VertexShaderScalar) -> usize {
        match s {
            VertexShaderScalar::U32 => 0,
            VertexShaderScalar::I32 => 1,
            VertexShaderScalar::F32 => 2,
        }
    }

    #[test]
    fn vertex_format_all_is_complete_and_in_order() {
        let got: Vec<usize> = VertexFormat::ALL.iter().map(|f| format_index(*f)).collect();
        let want: Vec<usize> = (0..45).collect();
        assert_eq!(got, want);
    }

    /// 宣言の順に並べた期待値（バイト数、シェーダー入力の（成分の型の番号、成分数））。
    /// `None` は `shader_input()` が `None` の形式。
    const EXPECTED: [(u64, Option<(usize, u32)>); 45] = [
        (1, Some((0, 1))),  // Uint8
        (2, Some((0, 2))),  // Uint8x2
        (4, Some((0, 4))),  // Uint8x4
        (1, Some((1, 1))),  // Sint8
        (2, Some((1, 2))),  // Sint8x2
        (4, Some((1, 4))),  // Sint8x4
        (1, Some((2, 1))),  // Unorm8
        (2, Some((2, 2))),  // Unorm8x2
        (4, Some((2, 4))),  // Unorm8x4
        (1, Some((2, 1))),  // Snorm8
        (2, Some((2, 2))),  // Snorm8x2
        (4, Some((2, 4))),  // Snorm8x4
        (2, Some((0, 1))),  // Uint16
        (4, Some((0, 2))),  // Uint16x2
        (8, Some((0, 4))),  // Uint16x4
        (2, Some((1, 1))),  // Sint16
        (4, Some((1, 2))),  // Sint16x2
        (8, Some((1, 4))),  // Sint16x4
        (2, Some((2, 1))),  // Unorm16
        (4, Some((2, 2))),  // Unorm16x2
        (8, Some((2, 4))),  // Unorm16x4
        (2, Some((2, 1))),  // Snorm16
        (4, Some((2, 2))),  // Snorm16x2
        (8, Some((2, 4))),  // Snorm16x4
        (2, Some((2, 1))),  // Float16
        (4, Some((2, 2))),  // Float16x2
        (8, Some((2, 4))),  // Float16x4
        (4, Some((2, 1))),  // Float32
        (8, Some((2, 2))),  // Float32x2
        (12, Some((2, 3))), // Float32x3
        (16, Some((2, 4))), // Float32x4
        (4, Some((0, 1))),  // Uint32
        (8, Some((0, 2))),  // Uint32x2
        (12, Some((0, 3))), // Uint32x3
        (16, Some((0, 4))), // Uint32x4
        (4, Some((1, 1))),  // Sint32
        (8, Some((1, 2))),  // Sint32x2
        (12, Some((1, 3))), // Sint32x3
        (16, Some((1, 4))), // Sint32x4
        (8, None),          // Float64
        (16, None),         // Float64x2
        (24, None),         // Float64x3
        (32, None),         // Float64x4
        (4, Some((2, 4))),  // Unorm10_10_10_2
        (4, Some((2, 4))),  // Unorm8x4Bgra
    ];

    #[test]
    fn vertex_format_values_match_expected_table_for_all_formats() {
        for f in VertexFormat::ALL {
            let (size, input) = EXPECTED[format_index(*f)];
            assert_eq!(f.byte_size(), size, "byte_size of {f:?}");
            let got = f
                .shader_input()
                .map(|i| (scalar_index(i.scalar()), i.components()));
            assert_eq!(got, input, "shader_input of {f:?}");
            assert_eq!(f.is_64bit(), input.is_none(), "is_64bit of {f:?}");
            assert_eq!(
                f.is_64bit(),
                f.shader_input().is_none(),
                "consistency of {f:?}"
            );
        }
    }

    #[test]
    fn vertex_shader_scalar_values_are_complete_and_in_order() {
        let all = [
            VertexShaderScalar::U32,
            VertexShaderScalar::I32,
            VertexShaderScalar::F32,
        ];
        let got: Vec<usize> = all.iter().map(|s| scalar_index(*s)).collect();
        assert_eq!(got, vec![0, 1, 2]);
    }
}
