//! 外部のコマンドを、時間と出力の上限つきで起動して標準出力を集める部品（TASK-2950・Issue #8400 のポインタ）。
//!
//! `gpu` module が probe と機種の確認の起動に使う。`unsafe` も新しい依存も使わない。
//! 子は独立したプロセスグループで起動し、標準出力の読み取りは別スレッドで行って `recv_timeout` で待つ。
//! 時間切れ・出力の上限超過・終了コードが 0 でないときは失敗にする。時間切れと上限超過では、
//! グループへ `TERM` を送り、猶予のあと `KILL` を送り、直下の子を `wait` する（孫が残らない）。
//! 読み取りスレッドは `join` しない（孫が標準出力を持ち続けても詰まらない）。
//! 失敗は値を含まない固定の種類 [`RunFailure`] だけで、出力の中身・パスは外へ出さない。

use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

/// `TERM` を送ってから `KILL` を送るまでの猶予。
pub const TERM_GRACE: Duration = Duration::from_secs(1);

/// 待ちの 1 回の最長。残り時間がこれより短ければ残り時間だけ待つ。
const POLL_STEP: Duration = Duration::from_millis(5);

/// 起動・待ち・読み取りの失敗（値を含まない）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunFailure;

/// 終了を受け入れるか。成功の終了で、かつ期限の内（期限ちょうどを含む）のときだけ真。
pub fn accept_exit(success: bool, now: Instant, deadline: Instant) -> bool {
    success && now <= deadline
}

/// 待ちの 1 回の前に、期限を過ぎていて子を止める段へ進むべきか。
///
/// 真なら `try_wait` を呼ばずに（子を回収せずに）[`terminate`] へ進む。回収の後にグループへ送る経路を作らないため、
/// 期限の確認は必ず `try_wait` の前に行う。
pub fn must_terminate_before_poll(now: Instant, deadline: Instant) -> bool {
    now >= deadline
}

/// `/bin/kill -s <signal> -- -<pgid>` でグループへシグナルを送る。起動できない・失敗したときは `false`。
fn signal_group(signal: &str, pgid: u32) -> bool {
    Command::new("/bin/kill")
        .args(["-s", signal, "--"])
        .arg(format!("-{pgid}"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// 子のグループを止め、直下の子を回収する。
///
/// `TERM` を送って `grace` 待ち、`KILL` を送り、直下の子を `wait` する。グループへの送信が失敗したとき
/// （`/bin/kill` が無い・グループが既に無い）は、直下の子を直に `kill` して回収する。
/// 呼ぶのは失敗の経路だけで、結果は呼び手が失敗として返す。
fn terminate(child: &mut Child, grace: Duration) {
    let pgid = child.id();
    if signal_group("TERM", pgid) {
        thread::sleep(grace);
    }
    if !signal_group("KILL", pgid) {
        let _ = child.kill();
    }
    let _ = child.wait();
}

/// `program args...` を独立したプロセスグループで起動し、標準出力を返す。
///
/// 起動から終了までが `timeout` の中に収まり、標準出力が `max_bytes` 以下で、終了コードが 0 のときだけ `Ok`。
/// 標準入力・標準エラーは捨てる。時間切れ・上限超過では [`terminate`] で止める。
/// 終了を見た時点で期限を過ぎていれば、成功でも失敗にする。
pub fn run_bounded(
    program: &Path,
    args: &[&str],
    timeout: Duration,
    grace: Duration,
    max_bytes: usize,
) -> Result<Vec<u8>, RunFailure> {
    let deadline = Instant::now().checked_add(timeout).ok_or(RunFailure)?;
    let limit = u64::try_from(max_bytes)
        .ok()
        .and_then(|n| n.checked_add(1))
        .ok_or(RunFailure)?;
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command.spawn().map_err(|_| RunFailure)?;
    let Some(stdout) = child.stdout.take() else {
        terminate(&mut child, grace);
        return Err(RunFailure);
    };
    let (tx, rx) = mpsc::channel();
    let spawned = thread::Builder::new().spawn(move || {
        let mut bytes = Vec::new();
        let read = stdout.take(limit).read_to_end(&mut bytes);
        // 受け手が時間切れで去っていたら送れないが、捨ててよい。
        let _ = tx.send(read.map(|_| bytes));
    });
    if spawned.is_err() {
        terminate(&mut child, grace);
        return Err(RunFailure);
    }
    let bytes = match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        Ok(Ok(bytes)) if bytes.len() <= max_bytes => bytes,
        _ => {
            terminate(&mut child, grace);
            return Err(RunFailure);
        }
    };
    loop {
        let now = Instant::now();
        if must_terminate_before_poll(now, deadline) {
            terminate(&mut child, grace);
            return Err(RunFailure);
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                return if accept_exit(status.success(), Instant::now(), deadline) {
                    Ok(bytes)
                } else {
                    Err(RunFailure)
                };
            }
            Ok(None) => thread::sleep(POLL_STEP.min(deadline.saturating_duration_since(now))),
            // 状態を読めない子は回収済みで pid が再利用されているおそれがあるので、シグナルを送らない。
            Err(_) => return Err(RunFailure),
        }
    }
}
