//! 子プロセスを起動し、終わり方を区別して返し、標準出力・標準エラーを上限つきで取り込む部品。
//!
//! Unix だけで使える。
//!
//! spec との対応: `docs/spec/05-tasks.md` の TASK-1090（ポインタのみ）。

use std::fmt;
use std::io::Read;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use crate::DetectError;

/// 打ち切りの既定の秒数。
pub const D1_TIMEOUT_SECS: u64 = 300;

/// 標準出力・標準エラーそれぞれの取り込みの上限（バイト）。
pub const MAX_CAPTURE_BYTES: usize = 16 * 1024 * 1024;

const POLL_INTERVAL: Duration = Duration::from_millis(10);
const REAP_GRACE: Duration = Duration::from_secs(5);
/// 子を回収した後、出力のスレッドの終わりを待つ時間の上限。
const DRAIN_GRACE: Duration = Duration::from_secs(2);

/// 子プロセスの終わり方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// 終了コードを返して終わった。
    Exited(i32),
    /// signal で終わった（signal の番号）。
    Signaled(i32),
    /// 打ち切りの時間を過ぎて止められた。
    TimedOut,
}

/// 終わり方と取り込んだ出力。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Captured {
    /// 終わり方。
    pub ended: Ended,
    /// 標準出力（上限まで）。
    pub stdout: Vec<u8>,
    /// 標準エラー（上限まで）。
    pub stderr: Vec<u8>,
    /// どちらかの出力で上限を超えた分を捨てたとき真。
    pub truncated: bool,
}

/// 実行器の失敗。`Display` は固定の英語で、入力の値・パス・出力を含まない。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum D1Error {
    /// 子プロセスを起動できなかった。
    Spawn,
    /// 子プロセスの終了を待てなかった。
    Wait,
    /// 打ち切りの期限を計算できなかった。
    InvalidTimeout,
    /// 取り込んだ出力が上限を超えた。
    OutputLimit,
    /// 出力の読み取りに失敗した、または読み切れなかった。
    OutputRead,
    /// 原型の run が完走しなかった。
    BaselineNotCompleted,
    /// 試験の出力を取り込めない引数・環境変数が付いていた。
    UnsupportedTestOutput,
    /// 作業ツリーごとの出力先を壊す引数（`--target-dir`・target-dir を設定する `--config`）が付いていた。
    UnsupportedTargetDir,
    /// ビルドが時間切れになった。
    BuildTimedOut,
    /// ビルドが異常終了した。
    BuildAbnormal,
    /// 数える側の失敗。
    Detect(DetectError),
}

impl fmt::Display for D1Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Spawn => f.write_str("failed to start the process"),
            Self::Wait => f.write_str("failed to wait for the process"),
            Self::InvalidTimeout => f.write_str("timeout is too large"),
            Self::OutputLimit => f.write_str("captured output exceeded the limit"),
            Self::OutputRead => f.write_str("failed to read the process output"),
            Self::BaselineNotCompleted => f.write_str("baseline run did not complete"),
            Self::UnsupportedTestOutput => f.write_str("unsupported test output option"),
            Self::UnsupportedTargetDir => f.write_str("unsupported target directory option"),
            Self::BuildTimedOut => f.write_str("build timed out"),
            Self::BuildAbnormal => f.write_str("build ended abnormally"),
            Self::Detect(e) => write!(f, "detect error: {e}"),
        }
    }
}

impl std::error::Error for D1Error {}

impl From<DetectError> for D1Error {
    fn from(e: DetectError) -> Self {
        Self::Detect(e)
    }
}

/// 出力を読むスレッドと共有する取り込み先。
#[derive(Default)]
struct Sink {
    buf: Vec<u8>,
    truncated: bool,
    failed: bool,
}

type SharedSink = Arc<Mutex<Sink>>;

fn lock(sink: &SharedSink) -> std::sync::MutexGuard<'_, Sink> {
    sink.lock().unwrap_or_else(|e| e.into_inner())
}

/// パイプを EOF まで読み、`max` バイトまでを取り込み先へ足す。超えた分は読み捨てて読み続ける（子を塞がない）。
/// 終わったら `done` へ知らせる。
fn spawn_reader<R: Read + Send + 'static>(
    mut r: R,
    max: usize,
    sink: SharedSink,
    done: mpsc::Sender<()>,
) -> Result<(), D1Error> {
    thread::Builder::new()
        .spawn(move || {
            let mut chunk = [0u8; 64 * 1024];
            loop {
                match r.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(n) => {
                        let mut g = lock(&sink);
                        let room = max.saturating_sub(g.buf.len());
                        let take = n.min(room);
                        g.buf.extend_from_slice(&chunk[..take]);
                        if take < n {
                            g.truncated = true;
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(_) => {
                        lock(&sink).failed = true;
                        break;
                    }
                }
            }
            let _ = done.send(());
        })
        .map(|_| ())
        .map_err(|_| D1Error::Spawn)
}

/// プロセスグループ全体に KILL を送る。成功したとき真。
fn kill_group(pgid: u32) -> bool {
    Command::new("/bin/kill")
        .args(["-s", "KILL", "--"])
        .arg(format!("-{pgid}"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// 子を止めて回収する。回収できなければ切り離したスレッドに任せて偽を返す。
fn stop_and_reap(child: &mut Child, pgid: u32) -> bool {
    if !kill_group(pgid) {
        let _ = child.kill();
    }
    let deadline = Instant::now().checked_add(REAP_GRACE);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return true,
            Ok(None) => {}
            Err(_) => return false,
        }
        match deadline {
            Some(d) if Instant::now() < d => thread::sleep(POLL_INTERVAL),
            _ => return false,
        }
    }
}

/// 回収を諦めた子を、切り離したスレッドで待たせる。
fn detach_wait(mut child: Child) {
    let _ = thread::Builder::new().spawn(move || {
        let _ = child.wait();
    });
}

/// 試験の出力を取り込めなくする引数。
const CAPTURE_ARGS: [&str; 3] = ["--show-output", "--nocapture", "--no-capture"];

/// 試験の出力を取り込めなくする環境変数。
const CAPTURE_ENV: &str = "RUST_TEST_NOCAPTURE";

/// 試験の run の前に、出力の読み取りが前提とする形を壊す設定が無いか確かめる。
/// - 引数に `--show-output`・`--nocapture`・`--no-capture` があるか、環境変数 `RUST_TEST_NOCAPTURE` が子へ明示に設定されているとき `UnsupportedTestOutput`。親から継承する分は `supervise_tests` が除去する。
/// - 試験の本文が標準出力へ集計行と同じ形の行を出す設定を、実行の前に断つ（`docs/detection-d1.md`）。
pub fn check_test_command(cmd: &Command) -> Result<(), D1Error> {
    if cmd
        .get_args()
        .any(|a| CAPTURE_ARGS.iter().any(|c| a == std::ffi::OsStr::new(c)))
    {
        return Err(D1Error::UnsupportedTestOutput);
    }
    let set = cmd.get_envs().any(|(k, v)| k == CAPTURE_ENV && v.is_some());
    if set {
        return Err(D1Error::UnsupportedTestOutput);
    }
    Ok(())
}

/// 試験の run を `check_test_command` で確かめてから `supervise` で流す。
/// 親から継承する `RUST_TEST_NOCAPTURE` は子の環境から除く。
pub fn supervise_tests(
    mut cmd: Command,
    timeout: Duration,
    max_capture: usize,
) -> Result<Captured, D1Error> {
    check_test_command(&cmd)?;
    cmd.env_remove(CAPTURE_ENV);
    supervise(cmd, timeout, max_capture)
}

/// 子プロセスを新しいプロセスグループで起動し、終わり方と出力を返す。
/// - 標準入力は閉じ、標準出力・標準エラーはパイプで取る。それぞれ別のスレッドで読み、最大 `max_capture` バイトまで取り込む。上限を超えた分は読み捨てて読み続け（子を塞がない）、`truncated` を真にする。
/// - 直接の子が終わったときも、残ったプロセスグループ全体（孫）を止める。
/// - `timeout` を過ぎたらプロセスグループ全体（孫を含む）を止めて回収し、`Ended::TimedOut` を返す。
/// - 子を回収した後、出力のスレッドの終わりを有界の時間だけ待つ。プロセスグループを離れた孫がパイプを握り続けても戻り、そのときはそれまでに取り込んだ分を返す。
/// - 終了は終了コードがあれば `Exited`、無ければ signal 番号の `Signaled`。
/// - 起動・待ち・出力の読み取りの失敗は `Err`（MAINT-6）。
pub fn supervise(
    mut cmd: Command,
    timeout: Duration,
    max_capture: usize,
) -> Result<Captured, D1Error> {
    let deadline = Instant::now()
        .checked_add(timeout)
        .ok_or(D1Error::InvalidTimeout)?;
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    let mut child = cmd.spawn().map_err(|_| D1Error::Spawn)?;
    drop(cmd);
    let pgid = child.id();
    let out_sink = SharedSink::default();
    let err_sink = SharedSink::default();
    let (tx, rx) = mpsc::channel();
    let started = child
        .stdout
        .take()
        .zip(child.stderr.take())
        .ok_or(D1Error::Spawn)
        .and_then(|(o, e)| {
            spawn_reader(o, max_capture, Arc::clone(&out_sink), tx.clone())?;
            spawn_reader(e, max_capture, Arc::clone(&err_sink), tx.clone())
        });
    drop(tx);
    if let Err(e) = started {
        if !stop_and_reap(&mut child, pgid) {
            detach_wait(child);
        }
        return Err(e);
    }
    let ended = loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                // 直接の子が終わっても、残った孫が書き続けないようグループを止める。
                let _ = kill_group(pgid);
                if let Some(c) = status.code() {
                    break Ended::Exited(c);
                }
                if let Some(s) = status.signal() {
                    break Ended::Signaled(s);
                }
                return Err(D1Error::Wait);
            }
            Ok(None) => {}
            Err(_) => {
                if !stop_and_reap(&mut child, pgid) {
                    detach_wait(child);
                }
                return Err(D1Error::Wait);
            }
        }
        let now = Instant::now();
        if now >= deadline {
            if !stop_and_reap(&mut child, pgid) {
                detach_wait(child);
                return Err(D1Error::Wait);
            }
            break Ended::TimedOut;
        }
        thread::sleep(POLL_INTERVAL.min(deadline - now));
    };

    // 出力のスレッドの終わりを有界の時間だけ待つ。グループを離れた孫がパイプを握っていても戻る。
    let drain_end = Instant::now().checked_add(DRAIN_GRACE);
    for _ in 0..2 {
        let left = drain_end.map_or(Duration::ZERO, |d| {
            d.saturating_duration_since(Instant::now())
        });
        if rx.recv_timeout(left).is_err() {
            break;
        }
    }
    let (o, e) = (lock(&out_sink), lock(&err_sink));
    if o.failed || e.failed {
        return Err(D1Error::OutputRead);
    }
    Ok(Captured {
        ended,
        stdout: o.buf.clone(),
        stderr: e.buf.clone(),
        truncated: o.truncated || e.truncated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMIT: Duration = Duration::from_secs(10);

    fn sh(script: &str) -> Command {
        let mut c = Command::new("/bin/sh");
        c.args(["-c", script]);
        c
    }

    fn run(script: &str, timeout: Duration) -> Captured {
        supervise(sh(script), timeout, 1024 * 1024).expect("supervise")
    }

    #[test]
    fn exit_zero() {
        assert_eq!(run("exit 0", LIMIT).ended, Ended::Exited(0));
    }

    #[test]
    fn exit_three() {
        assert_eq!(run("exit 3", LIMIT).ended, Ended::Exited(3));
    }

    #[test]
    fn signal_abort() {
        assert_eq!(run("kill -ABRT $$", LIMIT).ended, Ended::Signaled(6));
    }

    #[test]
    fn timeout_kills_child() {
        let t = Duration::from_secs(1);
        let start = Instant::now();
        let r = run("sleep 60", t);
        let el = start.elapsed();
        assert_eq!(r.ended, Ended::TimedOut);
        assert!(el >= t && el < t + Duration::from_secs(10));
    }

    #[test]
    fn timeout_kills_grandchild() {
        let t = Duration::from_secs(1);
        let start = Instant::now();
        let r = run("echo $$; sleep 60 & wait", t);
        assert_eq!(r.ended, Ended::TimedOut);
        assert!(start.elapsed() < t + Duration::from_secs(10));
        let text = String::from_utf8_lossy(&r.stdout).into_owned();
        let pgid: u32 = text.lines().next().unwrap().trim().parse().unwrap();
        let alive = || {
            Command::new("/bin/kill")
                .args(["-s", "0", "--"])
                .arg(format!("-{pgid}"))
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
        };
        let until = Instant::now() + Duration::from_secs(10);
        while alive() && Instant::now() < until {
            thread::sleep(Duration::from_millis(50));
        }
        assert!(!alive());
    }

    #[test]
    fn grandchild_holding_pipe_does_not_hang() {
        let start = Instant::now();
        let r = run("sleep 60 & exit 0", LIMIT);
        assert_eq!(r.ended, Ended::Exited(0));
        assert!(start.elapsed() < Duration::from_secs(20));
    }

    #[test]
    fn output_over_limit_is_truncated() {
        let max = 1024 * 1024;
        let r = supervise(sh("head -c 3000000 /dev/zero"), LIMIT, max).unwrap();
        assert_eq!(r.ended, Ended::Exited(0));
        assert!(r.truncated);
        assert_eq!(r.stdout.len(), max);
    }

    #[test]
    fn flooding_output_is_truncated_and_does_not_block() {
        let r = supervise(sh("yes"), Duration::from_secs(1), 1024).unwrap();
        assert_eq!(r.ended, Ended::TimedOut);
        assert!(r.truncated);
        assert_eq!(r.stdout.len(), 1024);
    }

    #[test]
    fn fast_exit_over_limit_is_truncated() {
        let r = supervise(sh("head -c 200000 /dev/zero"), LIMIT, 1024).unwrap();
        assert_eq!(r.ended, Ended::Exited(0));
        assert!(r.truncated);
        assert_eq!(r.stdout.len(), 1024);
    }

    #[test]
    fn detached_grandchild_holding_pipe_returns() {
        let has_setsid = Command::new("/bin/sh")
            .args(["-c", "command -v setsid >/dev/null"])
            .status()
            .is_ok_and(|s| s.success());
        if !has_setsid {
            return;
        }
        let start = Instant::now();
        let r = run("echo before; setsid sleep 5 & exit 0", LIMIT);
        assert_eq!(r.ended, Ended::Exited(0));
        assert_eq!(r.stdout, b"before\n");
        assert!(start.elapsed() < DRAIN_GRACE + Duration::from_secs(4));
    }

    #[test]
    fn stdout_and_stderr_are_separate() {
        let r = run("printf out; printf err >&2", LIMIT);
        assert_eq!(r.stdout, b"out");
        assert_eq!(r.stderr, b"err");
        assert!(!r.truncated);
    }

    #[test]
    fn capture_options_are_rejected_before_spawn() {
        for a in ["--show-output", "--nocapture", "--no-capture"] {
            let mut c = Command::new("/nonexistent/prog");
            c.args(["test", "--", a]);
            assert_eq!(check_test_command(&c), Err(D1Error::UnsupportedTestOutput));
            assert_eq!(
                supervise_tests(c, LIMIT, 1024).err(),
                Some(D1Error::UnsupportedTestOutput)
            );
        }
        let mut c = Command::new("/bin/sh");
        c.env(CAPTURE_ENV, "1");
        assert_eq!(check_test_command(&c), Err(D1Error::UnsupportedTestOutput));
        let mut cleared = Command::new("/bin/sh");
        cleared.env_clear();
        assert_eq!(check_test_command(&cleared), Ok(()));
        let mut ok = Command::new("/bin/sh");
        ok.args(["test", "--", "--test-threads=1"])
            .env_remove(CAPTURE_ENV);
        assert_eq!(check_test_command(&ok), Ok(()));
    }

    #[test]
    fn spawn_failure() {
        let path = "/nonexistent/secret-program-path";
        let e = supervise(Command::new(path), LIMIT, 1024).unwrap_err();
        assert_eq!(e, D1Error::Spawn);
        assert!(!e.to_string().contains("secret-program-path"));
    }

    #[test]
    fn huge_timeout_is_invalid() {
        let r = supervise(sh("exit 0"), Duration::MAX, 1024);
        assert_eq!(r.err(), Some(D1Error::InvalidTimeout));
    }

    #[test]
    fn default_timeout_constant() {
        assert_eq!(D1_TIMEOUT_SECS, 300);
    }

    #[test]
    fn display_is_fixed_english() {
        let cases = [
            (D1Error::Spawn, "failed to start the process"),
            (D1Error::Wait, "failed to wait for the process"),
            (D1Error::InvalidTimeout, "timeout is too large"),
            (D1Error::OutputLimit, "captured output exceeded the limit"),
            (D1Error::OutputRead, "failed to read the process output"),
            (
                D1Error::BaselineNotCompleted,
                "baseline run did not complete",
            ),
            (
                D1Error::UnsupportedTestOutput,
                "unsupported test output option",
            ),
            (D1Error::BuildTimedOut, "build timed out"),
            (D1Error::BuildAbnormal, "build ended abnormally"),
            (
                D1Error::from(DetectError::Overflow),
                "detect error: arithmetic overflow",
            ),
        ];
        for (e, s) in cases {
            assert_eq!(e.to_string(), s);
        }
    }
}
