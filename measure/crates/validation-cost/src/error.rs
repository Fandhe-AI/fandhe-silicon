//! 本 crate のエラー。文言は固定の英語で、入力の値やパスを持たない。

use std::fmt;

/// 失敗の種類と固定の説明。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolError {
    /// 引数の誤り。
    Usage(&'static str),
    /// 測定の行の誤り。
    Log(&'static str),
    /// run の記録の誤り。
    Record(&'static str),
    /// 比べる run の間で、同じでなければならない条件が違う。値は条件の名前。
    Differs(&'static str),
    /// ファイルや出力の読み書きの失敗。
    Io(&'static str),
}

impl ToolError {
    /// プロセスの終了コード。引数の誤りは 2、ほかは 1。
    pub fn exit_code(&self) -> u8 {
        match self {
            Self::Usage(_) => 2,
            _ => 1,
        }
    }
}

impl fmt::Display for ToolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage(m) => write!(f, "usage: {m}"),
            Self::Log(m) => write!(f, "log: {m}"),
            Self::Record(m) => write!(f, "record: {m}"),
            Self::Differs(condition) => write!(f, "the runs differ in {condition}"),
            Self::Io(m) => write!(f, "io: {m}"),
        }
    }
}

impl std::error::Error for ToolError {}
