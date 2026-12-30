//! 頂点形式のバイト列から、頂点シェーダーが受ける値を計算する CPU の参照（TASK-2212）。試験から呼ばれる。
//!
//! feature `test-support` と `graphics` の両方があるときだけ公開される。
//! 扱うのは整数の形式と、8・16 ビット成分の正規化の形式（`Unorm8x4Bgra` を除く）。
//! 浮動小数・詰めた形式（`Unorm10_10_10_2`）・64 ビット・`Unorm8x4Bgra` と、長さの合わない入力は `Err` を返す。

use crate::error::ContractError;
use crate::graphics::VertexFormat;

/// 参照が返す値。成分は形式の並びの順。
#[derive(Debug, Clone, PartialEq)]
pub enum VertexValue {
    /// 符号なし整数の成分。
    U32(Vec<u32>),
    /// 符号つき整数の成分。
    I32(Vec<i32>),
    /// 32 ビット浮動小数の成分。
    F32(Vec<f32>),
}

/// 1 頂点ぶんのバイト列を `format` として読み、成分の値を返す。
///
/// 多バイトの成分はリトルエンディアンで読む。整数は 32 ビットへ広げる。
/// 正規化は型の最大値で割り、符号つきの結果は -1.0 を下限にする。
///
/// ```
/// use fandhe_silicon_core::graphics::VertexFormat;
/// use fandhe_silicon_core::parity::vertex_reference::{VertexValue, reference_vertex_value};
///
/// let value = reference_vertex_value(VertexFormat::Unorm8x2, &[0, 255]).unwrap();
/// assert_eq!(value, VertexValue::F32(vec![0.0, 1.0]));
/// ```
///
/// # Errors
///
/// 次のときは [`ContractError::InvalidArgument`]。
///
/// - `bytes` の長さが `format.byte_size()` と違う
/// - `format` が浮動小数・詰めた形式（`Unorm10_10_10_2`）・64 ビット・`Unorm8x4Bgra`
pub fn reference_vertex_value(
    format: VertexFormat,
    bytes: &[u8],
) -> Result<VertexValue, ContractError> {
    use VertexFormat as F;

    if u64::try_from(bytes.len()) != Ok(format.byte_size()) {
        return Err(ContractError::InvalidArgument(format!(
            "vertex data for {format:?} must be {} bytes, got {}",
            format.byte_size(),
            bytes.len()
        )));
    }

    Ok(match format {
        F::Uint8 | F::Uint8x2 | F::Uint8x4 => {
            VertexValue::U32(components(bytes, |b: [u8; 1]| u32::from(b[0])))
        }
        F::Uint16 | F::Uint16x2 | F::Uint16x4 => {
            VertexValue::U32(components(bytes, |b| u32::from(u16::from_le_bytes(b))))
        }
        F::Uint32 | F::Uint32x2 | F::Uint32x3 | F::Uint32x4 => {
            VertexValue::U32(components(bytes, u32::from_le_bytes))
        }
        F::Sint8 | F::Sint8x2 | F::Sint8x4 => {
            VertexValue::I32(components(bytes, |b| i32::from(i8::from_le_bytes(b))))
        }
        F::Sint16 | F::Sint16x2 | F::Sint16x4 => {
            VertexValue::I32(components(bytes, |b| i32::from(i16::from_le_bytes(b))))
        }
        F::Sint32 | F::Sint32x2 | F::Sint32x3 | F::Sint32x4 => {
            VertexValue::I32(components(bytes, i32::from_le_bytes))
        }
        F::Unorm8 | F::Unorm8x2 | F::Unorm8x4 => {
            VertexValue::F32(components(bytes, |b: [u8; 1]| f32::from(b[0]) / 255.0))
        }
        F::Unorm16 | F::Unorm16x2 | F::Unorm16x4 => VertexValue::F32(components(bytes, |b| {
            f32::from(u16::from_le_bytes(b)) / 65535.0
        })),
        F::Snorm8 | F::Snorm8x2 | F::Snorm8x4 => VertexValue::F32(components(bytes, |b| {
            (f32::from(i8::from_le_bytes(b)) / 127.0).max(-1.0)
        })),
        F::Snorm16 | F::Snorm16x2 | F::Snorm16x4 => VertexValue::F32(components(bytes, |b| {
            (f32::from(i16::from_le_bytes(b)) / 32767.0).max(-1.0)
        })),
        F::Float16
        | F::Float16x2
        | F::Float16x4
        | F::Float32
        | F::Float32x2
        | F::Float32x3
        | F::Float32x4
        | F::Float64
        | F::Float64x2
        | F::Float64x3
        | F::Float64x4
        | F::Unorm10_10_10_2
        | F::Unorm8x4Bgra => {
            return Err(ContractError::InvalidArgument(format!(
                "unsupported vertex format: {format:?}"
            )));
        }
    })
}

/// `bytes` を `N` バイトずつ読む。長さは呼び出し元が検査済みで、余りは出ない。
fn components<const N: usize, T>(bytes: &[u8], read: impl Fn([u8; N]) -> T) -> Vec<T> {
    bytes.as_chunks::<N>().0.iter().copied().map(read).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use VertexFormat as F;

    const SIXTY_FOUR_BIT: [F; 4] = [F::Float64, F::Float64x2, F::Float64x3, F::Float64x4];

    const OTHER_UNSUPPORTED: [F; 9] = [
        F::Float16,
        F::Float16x2,
        F::Float16x4,
        F::Float32,
        F::Float32x2,
        F::Float32x3,
        F::Float32x4,
        F::Unorm10_10_10_2,
        F::Unorm8x4Bgra,
    ];

    fn supported() -> Vec<F> {
        VertexFormat::ALL
            .iter()
            .copied()
            .filter(|f| !SIXTY_FOUR_BIT.contains(f) && !OTHER_UNSUPPORTED.contains(f))
            .collect()
    }

    fn read(format: F, bytes: &[u8]) -> VertexValue {
        reference_vertex_value(format, bytes).unwrap()
    }

    fn assert_rejected(format: F, len: usize) {
        let result = reference_vertex_value(format, &vec![0; len]);
        assert!(
            matches!(result, Err(ContractError::InvalidArgument(_))),
            "{format:?} with {len} bytes: {result:?}"
        );
    }

    fn byte_len(format: F) -> usize {
        usize::try_from(format.byte_size()).unwrap()
    }

    #[test]
    fn unsigned_integers_are_widened_in_component_order() {
        assert_eq!(
            read(F::Uint8x4, &[0, 255, 1, 128]),
            VertexValue::U32(vec![0, 255, 1, 128])
        );
        assert_eq!(
            read(F::Uint16x4, &[0, 0, 0xff, 0xff, 0x02, 0x01, 0x00, 0x80]),
            VertexValue::U32(vec![0, 65535, 258, 32768])
        );
        assert_eq!(
            read(
                F::Uint32x4,
                &[
                    0, 0, 0, 0, 0xff, 0xff, 0xff, 0xff, 4, 3, 2, 1, 0, 0, 0, 0x80
                ]
            ),
            VertexValue::U32(vec![0, u32::MAX, 0x0102_0304, 0x8000_0000])
        );
    }

    #[test]
    fn signed_integers_are_sign_extended_in_component_order() {
        assert_eq!(
            read(F::Sint8x4, &[0x80, 0x7f, 0xff, 0x02]),
            VertexValue::I32(vec![-128, 127, -1, 2])
        );
        assert_eq!(
            read(
                F::Sint16x4,
                &[0x00, 0x80, 0xff, 0x7f, 0xff, 0xff, 0x02, 0x01]
            ),
            VertexValue::I32(vec![-32768, 32767, -1, 258])
        );
        assert_eq!(
            read(
                F::Sint32x4,
                &[
                    0, 0, 0, 0x80, 0xff, 0xff, 0xff, 0x7f, 0xff, 0xff, 0xff, 0xff, 4, 3, 2, 1
                ]
            ),
            VertexValue::I32(vec![i32::MIN, i32::MAX, -1, 0x0102_0304])
        );
    }

    #[test]
    fn unsigned_normalized_values_are_divided_by_the_maximum() {
        assert_eq!(
            read(F::Unorm8x4, &[0, 255, 51, 0]),
            VertexValue::F32(vec![0.0, 1.0, 0.2, 0.0])
        );
        // 13107 = 0x3333
        assert_eq!(
            read(F::Unorm16x4, &[0, 0, 0xff, 0xff, 0x33, 0x33, 0, 0]),
            VertexValue::F32(vec![0.0, 1.0, 0.2, 0.0])
        );
    }

    #[test]
    fn signed_normalized_values_are_clamped_at_minus_one() {
        assert_eq!(
            read(F::Snorm8x4, &[0x7f, 0x00, 0x80, 0x81]),
            VertexValue::F32(vec![1.0, 0.0, -1.0, -1.0])
        );
        assert_eq!(
            read(
                F::Snorm16x4,
                &[0xff, 0x7f, 0x00, 0x00, 0x00, 0x80, 0x01, 0x80]
            ),
            VertexValue::F32(vec![1.0, 0.0, -1.0, -1.0])
        );
    }

    #[test]
    fn value_type_and_count_match_shader_input() {
        use crate::graphics::VertexShaderScalar as S;

        let formats = supported();
        assert_eq!(formats.len(), 32);
        for format in formats {
            let input = format.shader_input().unwrap();
            let (scalar, count) = match read(format, &vec![0; byte_len(format)]) {
                VertexValue::U32(v) => (S::U32, v.len()),
                VertexValue::I32(v) => (S::I32, v.len()),
                VertexValue::F32(v) => (S::F32, v.len()),
            };
            assert_eq!(scalar, input.scalar(), "{format:?}");
            assert_eq!(
                count,
                usize::try_from(input.components()).unwrap(),
                "{format:?}"
            );
        }
    }

    #[test]
    fn wrong_length_is_rejected() {
        for format in supported() {
            assert_rejected(format, 0);
            assert_rejected(format, byte_len(format) - 1);
            assert_rejected(format, byte_len(format) + 1);
        }
    }

    #[test]
    fn sixty_four_bit_formats_are_rejected() {
        for format in SIXTY_FOUR_BIT {
            assert_rejected(format, byte_len(format));
        }
    }

    #[test]
    fn float_and_packed_formats_are_rejected() {
        for format in OTHER_UNSUPPORTED {
            assert_rejected(format, byte_len(format));
        }
    }
}
