//! バイト列を Metal とファイル越しに受け渡す一時の置き場（TASK-506・TASK-1680 のポインタ）。
//!
//! Metal の binary archive の書き出しと metallib の読み込みはファイルの URL で行うので、バイト列との間に 1 つのファイルを挟む。
//! 置き場は使うたびに新しく作るディレクトリで、所有者だけが触れる権限で作り、使い終わりに中身ごと消す。
//! 失敗の文字列にパスを含めない。`backend_metal` の Metal の側（macOS）と、このファイルの試験（unix）が使う。

use std::io::Write as _;
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// ディレクトリの名前の、プロセスの中の連番。
static NEXT: AtomicU64 = AtomicU64::new(0);

/// 同じ名前が既にあるときに、次の番号で作り直す回数の上限。
const MAX_ATTEMPTS: u32 = 16;

/// 置き場の名前の頭。
const NAME_PREFIX: &str = "fandhe-silicon-cache-";

/// 受け渡しのファイルを 1 つ置くディレクトリ。[`close`](Self::close) か `Drop` で中身ごと消す。
#[derive(Debug)]
pub(crate) struct CacheScratch {
    dir: PathBuf,
    /// 受け渡しのファイルのパス。作った時点ではファイルは無い。
    file: String,
    removed: bool,
}

impl CacheScratch {
    /// OS の一時の場所の下に、binary archive の置き場を作る。
    pub(crate) fn create() -> Result<Self, String> {
        Self::create_in(&std::env::temp_dir(), "archive.bin")
    }

    /// `parent` の下に、受け渡しのファイルの名前が `file_name` の置き場を作る。ファイルは作らない。
    ///
    /// `parent` が絶対・UTF-8 でなければ、何も作らずに失敗する。作るのはこの呼び出しで新しくできたディレクトリだけで、
    /// 既にある名前（シンボリックリンクを含む）は使わずに次の番号で作り直す。
    fn create_in(parent: &Path, file_name: &str) -> Result<Self, String> {
        if !parent.is_absolute() {
            return Err("temporary directory path is not absolute".into());
        }
        let mut builder = std::fs::DirBuilder::new();
        builder.mode(0o700);
        for _ in 0..MAX_ATTEMPTS {
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            let dir = parent.join(format!("{NAME_PREFIX}{}-{number}", std::process::id()));
            let file = dir
                .join(file_name)
                .into_os_string()
                .into_string()
                .map_err(|_| "temporary directory path is not valid UTF-8".to_string())?;
            match builder.create(&dir) {
                Ok(()) => {
                    return Ok(Self {
                        dir,
                        file,
                        removed: false,
                    });
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(format!("cannot create temporary directory: {e}")),
            }
        }
        Err("cannot find an unused temporary directory name".into())
    }

    /// 受け渡しのファイルのパス。
    pub(crate) fn file(&self) -> &str {
        &self.file
    }

    /// 受け渡しのファイルを、所有者だけが読み書きできる権限で新しく作って `bytes` を書く。既にある名前には書かない。
    fn write(&self, bytes: &[u8]) -> Result<(), String> {
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&self.file)
            .and_then(|mut file| file.write_all(bytes))
            .map_err(|e| format!("cannot write temporary file: {e}"))
    }

    /// 置き場を中身ごと消す。消せなければ失敗を返す。
    pub(crate) fn close(mut self) -> Result<(), String> {
        self.remove()
            .map_err(|e| format!("cannot remove temporary directory: {e}"))
    }

    fn remove(&mut self) -> std::io::Result<()> {
        if !self.removed {
            std::fs::remove_dir_all(&self.dir)?;
            self.removed = true;
        }
        Ok(())
    }
}

impl Drop for CacheScratch {
    /// 途中で失敗した道でも消す。ここでの失敗は伝えない。
    fn drop(&mut self) {
        let _ = self.remove();
    }
}

/// `bytes` を OS の一時の場所の下のファイル `file_name` に書き、そのパスで `read` を 1 回呼ぶ。
///
/// 置き場は `read` が戻った直後、値を返す前に消す。`read` の失敗と panic でも消す。外側の `Err` は、置き場を作れない・書けない・
/// `read` が成功したのに消せないときで、`read` の失敗は内側の `Err` にそのまま載る。
pub(crate) fn with_temporary_file<T, E>(
    file_name: &str,
    bytes: &[u8],
    read: impl FnOnce(&str) -> Result<T, E>,
) -> Result<Result<T, E>, String> {
    with_temporary_file_in(&std::env::temp_dir(), file_name, bytes, read)
}

/// [`with_temporary_file`] の、置き場の親を受ける形。
fn with_temporary_file_in<T, E>(
    parent: &Path,
    file_name: &str,
    bytes: &[u8],
    read: impl FnOnce(&str) -> Result<T, E>,
) -> Result<Result<T, E>, String> {
    let scratch = CacheScratch::create_in(parent, file_name)?;
    scratch.write(bytes)?;
    let result = read(scratch.file());
    let removed = scratch.close();
    if result.is_ok() {
        removed?;
    }
    Ok(result)
}

/// `text` の中の受け渡しのファイルのパス `file` を、ファイルの名前だけに置き換える。
///
/// macOS が解決した `/private` 付きの形も置き換える。置き換えた後にも置き場の名前が残れば `None`。
pub(crate) fn without_scratch_path(text: &str, file: &str) -> Option<String> {
    let name = Path::new(file).file_name()?.to_str()?;
    let hidden = text
        .replace(&format!("/private{file}"), name)
        .replace(file, name);
    (!hidden.contains(NAME_PREFIX)).then_some(hidden)
}

/// 失敗の文 `text` に置き場の名前があれば `number` の文に替え、無ければそのまま返す。
///
/// 置き場を消した後の失敗に使う。そのときパスはもう手元に無いので、パスだけを置き換えずに文ごと替える。
pub(crate) fn hide_scratch_name(text: String, number: impl FnOnce() -> String) -> String {
    if text.contains(NAME_PREFIX) {
        number()
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::ffi::OsStrExt as _;
    use std::os::unix::fs::PermissionsExt as _;

    const NAME: &str = "archive.bin";

    /// 試験ごとの親のディレクトリ。`Drop` で消す。
    struct Parent(PathBuf);

    impl Parent {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "fandhe-silicon-cache-scratch-test-{}-{name}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir(&dir).unwrap();
            Self(dir)
        }

        fn entries(&self) -> usize {
            std::fs::read_dir(&self.0).unwrap().count()
        }
    }

    impl Drop for Parent {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn create_makes_an_owner_only_directory_without_the_file() {
        let parent = Parent::new("mode");
        let scratch = CacheScratch::create_in(&parent.0, NAME).unwrap();
        let meta = std::fs::symlink_metadata(&scratch.dir).unwrap();
        assert!(meta.is_dir());
        assert_eq!(meta.permissions().mode() & 0o777, 0o700);
        assert_eq!(Path::new(scratch.file()).parent(), Some(&*scratch.dir));
        assert!(!Path::new(scratch.file()).exists());
        scratch.close().unwrap();
        assert_eq!(parent.entries(), 0);
    }

    #[test]
    fn create_uses_the_temporary_directory_of_the_system() {
        let scratch = CacheScratch::create().unwrap();
        assert_eq!(scratch.dir.parent(), Some(&*std::env::temp_dir()));
        let dir = scratch.dir.clone();
        scratch.close().unwrap();
        assert!(!dir.exists());
    }

    #[test]
    fn two_scratches_never_share_a_directory() {
        let parent = Parent::new("two");
        let a = CacheScratch::create_in(&parent.0, NAME).unwrap();
        let b = CacheScratch::create_in(&parent.0, NAME).unwrap();
        assert_ne!(a.dir, b.dir);
        std::fs::write(b.file(), [1]).unwrap();
        drop(a);
        assert!(Path::new(b.file()).exists());
    }

    /// 既にある名前（ディレクトリとシンボリックリンク）を使わず、消しもしない。
    #[test]
    fn taken_names_are_skipped_and_left_alone() {
        let parent = Parent::new("taken");
        let target = Parent::new("taken-target");
        let kept = target.0.join("kept");
        std::fs::write(&kept, [7]).unwrap();
        // ほかの試験が番号を取っても当たるよう、続く番号を広めに塞ぐ。
        let next = NEXT.load(Ordering::Relaxed);
        let taken: Vec<PathBuf> = (next..next + 8)
            .map(|n| {
                parent
                    .0
                    .join(format!("{NAME_PREFIX}{}-{n}", std::process::id()))
            })
            .collect();
        for (i, path) in taken.iter().enumerate() {
            if i % 2 == 0 {
                std::os::unix::fs::symlink(&target.0, path).unwrap();
            } else {
                std::fs::create_dir(path).unwrap();
            }
        }
        let scratch = CacheScratch::create_in(&parent.0, NAME).unwrap();
        assert!(!taken.contains(&scratch.dir));
        scratch.close().unwrap();
        assert_eq!(parent.entries(), taken.len());
        assert_eq!(std::fs::read(&kept).unwrap(), [7]);
    }

    #[test]
    fn drop_and_close_remove_the_contents() {
        let parent = Parent::new("remove");
        for close in [true, false] {
            let scratch = CacheScratch::create_in(&parent.0, NAME).unwrap();
            std::fs::write(scratch.file(), [1, 2, 3]).unwrap();
            std::fs::write(scratch.dir.join("other"), [4]).unwrap();
            if close {
                scratch.close().unwrap();
            } else {
                drop(scratch);
            }
            assert_eq!(parent.entries(), 0, "close: {close}");
        }
    }

    #[test]
    fn close_reports_a_directory_that_cannot_be_removed() {
        let parent = Parent::new("close-fails");
        let scratch = CacheScratch::create_in(&parent.0, NAME).unwrap();
        std::fs::remove_dir(&scratch.dir).unwrap();
        let err = scratch.close().unwrap_err();
        assert!(err.starts_with("cannot remove temporary directory: "));
        assert_hides(&err, &parent.0);
    }

    #[test]
    fn unusable_parents_fail_without_creating_anything() {
        assert_eq!(
            CacheScratch::create_in(Path::new("relative"), NAME).unwrap_err(),
            "temporary directory path is not absolute"
        );
        let parent = Parent::new("unusable");
        let not_utf8 = parent.0.join(std::ffi::OsStr::from_bytes(b"\xff"));
        // macOS のファイルシステムは UTF-8 でない名前を作らせない。作れなくても、期待の文字列が「作ろうとする前に断った」ことを示す。
        let made = std::fs::create_dir(&not_utf8).is_ok();
        assert!(made || cfg!(target_os = "macos"));
        assert_eq!(
            CacheScratch::create_in(&not_utf8, NAME).unwrap_err(),
            "temporary directory path is not valid UTF-8"
        );
        if made {
            assert_eq!(std::fs::read_dir(&not_utf8).unwrap().count(), 0);
        }
        assert_eq!(parent.entries(), usize::from(made));
        let err = CacheScratch::create_in(&parent.0.join("missing"), NAME).unwrap_err();
        assert!(err.starts_with("cannot create temporary directory: "));
        assert_hides(&err, &parent.0);
    }

    /// 失敗の文字列に、親のパスも置き場の名前も出ない。
    fn assert_hides(text: &str, parent: &Path) {
        assert!(!text.contains(parent.to_str().unwrap()), "{text}");
        assert!(!text.contains("fandhe-silicon-cache"), "{text}");
    }

    /// 置き場の名前を含む文だけが替わる。ほかの文は 1 字も変わらず、番号の文も作らない。
    #[test]
    fn only_a_text_with_the_scratch_name_becomes_the_number() {
        let parent = Parent::new("hide-name");
        let scratch = CacheScratch::create_in(&parent.0, NAME).unwrap();
        for text in [
            scratch.file().to_string(),
            format!("cannot open file:///private{}: bad", scratch.file()),
            format!("in {}", scratch.dir.display()),
        ] {
            assert_eq!(hide_scratch_name(text, || "domain 3".into()), "domain 3");
        }
        for text in ["", "Invalid library file", "in /var/tmp/fandhe-silicon"] {
            let kept = hide_scratch_name(text.into(), || panic!("must not be replaced"));
            assert_eq!(kept, text);
        }
    }

    #[test]
    fn the_file_is_owner_only_and_holds_the_bytes_while_it_is_read() {
        let parent = Parent::new("read");
        let bytes = [3_u8, 1, 4, 1, 5];
        let read = with_temporary_file_in(&parent.0, "library.metallib", &bytes, |file| {
            let path = Path::new(file);
            assert!(path.is_absolute());
            assert_eq!(path.file_name().unwrap(), "library.metallib");
            let meta = std::fs::symlink_metadata(path).unwrap();
            assert!(meta.is_file());
            assert_eq!(meta.permissions().mode() & 0o777, 0o600);
            let dir = std::fs::symlink_metadata(path.parent().unwrap()).unwrap();
            assert_eq!(dir.permissions().mode() & 0o777, 0o700);
            Ok::<_, ()>(std::fs::read(path).unwrap())
        });
        assert_eq!(read, Ok(Ok(bytes.to_vec())));
        assert_eq!(parent.entries(), 0);
    }

    #[test]
    fn the_file_of_the_system_directory_is_gone_when_the_value_comes_back() {
        let read = with_temporary_file("library.metallib", &[], |file| {
            let path = Path::new(file);
            assert_eq!(
                path.parent().and_then(Path::parent),
                Some(&*std::env::temp_dir())
            );
            assert_eq!(std::fs::read(path).unwrap(), []);
            Ok::<_, ()>(path.to_path_buf())
        });
        let path = read.unwrap().unwrap();
        assert!(!path.exists());
        assert!(!path.parent().unwrap().exists());
    }

    #[test]
    fn a_failed_read_keeps_its_error_and_removes_the_file() {
        let parent = Parent::new("read-fails");
        let read = with_temporary_file_in(&parent.0, NAME, &[1], |_| Err::<(), _>("refused"));
        assert_eq!(read, Ok(Err("refused")));
        assert_eq!(parent.entries(), 0);
        // 読み取りの失敗は、置き場を消せないことより先に返る。
        let read = with_temporary_file_in(&parent.0, NAME, &[1], |file| {
            std::fs::remove_dir_all(Path::new(file).parent().unwrap()).unwrap();
            Err::<(), _>("refused")
        });
        assert_eq!(read, Ok(Err("refused")));
    }

    #[test]
    fn a_panicking_read_removes_the_file() {
        let parent = Parent::new("read-panics");
        let caught = std::panic::catch_unwind(|| {
            with_temporary_file_in(&parent.0, NAME, &[1], |_| -> Result<(), ()> {
                panic!("the read panics")
            })
        });
        assert!(caught.is_err());
        assert_eq!(parent.entries(), 0);
    }

    #[test]
    fn a_file_that_cannot_be_removed_or_made_is_a_failure_without_the_path() {
        let parent = Parent::new("outer-fails");
        let err = with_temporary_file_in(&parent.0, NAME, &[1], |file| {
            std::fs::remove_dir_all(Path::new(file).parent().unwrap()).unwrap();
            Ok::<_, ()>(())
        })
        .unwrap_err();
        assert!(err.starts_with("cannot remove temporary directory: "));
        assert_hides(&err, &parent.0);
        let missing = parent.0.join("missing");
        let err = with_temporary_file_in(&missing, NAME, &[1], |_| -> Result<(), ()> {
            panic!("must not be read")
        })
        .unwrap_err();
        assert!(err.starts_with("cannot create temporary directory: "));
        assert_hides(&err, &parent.0);
    }

    /// 既にある名前（ファイルとシンボリックリンク）には書かず、リンク先にも触れない。
    #[test]
    fn writing_never_follows_or_replaces_an_existing_name() {
        let parent = Parent::new("existing");
        let kept = parent.0.join("kept");
        std::fs::write(&kept, [7]).unwrap();
        for link in [true, false] {
            let scratch = CacheScratch::create_in(&parent.0, NAME).unwrap();
            if link {
                std::os::unix::fs::symlink(&kept, scratch.file()).unwrap();
            } else {
                std::fs::write(scratch.file(), [8]).unwrap();
            }
            let err = scratch.write(&[1, 2]).unwrap_err();
            assert!(err.starts_with("cannot write temporary file: "), "{err}");
            assert_hides(&err, &parent.0);
            let expected = if link { [7] } else { [8] };
            assert_eq!(std::fs::read(scratch.file()).unwrap(), expected);
        }
        assert_eq!(std::fs::read(&kept).unwrap(), [7]);
    }

    #[test]
    fn the_scratch_path_is_replaced_or_the_text_is_refused() {
        let file = "/var/tmp/fandhe-silicon-cache-1-2/library.metallib";
        for (text, expected) in [
            ("Invalid library file", Some("Invalid library file")),
            (
                "cannot open /var/tmp/fandhe-silicon-cache-1-2/library.metallib: bad",
                Some("cannot open library.metallib: bad"),
            ),
            (
                "file:///private/var/tmp/fandhe-silicon-cache-1-2/library.metallib",
                Some("file://library.metallib"),
            ),
            ("in /var/tmp/fandhe-silicon-cache-1-2", None),
            ("/other/fandhe-silicon-cache-1-2/library.metallib", None),
            ("", Some("")),
        ] {
            assert_eq!(
                without_scratch_path(text, file).as_deref(),
                expected,
                "{text}"
            );
        }
    }
}
