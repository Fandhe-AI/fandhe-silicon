//! bin `draw-gate` の終了コードと出力。

mod common;

use std::ffi::OsStr;
use std::fs::File;
use std::path::PathBuf;
use std::process::{Command, Output};

use common::{lines, log, wrong_sha};
use fandhe_silicon_core::parity::draw_gate_inputs::DrawGateArm;
use measure_draw_gate::MAX_LOG_BYTES;

/// 試験ごとに違う名前で上書きして作る。
fn path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name)
}

fn write(name: &str, bytes: &[u8]) -> PathBuf {
    let path = path(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn draw_gate<S: AsRef<OsStr>>(args: &[S]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_draw-gate"))
        .args(args)
        .output()
        .unwrap()
}

fn last_line(output: &Output) -> &str {
    std::str::from_utf8(&output.stdout)
        .unwrap()
        .lines()
        .last()
        .unwrap()
}

#[test]
fn exit_code_is_zero_when_every_group_passes() {
    let all = lines(|_, _| {});
    let (first, second) = all.split_at(all.len() / 2);
    let output = draw_gate(&[
        write("pass-1.log", first.join("\n").as_bytes()),
        write("pass-2.log", second.join("\n").as_bytes()),
    ]);
    assert_eq!(output.status.code(), Some(0));
    assert!(last_line(&output).ends_with("must_stop=false"));
    assert!(output.stderr.is_empty());
}

#[test]
fn exit_code_is_one_when_a_group_fails() {
    let text = log(|key, fields| {
        if key.arm == DrawGateArm::DIcb && key.row.draws() == 1_000 && key.frame == 0 {
            fields.sha = wrong_sha();
        }
    });
    let output = draw_gate(&[write("fail.log", &text)]);
    assert_eq!(output.status.code(), Some(1));
    assert!(last_line(&output).ends_with("must_stop=false"));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("arm=D-icb row=n1000_s0_d0 result=fail"));
}

/// 終了コード 2 で、標準出力が空。標準エラーにパスと入力の文字列が出ない。
fn assert_refused(args: &[PathBuf], message: &str) {
    let output = draw_gate(args);
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains(message), "{stderr}");
    assert!(!stderr.contains(env!("CARGO_TARGET_TMPDIR")));
    assert!(!stderr.contains("sha256="));
    assert!(!stderr.contains("secret-input"));
}

#[test]
fn exit_code_is_two_when_it_cannot_judge() {
    assert_refused(&[], "usage");
    assert_refused(&[path("no-such.log")], "cannot read");

    let large = path("large.log");
    // 中身の無い長さだけのファイル。
    File::create(&large)
        .unwrap()
        .set_len(MAX_LOG_BYTES + 1)
        .unwrap();
    assert_refused(&[large], "too large");

    let mut text = lines(|_, _| {});
    text.pop();
    let missing = write("missing.log", text.join("\n").as_bytes());
    assert_refused(&[missing], "missing");

    text.push("draw-gate: arm=secret-input sha256=".to_owned());
    let broken = write("broken.log", text.join("\n").as_bytes());
    assert_refused(&[broken], "broken");
}
