//! `GL_VERSION` の文字列から、版の下限を満たすかを答える子モジュール（TASK-2596 のポインタ）。

#![forbid(unsafe_code)]
#![cfg_attr(not(test), expect(dead_code, reason = "called only from tests"))]

/// GLES の `GL_VERSION` の先頭に付く字句。
const ES_PREFIX: &str = "OpenGL ES ";
/// デスクトップの GL の下限（major, minor）。
const DESKTOP_MINIMUM: (u32, u32) = (3, 3);
/// GLES の下限（major, minor）。
const ES_MINIMUM: (u32, u32) = (3, 0);

/// `GL_VERSION` の値が下限を満たすか。値が無いときと、版を読めないときは `false`。
pub(super) fn meets_minimum(version: Option<&str>) -> bool {
    let Some(text) = version else {
        return false;
    };
    let (number, minimum) = match text.strip_prefix(ES_PREFIX) {
        Some(rest) => (rest, ES_MINIMUM),
        None => (text, DESKTOP_MINIMUM),
    };
    major_minor(number).is_some_and(|found| found >= minimum)
}

/// 先頭の `<major>.<minor>` を読む。続く `.<release>` と、空白の後ろのドライバーの文字列は見ない。
fn major_minor(text: &str) -> Option<(u32, u32)> {
    let mut parts = text.split(' ').next()?.split('.');
    Some((number(parts.next()?)?, number(parts.next()?)?))
}

/// ASCII の数字だけの並びを読む。空・符号つき・桁あふれは `None`。
fn number(digits: &str) -> Option<u32> {
    if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimum_is_judged_from_the_version_string() {
        let table: &[(Option<&str>, bool)] = &[
            // デスクトップ
            (Some("3.2.0"), false),
            (Some("3.2.9"), false),
            (Some("3.3.0"), true),
            (Some("3.3 (Core Profile) Simulated"), true),
            (Some("4.6.0 Simulated"), true),
            (Some("4.0"), true),
            // ES
            (Some("OpenGL ES 2.0"), false),
            (Some("OpenGL ES 3.0"), true),
            (Some("OpenGL ES 3.2 Simulated"), true),
            // 読めない
            (None, false),
            (Some(""), false),
            (Some(" "), false),
            (Some("unknown"), false),
            (Some("3"), false),
            (Some("4."), false),
            (Some(".3"), false),
            (Some("+4.6"), false),
            (Some("4.+6"), false),
            (Some("4.6x"), false),
            (Some("4,6"), false),
            (Some("OpenGL ES"), false),
            (Some("OpenGL ES "), false),
            (Some("OpenGL ES-CM 1.1"), false),
            // 桁あふれ
            (Some("4294967296.0"), false),
            (Some("4.4294967296"), false),
            (Some("OpenGL ES 4294967296.0"), false),
            // release の部分は見ない
            (Some("3.3.x"), true),
        ];
        for &(input, expected) in table {
            assert_eq!(meets_minimum(input), expected, "input: {input:?}");
        }
    }
}
