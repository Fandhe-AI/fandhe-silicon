//! sRGB のテクスチャを、GL の clear の代わりにシェーダーでクリアする判定（TASK-2608 のポインタ）。
//!
//! Mesa の Intel のドライバーで、sRGB の描画先への描画が崩れた報告がある（<https://gitlab.freedesktop.org/mesa/mesa/-/issues/2565>）。
//! adapter の列挙が、`GL_RENDERER` の語から当たる物を決める。

#![forbid(unsafe_code)]
#![cfg_attr(not(test), expect(dead_code, reason = "called only from tests"))]

use super::version::ContextVersion;

/// クリアのシェーダーを書く言語の版。adapter を出す下限の版の context でも受ける版に固定する。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Dialect {
    /// GLSL 3.30。デスクトップの GL 3.3 以上の context 用。
    Glsl330,
    /// GLSL ES 3.00。GLES 3.0 以上の context 用。
    GlslEs300,
}

/// クリアをシェーダーで行うなら、その言語の版を返す。GL の clear でよければ `None`。
///
/// `renderer` は小文字の `GL_RENDERER`。利用者が作った context（`external`）では、いつも `None`。
pub(super) fn dialect(external: bool, renderer: &str, context: ContextVersion) -> Option<Dialect> {
    let affected = !external
        && renderer.contains("mesa")
        && renderer.contains("intel")
        && renderer.split([' ', '(', ')']).any(is_generation);
    affected.then_some(match context {
        ContextVersion::Desktop(..) => Dialect::Glsl330,
        ContextVersion::Es(_) => Dialect::GlslEs300,
    })
}

/// `skl`・`kbl` のような、3 文字で最後が `l` の語か。
fn is_generation(word: &str) -> bool {
    word.chars().count() == 3 && word.ends_with('l')
}
