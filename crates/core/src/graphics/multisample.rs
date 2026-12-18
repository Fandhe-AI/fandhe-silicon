//! マルチサンプルの状態の値の型と、値の規則・サンプル数の一致を照らす純粋関数の置き場（TASK-2231）。
//!
//! `graphics` モジュールから再公開される（公開のパスは `fandhe_silicon_core::graphics::…`）。
//! 背後実装の API は呼ばず、状態を持たない。

use crate::error::ContractError;

/// マルチサンプルの状態。既定は `count` 1・`mask` が全ビット 1・alpha to coverage 無効。
/// 外の crate からは構造体式で作れず、`new()` か `default()` から欄を書き換える。
///
/// ```
/// use fandhe_silicon_core::graphics::MultisampleState;
/// let mut s = MultisampleState::new();
/// assert_eq!(s, MultisampleState::default());
/// s.count = 4;
/// s.mask = 0b1010;
/// s.alpha_to_coverage_enabled = true;
/// assert_eq!((s.count, s.mask, s.alpha_to_coverage_enabled), (4, 0b1010, true));
/// ```
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::graphics::MultisampleState;
/// let _ = MultisampleState { count: 4, mask: 0, alpha_to_coverage_enabled: false };
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct MultisampleState {
    /// 1 画素あたりのサンプル数。1 は非マルチサンプル。
    pub count: u32,
    /// サンプルごとの有効のビットのマスク。全サンプルは `u64::MAX`。
    pub mask: u64,
    /// alpha to coverage を有効にするか。
    pub alpha_to_coverage_enabled: bool,
}

impl Default for MultisampleState {
    fn default() -> Self {
        Self::new()
    }
}

impl MultisampleState {
    /// `count` 1・`mask` が `u64::MAX`・alpha to coverage 無効の値。`default()` と同じ。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            count: 1,
            mask: u64::MAX,
            alpha_to_coverage_enabled: false,
        }
    }
}

/// マルチサンプルの状態の値の規則を上から照らす。形式ごとの能力との照らしはしない。
///
/// 1. `count` が 1・2・4・8・16・32 のどれかであること
/// 2. `count` が 1 のとき alpha to coverage が無効であること
/// 3. `count` が 1 のとき `mask` のビット 0 が立っていること
///
/// `count` 以上の位置の `mask` のビットと、`count` が 1 より大きいときの `mask` は照らさない。
///
/// ```
/// use fandhe_silicon_core::graphics::{MultisampleState, check_multisample_state};
/// let mut s = MultisampleState::new();
/// s.count = 4;
/// s.alpha_to_coverage_enabled = true;
/// assert!(check_multisample_state(&s).is_ok());
/// ```
///
/// ```
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::graphics::{MultisampleState, check_multisample_state};
/// let mut s = MultisampleState::new();
/// s.count = 3;
/// let Err(ContractError::InvalidArgument(m)) = check_multisample_state(&s) else { panic!() };
/// assert!(m.starts_with("multisample count must be a power of two in 1..=32"));
/// ```
///
/// # Errors
///
/// 当たった最初の規則について `ContractError::InvalidArgument`。
pub fn check_multisample_state(state: &MultisampleState) -> Result<(), ContractError> {
    if !state.count.is_power_of_two() || state.count > 32 {
        return Err(ContractError::InvalidArgument(format!(
            "multisample count must be a power of two in 1..=32: {:?}",
            state.count
        )));
    }
    if state.count == 1 && state.alpha_to_coverage_enabled {
        return Err(ContractError::InvalidArgument(format!(
            "multisample alpha_to_coverage requires count greater than 1: {:?}",
            state.count
        )));
    }
    if state.count == 1 && state.mask & 1 == 0 {
        return Err(ContractError::InvalidArgument(format!(
            "multisample mask bit 0 must be set when count is 1: {:?}",
            state.mask
        )));
    }
    Ok(())
}

/// パイプラインと描画パスのサンプル数が同じかを照らす。値の規則は照らさない。
///
/// ```
/// use fandhe_silicon_core::graphics::check_multisample_count_match;
/// assert!(check_multisample_count_match(4, 4).is_ok());
/// ```
///
/// ```
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::graphics::check_multisample_count_match;
/// let Err(ContractError::InvalidArgument(m)) = check_multisample_count_match(1, 4) else { panic!() };
/// assert!(m.starts_with("multisample count of the pipeline does not match the render pass"));
/// ```
///
/// # Errors
///
/// 2 つが違うとき `ContractError::InvalidArgument`。
pub fn check_multisample_count_match(
    pipeline_count: u32,
    pass_count: u32,
) -> Result<(), ContractError> {
    if pipeline_count != pass_count {
        return Err(ContractError::InvalidArgument(format!(
            "multisample count of the pipeline does not match the render pass: {pipeline_count:?} vs {pass_count:?}"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_equals_default_with_all_fields() {
        assert_eq!(MultisampleState::new(), MultisampleState::default());
        let MultisampleState {
            count,
            mask,
            alpha_to_coverage_enabled,
        } = MultisampleState::new();
        assert_eq!(count, 1);
        assert_eq!(mask, u64::MAX);
        assert!(!alpha_to_coverage_enabled);
    }

    #[test]
    fn count_domain_is_powers_of_two_up_to_32() {
        let mut accepted = Vec::new();
        for count in 0..=64u32 {
            let mut s = MultisampleState::new();
            s.count = count;
            match check_multisample_state(&s) {
                Ok(()) => accepted.push(count),
                Err(ContractError::InvalidArgument(m)) => {
                    assert!(m.starts_with("multisample count must be a power of two in 1..=32"));
                }
                Err(e) => panic!("unexpected error: {e:?}"),
            }
        }
        assert_eq!(accepted, [1, 2, 4, 8, 16, 32]);
    }

    fn state(count: u32, mask: u64, a2c: bool) -> MultisampleState {
        let mut s = MultisampleState::new();
        s.count = count;
        s.mask = mask;
        s.alpha_to_coverage_enabled = a2c;
        s
    }

    fn message(r: Result<(), ContractError>) -> String {
        match r {
            Err(ContractError::InvalidArgument(m)) => m,
            other => panic!("expected InvalidArgument: {other:?}"),
        }
    }

    #[test]
    fn alpha_to_coverage_with_count_one_is_rejected() {
        let m = message(check_multisample_state(&state(1, u64::MAX, true)));
        assert!(m.starts_with("multisample alpha_to_coverage requires count greater than 1"));
        assert!(check_multisample_state(&state(1, u64::MAX, false)).is_ok());
        assert!(check_multisample_state(&state(2, u64::MAX, true)).is_ok());
    }

    #[test]
    fn mask_bit_zero_with_count_one_is_rejected() {
        let m = message(check_multisample_state(&state(1, 0b10, false)));
        assert!(m.starts_with("multisample mask bit 0 must be set when count is 1"));
        assert!(check_multisample_state(&state(1, 0b1, false)).is_ok());
    }

    #[test]
    fn mask_is_not_checked_when_count_is_above_one() {
        for count in [2, 4, 8, 16, 32] {
            assert!(check_multisample_state(&state(count, 0, false)).is_ok());
        }
    }

    #[test]
    fn first_matching_rule_wins() {
        // 規則 1 が規則 2・3 より先
        let m = message(check_multisample_state(&state(3, 0, true)));
        assert!(m.starts_with("multisample count must be a power of two"));
        // 規則 2 が規則 3 より先
        let m = message(check_multisample_state(&state(1, 0, true)));
        assert!(m.starts_with("multisample alpha_to_coverage"));
    }

    #[test]
    fn count_match_accepts_equal_and_rejects_different() {
        assert!(check_multisample_count_match(1, 1).is_ok());
        assert!(check_multisample_count_match(4, 4).is_ok());
        let m = message(check_multisample_count_match(1, 4));
        assert!(m.starts_with("multisample count of the pipeline does not match the render pass"));
        assert!(check_multisample_count_match(4, 1).is_err());
    }
}
