//! 本 crate の失敗の種類。どの module もこの型で返し、bin が終了コードと標準エラーの 1 行にする。
//! 文言はコードに書いた固定の字句だけで、読んだ中身は混ぜない。

use std::fmt;

/// 失敗の種類と固定の説明。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolError {
    /// 引数の誤り。
    Usage(&'static str),
    /// 作り方のファイルの形の誤り。
    Recipe(&'static str),
    /// `nvdisasm` を起動できない・失敗した。
    Tool(&'static str),
    /// `nvdisasm` の出力や入力のファイルが、作り方と合わない。
    Mismatch(&'static str),
    /// 逆アセンブラが返した JSON を解釈できない。
    Listing(&'static str),
    /// 記録か run の記録の形の誤り。
    Record(&'static str),
    /// 結び付けや比べの条件が違う。値は条件の名前。
    Differs(&'static str),
    /// ファイルや出力の読み書きの失敗。
    Io(&'static str),
}

impl ToolError {
    /// プロセスの終了コード。引数と作り方の誤りは 2、ほかは 1。
    pub fn exit_code(&self) -> u8 {
        match self {
            Self::Usage(_) | Self::Recipe(_) => 2,
            _ => 1,
        }
    }
}

impl fmt::Display for ToolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage(m) => write!(f, "usage: {m}"),
            Self::Recipe(m) => write!(f, "recipe: {m}"),
            Self::Tool(m) => write!(f, "nvdisasm: {m}"),
            Self::Mismatch(m) => write!(f, "mismatch: {m}"),
            Self::Listing(m) => write!(f, "listing: {m}"),
            Self::Record(m) => write!(f, "record: {m}"),
            Self::Differs(condition) => write!(f, "differs: {condition}"),
            Self::Io(m) => write!(f, "io: {m}"),
        }
    }
}

impl std::error::Error for ToolError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_usage_and_recipe_exit_with_two() {
        assert_eq!(ToolError::Usage("x").exit_code(), 2);
        assert_eq!(ToolError::Recipe("x").exit_code(), 2);
        for error in [
            ToolError::Tool("x"),
            ToolError::Mismatch("x"),
            ToolError::Listing("x"),
            ToolError::Record("x"),
            ToolError::Differs("x"),
            ToolError::Io("x"),
        ] {
            assert_eq!(error.exit_code(), 1, "{error}");
        }
    }
}
