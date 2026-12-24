//! 子のプロセスを、許した環境変数だけで起動して時間の上限で止める部品。spec TASK-1065 のポインタ。
//!
//! 起動はシェルを介さず、絶対パスの実行ファイルに引数を配列で渡す。止めるのは起動した子だけで、
//! 子が起こした孫は止めない。終わり方と渡す環境変数の表は `docs/gemm-perf.md`。

use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Read, Seek};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use fandhe_silicon_core::parity::gemm_gate::DEBUG_LAYER_ENV;
use measure_perf::evidence::EnvSnapshot;
use measure_perf::probe::env_snapshot_from_probe;
use measure_perf::record::UtcTime;

use crate::error::ToolError;

/// 親から子へ値を引き継ぐ環境変数の名前。
pub const PASSED_ENV: [&str; 4] = ["PATH", "HOME", "TMPDIR", "DEVELOPER_DIR"];

/// 終了を待つ間隔。
const POLL_STEP: Duration = Duration::from_millis(10);
/// probe の標準出力を読む上限（バイト）。
const PROBE_MAX_BYTES: u64 = 64 * 1024;
/// probe の出力のファイルの通し番号の上限。
const PROBE_FILE_LIMIT: u32 = 100_000;

const BAD_PROGRAM: ToolError = ToolError::Launch("the program path is not absolute");
const BAD_ENV: ToolError = ToolError::Launch("the environment has a rejected name");
const BAD_CLOCK: ToolError = ToolError::Launch("cannot read the clock");
const NOT_STARTED: ToolError = ToolError::Launch("cannot start the child");
const NOT_WAITED: ToolError = ToolError::Launch("cannot wait for the child");
const PROBE_FAILED: ToolError = ToolError::Session("the probe failed");
const PROBE_FILE: ToolError = ToolError::Io("cannot create a probe output file");

/// 起動する子の指定。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChildSpec {
    /// 実行ファイルの絶対パス。
    pub program: PathBuf,
    /// 引数（プログラム名を除く）。
    pub args: Vec<OsString>,
    /// 子の環境の全部。ここに無い変数は渡らない。
    pub env: Vec<(&'static str, OsString)>,
}

/// 子の終わり方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChildEnd {
    /// 終了コード 0。
    Success,
    /// 0 以外の終了コード、またはシグナル。
    Failure,
    /// 上限を過ぎたので止めた。
    TimedOut,
}

/// 起動した子 1 つの結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChildRun {
    /// 終わり方。
    pub end: ChildEnd,
    /// 起動の直前から終了の確認までの時間（ns）。
    pub wall_ns: u64,
    /// 起動の直前の時刻。
    pub started_utc: UtcTime,
    /// 終了の確認の後の時刻。
    pub ended_utc: UtcTime,
}

/// 子の環境を組む。[`PASSED_ENV`] のうち `lookup` が返すもの、`MTL_DEBUG_LAYER=0`、`own` の順。
///
/// `own` の検査はしない。名前の検査は [`run_child`] が起動の前に行う。
pub fn child_env(
    lookup: impl Fn(&str) -> Option<OsString>,
    own: &[(&'static str, OsString)],
) -> Vec<(&'static str, OsString)> {
    let mut env: Vec<(&'static str, OsString)> = PASSED_ENV
        .iter()
        .filter_map(|&name| lookup(name).map(|value| (name, value)))
        .collect();
    env.push((DEBUG_LAYER_ENV, OsString::from("0")));
    env.extend_from_slice(own);
    env
}

/// 同じ名が 2 回無く、`MTL` で始まる名は値が `0` の `MTL_DEBUG_LAYER` だけか。
fn env_is_allowed(env: &[(&'static str, OsString)]) -> bool {
    env.iter().enumerate().all(|(i, (name, value))| {
        let unique = env.iter().skip(i + 1).all(|(other, _)| other != name);
        let layer = !name.starts_with("MTL") || (*name == DEBUG_LAYER_ENV && value == "0");
        unique && layer
    })
}

fn utc_now() -> Result<UtcTime, ToolError> {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| BAD_CLOCK)?
        .as_secs();
    UtcTime::from_unix_secs(secs).map_err(|_| BAD_CLOCK)
}

/// 子を止めて回収する。失敗は呼び出し側の結果を変えないので捨てる。
fn stop(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// 上限まで待つ。`Ok` でも `Err` でも、子は回収してから返る。
fn wait_within(child: &mut Child, clock: Instant, limit: Duration) -> Result<ChildEnd, ToolError> {
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(ChildEnd::Success),
            Ok(Some(_)) => return Ok(ChildEnd::Failure),
            Ok(None) => {}
            Err(_) => {
                stop(child);
                return Err(NOT_WAITED);
            }
        }
        let elapsed = clock.elapsed();
        if elapsed >= limit {
            stop(child);
            return Ok(ChildEnd::TimedOut);
        }
        thread::sleep(POLL_STEP.min(limit.saturating_sub(elapsed)));
    }
}

/// 子を起動して終わりを待つ。`limit` を過ぎたら止める。
///
/// 標準入力は空で、標準出力と標準エラーは渡したファイルへ書かせる。
/// `program` が絶対パスでない、`env` に同じ名が 2 回ある、または `MTL` で始まる名が
/// 値 `0` の `MTL_DEBUG_LAYER` 以外にあれば、起動せずに [`ToolError::Launch`]。
pub fn run_child(
    spec: &ChildSpec,
    limit: Duration,
    stdout: File,
    stderr: File,
) -> Result<ChildRun, ToolError> {
    if !spec.program.is_absolute() {
        return Err(BAD_PROGRAM);
    }
    if !env_is_allowed(&spec.env) {
        return Err(BAD_ENV);
    }
    let mut command = Command::new(&spec.program);
    command
        .args(&spec.args)
        .env_clear()
        .envs(spec.env.iter().map(|(name, value)| (name, value)))
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(stderr);
    let started_utc = utc_now()?;
    let clock = Instant::now();
    let mut child = command.spawn().map_err(|_| NOT_STARTED)?;
    let end = wait_within(&mut child, clock, limit)?;
    let wall_ns = u64::try_from(clock.elapsed().as_nanos()).map_err(|_| BAD_CLOCK)?;
    Ok(ChildRun {
        end,
        wall_ns,
        started_utc,
        ended_utc: utc_now()?,
    })
}

/// `work` の下に、空いている通し番号の名前で読み書きできる新しいファイルを作る。
fn create_numbered(work: &Path, suffix: &str) -> Result<File, ToolError> {
    for n in 0..PROBE_FILE_LIMIT {
        let path = work.join(format!("probe-{n}.{suffix}"));
        match OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(path)
        {
            Ok(file) => return Ok(file),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(_) => return Err(PROBE_FILE),
        }
    }
    Err(PROBE_FILE)
}

/// `script probe` を起動し、標準出力の JSON を環境の断面にする。
///
/// 標準出力と標準エラーは `work` の下の新しいファイルに受ける。起動の失敗・0 以外の終了・
/// 上限・64 KiB を超える出力・読めない出力・断面にできない出力は [`ToolError::Session`]。
/// ファイルを作れないときは [`ToolError::Io`]。
pub fn read_probe(script: &Path, limit: Duration, work: &Path) -> Result<EnvSnapshot, ToolError> {
    let mut stdout = create_numbered(work, "stdout")?;
    let stderr = create_numbered(work, "stderr")?;
    let spec = ChildSpec {
        program: script.to_path_buf(),
        args: vec![OsString::from("probe")],
        env: child_env(|name| std::env::var_os(name), &[]),
    };
    let child_stdout = stdout.try_clone().map_err(|_| PROBE_FILE)?;
    let run = run_child(&spec, limit, child_stdout, stderr).map_err(|_| PROBE_FAILED)?;
    if run.end != ChildEnd::Success {
        return Err(PROBE_FAILED);
    }
    // 子と位置を共有するので、先頭へ戻してから読む。
    stdout.rewind().map_err(|_| PROBE_FAILED)?;
    let mut bytes = Vec::new();
    let read = stdout
        .take(PROBE_MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| PROBE_FAILED)?;
    if u64::try_from(read).map_or(true, |n| n > PROBE_MAX_BYTES) {
        return Err(PROBE_FAILED);
    }
    env_snapshot_from_probe(&bytes).map_err(|_| PROBE_FAILED)
}
