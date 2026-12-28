//! GL の debug の関数（物の名前とグループを GL に渡す関数）を使うかの選び方と、渡す前の名前の扱い（TASK-2610 のポインタ）。
//!
//! adapter の列挙が選び、結果を adapter が持つ。device を開くときに instance の旗と合わせ、名前を送るかを `Labels` に決める。このファイルは debug の関数を呼ばない。
//! Mali の GPU を分けるのは、`glPushDebugGroup` で落ちる報告があるため（<https://docs.rs/wgpu-types/30.0.1/wgpu_types/enum.GlDebugFns.html>）。

#![forbid(unsafe_code)]
#![cfg_attr(not(test), expect(dead_code, reason = "called only from tests"))]

use std::ffi::CString;

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::instance_flags::InstanceFlags;

use super::gl::Current;
use super::version::ContextVersion;

/// debug の関数を持つことを示す拡張の名前。デスクトップの GL と GLES で同じ。
const EXTENSION: &str = "GL_KHR_debug";

/// debug の関数の使い方の指定。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DebugFns {
    /// Mali でないと分かった GPU で、context が持てば使う。
    Auto,
    /// context が持てば使う。Mali でないと分からない GPU では、device を開くのを断る。
    ForceEnabled,
    /// 使わない。
    Disabled,
}

/// 選んだ結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DebugChoice {
    /// 使う。
    Use,
    /// 使わない。
    Skip,
    /// 指定に応えられない。device を開かない。
    Refuse,
}

impl DebugFns {
    /// 指定・`GL_RENDERER`・context が関数を持つかから選ぶ。
    ///
    /// `renderer` は読めた文字列で、読めなければ `None`。読めないときは Mali と見分けられないので、Mali と同じに扱う。
    /// `offered` は、答えで結果が変わるときだけ呼ぶ。
    pub(super) fn choose(
        self,
        renderer: Option<&str>,
        offered: impl FnOnce() -> bool,
    ) -> DebugChoice {
        let not_mali = renderer.is_some_and(|text| !text.to_ascii_lowercase().contains("mali"));
        match (self, not_mali) {
            (Self::Disabled, _) | (Self::Auto, false) => DebugChoice::Skip,
            (Self::ForceEnabled, false) => DebugChoice::Refuse,
            (Self::Auto | Self::ForceEnabled, true) => {
                if offered() {
                    DebugChoice::Use
                } else {
                    DebugChoice::Skip
                }
            }
        }
    }
}

/// context の版か拡張が、debug の関数を持つと示しているか。
///
/// デスクトップの GL 4.3 以上と GLES 3.2 以上は標準で持つ。それより前の版では拡張の名前を読み、読めなければ持たないとする。
pub(super) fn offered(gl: &Current<'_>, context: ContextVersion) -> bool {
    let standard = match context {
        ContextVersion::Desktop(version, _) => version >= (4, 3),
        ContextVersion::Es(version) => version >= (3, 2),
    };
    standard
        || gl
            .extensions()
            .is_some_and(|names| names.iter().any(|name| name == EXTENSION))
}

/// 名前を GL へ送るかの門。device が 1 つ持つ。物の名前・グループの名前・マーカーに共通。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Labels {
    send: bool,
    used: bool,
}

impl Labels {
    /// debug の関数を使い、`DISCARD_HAL_LABELS` が立っていないときだけ送る。
    pub(super) fn new(debug: DebugChoice, flags: InstanceFlags) -> Self {
        let discard = flags.contains(InstanceFlags::DISCARD_HAL_LABELS);
        let used = debug == DebugChoice::Use;
        Self {
            send: used && !discard,
            used,
        }
    }

    /// debug の関数を使うか。名前を捨てる旗では変わらない。
    pub(super) fn functions_used(self) -> bool {
        self.used
    }

    /// GL へ送る NUL 終端の写しを返す。送らないときは、写しを作らずに `None`。
    ///
    /// - 前提: 名前の付く物を作る GL の呼び出しより前に呼ぶ。
    /// - エラー: 途中に NUL を含む名前は、送るかどうかに依らず `InvalidArgument`。文に名前の中身を載せない。
    pub(super) fn prepare(self, label: &str) -> Result<Option<CString>, ContractError> {
        if !self.send {
            return match label.bytes().position(|byte| byte == 0) {
                Some(position) => Err(nul_in_label(position)),
                None => Ok(None),
            };
        }
        CString::new(label)
            .map(Some)
            .map_err(|error| nul_in_label(error.nul_position()))
    }
}

/// NUL を含む名前を断るエラー。`position` は最初の NUL のバイト位置。
fn nul_in_label(position: usize) -> ContractError {
    ContractError::InvalidArgument(format!("the label contains a NUL byte at byte {position}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    // GL-71
    #[test]
    fn labels_are_sent_only_without_the_discard_flag() {
        for bits in 0..=InstanceFlags::all().bits() {
            let flags = InstanceFlags::from_bits(bits).unwrap();
            for debug in [DebugChoice::Use, DebugChoice::Skip, DebugChoice::Refuse] {
                let discard = bits & (1 << 2) != 0;
                let sent = debug == DebugChoice::Use && !discard;
                let expected = sent.then(|| c"name".to_owned());
                let label = Labels::new(debug, flags).prepare("name");
                assert_eq!(label, Ok(expected), "{debug:?} {bits:#b}");
            }
        }
    }

    // GL-71
    #[test]
    fn a_nul_byte_is_rejected_whether_or_not_the_label_is_sent() {
        let sent = Labels {
            send: true,
            used: true,
        };
        let kept = Labels {
            send: false,
            used: false,
        };
        for (label, position) in [("\0abc", 0), ("secret\0abc", 6), ("名\0", 3), ("\0\0", 0)] {
            let error = sent.prepare(label).unwrap_err();
            assert_eq!(kept.prepare(label), Err(error.clone()), "{label:?}");
            let expected = format!("the label contains a NUL byte at byte {position}");
            assert_eq!(error, ContractError::InvalidArgument(expected), "{label:?}");
        }
        // 空の名前と ASCII でない名前は受ける。
        for label in ["", "名前", "a b\n"] {
            let text = CString::new(label).unwrap();
            assert_eq!(sent.prepare(label), Ok(Some(text)), "{label:?}");
            assert_eq!(kept.prepare(label), Ok(None), "{label:?}");
        }
    }
}
