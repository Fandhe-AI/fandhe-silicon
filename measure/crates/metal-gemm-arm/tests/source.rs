//! `source` module の純粋な関数と定数の試験（TASK-1008 のポインタ）。値は合成のものだけ。

use std::fs;
use std::path::PathBuf;

use fandhe_silicon_core::hash::sha256_bytes;
use measure_metal_gemm_arm::source::{
    GEMM_SOURCE_PATH, GEMM_SOURCE_SHA256, MAX_SOURCE_BYTES, SOURCE_REV, SourceError, load_source,
    load_source_against, verify_source, verify_source_against,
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

/// ディレクトリ・無いパスは拒む（開いた後の記述子の種別の検査を正にしても変わらない）。
///
/// 既にあるディレクトリ（この crate のディレクトリ）と、その下の作らない名前を使い、試験の中では何も作らない・消さない。
#[test]
fn a_directory_and_a_missing_path_are_unreadable() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    assert_eq!(
        load_source_against(&dir, &GEMM_SOURCE_SHA256),
        Err(SourceError::Unreadable)
    );
    assert_eq!(load_source(&dir), Err(SourceError::Unreadable));
    let missing = dir.join("tests").join("no-such-source.metal");
    assert!(!missing.exists());
    assert_eq!(
        load_source_against(&missing, &GEMM_SOURCE_SHA256),
        Err(SourceError::Unreadable)
    );
}

/// 開いた後の記述子の再検査（`ensure_regular_file`）に、通常のファイルでない記述子（名前の無いパイプの読み側）を直に
/// 渡すと `Unreadable` を返す。
///
/// 検査と開く操作の間にパスが FIFO に置き換わり、開けてしまった記述子が再検査に来た状況を、ファイルを作らずに作る
/// （再検査は記述子の `metadata()` だけを見るので、パイプでも FIFO でも同じ種別の判定になる）。FIFO のパスを
/// `O_NONBLOCK` で開く部分（`open_for_read`）と、初めから FIFO を指すパスの拒否は、測定の別の crate（`measure-clock-resolution`
/// の bin `gpu-resolution`）の試験が、試験の一時ディレクトリの中の実物の FIFO で確かめる。
#[cfg(unix)]
#[test]
fn a_non_regular_descriptor_given_to_the_recheck_is_unreadable() {
    use measure_metal_gemm_arm::source::ensure_regular_file;
    use std::os::fd::OwnedFd;

    let (reader, _writer) = std::io::pipe().unwrap();
    let file = fs::File::from(OwnedFd::from(reader));
    assert_eq!(
        ensure_regular_file(file).map(|_| ()),
        Err(SourceError::Unreadable)
    );
}
