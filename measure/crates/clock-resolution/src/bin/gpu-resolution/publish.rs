//! 記録の 1 ファイルを、書き切ってから最終のパスへ公開する部品（TASK-2950・Issue #8400 のポインタ）。
//!
//! `gpu` module の `run_with` が記録を書くときだけ使う。共有の `measure_perf::write_new`（最終のパスへ直に
//! `create_new` する）は変えず、この bin の中だけで、書きかけのファイルが最終のパスに現れない形にする。
//!
//! 手順は、出力のディレクトリの中に作業用のディレクトリを作り（`mode(0o700)`・再帰しない・名前が既にあれば失敗）、
//! その中の一時のファイルへ `create_new` で書いて `sync_all` し、最終のパスへ `hard_link` で公開（既にあれば失敗する
//! ので上書きしない）してから、`remove_file` と `remove_dir` で片づける（`remove_dir_all` は使わない）。
//! 失敗したときも同じ片づけをして、元の誤りを返す。
//!
//! 名前は最終の名前と関係のない短いもの（`.` で始まり pid と通し番号だけ）を `OsString` で組む（`to_str` を使わない）ので、
//! 最終の名前が非 UTF-8 でも長くても、一時の側の名前で失敗しない。中断で残った作業用のディレクトリは、別の名前を使う
//! 次の実行を妨げず、この部品は消さない。出力先にハードリンクを作れることを要する。

use std::ffi::OsString;
use std::fs::{DirBuilder, OpenOptions};
use std::io::{self, Write};
#[cfg(unix)]
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// 作業用のディレクトリの名前の通し番号（同じプロセスの中で名前を分ける。別のプロセスは pid で分かれる）。
static WORK_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// 作業用のディレクトリの中の、一時のファイルの名前。
const TEMP_NAME: &str = "r.tmp";

/// 作業用のディレクトリの名前を試す回数（名前の衝突だけで増える）。
const NAME_ATTEMPTS: u32 = 16;

/// 作業用のディレクトリを作る親（最終のパスのディレクトリ。パスが名前だけなら今のディレクトリ）。
fn parent_of(final_path: &Path) -> PathBuf {
    match final_path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

/// 作業用のディレクトリの名前。最終の名前とは無関係で、`.w<pid>-<通し番号>`。
fn work_name() -> OsString {
    let n = WORK_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    OsString::from(format!(".w{}-{n}", std::process::id()))
}

/// 作業用のディレクトリを作る（`mode(0o700)`・再帰しない）。名前が衝突したときだけ名前を変えてやり直す。
fn create_work_dir(parent: &Path) -> io::Result<PathBuf> {
    for _ in 0..NAME_ATTEMPTS {
        let dir = parent.join(work_name());
        let mut builder = DirBuilder::new();
        builder.recursive(false);
        #[cfg(unix)]
        builder.mode(0o700);
        match builder.create(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::from(io::ErrorKind::AlreadyExists))
}

/// `bytes` を最終のパスへ新しいファイルとして公開する。最終のパスが既にあれば `AlreadyExists` で、中身は変えない。
pub(crate) fn publish_new(final_path: &Path, bytes: &[u8]) -> io::Result<()> {
    let work = create_work_dir(&parent_of(final_path))?;
    let temp = work.join(TEMP_NAME);
    let result = write_and_link(&temp, final_path, bytes);
    // 成否に関わらず片づける。片づけの失敗は、記録（最終のパス）の成否を変えない。
    let _ = std::fs::remove_file(&temp);
    let _ = std::fs::remove_dir(&work);
    result
}

/// 一時のファイルへ書き切って `sync_all` し、最終のパスへ `hard_link` する。
fn write_and_link(temp: &Path, final_path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(temp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    std::fs::hard_link(temp, final_path)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::ffi::OsStr;
    use std::os::unix::ffi::{OsStrExt, OsStringExt};

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("publish-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn names(dir: &Path) -> Vec<OsString> {
        let mut v: Vec<OsString> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn a_published_file_has_the_whole_content_and_only_the_final_name_remains() {
        let dir = scratch("whole");
        let path = dir.join("rec.json");
        publish_new(&path, b"whole\n").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"whole\n");
        assert_eq!(names(&dir), [OsString::from("rec.json")]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_existing_final_path_is_not_overwritten_and_no_work_directory_is_left() {
        let dir = scratch("exists");
        let path = dir.join("rec.json");
        std::fs::write(&path, b"first").unwrap();
        let err = publish_new(&path, b"second").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&path).unwrap(), b"first");
        assert_eq!(names(&dir), [OsString::from("rec.json")]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_failure_midway_leaves_no_final_path_and_no_work_directory() {
        let dir = scratch("midway");
        // 最終のパスのディレクトリが無い（作業用のディレクトリも作れない）: どちらも残らない。
        let missing = dir.join("absent").join("rec.json");
        assert!(publish_new(&missing, b"x").is_err());
        assert!(!dir.join("absent").exists());
        // 作業用のディレクトリは作れたが、公開に失敗する（最終のパスが空でないディレクトリ）: 片づけて元の誤りを返す。
        let blocked = dir.join("rec.json");
        std::fs::create_dir_all(blocked.join("child")).unwrap();
        let err = publish_new(&blocked, b"x").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(names(&dir), [OsString::from("rec.json")]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_work_directory_left_by_an_aborted_run_does_not_block_and_is_not_removed() {
        let dir = scratch("stale");
        let stale = dir.join(".w1-0");
        std::fs::create_dir(&stale).unwrap();
        std::fs::write(stale.join("r.tmp"), b"half").unwrap();
        let path = dir.join("rec.json");
        publish_new(&path, b"ok").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"ok");
        assert_eq!(std::fs::read(stale.join("r.tmp")).unwrap(), b"half");
        assert_eq!(
            names(&dir),
            [OsString::from(".w1-0"), OsString::from("rec.json")]
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_non_utf8_final_name_can_be_written() {
        let dir = scratch("nonutf8");
        let name = OsString::from_vec(vec![b'r', 0xff, 0xfe, b'.', b'j']);
        assert!(OsStr::from_bytes(name.as_bytes()).to_str().is_none());
        let path = dir.join(&name);
        // 非 UTF-8 の名前を受け付けないファイルシステム（macOS の APFS は `EILSEQ`）では、前提が成り立たないので流さない。
        // 受け付ける環境（Linux など）では、下の公開が名前を `to_str` に通さずに通ることを確かめる。
        if std::fs::write(&path, b"").is_err() {
            std::fs::remove_dir_all(&dir).unwrap();
            return;
        }
        std::fs::remove_file(&path).unwrap();
        publish_new(&path, b"bytes").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"bytes");
        assert_eq!(names(&dir), [name]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_long_final_name_does_not_fail_on_the_temporary_side() {
        let dir = scratch("long");
        // 名前の上限（多くの環境で 255 バイト）ぎりぎり。一時の名前は最終の名前から作らないので、足されても超えない。
        let name = "a".repeat(250) + ".json";
        let path = dir.join(&name);
        publish_new(&path, b"long").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"long");
        assert_eq!(names(&dir), [OsString::from(name)]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_work_directory_is_private_and_not_created_recursively() {
        let dir = scratch("mode");
        let work = create_work_dir(&dir).unwrap();
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&work).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
        // 親が無ければ作らずに失敗する（再帰しない）。
        let err = create_work_dir(&dir.join("absent")).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
        std::fs::remove_dir(&work).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
