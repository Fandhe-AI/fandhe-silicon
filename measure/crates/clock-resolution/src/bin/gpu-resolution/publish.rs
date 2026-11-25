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

/// 公開の失敗。作業用のディレクトリを確保できなかった失敗と、最終のパスへ公開できなかった失敗を区別する。
///
/// 呼び手は、公開の側の `AlreadyExists`（最終のパスが既にある）だけを「記録が既にある」にする。作業用のディレクトリの
/// 名前がすべて衝突した `AlreadyExists` は、記録が既にあるのではないので、確保の失敗の側に入れる。
#[derive(Debug)]
pub(crate) enum PublishError {
    /// 作業用のディレクトリを作れない、または一時のファイルへ書けない（最終のパスには何もできていない）。
    Work(io::Error),
    /// 最終のパスへの公開（`hard_link`）に失敗した。
    Publish(io::Error),
}

/// 作業用のディレクトリを作る（`mode(0o700)`・再帰しない）。名前が衝突したときだけ名前を変えてやり直す。
fn create_work_dir(parent: &Path) -> io::Result<PathBuf> {
    create_work_dir_with(
        parent,
        std::iter::repeat_with(work_name).take(NAME_ATTEMPTS as usize),
    )
}

/// [`create_work_dir`] の、試す名前の列を引数に取る版（試験が、すべての名前が衝突する場合を作るために使う）。
fn create_work_dir_with(
    parent: &Path,
    names: impl Iterator<Item = OsString>,
) -> io::Result<PathBuf> {
    for name in names {
        let dir = parent.join(name);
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

/// `bytes` を最終のパスへ新しいファイルとして公開する。最終のパスが既にあれば `Publish(AlreadyExists)` で、中身は変えない。
pub(crate) fn publish_new(final_path: &Path, bytes: &[u8]) -> Result<(), PublishError> {
    let work = create_work_dir(&parent_of(final_path)).map_err(PublishError::Work)?;
    publish_in(&work, final_path, bytes)
}

/// 確保した作業用のディレクトリの中で書いて公開し、成否に関わらず片づける。
fn publish_in(work: &Path, final_path: &Path, bytes: &[u8]) -> Result<(), PublishError> {
    let temp = work.join(TEMP_NAME);
    let result = write_and_link(&temp, final_path, bytes);
    // 成否に関わらず片づける。片づけの失敗は、記録（最終のパス）の成否を変えない。
    let _ = std::fs::remove_file(&temp);
    let _ = std::fs::remove_dir(work);
    result
}

/// 一時のファイルへ書き切って `sync_all` し、最終のパスへ `hard_link` する。
fn write_and_link(temp: &Path, final_path: &Path, bytes: &[u8]) -> Result<(), PublishError> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(temp)
        .map_err(PublishError::Work)?;
    file.write_all(bytes).map_err(PublishError::Work)?;
    file.sync_all().map_err(PublishError::Work)?;
    drop(file);
    std::fs::hard_link(temp, final_path).map_err(PublishError::Publish)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::test_dir::TempDir;
    use std::ffi::OsStr;
    use std::os::unix::ffi::{OsStrExt, OsStringExt};

    fn names(dir: &Path) -> Vec<OsString> {
        let mut v: Vec<OsString> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        v.sort();
        v
    }

    fn kind(error: &PublishError) -> (&'static str, io::ErrorKind) {
        match error {
            PublishError::Work(e) => ("work", e.kind()),
            PublishError::Publish(e) => ("publish", e.kind()),
        }
    }

    #[test]
    fn a_published_file_has_the_whole_content_and_only_the_final_name_remains() {
        let dir = TempDir::new("pub-whole");
        let path = dir.0.join("rec.json");
        publish_new(&path, b"whole\n").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"whole\n");
        assert_eq!(names(&dir.0), [OsString::from("rec.json")]);
    }

    #[test]
    fn an_existing_final_path_is_not_overwritten_and_is_a_publish_failure() {
        let dir = TempDir::new("pub-exists");
        let path = dir.0.join("rec.json");
        std::fs::write(&path, b"first").unwrap();
        let err = publish_new(&path, b"second").unwrap_err();
        assert_eq!(kind(&err), ("publish", io::ErrorKind::AlreadyExists));
        assert_eq!(std::fs::read(&path).unwrap(), b"first");
        assert_eq!(names(&dir.0), [OsString::from("rec.json")]);
    }

    #[test]
    fn a_failure_midway_leaves_no_final_path_and_no_work_directory() {
        let dir = TempDir::new("pub-midway");
        // 最終のパスのディレクトリが無い（作業用のディレクトリも作れない）: 確保の失敗で、どちらも残らない。
        let missing = dir.0.join("absent").join("rec.json");
        let err = publish_new(&missing, b"x").unwrap_err();
        assert_eq!(kind(&err), ("work", io::ErrorKind::NotFound));
        assert!(!dir.0.join("absent").exists());
        // 作業用のディレクトリは作れたが、公開に失敗する（最終のパスが空でないディレクトリ）: 片づけて公開の失敗を返す。
        let blocked = dir.0.join("rec.json");
        std::fs::create_dir_all(blocked.join("child")).unwrap();
        let err = publish_new(&blocked, b"x").unwrap_err();
        assert_eq!(kind(&err), ("publish", io::ErrorKind::AlreadyExists));
        assert_eq!(names(&dir.0), [OsString::from("rec.json")]);
    }

    #[test]
    fn exhausting_the_work_directory_names_is_a_work_failure_not_an_existing_record() {
        let dir = TempDir::new("pub-collide");
        let taken: Vec<OsString> = (0..3).map(|n| OsString::from(format!(".c{n}"))).collect();
        for name in &taken {
            std::fs::create_dir(dir.0.join(name)).unwrap();
        }
        // 試す名前がすべて既にある: 確保の失敗（`AlreadyExists` でも「記録が既にある」ではない）。
        let err = create_work_dir_with(&dir.0, taken.clone().into_iter()).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        let as_publish_error = PublishError::Work(err);
        assert_eq!(
            kind(&as_publish_error),
            ("work", io::ErrorKind::AlreadyExists)
        );
        // 最終のパスは作られず、作業用のディレクトリは増えない。
        assert_eq!(names(&dir.0), taken);
    }

    #[test]
    fn a_work_directory_left_by_an_aborted_run_does_not_block_and_is_not_removed() {
        let dir = TempDir::new("pub-stale");
        let stale = dir.0.join(".w1-0");
        std::fs::create_dir(&stale).unwrap();
        std::fs::write(stale.join("r.tmp"), b"half").unwrap();
        let path = dir.0.join("rec.json");
        publish_new(&path, b"ok").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"ok");
        assert_eq!(std::fs::read(stale.join("r.tmp")).unwrap(), b"half");
        assert_eq!(
            names(&dir.0),
            [OsString::from(".w1-0"), OsString::from("rec.json")]
        );
    }

    #[test]
    fn a_non_utf8_final_name_can_be_written() {
        let dir = TempDir::new("pub-nonutf8");
        let name = OsString::from_vec(vec![b'r', 0xff, 0xfe, b'.', b'j']);
        assert!(OsStr::from_bytes(name.as_bytes()).to_str().is_none());
        let path = dir.0.join(&name);
        // 非 UTF-8 の名前を受け付けないファイルシステム（macOS の APFS は `EILSEQ`）では、前提が成り立たないので流さない。
        // 受け付ける環境（Linux など）では、下の公開が名前を `to_str` に通さずに通ることを確かめる。
        if std::fs::write(&path, b"").is_err() {
            return;
        }
        std::fs::remove_file(&path).unwrap();
        publish_new(&path, b"bytes").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"bytes");
        assert_eq!(names(&dir.0), [name]);
    }

    #[test]
    fn a_long_final_name_does_not_fail_on_the_temporary_side() {
        let dir = TempDir::new("pub-long");
        // 名前の上限（多くの環境で 255 バイト）ぎりぎり。一時の名前は最終の名前から作らないので、足されても超えない。
        let name = "a".repeat(250) + ".json";
        let path = dir.0.join(&name);
        publish_new(&path, b"long").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"long");
        assert_eq!(names(&dir.0), [OsString::from(name)]);
    }

    #[test]
    fn the_work_directory_is_private_and_not_created_recursively() {
        let dir = TempDir::new("pub-mode");
        let work = create_work_dir(&dir.0).unwrap();
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&work).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
        // 親が無ければ作らずに失敗する（再帰しない）。
        let err = create_work_dir(&dir.0.join("absent")).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
    }
}
