//! 呼び出しの記録の書き出し（TASK-1422 のポインタ）。
//!
//! `Trace::Directory` のとき、背後実装は device を返す直前に `__backend_begin_trace` を呼んで記録のファイルを作る。
//! 失敗したら device を返さない。`Trace::Off` では `None` を返し、ファイルにも行の組み立てにも触らない。
//!
//! 形式は UTF-8 のテキストで、1 行目は `fandhe-silicon-trace 1`（形式の名前と版）、2 行目から操作 1 つに 1 行。
//! 行は `<操作の名前> <結果> <名前>=<数>...` で、結果は `ok` か `ContractError` の値の名前。
//! 操作の名前・欄の名前はソースに書いた字句、値は `u64` だけを受けるので、バッファの中身・エラーの説明の文字列・
//! パス・ホストの情報は行に入らない。
//!
//! `scoped_device` と同じく背後実装のための口で、上・下-2 は使わない。

use crate::device_descriptor::Trace;
use crate::error::ContractError;
use std::fmt::Write as _;
use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// 1 行目。形式の名前と版。行の形を変えたら版を上げる。
const HEADER: &str = "fandhe-silicon-trace 1\n";

/// 1 つのディレクトリの中で試すファイルの番号の上限。
const MAX_FILES: u32 = 9_999;

/// 1 行に書く欄。名前と数の組。
pub(crate) type Fields = Vec<(&'static str, u64)>;

/// 開いた記録のファイル。落とすと閉じる。
pub struct TraceRecording {
    state: Mutex<State<File>>,
}

struct State<W> {
    out: W,
    /// 最初に失敗した書き込みの種類。`Some` の間は書かない。
    failed: Option<ErrorKind>,
}

impl std::fmt::Debug for TraceRecording {
    /// ファイルの場所は出さない。
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TraceRecording(..)")
    }
}

/// 記録を始める。`Off` は `Ok(None)`。
///
/// `Directory` は、そのディレクトリの中に `fandhe-silicon-trace-<番号>.txt` を新しく作り、1 行目を書く。
/// 番号は 1 から順に試し、すでにある名前は上書きせずに次へ進む。ディレクトリは作らない。
///
/// # Errors
///
/// ディレクトリでない・作れない・書けない・番号が尽きたとき `ContractError::DeviceUnavailable`。
/// 文字列は、呼び出しが失敗した場合はその名前とエラーの `Debug`、
/// ディレクトリでない・番号が尽きた場合は固定の文。パスは入れない。
#[doc(hidden)]
pub fn __backend_begin_trace(trace: &Trace) -> Result<Option<TraceRecording>, ContractError> {
    let dir = match trace {
        Trace::Off => return Ok(None),
        Trace::Directory(dir) => dir,
    };
    let mut out = create_file(dir)?;
    out.write_all(HEADER.as_bytes())
        .map_err(|e| unavailable("write", &e))?;
    Ok(Some(TraceRecording {
        state: Mutex::new(State { out, failed: None }),
    }))
}

fn unavailable(call: &str, error: &std::io::Error) -> ContractError {
    ContractError::DeviceUnavailable(format!("trace {call} failed: {error:?}"))
}

fn create_file(dir: &Path) -> Result<File, ContractError> {
    let metadata = std::fs::metadata(dir).map_err(|e| unavailable("metadata", &e))?;
    if !metadata.is_dir() {
        return Err(ContractError::DeviceUnavailable(
            "trace directory is not a directory".to_string(),
        ));
    }
    for n in 1..=MAX_FILES {
        let path = dir.join(format!("fandhe-silicon-trace-{n}.txt"));
        match OpenOptions::new().write(true).create_new(true).open(path) {
            Ok(file) => return Ok(file),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(unavailable("create", &e)),
        }
    }
    Err(ContractError::DeviceUnavailable(format!(
        "trace directory already holds {MAX_FILES} recordings"
    )))
}

impl TraceRecording {
    /// 操作 1 つを 1 行で書く。書けなくても操作の結果は変えない。
    ///
    /// 最初に書けなかった後は書かない（途中の行が欠けた記録を続けない）。その種類は `write_error` で読める。
    #[doc(hidden)]
    pub fn __backend_record(
        &self,
        op: &'static str,
        result: Result<(), &ContractError>,
        fields: &[(&'static str, u64)],
    ) {
        self.lock().record(op, result, fields);
    }

    /// 最初に失敗した書き込みの種類。全部書けていれば `None`。
    #[must_use]
    pub fn write_error(&self) -> Option<ErrorKind> {
        self.lock().failed
    }

    /// 毒された錠も使う。守る値は書き込み先と失敗の印だけで、行の途中の状態を持たない。
    fn lock(&self) -> MutexGuard<'_, State<File>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl<W: Write> State<W> {
    fn record(
        &mut self,
        op: &'static str,
        result: Result<(), &ContractError>,
        fields: &[(&'static str, u64)],
    ) {
        if self.failed.is_some() {
            return;
        }
        let line = format_line(op, result, fields);
        if let Err(e) = self.out.write_all(line.as_bytes()) {
            self.failed = Some(e.kind());
        }
    }
}

fn format_line(
    op: &'static str,
    result: Result<(), &ContractError>,
    fields: &[(&'static str, u64)],
) -> String {
    let outcome = match result {
        Ok(()) => "ok",
        Err(e) => error_name(e),
    };
    let mut line = format!("{op} {outcome}");
    for (name, value) in fields {
        // `String` への書き込みは失敗しない。
        let _ = write!(line, " {name}={value}");
    }
    line.push('\n');
    line
}

/// 値の名前。説明の文字列などの欄は使わない。
fn error_name(error: &ContractError) -> &'static str {
    match error {
        ContractError::InvalidCombination(_) => "InvalidCombination",
        ContractError::DeviceUnavailable(_) => "DeviceUnavailable",
        ContractError::DeviceLost { .. } => "DeviceLost",
        ContractError::DeviceMismatch => "DeviceMismatch",
        ContractError::InvalidArgument(_) => "InvalidArgument",
        ContractError::AllocationFailed { .. } => "AllocationFailed",
        ContractError::ArtifactRejected { .. } => "ArtifactRejected",
        ContractError::ValidationFailed(_) => "ValidationFailed",
        ContractError::Timeout => "Timeout",
        ContractError::Unsupported { .. } => "Unsupported",
        ContractError::CapabilityInsufficient { .. } => "CapabilityInsufficient",
        ContractError::DeviceIdentityMismatch { .. } => "DeviceIdentityMismatch",
        ContractError::UnsupportedExtensionDefault { .. } => "UnsupportedExtensionDefault",
        ContractError::BackendFailure { .. } => "BackendFailure",
        ContractError::CapacityExceeded { .. } => "CapacityExceeded",
        ContractError::PropagatedFailure { .. } => "PropagatedFailure",
        ContractError::LimitInsufficient { .. } => "LimitInsufficient",
        ContractError::PipelineCacheRejected { .. } => "PipelineCacheRejected",
    }
}

/// 書き込みが必ず失敗する記録。読み取り専用で開くので、指すファイルは変わらない。
#[cfg(all(test, feature = "test-support"))]
pub(crate) fn unwritable_recording() -> TraceRecording {
    let out = File::open(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"))
        .expect("open an existing file");
    TraceRecording {
        state: Mutex::new(State { out, failed: None }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 決めた回数だけ書けて、その後は失敗する書き込み先。
    struct Failing {
        left: usize,
        written: Vec<u8>,
        calls: usize,
    }

    impl Write for Failing {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.calls += 1;
            if self.left == 0 {
                return Err(ErrorKind::StorageFull.into());
            }
            self.left -= 1;
            self.written.extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn recording_stops_at_the_first_failed_write() {
        let mut state = State {
            out: Failing {
                left: 2,
                written: Vec::new(),
                calls: 0,
            },
            failed: None,
        };
        for n in 0..5 {
            state.record("op", Ok(()), &[("n", n)]);
        }
        assert_eq!(state.failed, Some(ErrorKind::StorageFull));
        assert_eq!(state.out.written, b"op ok n=0\nop ok n=1\n");
        assert_eq!(state.out.calls, 3);
    }

    #[test]
    fn a_line_has_the_name_the_outcome_and_the_numbers() {
        assert_eq!(format_line("submit", Ok(()), &[]), "submit ok\n");
        assert_eq!(
            format_line("upload", Ok(()), &[("dst", 3), ("bytes", u64::MAX)]),
            "upload ok dst=3 bytes=18446744073709551615\n"
        );
    }

    #[test]
    fn an_error_is_written_by_its_name_only() {
        const SECRET: &str = "secret /tmp/x\nnext";
        let errors = [
            ContractError::InvalidArgument(SECRET.into()),
            ContractError::BackendFailure {
                op: "inner",
                backend: crate::capability::BackendKind::Metal,
                detail: SECRET.into(),
            },
            ContractError::ArtifactRejected {
                kind: "k",
                reason: SECRET.into(),
            },
        ];
        let lines: Vec<_> = errors
            .iter()
            .map(|e| format_line("op", Err(e), &[]))
            .collect();
        assert_eq!(
            lines,
            [
                "op InvalidArgument\n",
                "op BackendFailure\n",
                "op ArtifactRejected\n"
            ]
        );
    }
}
