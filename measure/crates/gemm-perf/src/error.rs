//! 本 crate のエラー。文言は固定の英語で、入力の値やパスを持たない。

use std::fmt;

/// 失敗の種類と固定の説明。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolError {
    /// 引数の誤り。
    Usage(&'static str),
    /// 計画の誤り。
    Plan(&'static str),
    /// 参照のファイルと一覧の誤り。
    Reference(&'static str),
    /// 子の起動の失敗。
    Launch(&'static str),
    /// 門の結果の照らしの失敗。
    Gate(&'static str),
    /// 回の流れの失敗。
    Session(&'static str),
    /// run の記録の誤り。
    Record(&'static str),
    /// 集計の失敗。
    Judge(&'static str),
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
        let (kind, message) = match self {
            Self::Usage(m) => ("usage", m),
            Self::Plan(m) => ("plan", m),
            Self::Reference(m) => ("reference", m),
            Self::Launch(m) => ("launch", m),
            Self::Gate(m) => ("gate", m),
            Self::Session(m) => ("session", m),
            Self::Record(m) => ("record", m),
            Self::Judge(m) => ("judge", m),
            Self::Io(m) => ("io", m),
        };
        write!(f, "{kind}: {message}")
    }
}

impl std::error::Error for ToolError {}
