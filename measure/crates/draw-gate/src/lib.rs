//! 描画の比較の記録の行を集めて合否を出す（TASK-855）。device には触れない。
//!
//! 順は、ログを集める → そろいを確かめる → 正解の SHA-256 を計算する → 合否 → 出力。
//! 所在と振る舞いは `docs/draw-gate.md`。

pub mod judge;
pub mod records;

use std::ffi::OsString;
use std::fmt;
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;

use fandhe_silicon_core::parity::cpu_reference::ReferenceError;

use judge::{ReferenceDigests, Verdict};
use records::{Collector, RecordKey};

/// 1 つのログとして受ける上限（バイト）。
pub const MAX_LOG_BYTES: u64 = 16 * 1024 * 1024;

/// 判定できなかった理由。入力の文字列とパスは持たない。
#[derive(Debug)]
pub enum JudgeError {
    /// ログの指定が無い。
    Usage,
    /// ログを開けない、または読めない。
    Read,
    /// ログが [`MAX_LOG_BYTES`] を超える。
    TooLarge,
    /// 記録の行の印があるのに、書式どおりに読めない。
    BrokenLine,
    /// 同じ腕・行・フレーム・検証の指定の行が 2 つある。
    Duplicate,
    /// 行が足りない。
    Missing {
        /// 足りない行の数。
        count: usize,
        /// 足りない行のうち、並びの最初の 1 つ。
        first: RecordKey,
    },
    /// 正解の画像を作れない。
    Reference(ReferenceError),
    /// 出力に失敗した。
    Output,
}

impl fmt::Display for JudgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage => f.write_str("usage: draw-gate <log>..."),
            Self::Read => f.write_str("cannot read a log file"),
            Self::TooLarge => f.write_str("a log file is too large"),
            Self::BrokenLine => f.write_str("a record line is broken"),
            Self::Duplicate => f.write_str("a record line appears twice"),
            Self::Missing { count, first } => {
                write!(f, "{count} record lines are missing (first: {first})")
            }
            Self::Reference(e) => write!(f, "reference failed: {e}"),
            Self::Output => f.write_str("cannot write the result"),
        }
    }
}

impl std::error::Error for JudgeError {}

/// `args`（ログのパスの並び）を判定し、結果を `out` に書いて返す。
///
/// エラーのときは合否を書かない（書き込みの途中の失敗を除く）。
pub fn run(args: &[OsString], out: &mut dyn Write) -> Result<Verdict, JudgeError> {
    if args.is_empty() {
        return Err(JudgeError::Usage);
    }
    let mut collector = Collector::new();
    for path in args {
        collector.add_log(&read_log(Path::new(path))?)?;
    }
    let records = collector.finish()?;
    let reference = ReferenceDigests::compute().map_err(JudgeError::Reference)?;
    let verdict = judge::judge(&records, &reference);
    write_verdict(&verdict, out)?;
    Ok(verdict)
}

/// 結果を 1 回で書き出す。
pub fn write_verdict(verdict: &Verdict, out: &mut dyn Write) -> Result<(), JudgeError> {
    out.write_all(verdict.to_string().as_bytes())
        .and_then(|()| out.flush())
        .map_err(|_| JudgeError::Output)
}

/// 上限 + 1 バイトまで読み、超過を見つける。
fn read_log(path: &Path) -> Result<Vec<u8>, JudgeError> {
    let file = File::open(path).map_err(|_| JudgeError::Read)?;
    let mut bytes = Vec::new();
    file.take(MAX_LOG_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| JudgeError::Read)?;
    if bytes.len() as u64 > MAX_LOG_BYTES {
        return Err(JudgeError::TooLarge);
    }
    Ok(bytes)
}
