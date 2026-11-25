//! `source` module の純粋な関数と定数の試験（TASK-1008 のポインタ）。値は合成のものだけ。

use std::fs;
use std::path::PathBuf;

use fandhe_silicon_core::hash::sha256_bytes;
use measure_metal_gemm_arm::source::{
    GEMM_SOURCE_PATH, GEMM_SOURCE_SHA256, MAX_SOURCE_BYTES, SOURCE_REV, SourceError,
    ensure_regular_file, load_source, load_source_against, open_for_read, verify_source,
    verify_source_against,
};

fn tmp(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("source-{name}"))
}

#[test]
fn pinned_digest_rejects_synthetic_bytes() {
    assert_eq!(verify_source(b""), Err(SourceError::DigestMismatch));
    assert_eq!(
        verify_source(b"synthetic"),
        Err(SourceError::DigestMismatch)
    );
}

#[test]
fn oversize_is_rejected_before_digest() {
    let big = vec![b'a'; MAX_SOURCE_BYTES + 1];
    assert_eq!(
        verify_source_against(&big, &sha256_bytes(&big)),
        Err(SourceError::TooLarge)
    );
}

#[test]
fn exact_limit_is_not_rejected_by_length() {
    let max = vec![b'a'; MAX_SOURCE_BYTES];
    assert_eq!(
        verify_source_against(&max, &sha256_bytes(&max)).map(str::len),
        Ok(MAX_SOURCE_BYTES)
    );
}

#[test]
fn matching_digest_is_accepted() {
    assert_eq!(
        verify_source_against(b"abc", &sha256_bytes(b"abc")),
        Ok("abc")
    );
}

#[test]
fn non_utf8_is_rejected() {
    let bytes = [0xffu8, 0xfe];
    assert_eq!(
        verify_source_against(&bytes, &sha256_bytes(&bytes)),
        Err(SourceError::NotUtf8)
    );
    assert!(verify_source(&bytes).is_err());
}

#[test]
fn pinned_constants_have_expected_shape() {
    assert_eq!(SOURCE_REV.len(), 40);
    assert!(
        SOURCE_REV
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    );
    assert_eq!(GEMM_SOURCE_SHA256.len(), 32);
    assert!(GEMM_SOURCE_SHA256.iter().any(|b| *b != 0));
    assert!(GEMM_SOURCE_PATH.ends_with(".metal"));
    assert!(!GEMM_SOURCE_PATH.starts_with('/'));
}

#[test]
fn load_source_missing_file_is_unreadable() {
    assert_eq!(
        load_source(&tmp("missing-never-created")),
        Err(SourceError::Unreadable)
    );
}

#[test]
fn load_source_directory_is_unreadable() {
    let dir = tmp("dir");
    fs::create_dir_all(&dir).unwrap();
    assert_eq!(load_source(&dir), Err(SourceError::Unreadable));
    fs::remove_dir(&dir).unwrap();
}

#[test]
fn load_source_synthetic_content_mismatches() {
    let p = tmp("synthetic-file");
    fs::write(&p, b"synthetic content").unwrap();
    let r = load_source(&p);
    fs::remove_file(&p).unwrap();
    assert_eq!(r, Err(SourceError::DigestMismatch));
}

#[test]
fn display_has_no_hex_or_path() {
    for e in [
        SourceError::Unreadable,
        SourceError::TooLarge,
        SourceError::DigestMismatch,
        SourceError::NotUtf8,
    ] {
        let s = e.to_string();
        assert!(!s.contains('/'));
        assert!(!s.contains("7c0127"));
    }
}

/// FIFO のパスを渡しても、開く前の検査で拒み、`open` を呼ばずに `Unreadable` を返す（書き手が現れるまで止まる `open` を避ける）。
///
/// どの Unix の target でも成り立つ（`O_NONBLOCK` を付けない target でも、初めから FIFO を指すパスは開かない）。
#[cfg(unix)]
#[test]
fn a_fifo_is_rejected_without_blocking() {
    use std::process::Command;
    use std::sync::mpsc;
    use std::time::Duration;

    let path = tmp("fifo");
    let _ = fs::remove_file(&path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let made = Command::new("mkfifo").arg(&path).status().unwrap();
    assert!(made.success(), "mkfifo must work for this test");
    let (tx, rx) = mpsc::channel();
    let target = path.clone();
    std::thread::spawn(move || {
        let against = load_source_against(&target, &GEMM_SOURCE_SHA256);
        let plain = load_source(&target);
        let _ = tx.send((against, plain));
    });
    let got = rx.recv_timeout(Duration::from_secs(10));
    let _ = fs::remove_file(&path);
    let (against, plain) = got.expect("opening a FIFO must not block");
    assert_eq!(against, Err(SourceError::Unreadable));
    assert_eq!(plain, Err(SourceError::Unreadable));
}

/// ディレクトリ・無いパスは拒む（開いた後の記述子の種別の検査を正にしても変わらない）。
#[test]
fn a_directory_and_a_missing_path_are_unreadable() {
    let dir = tmp("a-directory");
    fs::create_dir_all(&dir).unwrap();
    assert_eq!(
        load_source_against(&dir, &GEMM_SOURCE_SHA256),
        Err(SourceError::Unreadable)
    );
    assert_eq!(load_source(&dir), Err(SourceError::Unreadable));
    assert_eq!(
        load_source_against(&tmp("never-created"), &GEMM_SOURCE_SHA256),
        Err(SourceError::Unreadable)
    );
    let _ = fs::remove_dir(&dir);
}

/// 開いた後の記述子の再検査（`ensure_regular_file`）に FIFO を直に渡すと、期限内に `Unreadable` が返る。
///
/// `O_NONBLOCK` を付けて開く target（`src/source.rs` の定数が `Some` の macOS と、値を確かめた Linux の arch）だけで流す
/// （フラグの無い target では、FIFO の `open` が書き手を待ちうる）。検査と開く操作の間にパスが FIFO に置き換わった
/// 状況を、置き換えの競合を起こさずに、開く部分と再検査の部分を分けて作る。
#[cfg(any(
    target_os = "macos",
    all(
        target_os = "linux",
        any(
            target_arch = "x86",
            target_arch = "x86_64",
            target_arch = "arm",
            target_arch = "aarch64",
            target_arch = "riscv32",
            target_arch = "riscv64",
            target_arch = "powerpc",
            target_arch = "powerpc64",
            target_arch = "s390x",
            target_arch = "loongarch64",
        )
    )
))]
#[test]
fn a_fifo_given_to_the_recheck_is_rejected_within_the_deadline() {
    use std::process::Command;
    use std::sync::mpsc;
    use std::time::Duration;

    let path = tmp("fifo-recheck");
    let _ = fs::remove_file(&path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let made = Command::new("mkfifo").arg(&path).status().unwrap();
    assert!(made.success(), "mkfifo must work for this test");
    let (tx, rx) = mpsc::channel();
    let target = path.clone();
    std::thread::spawn(move || {
        // 開けたことと、開いた記述子を再検査が拒んだことを分けて返す（開く側の失敗で試験が通らないように）。
        let result = open_for_read(&target)
            .map(|file| ensure_regular_file(file).map(|_| ()))
            .map_err(|e| e.kind());
        let _ = tx.send(result);
    });
    let got = rx.recv_timeout(Duration::from_secs(10));
    let _ = fs::remove_file(&path);
    let opened = got.expect("opening a FIFO with O_NONBLOCK must not block");
    let rechecked =
        opened.expect("the FIFO must be opened so that the recheck runs on its descriptor");
    assert_eq!(rechecked, Err(SourceError::Unreadable));
}
