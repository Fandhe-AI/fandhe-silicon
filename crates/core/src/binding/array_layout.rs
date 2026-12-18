//! 配列の配置の宣言・形の情報と、その検査の純粋関数（TASK-2004）。
//!
//! 宣言は要素の型と rank、形の情報は要素の型・extents・strides・offset を持つ。
//! 値は純粋なデータで、どの関数も入力を変えない。

use core::ops::Range;

use crate::capability_entries::NumericType;
use crate::error::ContractError;

/// 1 要素のバイト数。8・16・32・64 ビットでない型は `None`。
const fn element_bytes(element: NumericType) -> Option<u64> {
    match element {
        NumericType::Sint8
        | NumericType::Uint8
        | NumericType::Float8E4M3
        | NumericType::Float8E5M2
        | NumericType::ScaleE8M0 => Some(1),
        NumericType::Sint16
        | NumericType::Uint16
        | NumericType::Float16
        | NumericType::Bfloat16 => Some(2),
        NumericType::Sint32 | NumericType::Uint32 | NumericType::Float32 => Some(4),
        NumericType::Sint64 | NumericType::Uint64 | NumericType::Float64 => Some(8),
        NumericType::Tf32
        | NumericType::Float6E2M3
        | NumericType::Float6E3M2
        | NumericType::Float4E2M1
        | NumericType::Sint4
        | NumericType::Uint4
        | NumericType::Sint2
        | NumericType::Uint2 => None,
    }
}

fn require_element_bytes(element: NumericType) -> Result<u64, ContractError> {
    element_bytes(element).ok_or_else(|| {
        ContractError::InvalidArgument(format!("element type has no byte size: {element:?}"))
    })
}

fn invalid(message: &str) -> ContractError {
    ContractError::InvalidArgument(message.to_owned())
}

/// 配列の配置の宣言。要素の型と rank を持つ。
///
/// ```
/// use fandhe_silicon_core::binding::ArrayLayoutDeclaration;
/// use fandhe_silicon_core::capability_entries::NumericType;
///
/// let d = ArrayLayoutDeclaration::new(NumericType::Float32, 2)?;
/// assert_eq!((d.element(), d.rank()), (NumericType::Float32, 2));
/// # Ok::<(), fandhe_silicon_core::error::ContractError>(())
/// ```
///
/// rank 0 は拒まれる。
///
/// ```
/// use fandhe_silicon_core::binding::ArrayLayoutDeclaration;
/// use fandhe_silicon_core::capability_entries::NumericType;
/// use fandhe_silicon_core::error::ContractError;
///
/// let r = ArrayLayoutDeclaration::new(NumericType::Float32, 0);
/// assert!(matches!(r, Err(ContractError::InvalidArgument(m)) if m.starts_with("rank must not be zero")));
/// ```
///
/// 欄は非公開で、構造体式は拒まれる。
///
/// ```compile_fail,E0451
/// use fandhe_silicon_core::binding::ArrayLayoutDeclaration;
/// use fandhe_silicon_core::capability_entries::NumericType;
///
/// let _ = ArrayLayoutDeclaration { element: NumericType::Float32, rank: 2 };
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ArrayLayoutDeclaration {
    element: NumericType,
    rank: u32,
}

impl ArrayLayoutDeclaration {
    /// 宣言を作る。
    ///
    /// - エラー: 1 要素が 8・16・32・64 ビットでない型と rank 0 は `InvalidArgument`
    pub fn new(element: NumericType, rank: u32) -> Result<Self, ContractError> {
        require_element_bytes(element)?;
        if rank == 0 {
            return Err(invalid("rank must not be zero"));
        }
        Ok(Self { element, rank })
    }

    /// 要素の型。
    #[must_use]
    pub const fn element(self) -> NumericType {
        self.element
    }

    /// 次元の数。
    #[must_use]
    pub const fn rank(self) -> u32 {
        self.rank
    }
}

/// 配列の形の情報。extents と strides は要素の数、offset はバイト。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ArrayLayout {
    element: NumericType,
    extents: Vec<u64>,
    strides: Vec<u64>,
    offset: u64,
}

impl ArrayLayout {
    /// 形の情報を作る。rank は extents の長さ。
    ///
    /// - エラー: 1 要素が 8・16・32・64 ビットでない型、空の extents、長さの違う extents と
    ///   strides、`u32` に収まらない rank、0 の extent、0 の stride は `InvalidArgument`。
    ///   この順に調べ、先に当たった 1 つを返す
    pub fn new(
        element: NumericType,
        extents: &[u64],
        strides: &[u64],
        offset: u64,
    ) -> Result<Self, ContractError> {
        require_element_bytes(element)?;
        if extents.is_empty() {
            return Err(invalid("rank must not be zero"));
        }
        if extents.len() != strides.len() {
            return Err(ContractError::InvalidArgument(format!(
                "extents and strides must have the same length: {:?} and {:?}",
                extents.len(),
                strides.len()
            )));
        }
        if u32::try_from(extents.len()).is_err() {
            return Err(invalid("rank exceeds u32"));
        }
        if extents.contains(&0) {
            return Err(invalid("extent must not be zero"));
        }
        if strides.contains(&0) {
            return Err(invalid("stride must not be zero"));
        }
        Ok(Self {
            element,
            extents: extents.to_vec(),
            strides: strides.to_vec(),
            offset,
        })
    }

    /// 要素の型。
    #[must_use]
    pub fn element(&self) -> NumericType {
        self.element
    }

    /// 次元の数。extents の長さに等しい。
    #[must_use]
    pub fn rank(&self) -> u32 {
        // `new` が u32 に収まる長さだけを通すので、値は切り詰められない。
        self.extents.len() as u32
    }

    /// 次元ごとの要素の数。
    #[must_use]
    pub fn extents(&self) -> &[u64] {
        &self.extents
    }

    /// 次元ごとの、隣の要素までの間隔（要素の数）。
    #[must_use]
    pub fn strides(&self) -> &[u64] {
        &self.strides
    }

    /// 先頭の要素の位置（バイト）。
    #[must_use]
    pub fn offset(&self) -> u64 {
        self.offset
    }
}

/// 形の情報が宣言に合うかを照らす。
///
/// 要素の型と rank の両方を比べ、違う欄の名前をすべて 1 つの `InvalidArgument` に含める。
///
/// ```
/// use fandhe_silicon_core::binding::{
///     ArrayLayout, ArrayLayoutDeclaration, check_array_layout_matches,
/// };
/// use fandhe_silicon_core::capability_entries::NumericType;
///
/// let d = ArrayLayoutDeclaration::new(NumericType::Float32, 2)?;
/// let l = ArrayLayout::new(NumericType::Float32, &[4, 2], &[1, 4], 0)?;
/// assert_eq!(check_array_layout_matches(d, &l), Ok(()));
/// # Ok::<(), fandhe_silicon_core::error::ContractError>(())
/// ```
///
/// ```
/// use fandhe_silicon_core::binding::{
///     ArrayLayout, ArrayLayoutDeclaration, check_array_layout_matches,
/// };
/// use fandhe_silicon_core::capability_entries::NumericType;
/// use fandhe_silicon_core::error::ContractError;
///
/// let d = ArrayLayoutDeclaration::new(NumericType::Float32, 2)?;
/// let l = ArrayLayout::new(NumericType::Sint32, &[4], &[1], 0)?;
/// let r = check_array_layout_matches(d, &l);
/// assert!(matches!(r, Err(ContractError::InvalidArgument(m)) if m.contains("element") && m.contains("rank")));
/// # Ok::<(), ContractError>(())
/// ```
pub fn check_array_layout_matches(
    declaration: ArrayLayoutDeclaration,
    layout: &ArrayLayout,
) -> Result<(), ContractError> {
    let mut differences = Vec::new();
    if declaration.element() != layout.element() {
        differences.push(format!(
            "element {:?} != {:?}",
            declaration.element(),
            layout.element()
        ));
    }
    if declaration.rank() != layout.rank() {
        differences.push(format!(
            "rank {:?} != {:?}",
            declaration.rank(),
            layout.rank()
        ));
    }
    if differences.is_empty() {
        return Ok(());
    }
    Err(ContractError::InvalidArgument(format!(
        "array layout does not match the declaration: {}",
        differences.join(", ")
    )))
}

/// 配列が占めるバイトの区間を返す。始まりは offset、終わりは最後の要素の次のバイト。
///
/// - 戻り値: 終わりが `buffer_len` と等しいときは通る
/// - エラー: 計算の桁あふれと `buffer_len` の超過は、どちらも `InvalidArgument` で文言が違う
///
/// ```
/// use fandhe_silicon_core::binding::{ArrayLayout, check_array_layout_range};
/// use fandhe_silicon_core::capability_entries::NumericType;
///
/// let l = ArrayLayout::new(NumericType::Float32, &[4, 2], &[1, 4], 16)?;
/// assert_eq!(check_array_layout_range(&l, 48), Ok(16..48));
/// # Ok::<(), fandhe_silicon_core::error::ContractError>(())
/// ```
///
/// ```
/// use fandhe_silicon_core::binding::{ArrayLayout, check_array_layout_range};
/// use fandhe_silicon_core::capability_entries::NumericType;
/// use fandhe_silicon_core::error::ContractError;
///
/// let l = ArrayLayout::new(NumericType::Float32, &[4, 2], &[1, 4], 16)?;
/// let r = check_array_layout_range(&l, 47);
/// assert!(matches!(r, Err(ContractError::InvalidArgument(m)) if m.starts_with("array layout exceeds the buffer")));
/// # Ok::<(), ContractError>(())
/// ```
pub fn check_array_layout_range(
    layout: &ArrayLayout,
    buffer_len: u64,
) -> Result<Range<u64>, ContractError> {
    let bytes = require_element_bytes(layout.element)?;
    let end = occupied_end(layout, bytes).ok_or_else(|| invalid("array layout size overflows"))?;
    if end > buffer_len {
        return Err(ContractError::InvalidArgument(format!(
            "array layout exceeds the buffer: end {end:?}, buffer length {buffer_len:?}"
        )));
    }
    Ok(layout.offset..end)
}

/// 最後の要素の次のバイト。桁あふれは `None`。
fn occupied_end(layout: &ArrayLayout, element_bytes: u64) -> Option<u64> {
    let mut last = 0_u64;
    for (extent, stride) in layout.extents.iter().zip(&layout.strides) {
        let step = extent.checked_sub(1)?.checked_mul(*stride)?;
        last = last.checked_add(step)?;
    }
    let size = last.checked_add(1)?.checked_mul(element_bytes)?;
    layout.offset.checked_add(size)
}

#[cfg(test)]
mod tests {
    use super::{
        ArrayLayout, ArrayLayoutDeclaration, check_array_layout_matches, check_array_layout_range,
        element_bytes,
    };
    use crate::capability_entries::NumericType as N;
    use crate::error::ContractError;

    #[test]
    fn element_bytes_are_defined_only_for_byte_sized_types() {
        let sized = [
            (N::Sint8, 1),
            (N::Uint8, 1),
            (N::Float8E4M3, 1),
            (N::Float8E5M2, 1),
            (N::ScaleE8M0, 1),
            (N::Sint16, 2),
            (N::Uint16, 2),
            (N::Float16, 2),
            (N::Bfloat16, 2),
            (N::Sint32, 4),
            (N::Uint32, 4),
            (N::Float32, 4),
            (N::Sint64, 8),
            (N::Uint64, 8),
            (N::Float64, 8),
        ];
        for (element, bytes) in sized {
            assert_eq!(element_bytes(element), Some(bytes), "{element:?}");
        }
        let unsized_types = [
            N::Tf32,
            N::Float6E2M3,
            N::Float6E3M2,
            N::Float4E2M1,
            N::Sint4,
            N::Uint4,
            N::Sint2,
            N::Uint2,
        ];
        for element in unsized_types {
            assert_eq!(element_bytes(element), None, "{element:?}");
        }
    }

    #[test]
    fn max_extent_and_stride_overflow_is_rejected() {
        let layout = ArrayLayout::new(N::Float32, &[u64::MAX], &[u64::MAX], 0).unwrap();
        let Err(ContractError::InvalidArgument(message)) =
            check_array_layout_range(&layout, u64::MAX)
        else {
            panic!("overflow must be rejected");
        };
        assert!(
            message.starts_with("array layout size overflows"),
            "{message}"
        );
    }

    fn message(result: Result<impl core::fmt::Debug, ContractError>) -> String {
        match result {
            Err(ContractError::InvalidArgument(m)) => m,
            other => panic!("expected InvalidArgument: {other:?}"),
        }
    }

    #[test]
    fn layout_new_rejects_each_invalid_input() {
        assert!(message(ArrayLayout::new(N::Sint4, &[1], &[1], 0)).starts_with("element type"));
        assert!(message(ArrayLayout::new(N::Float32, &[], &[], 0)).starts_with("rank must not"));
        assert!(
            message(ArrayLayout::new(N::Float32, &[2, 2], &[1], 0))
                .starts_with("extents and strides must have the same length")
        );
        assert!(
            message(ArrayLayout::new(N::Float32, &[0], &[1], 0))
                .starts_with("extent must not be zero")
        );
        assert!(
            message(ArrayLayout::new(N::Float32, &[1], &[0], 0))
                .starts_with("stride must not be zero")
        );
    }

    #[test]
    fn layout_new_checks_in_documented_order() {
        // 型が先。空の extents より前に当たる。
        assert!(message(ArrayLayout::new(N::Tf32, &[], &[], 0)).starts_with("element type"));
        // 空の extents は長さの不一致より先。
        assert!(message(ArrayLayout::new(N::Float32, &[], &[1], 0)).starts_with("rank must not"));
        // 長さの不一致は 0 の extent より先。
        assert!(
            message(ArrayLayout::new(N::Float32, &[0, 1], &[1], 0))
                .starts_with("extents and strides must have the same length")
        );
        // 0 の extent は 0 の stride より先。
        assert!(
            message(ArrayLayout::new(N::Float32, &[0], &[0], 0))
                .starts_with("extent must not be zero")
        );
    }

    #[test]
    fn matches_reports_only_the_differing_fields() {
        let d = ArrayLayoutDeclaration::new(N::Float32, 2).unwrap();
        let ok = ArrayLayout::new(N::Float32, &[2, 2], &[2, 1], 0).unwrap();
        assert_eq!(check_array_layout_matches(d, &ok), Ok(()));

        let element_only = ArrayLayout::new(N::Sint32, &[2, 2], &[2, 1], 0).unwrap();
        let m = message(check_array_layout_matches(d, &element_only));
        assert!(m.contains("element") && !m.contains("rank"), "{m}");

        let rank_only = ArrayLayout::new(N::Float32, &[2], &[1], 0).unwrap();
        let m = message(check_array_layout_matches(d, &rank_only));
        assert!(m.contains("rank") && !m.contains("element"), "{m}");
    }

    #[test]
    fn range_rejects_offset_addition_overflow() {
        let layout = ArrayLayout::new(N::Float32, &[1], &[1], u64::MAX).unwrap();
        let m = message(check_array_layout_range(&layout, u64::MAX));
        assert!(m.starts_with("array layout size overflows"), "{m}");
    }
}
