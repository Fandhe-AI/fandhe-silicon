//! `scripts/metal-session.sh probe` を起動して標準出力を受け取る部品（TASK-2962 のポインタ）。
//!
//! [`crate::run`] が、腕ごとの測定の直前・直後に呼ぶ。受け取ったバイト列は呼び手が
//! `measure_perf::probe::env_snapshot_from_probe` に渡して環境の断面にする。
//! 起動は固定の `/bin/sh` の包みで行い、スクリプトのパスと引数は位置パラメータ `"$@"` で渡す（シェルの文字列に連結しない）。
//! 標準入力・標準エラーは捨て、標準出力は [`PROBE_MAX_BYTES`] までしか読まない。
//! 終了コードが 0 でない・出力が上限を超える・時間切れ・起動できない・読めないときは [`ArmError::Probe`]。
//! 失敗の文言は固定の英語で、probe の中身・パスを含まない。

use crate::ArmError;
use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

/// probe の標準出力を読む上限（バイト）。超えたら失敗にする。
pub const PROBE_MAX_BYTES: usize = 64 * 1024;

/// probe を待つ時間の上限。超えたら子を止めて失敗にする。
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(60);

/// 終了を待つ間隔。
const POLL_STEP: Duration = Duration::from_millis(10);

/// 固定の包み。`$0` が本来のスクリプト、`$@` が引数（位置パラメータで渡し、文字列に連結しない）。
const WRAPPER: &str = r#"exec "$0" "$@""#;

/// `script probe` を起動し、標準出力のバイト列を返す。時間の上限は [`PROBE_TIMEOUT`]。
///
/// 相対パスは絶対パスにしてから起動する（`PATH` を探させない）。
pub fn run_probe(script: &Path) -> Result<Vec<u8>, ArmError> {
    run_probe_within(script, PROBE_TIMEOUT)
}

/// [`run_probe`] の本体。起動から終了までを `timeout` の中で待つ（試験が短くするために公開する）。
pub fn run_probe_within(script: &Path, timeout: Duration) -> Result<Vec<u8>, ArmError> {
    let path = std::path::absolute(script).map_err(|_| ArmError::Probe)?;
    let deadline = Instant::now().checked_add(timeout).ok_or(ArmError::Probe)?;
    let limit = u64::try_from(PROBE_MAX_BYTES)
        .ok()
        .and_then(|n| n.checked_add(1))
        .ok_or(ArmError::Probe)?;
    let mut child = Command::new("/bin/sh")
        .args(["-c", WRAPPER])
        .arg(&path)
        .arg("probe")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| ArmError::Probe)?;
    let Some(stdout) = child.stdout.take() else {
        stop(&mut child);
        return Err(ArmError::Probe);
    };
    let (tx, rx) = mpsc::channel();
    let spawned = thread::Builder::new().spawn(move || {
        let mut bytes = Vec::new();
        let read = stdout.take(limit).read_to_end(&mut bytes);
        // 受け手が時間切れで去っていたら送れないが、捨ててよい。
        let _ = tx.send(read.map(|_| bytes));
    });
    if spawned.is_err() {
        stop(&mut child);
        return Err(ArmError::Probe);
    }
    // 出力の終わり（EOF）または上限の超えを待つ。
    let remaining = deadline.saturating_duration_since(Instant::now());
    let bytes = match rx.recv_timeout(remaining) {
        Ok(Ok(bytes)) if bytes.len() <= PROBE_MAX_BYTES => bytes,
        _ => {
            stop(&mut child);
            return Err(ArmError::Probe);
        }
    };
    // 出力が閉じた後、期限までに終了コード 0 で終わることを確かめる。
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(bytes),
            Ok(Some(_)) | Err(_) => return Err(ArmError::Probe),
            Ok(None) if Instant::now() >= deadline => {
                stop(&mut child);
                return Err(ArmError::Probe);
            }
            Ok(None) => thread::sleep(POLL_STEP),
        }
    }
}

/// 子を止めて回収する（失敗は無視する。呼び手はすでに失敗を返す）。
fn stop(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}
