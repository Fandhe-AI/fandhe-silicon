//! multiview の view のマスクの値の型の置き場（TASK-2203）。
//!
//! `graphics` モジュールから再公開される（公開のパスは `fandhe_silicon_core::graphics::…`）。
//! 背後実装の API は呼ばず、状態を持たない。

use crate::capability::{CapabilityLevel, FeatureId};
use crate::capability_requirement::Requirement;
use crate::error::ContractError;
use crate::feature_key::{FEATURE_MULTIVIEW, FEATURE_SELECTIVE_MULTIVIEW};

/// view のマスクを表す 32 ビットの値。欄は非公開で、口から作る。`Default` は無い。
///
/// ```
/// use fandhe_silicon_core::graphics::ViewMask;
/// assert_eq!(ViewMask::from_view_count(1).unwrap().bits(), 1);
/// assert_eq!(ViewMask::from_view_count(32).unwrap().bits(), u32::MAX);
/// ```
///
/// 1 から 32 の外の数は拒まれる。
///
/// ```
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::graphics::ViewMask;
/// for n in [0, 33] {
///     let Err(ContractError::InvalidArgument(m)) = ViewMask::from_view_count(n) else {
///         panic!("must be rejected");
///     };
///     assert!(m.starts_with("view count must be in 1..=32"));
/// }
/// ```
///
/// ```
/// use fandhe_silicon_core::graphics::ViewMask;
/// let m = ViewMask::from_bits(0b101);
/// assert_eq!(m.view_count(), 2);
/// assert_eq!(m.highest_view(), Some(2));
/// assert!(!m.is_full());
/// ```
///
/// 欄は非公開なので、構造体式では作れない。
///
/// ```compile_fail,E0423
/// use fandhe_silicon_core::graphics::ViewMask;
/// let _ = ViewMask(3);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ViewMask(u32);

impl ViewMask {
    /// ビットの値からそのまま作る。失敗しない。0 も作れる。
    #[must_use]
    pub const fn from_bits(bits: u32) -> Self {
        Self(bits)
    }

    /// view の数 `count`（1 から 32）から、下位 `count` ビットが立つ値を作る。
    ///
    /// # Errors
    ///
    /// `count` が 0 または 33 以上のとき `InvalidArgument`（文言の頭は `view count must be in 1..=32`）。
    pub fn from_view_count(count: u32) -> Result<Self, ContractError> {
        if !(1..=32).contains(&count) {
            return Err(ContractError::InvalidArgument(format!(
                "view count must be in 1..=32: {count:?}"
            )));
        }
        Ok(Self(u32::MAX >> (32 - count)))
    }

    /// ビットの値を返す。
    #[must_use]
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// 立っているビットの数を返す。
    #[must_use]
    pub const fn view_count(self) -> u32 {
        self.0.count_ones()
    }

    /// 立っている最上位のビットの位置を返す。0 のときは `None`。
    #[must_use]
    pub const fn highest_view(self) -> Option<u32> {
        if self.0 == 0 {
            None
        } else {
            Some(31 - self.0.leading_zeros())
        }
    }

    /// 0 でなく、下位から途切れずにビットが立つとき `true`。
    #[must_use]
    pub const fn is_full(self) -> bool {
        self.0 != 0 && self.0.trailing_ones() == self.0.count_ones()
    }
}

/// view のマスクが 0 でないことを照らす。
///
/// 1 回の検査で呼ぶ順は `check_view_mask` → `view_mask_requirements`（→ `check_requirements`）→ `check_view_mask_limit`。
///
/// ```
/// use fandhe_silicon_core::graphics::{ViewMask, check_view_mask};
/// assert!(check_view_mask(ViewMask::from_bits(0b101)).is_ok());
/// ```
///
/// ```
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::graphics::{ViewMask, check_view_mask};
/// let Err(ContractError::InvalidArgument(m)) = check_view_mask(ViewMask::from_bits(0)) else {
///     panic!("must be rejected");
/// };
/// assert!(m.starts_with("view mask must not be zero"));
/// ```
///
/// # Errors
///
/// マスクが 0 のとき `InvalidArgument`（文言の頭は `view mask must not be zero`）。
pub fn check_view_mask(mask: ViewMask) -> Result<(), ContractError> {
    if mask.bits() == 0 {
        return Err(ContractError::InvalidArgument(format!(
            "view mask must not be zero: {mask:?}"
        )));
    }
    Ok(())
}

/// view のマスクが要る能力の要求の列を作る。先頭は常に `FEATURE_MULTIVIEW`。
/// 下位から途切れずに立つ全部のマスクでなければ、続けて `FEATURE_SELECTIVE_MULTIVIEW` を足す。
///
/// 0 のマスクの誤りは照らさない（0 は全部でないので 2 件を返す）。先に `check_view_mask` を呼ぶこと。
/// 返した列は `check_requirements` に渡せる。
///
/// ```
/// use fandhe_silicon_core::capability::CapabilityLevel;
/// use fandhe_silicon_core::feature_key::{FEATURE_MULTIVIEW, FEATURE_SELECTIVE_MULTIVIEW};
/// use fandhe_silicon_core::graphics::{ViewMask, view_mask_requirements};
/// let full = view_mask_requirements(ViewMask::from_bits(0b11), |_| CapabilityLevel::S1);
/// let keys: Vec<_> = full.iter().map(|r| r.feature).collect();
/// assert_eq!(keys, [FEATURE_MULTIVIEW]);
/// let sparse = view_mask_requirements(ViewMask::from_bits(0b101), |_| CapabilityLevel::S2);
/// let keys: Vec<_> = sparse.iter().map(|r| r.feature).collect();
/// assert_eq!(keys, [FEATURE_MULTIVIEW, FEATURE_SELECTIVE_MULTIVIEW]);
/// assert!(sparse.iter().all(|r| r.required == CapabilityLevel::S2));
/// ```
///
/// ```
/// use fandhe_silicon_core::capability::{Capabilities, CapabilityLevel, FeatureId, LimitsTable};
/// use fandhe_silicon_core::capability_requirement::check_requirements;
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::feature_key::{FEATURE_MULTIVIEW, FEATURE_SELECTIVE_MULTIVIEW};
/// use fandhe_silicon_core::graphics::{ViewMask, view_mask_requirements};
/// static LIMITS: LimitsTable = LimitsTable {
///     max_buffer_bytes: 0,
///     max_dispatch_dims: [0, 0, 0],
///     max_texture_size: 0,
/// };
/// struct Dev;
/// impl Capabilities for Dev {
///     fn query(&self, f: FeatureId) -> CapabilityLevel {
///         if f == FEATURE_MULTIVIEW { CapabilityLevel::S2 } else { CapabilityLevel::S1 }
///     }
///     fn limits(&self) -> &LimitsTable {
///         &LIMITS
///     }
/// }
/// let r = view_mask_requirements(ViewMask::from_bits(0b101), |_| CapabilityLevel::S2);
/// let Err(ContractError::CapabilityInsufficient { feature, .. }) = check_requirements(&Dev, &r) else {
///     panic!("must be insufficient");
/// };
/// assert_eq!(feature, FEATURE_SELECTIVE_MULTIVIEW);
/// ```
#[must_use]
pub fn view_mask_requirements(
    mask: ViewMask,
    required_level: fn(FeatureId) -> CapabilityLevel,
) -> Vec<Requirement> {
    let mut out = Vec::new();
    let mut push = |feature: FeatureId| {
        out.push(Requirement {
            feature,
            required: required_level(feature),
        });
    };
    push(FEATURE_MULTIVIEW);
    if !mask.is_full() {
        push(FEATURE_SELECTIVE_MULTIVIEW);
    }
    out
}

/// マスクの最上位の view の位置に 1 を足した数が `max_view_count` 以下かを照らす。
/// 立つビットの数ではなく最上位の位置で比べる。上限の値は、呼び出し側が device の上限の値から渡す。
///
/// ```
/// use fandhe_silicon_core::graphics::{ViewMask, check_view_mask_limit};
/// assert!(check_view_mask_limit(ViewMask::from_bits(0b101), 3).is_ok());
/// ```
///
/// ```
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::graphics::{ViewMask, check_view_mask_limit};
/// let Err(ContractError::InvalidArgument(m)) = check_view_mask_limit(ViewMask::from_bits(0b101), 2) else {
///     panic!("must be rejected");
/// };
/// assert!(m.starts_with("view mask exceeds the max view count"));
/// ```
///
/// # Errors
///
/// マスクが 0 のとき `InvalidArgument`（文言の頭は `view mask must not be zero`）。
/// 最上位の位置に 1 を足した数が `max_view_count` を超えるとき `InvalidArgument`
/// （文言の頭は `view mask exceeds the max view count`）。
pub fn check_view_mask_limit(mask: ViewMask, max_view_count: u32) -> Result<(), ContractError> {
    check_view_mask(mask)?;
    if let Some(h) = mask.highest_view()
        && h >= max_view_count
    {
        return Err(ContractError::InvalidArgument(format!(
            "view mask exceeds the max view count: {mask:?} vs {max_view_count:?}"
        )));
    }
    Ok(())
}

/// パイプラインと render pass の view のマスクが一致するかを照らす。
/// 両方 `None`、または両方 `Some` でビットが等しいときだけ通る。
///
/// ```
/// use fandhe_silicon_core::graphics::{ViewMask, check_view_mask_match};
/// let m = Some(ViewMask::from_bits(0b11));
/// assert!(check_view_mask_match(None, None).is_ok());
/// assert!(check_view_mask_match(m, m).is_ok());
/// ```
///
/// ```
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::graphics::{ViewMask, check_view_mask_match};
/// let a = Some(ViewMask::from_bits(0b11));
/// let b = Some(ViewMask::from_bits(0b111));
/// for (p, q) in [(a, None), (None, a), (a, b)] {
///     let Err(ContractError::InvalidArgument(m)) = check_view_mask_match(p, q) else {
///         panic!("must be rejected");
///     };
///     assert!(m.starts_with("view mask of the pipeline does not match the render pass"));
/// }
/// ```
///
/// # Errors
///
/// 片方だけ `Some`、またはビットが違うとき `InvalidArgument`
/// （文言の頭は `view mask of the pipeline does not match the render pass`）。
pub fn check_view_mask_match(
    pipeline: Option<ViewMask>,
    pass: Option<ViewMask>,
) -> Result<(), ContractError> {
    if pipeline == pass {
        return Ok(());
    }
    Err(ContractError::InvalidArgument(format!(
        "view mask of the pipeline does not match the render pass: {pipeline:?} vs {pass:?}"
    )))
}

#[cfg(test)]
mod tests {
    use super::{
        ViewMask, check_view_mask, check_view_mask_limit, check_view_mask_match,
        view_mask_requirements,
    };
    use crate::capability::{CapabilityLevel, FeatureId};
    use crate::error::ContractError;
    use crate::feature_key::{FEATURE_MULTIVIEW, FEATURE_SELECTIVE_MULTIVIEW};

    fn invalid_message(r: Result<(), ContractError>) -> String {
        match r {
            Err(ContractError::InvalidArgument(m)) => m,
            other => panic!("expected InvalidArgument, got {other:?}"),
        }
    }

    fn per_feature_level(f: FeatureId) -> CapabilityLevel {
        if f == FEATURE_MULTIVIEW {
            CapabilityLevel::S1
        } else {
            CapabilityLevel::S2
        }
    }

    #[test]
    fn view_count_32_is_all_bits() {
        assert_eq!(ViewMask::from_view_count(32).unwrap().bits(), u32::MAX);
    }

    #[test]
    fn view_count_masks_are_full() {
        for n in 1..=32 {
            let m = ViewMask::from_view_count(n).unwrap();
            assert!(m.is_full());
            assert_eq!(m.view_count(), n);
        }
    }

    #[test]
    fn sparse_masks_are_not_full() {
        for bits in [0, 0b10, 0b101, 0x8000_0000] {
            assert!(!ViewMask::from_bits(bits).is_full());
        }
    }

    #[test]
    fn highest_view_covers_zero_and_bounds() {
        assert_eq!(ViewMask::from_bits(0).highest_view(), None);
        assert_eq!(ViewMask::from_bits(1).highest_view(), Some(0));
        assert_eq!(ViewMask::from_bits(0x8000_0000).highest_view(), Some(31));
        assert_eq!(ViewMask::from_bits(u32::MAX).highest_view(), Some(31));
    }

    #[test]
    fn check_view_mask_rejects_only_zero() {
        assert!(
            invalid_message(check_view_mask(ViewMask::from_bits(0)))
                .starts_with("view mask must not be zero")
        );
        for bits in [1, 0b10, 0x8000_0000, u32::MAX] {
            assert!(check_view_mask(ViewMask::from_bits(bits)).is_ok());
        }
    }

    #[test]
    fn requirements_follow_fullness_and_required_level() {
        let full = view_mask_requirements(ViewMask::from_bits(0b1), per_feature_level);
        assert_eq!(full.len(), 1);
        assert_eq!(full[0].feature, FEATURE_MULTIVIEW);
        assert_eq!(full[0].required, CapabilityLevel::S1);
        for bits in [0b10, 0b101, 0x8000_0000] {
            let r = view_mask_requirements(ViewMask::from_bits(bits), per_feature_level);
            assert_eq!(r.len(), 2);
            assert_eq!(r[0].feature, FEATURE_MULTIVIEW);
            assert_eq!(r[0].required, CapabilityLevel::S1);
            assert_eq!(r[1].feature, FEATURE_SELECTIVE_MULTIVIEW);
            assert_eq!(r[1].required, CapabilityLevel::S2);
        }
        // 0 は全部でないので 2 件になる（誤りは照らさない）
        assert_eq!(
            view_mask_requirements(ViewMask::from_bits(0), per_feature_level).len(),
            2
        );
        assert_eq!(
            view_mask_requirements(ViewMask::from_bits(u32::MAX), per_feature_level).len(),
            1
        );
    }

    #[test]
    fn limit_check_boundaries() {
        let zero = invalid_message(check_view_mask_limit(ViewMask::from_bits(0), 4));
        assert!(zero.starts_with("view mask must not be zero"));
        let none = invalid_message(check_view_mask_limit(ViewMask::from_bits(1), 0));
        assert!(none.starts_with("view mask exceeds the max view count"));
        let top = ViewMask::from_bits(0x8000_0000);
        assert!(check_view_mask_limit(top, 32).is_ok());
        assert!(check_view_mask_limit(top, u32::MAX).is_ok());
        assert!(
            invalid_message(check_view_mask_limit(top, 31))
                .starts_with("view mask exceeds the max view count")
        );
        // 立つビットの数ではなく最上位の位置で比べる
        assert!(check_view_mask_limit(ViewMask::from_bits(0b101), 3).is_ok());
        assert!(check_view_mask_limit(ViewMask::from_bits(0b101), 2).is_err());
    }

    #[test]
    fn match_check_cases() {
        let a = Some(ViewMask::from_bits(0b11));
        let b = Some(ViewMask::from_bits(0b101));
        assert!(check_view_mask_match(None, None).is_ok());
        assert!(check_view_mask_match(a, a).is_ok());
        for (p, q) in [(a, None), (None, a), (a, b)] {
            assert!(
                invalid_message(check_view_mask_match(p, q))
                    .starts_with("view mask of the pipeline does not match the render pass")
            );
        }
    }
}
