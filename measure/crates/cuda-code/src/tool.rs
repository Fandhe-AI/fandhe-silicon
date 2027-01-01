//! `nvdisasm` の起動。`record` の副命令が 1 回だけ呼び、標準出力を返す。
//!
//! shell を通さず、環境変数を渡さずに起動する。時間と出力の大きさに上限を置き、
//! 終了コードが 0 でないときと、標準エラーに何か出たときは、標準出力を使わない。
//! 失敗の文に道具の出力は入れない。起動は unix だけで行う。

use std::path::Path;
use std::time::Duration;

use crate::error::ToolError;

/// 起動してから打ち切るまでの時間。
pub const TIMEOUT: Duration = Duration::from_secs(60);

/// `tool` で `cubin` を逆アセンブルした JSON を返す。どちらのパスも呼び手が絶対パスにする。
pub fn disassemble(tool: &Path, cubin: &Path, annotations: bool) -> Result<Vec<u8>, ToolError> {
    disassemble_within(tool, cubin, annotations, TIMEOUT)
}

#[cfg(unix)]
fn disassemble_within(
    tool: &Path,
    cubin: &Path,
    annotations: bool,
    timeout: Duration,
) -> Result<Vec<u8>, ToolError> {
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    use measure_detect::supervise::{D1Error, Ended, supervise};
    use measure_perf::jsonread;

    use crate::record::nvdisasm_options;

    let metadata = std::fs::metadata(tool)
        .ok()
        .filter(std::fs::Metadata::is_file)
        .ok_or(ToolError::Tool("not found"))?;
    if metadata.permissions().mode() & 0o111 == 0 {
        return Err(ToolError::Tool("not executable"));
    }
    let mut command = Command::new(tool);
    command
        .env_clear()
        .args(nvdisasm_options(annotations))
        .arg(cubin);
    let captured = supervise(command, timeout, jsonread::MAX_BYTES).map_err(|e| match e {
        D1Error::Spawn => ToolError::Tool("cannot start"),
        _ => ToolError::Tool("failed"),
    })?;
    match captured.ended {
        Ended::Exited(0) => {}
        Ended::TimedOut => return Err(ToolError::Tool("timed out")),
        Ended::Exited(_) | Ended::Signaled(_) => return Err(ToolError::Tool("failed")),
    }
    if captured.truncated {
        return Err(ToolError::Tool("output too large"));
    }
    if !captured.stderr.is_empty() {
        return Err(ToolError::Tool("wrote to standard error"));
    }
    Ok(captured.stdout)
}

#[cfg(not(unix))]
fn disassemble_within(
    _tool: &Path,
    _cubin: &Path,
    _annotations: bool,
    _timeout: Duration,
) -> Result<Vec<u8>, ToolError> {
    Err(ToolError::Tool("unsupported platform"))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// 60 秒を待たずに打ち切りを確かめるため、時間を受ける関数を直接呼ぶ。
    #[test]
    fn a_tool_that_does_not_return_is_stopped() {
        let work = crate::work::WorkDir::new("cuda-code-timeout");
        let cubin = work.path().join("x.cubin");
        std::fs::write(work.path().join("x.cubin.sleep"), "30").unwrap();
        let fake = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fake/nvdisasm");
        let started = std::time::Instant::now();
        let result = disassemble_within(&fake, &cubin, false, Duration::from_millis(500));
        assert_eq!(result, Err(ToolError::Tool("timed out")));
        assert!(started.elapsed() < Duration::from_secs(20));
    }
}
