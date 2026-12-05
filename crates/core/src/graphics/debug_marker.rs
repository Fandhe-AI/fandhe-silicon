//! 描画パスのデバッグ用のマーカーとグループの名前の検査（TASK-840 のポインタ）。

use crate::error::ContractError;

/// デバッグ用のマーカー・グループの名前を検査する。NUL を含む名前は `InvalidArgument`。
/// 空の名前と ASCII 以外の文字は通す。device・状態には触れない。
///
/// ```
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::graphics::check_debug_label;
/// assert!(check_debug_label("pass").is_ok());
/// assert!(matches!(check_debug_label("a\0b"), Err(ContractError::InvalidArgument(_))));
/// ```
pub fn check_debug_label(label: &str) -> Result<(), ContractError> {
    if label.contains('\0') {
        return Err(ContractError::InvalidArgument(
            "debug label contains a NUL byte".to_string(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graphics::RenderEncoder;

    #[test]
    fn label_without_nul_is_accepted() {
        for label in ["", "pass", "描画 pass", "a b\n"] {
            assert!(check_debug_label(label).is_ok(), "{label:?}");
        }
    }

    #[test]
    fn label_with_nul_is_rejected() {
        for label in ["\0abc", "ab\0cd", "abc\0", "\0", "\0\0"] {
            assert!(
                matches!(check_debug_label(label), Err(ContractError::InvalidArgument(s)) if !s.is_empty()),
                "{label:?}"
            );
        }
    }

    #[test]
    fn open_group_count_follows_push_and_pop() {
        let mut e = RenderEncoder::__backend_new(1, 1, 1);
        assert_eq!(e.__backend_open_groups(), 0);
        e.__backend_push_group().unwrap();
        e.__backend_push_group().unwrap();
        assert_eq!(e.__backend_open_groups(), 2);
        e.__backend_pop_group().unwrap();
        assert_eq!(e.__backend_open_groups(), 1);
        e.__backend_pop_group().unwrap();
        assert_eq!(e.__backend_open_groups(), 0);
    }

    #[test]
    fn pop_without_open_group_is_rejected_and_keeps_count() {
        let mut e = RenderEncoder::__backend_new(1, 1, 1);
        assert!(matches!(
            e.__backend_pop_group(),
            Err(ContractError::InvalidArgument(s)) if !s.is_empty()
        ));
        assert_eq!(e.__backend_open_groups(), 0);
        e.__backend_push_group().unwrap();
        assert_eq!(e.__backend_open_groups(), 1);
    }

    #[test]
    fn counts_are_per_encoder() {
        let mut a = RenderEncoder::__backend_new(1, 1, 1);
        let mut b = RenderEncoder::__backend_new_rejected(1, 2, 1, ContractError::DeviceMismatch);
        a.__backend_push_group().unwrap();
        assert_eq!(b.__backend_open_groups(), 0);
        assert!(b.__backend_pop_group().is_err());
        assert_eq!(a.__backend_open_groups(), 1);
    }
}
