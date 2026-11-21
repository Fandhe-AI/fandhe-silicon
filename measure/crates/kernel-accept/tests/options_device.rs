//! 一覧の全入口を、数学モードと関数の精度を付けた入力でパイプラインにできるかを確かめる試験（TASK-486 のポインタ）。
//!
//! Metal の device に触るので `#[ignore]` を付ける。
//! 一覧とディレクトリは環境変数で受け、一覧の 1 行ごとに子プロセス `accept-kernel-with-options` を起動する（1 プロセス 1 device）。
//! 子プロセスは 1 行ごとに `ROW_LIMIT` まで待ち、超えたら止めて `timeout` として数える（待ちは上限を持つ）。
//! 判定は試験の枠で行い、組み合わせの環境変数が無い未実施も失敗にする。
#![cfg(target_os = "macos")]

use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use fandhe_silicon_core::test_frame::{
    Declaration, Label, MachineCombination, RunResult, RunSetting, Subject, Verdict,
    judge_and_export,
};
use measure_kernel_accept::manifest::{self, Mode};

const MANIFEST_ENV: &str = "FANDHE_SILICON_KERNEL_MANIFEST";
const DIR_ENV: &str = "FANDHE_SILICON_KERNEL_DIR";
/// 1 行の子プロセスを待つ上限。
const ROW_LIMIT: Duration = Duration::from_secs(60);
/// 子プロセスの終わりを見る間隔。
const POLL: Duration = Duration::from_millis(50);

fn env_path(name: &str) -> PathBuf {
    match std::env::var_os(name) {
        Some(v) if !v.is_empty() => PathBuf::from(v),
        _ => panic!("a required environment variable is missing"),
    }
}

/// 1 行の子プロセスを起動し、`ROW_LIMIT` までに終われば終了の状態を返す。超えたら止めて `None` を返す。
fn run_row(manifest_path: &Path, dir: &Path, path: &str, entry: &str) -> Option<ExitStatus> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_accept-kernel-with-options"))
        .arg(manifest_path)
        .arg(dir)
        .arg(path)
        .arg(entry)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn accept-kernel-with-options");
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait().expect("wait accept-kernel-with-options") {
            return Some(status);
        }
        if start.elapsed() >= ROW_LIMIT {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(POLL);
    }
}

fn run_mode(test_id: &str, behavior: &str, mode: Mode) {
    let manifest_path = env_path(MANIFEST_ENV);
    let dir = env_path(DIR_ENV);
    let m = manifest::load(&manifest_path).unwrap_or_else(|e| panic!("manifest: {e}"));

    let subject = Subject::from_parts(test_id, &[behavior], &[]).expect("subject");
    let declaration =
        Declaration::from_parts(&[MachineCombination::MetalMacMini], &[]).expect("declaration");
    let setting = RunSetting::from_env();

    let outcome = judge_and_export(&subject, &declaration, &setting, |_| {
        let (mut rows, mut zero, mut nonzero, mut signal, mut timeout) =
            (0usize, 0usize, 0usize, 0usize, 0usize);
        for row in m.entries().iter().filter(|r| r.mode() == mode) {
            rows += 1;
            let Some(status) = run_row(&manifest_path, &dir, row.path(), row.entry()) else {
                timeout += 1;
                println!("line {}: timeout", row.line());
                continue;
            };
            match status.code() {
                Some(0) => {
                    zero += 1;
                    println!("line {}: exit 0", row.line());
                }
                Some(c) => {
                    nonzero += 1;
                    println!("line {}: exit {c}", row.line());
                }
                None => {
                    signal += 1;
                    println!("line {}: signal", row.line());
                }
            }
        }
        println!("rows={rows} zero={zero} nonzero={nonzero} signal={signal} timeout={timeout}");
        if rows > 0 && zero == rows {
            RunResult::Verdict(Verdict::Match)
        } else {
            RunResult::Verdict(Verdict::Mismatch)
        }
    })
    .expect("export");
    assert_eq!(outcome.label(), &Label::Ok);
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn msl_entries_return_pipelines_with_options() {
    // 項目 ID のポインタ: ART-23
    run_mode("kernel_accept_with_options_msl", "ART-23", Mode::Msl);
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn specialized_entries_return_pipelines_with_options() {
    // 項目 ID のポインタ: ART-23
    run_mode(
        "kernel_accept_with_options_specialized",
        "ART-23",
        Mode::Specialized,
    );
}
