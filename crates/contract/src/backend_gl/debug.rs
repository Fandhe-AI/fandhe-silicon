//! GL の debug の関数（物の名前とグループを GL に渡す関数）を使うかの選び方（TASK-2610 のポインタ）。
//!
//! adapter の列挙が選び、結果を adapter が持つ。このファイルは debug の関数を呼ばない。
//! Mali の GPU を分けるのは、`glPushDebugGroup` で落ちる報告があるため（<https://docs.rs/wgpu-types/30.0.1/wgpu_types/enum.GlDebugFns.html>）。

#![forbid(unsafe_code)]
#![cfg_attr(not(test), expect(dead_code, reason = "called only from tests"))]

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
