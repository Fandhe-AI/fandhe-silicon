//! 下位の API へ渡す名前の照らし（TASK-1918 のポインタ）。
//!
//! 背後実装が、名前を受ける操作の中で、下位を呼ぶ前に使う。下位の API は呼ばず、`unsafe` を持たない。

use fandhe_silicon_core::error::ContractError;

/// 名前の途中の NUL を拒む。空の名前は通す。長さの上限は置かない。
///
/// `what` は説明の文の先頭に置く欄の呼び名。文には名前の中身を載せない。
pub(crate) fn check_label(what: &str, label: &str) -> Result<(), ContractError> {
    match label.bytes().position(|byte| byte == 0) {
        Some(offset) => Err(ContractError::InvalidArgument(format!(
            "{what} contains a NUL byte at byte offset {offset}"
        ))),
        None => Ok(()),
    }
}

/// 下位へ渡す名前。`discard` が立つ device では何も渡さない。
pub(crate) fn label_for_native(discard: bool, label: Option<&str>) -> Option<&str> {
    if discard { None } else { label }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_nul_is_rejected_with_its_position_and_without_the_text() {
        for (label, offset) in [("\0", 0), ("secret\0tail", 6), ("名\0", 3), ("a\0b\0", 1)] {
            assert_eq!(
                check_label("query set label", label),
                Err(ContractError::InvalidArgument(format!(
                    "query set label contains a NUL byte at byte offset {offset}"
                )))
            );
        }
    }

    #[test]
    fn empty_long_and_multibyte_labels_are_accepted() {
        let long = "x".repeat(1 << 16);
        for label in ["", "copy", "名前", long.as_str()] {
            assert_eq!(check_label("query set label", label), Ok(()));
        }
    }

    #[test]
    fn the_flag_drops_the_label_and_an_empty_label_is_kept() {
        assert_eq!(label_for_native(false, Some("")), Some(""));
        assert_eq!(label_for_native(false, Some("a")), Some("a"));
        assert_eq!(label_for_native(false, None), None);
        for label in [None, Some(""), Some("a")] {
            assert_eq!(label_for_native(true, label), None);
        }
    }
}
