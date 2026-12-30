//! sRGB のテクスチャを、GL の clear の代わりにシェーダーでクリアする判定と、そのプログラム（TASK-2608 のポインタ）。
//!
//! Mesa の Intel のドライバーで、sRGB の描画先への描画が崩れた報告がある（<https://gitlab.freedesktop.org/mesa/mesa/-/issues/2565>）。
//! adapter の列挙が、`GL_RENDERER` の語から当たる物を決める。
//! プログラムは、device を開くときに作る。

#![forbid(unsafe_code)]

use super::device::Fault;
use super::gl::{Current, Program, Shader, ShaderStage};
use super::version::ContextVersion;

/// 描画先の全体を覆う三角形を 1 つ出す頂点シェーダー。頂点のバッファを使わず、頂点の番号 0・1・2 から位置を作る。
///
/// 版の行は `Dialect::header` が前に付ける。GLSL 3.30 のソースの文字は ASCII に限られるので、中に注釈を書かない。
const VERTEX: &str = include_str!("shaders/clear.vert");
/// `clear_color` を番号 0 の描画先に書くフラグメントシェーダー。書き方は `VERTEX` と同じ。
const FRAGMENT: &str = include_str!("shaders/clear.frag");

/// クリアのシェーダーを書く言語の版。adapter を出す下限の版の context でも受ける版に固定する。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Dialect {
    /// GLSL 3.30。デスクトップの GL 3.3 以上の context 用。
    Glsl330,
    /// GLSL ES 3.00。GLES 3.0 以上の context 用。
    GlslEs300,
}

impl Dialect {
    /// シェーダーの先頭に置く版の行。
    fn header(self) -> &'static str {
        match self {
            Self::Glsl330 => "#version 330 core\n",
            Self::GlslEs300 => "#version 300 es\n",
        }
    }

    /// 頂点とフラグメントの、版の行を付けたソース。
    pub(super) fn sources(self) -> [String; 2] {
        [VERTEX, FRAGMENT].map(|body| format!("{}{body}", self.header()))
    }
}

/// クリアのプログラムを作る。シェーダーは、成功しても失敗しても残さない。失敗したときは、プログラムも残さない。
pub(super) fn create_program(gl: &Current<'_>, dialect: Dialect) -> Result<Program, Fault> {
    let [vertex, fragment] = dialect.sources();
    with_shader(gl, ShaderStage::Vertex, &vertex, |vertex| {
        with_shader(gl, ShaderStage::Fragment, &fragment, |fragment| {
            let program = gl.create_program().ok_or(Fault::Missing("clear program"))?;
            if gl.link_program(&program, &[vertex, fragment]) {
                return Ok(program);
            }
            gl.delete_program(program);
            Err(Fault::ClearShader("link"))
        })
    })
}

/// シェーダーを 1 つ作ってコンパイルし、`op` に渡す。作ったシェーダーは、返す前に 1 回だけ消す。
fn with_shader<T>(
    gl: &Current<'_>,
    stage: ShaderStage,
    source: &str,
    op: impl FnOnce(&Shader) -> Result<T, Fault>,
) -> Result<T, Fault> {
    let (object, step) = match stage {
        ShaderStage::Vertex => ("clear vertex shader", "compile the vertex stage"),
        ShaderStage::Fragment => ("clear fragment shader", "compile the fragment stage"),
        ShaderStage::Compute => ("clear compute shader", "compile the compute stage"),
    };
    let shader = gl.create_shader(stage).ok_or(Fault::Missing(object))?;
    let result = if gl.compile_shader(&shader, source) {
        op(&shader)
    } else {
        Err(Fault::ClearShader(step))
    };
    gl.delete_shader(shader);
    result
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

#[cfg(test)]
mod tests {
    use super::*;

    // GL-57
    #[test]
    fn the_sources_start_with_the_version_of_the_context() {
        for (dialect, version) in [
            (Dialect::Glsl330, "#version 330 core"),
            (Dialect::GlslEs300, "#version 300 es"),
        ] {
            let sources = dialect.sources();
            for (source, body) in sources.iter().zip([VERTEX, FRAGMENT]) {
                let (first, rest) = source.split_once('\n').unwrap();
                assert_eq!((first, rest), (version, body));
                assert!(source.is_ascii());
                assert_eq!(source.matches("#version").count(), 1);
            }
            assert!(sources[0].contains("gl_Position"));
            // GLSL ES のフラグメントシェーダーは、浮動小数の精度を書かないとコンパイルできない。
            assert!(sources[1].contains("precision highp float;"));
        }
    }
}
