//! GL の dispatch が束縛するバッファの範囲を照らす内側の関数（TASK-2665）。
//!
//! 照らしを通った範囲だけが `CheckedRange` になる。呼ぶのは dispatch の記録で、実行は読むだけ。

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    expect(dead_code, reason = "no product code records a GL dispatch yet")
)]

use fandhe_silicon_core::error::ContractError;

use super::compute_shaders::{SourceKind, TranslatedBuffer};

/// 束縛する位置に求める倍数（バイト）。
///
/// GL が受けない位置を渡さないために求める。実装ごとの値は問い合わせない。
const OFFSET_MULTIPLE: u64 = 256;

/// 照らしを通った束縛の範囲 1 件。作るのは `check_storage_ranges` だけ。
#[derive(Debug, PartialEq, Eq)]
pub(in super::super) struct CheckedRange {
    /// WGSL の `@binding`。
    binding: u32,
    /// バッファの識別子。
    buffer: u64,
    /// 範囲の先頭の位置（バイト）。
    offset: u64,
    /// `offset` からバッファの終わりまでのバイト数。
    size: u64,
    /// `size` と同じ値。
    length: u32,
}

impl CheckedRange {
    pub(super) fn binding(&self) -> u32 {
        self.binding
    }

    pub(super) fn buffer(&self) -> u64 {
        self.buffer
    }

    pub(super) fn offset(&self) -> u64 {
        self.offset
    }

    pub(super) fn size(&self) -> u64 {
        self.size
    }

    pub(super) fn length(&self) -> u32 {
        self.length
    }
}

/// `buffers` の並びの順に束縛を照らし、同じ順の範囲を返す。
///
/// - 引数: `bound` の組は（slot, バッファの識別子, バッファの長さ, offset）の順。長さと offset はバイト。
///   `kind` は、断りの文でソースを呼ぶ語を決める。
/// - 前提: slot の重なりと `buffers` に無い slot は呼び手が照らす。
/// - エラー: 束縛の欠け、位置の倍数・型の整列の違反、最小の大きさの不足、大きすぎる位置・範囲は
///   `InvalidArgument`。1 件でも失敗すれば範囲を返さない。
pub(super) fn check_storage_ranges(
    buffers: &[TranslatedBuffer],
    bound: &[(u32, u64, u64, u64)],
    kind: SourceKind,
) -> Result<Vec<CheckedRange>, ContractError> {
    buffers
        .iter()
        .map(|declared| check_storage_range(declared, bound, kind))
        .collect()
}

/// 宣言 1 件の束縛を照らす。
fn check_storage_range(
    declared: &TranslatedBuffer,
    bound: &[(u32, u64, u64, u64)],
    kind: SourceKind,
) -> Result<CheckedRange, ContractError> {
    let invalid = |msg: String| ContractError::InvalidArgument(msg);
    let slot = declared.binding;
    let language = kind.language();
    let Some(&(_, buffer, byte_len, offset)) = bound.iter().find(|(s, ..)| *s == slot) else {
        return Err(invalid(format!(
            "buffer slot {slot} of the {language} source is not bound"
        )));
    };
    if offset.checked_rem(OFFSET_MULTIPLE) != Some(0) {
        return Err(invalid(format!(
            "binding slot {slot} offset is not a multiple of {OFFSET_MULTIPLE}"
        )));
    }
    if offset.checked_rem(u64::from(declared.align)) != Some(0) {
        return Err(invalid(format!(
            "binding slot {slot} offset is not a multiple of the alignment of its {language} type"
        )));
    }
    let Some(size) = byte_len
        .checked_sub(offset)
        .filter(|rest| *rest >= declared.min_size)
    else {
        return Err(invalid(format!(
            "binding slot {slot} is smaller than the minimum size of its {language} type"
        )));
    };
    // GL へは位置と大きさを `isize` で、長さの変数を `u32` で渡すため、それぞれに入ることを求める。
    let (Ok(length), Ok(_), Ok(_)) = (
        u32::try_from(size),
        isize::try_from(size),
        isize::try_from(offset),
    ) else {
        return Err(invalid(format!("binding slot {slot} range is too large")));
    };
    Ok(CheckedRange {
        binding: slot,
        buffer,
        offset,
        size,
        length,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOT_MULTIPLE: &str = "binding slot 3 offset is not a multiple of 256";
    const MISALIGNED: &str =
        "binding slot 3 offset is not a multiple of the alignment of its WGSL type";
    const TOO_SMALL: &str = "binding slot 3 is smaller than the minimum size of its WGSL type";
    const TOO_LARGE: &str = "binding slot 3 range is too large";

    fn declared(binding: u32, min_size: u64, align: u32) -> TranslatedBuffer {
        TranslatedBuffer {
            binding,
            block_name: String::new(),
            length_uniform: String::new(),
            min_size,
            align,
        }
    }

    /// slot 3 の宣言 1 件に、長さと offset を束縛して照らす。
    fn check_one(
        min_size: u64,
        align: u32,
        byte_len: u64,
        offset: u64,
    ) -> Result<Vec<CheckedRange>, ContractError> {
        let buffers = [declared(3, min_size, align)];
        let bound = [(3, 7, byte_len, offset)];
        check_storage_ranges(&buffers, &bound, SourceKind::TranslatedWgsl)
    }

    fn range(binding: u32, buffer: u64, offset: u64, size: u64, length: u32) -> CheckedRange {
        CheckedRange {
            binding,
            buffer,
            offset,
            size,
            length,
        }
    }

    fn rejected(message: &str) -> Result<Vec<CheckedRange>, ContractError> {
        Err(ContractError::InvalidArgument(message.to_string()))
    }

    #[test]
    fn requires_the_minimum_size_after_the_offset() {
        assert_eq!(check_one(16, 4, 15, 0), rejected(TOO_SMALL));
        assert_eq!(check_one(16, 4, 16, 0), Ok(vec![range(3, 7, 0, 16, 16)]));
        assert_eq!(check_one(16, 4, 256 + 15, 256), rejected(TOO_SMALL));
        assert_eq!(
            check_one(16, 4, 256 + 16, 256),
            Ok(vec![range(3, 7, 256, 16, 16)])
        );
    }

    #[test]
    fn requires_an_offset_multiple_of_256() {
        for offset in [0, 256] {
            let size = 1024 - offset;
            let length = u32::try_from(size).unwrap();
            assert_eq!(
                check_one(4, 4, 1024, offset),
                Ok(vec![range(3, 7, offset, size, length)])
            );
        }
        for offset in [1, 255, 257] {
            assert_eq!(check_one(4, 1, 1024, offset), rejected(NOT_MULTIPLE));
        }
    }

    #[test]
    fn requires_the_alignment_of_the_type() {
        assert_eq!(check_one(4, 512, 1024, 256), rejected(MISALIGNED));
        assert_eq!(
            check_one(4, 512, 1024, 512),
            Ok(vec![range(3, 7, 512, 512, 512)])
        );
        assert_eq!(check_one(4, 0, 1024, 0), rejected(MISALIGNED));
    }

    #[test]
    fn rejects_an_offset_at_or_past_the_end() {
        assert_eq!(check_one(4, 4, 256, 512), rejected(TOO_SMALL));
        assert_eq!(check_one(4, 4, 256, 256), rejected(TOO_SMALL));
    }

    #[test]
    fn rejects_an_offset_longer_than_isize() {
        let limit = u64::try_from(isize::MAX).unwrap();
        let last = limit - limit % OFFSET_MULTIPLE;
        assert_eq!(
            check_one(16, 4, last + 16, last),
            Ok(vec![range(3, 7, last, 16, 16)])
        );
        let over = last + OFFSET_MULTIPLE;
        assert_eq!(check_one(16, 4, over + 16, over), rejected(TOO_LARGE));
    }

    #[test]
    fn rejects_a_range_longer_than_u32() {
        // 32 bit の対象では `isize` の上限が先に効く。
        let max = u64::from(u32::MAX).min(u64::try_from(isize::MAX).unwrap());
        let length = u32::try_from(max).unwrap();
        assert_eq!(
            check_one(4, 4, max, 0),
            Ok(vec![range(3, 7, 0, max, length)])
        );
        assert_eq!(check_one(4, 4, max + 1, 0), rejected(TOO_LARGE));
    }

    #[test]
    fn reports_the_slot_that_is_not_bound() {
        let buffers = [declared(1, 4, 4), declared(5, 4, 4)];
        assert_eq!(
            check_storage_ranges(&buffers, &[(1, 10, 16, 0)], SourceKind::TranslatedWgsl),
            rejected("buffer slot 5 of the WGSL source is not bound")
        );
    }

    #[test]
    fn a_refusal_names_the_kind_of_the_source() {
        let check = |min_size, align, bound: &[(u32, u64, u64, u64)]| {
            let buffers = [declared(3, min_size, align)];
            check_storage_ranges(&buffers, bound, SourceKind::Untranslated)
        };
        assert_eq!(
            check(4, 4, &[]),
            rejected("buffer slot 3 of the shader source is not bound")
        );
        assert_eq!(
            check(4, 512, &[(3, 7, 1024, 256)]),
            rejected("binding slot 3 offset is not a multiple of the alignment of its shader type")
        );
        assert_eq!(
            check(16, 4, &[(3, 7, 15, 0)]),
            rejected("binding slot 3 is smaller than the minimum size of its shader type")
        );
    }

    #[test]
    fn returns_ranges_in_the_order_of_the_declarations() {
        let buffers = [declared(1, 4, 4), declared(5, 4, 4)];
        assert_eq!(
            check_storage_ranges(
                &buffers,
                &[(5, 20, 768, 512), (1, 10, 16, 0)],
                SourceKind::TranslatedWgsl
            ),
            Ok(vec![range(1, 10, 0, 16, 16), range(5, 20, 512, 256, 256)])
        );
        assert_eq!(
            check_storage_ranges(&[], &[], SourceKind::TranslatedWgsl),
            Ok(Vec::new())
        );
    }

    #[test]
    fn returns_no_range_when_a_later_binding_fails() {
        let buffers = [declared(1, 4, 4), declared(3, 32, 4)];
        assert_eq!(
            check_storage_ranges(
                &buffers,
                &[(1, 10, 16, 0), (3, 20, 16, 0)],
                SourceKind::TranslatedWgsl
            ),
            rejected(TOO_SMALL)
        );
    }

    #[test]
    fn checks_the_alignment_before_the_size() {
        assert_eq!(check_one(16, 512, 260, 256), rejected(MISALIGNED));
    }
}
