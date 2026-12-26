//! パイプラインのキャッシュの中身を Metal とファイル越しに受け渡す一時の置き場（TASK-506 のポインタ）。
//!
//! Metal の binary archive の書き出しはファイルの URL だけを受けるので、バイト列との間に 1 つのファイルを挟む。
//! 置き場は使うたびに新しく作るディレクトリで、所有者だけが触れる権限で作り、使い終わりに中身ごと消す。
//! 失敗の文字列にパスを含めない。`backend_metal` の Metal の側（macOS）と、このファイルの試験（unix）が使う。

use std::os::unix::fs::DirBuilderExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// ディレクトリの名前の、プロセスの中の連番。
static NEXT: AtomicU64 = AtomicU64::new(0);

/// 同じ名前が既にあるときに、次の番号で作り直す回数の上限。
const MAX_ATTEMPTS: u32 = 16;

/// 受け渡しのファイルを 1 つ置くディレクトリ。[`close`](Self::close) か `Drop` で中身ごと消す。
#[derive(Debug)]
pub(crate) struct CacheScratch {
    dir: PathBuf,
    /// 受け渡しのファイルのパス。作った時点ではファイルは無い。
    file: String,
    removed: bool,
}

impl CacheScratch {
    /// OS の一時の場所の下に置き場を作る。
    pub(crate) fn create() -> Result<Self, String> {
        Self::create_in(&std::env::temp_dir())
    }

    /// `parent` の下に置き場を作る。
    ///
    /// `parent` が絶対・UTF-8 でなければ、何も作らずに失敗する。作るのはこの呼び出しで新しくできたディレクトリだけで、
    /// 既にある名前（シンボリックリンクを含む）は使わずに次の番号で作り直す。
    fn create_in(parent: &Path) -> Result<Self, String> {
        if !parent.is_absolute() {
            return Err("temporary directory path is not absolute".into());
        }
        let mut builder = std::fs::DirBuilder::new();
        builder.mode(0o700);
        for _ in 0..MAX_ATTEMPTS {
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            let dir = parent.join(format!(
                "fandhe-silicon-cache-{}-{number}",
                std::process::id()
            ));
            let file = dir
                .join("archive.bin")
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::ffi::OsStrExt as _;
    use std::os::unix::fs::PermissionsExt as _;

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
        let scratch = CacheScratch::create_in(&parent.0).unwrap();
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
        let a = CacheScratch::create_in(&parent.0).unwrap();
        let b = CacheScratch::create_in(&parent.0).unwrap();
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
                    .join(format!("fandhe-silicon-cache-{}-{n}", std::process::id()))
            })
            .collect();
        for (i, path) in taken.iter().enumerate() {
            if i % 2 == 0 {
                std::os::unix::fs::symlink(&target.0, path).unwrap();
            } else {
                std::fs::create_dir(path).unwrap();
            }
        }
        let scratch = CacheScratch::create_in(&parent.0).unwrap();
        assert!(!taken.contains(&scratch.dir));
        scratch.close().unwrap();
        assert_eq!(parent.entries(), taken.len());
        assert_eq!(std::fs::read(&kept).unwrap(), [7]);
    }

    #[test]
    fn drop_and_close_remove_the_contents() {
        let parent = Parent::new("remove");
        for close in [true, false] {
            let scratch = CacheScratch::create_in(&parent.0).unwrap();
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
        let scratch = CacheScratch::create_in(&parent.0).unwrap();
        std::fs::remove_dir(&scratch.dir).unwrap();
        let err = scratch.close().unwrap_err();
        assert!(err.starts_with("cannot remove temporary directory: "));
        assert_hides(&err, &parent.0);
    }

    #[test]
    fn unusable_parents_fail_without_creating_anything() {
        assert_eq!(
            CacheScratch::create_in(Path::new("relative")).unwrap_err(),
            "temporary directory path is not absolute"
        );
        let parent = Parent::new("unusable");
        let not_utf8 = parent.0.join(std::ffi::OsStr::from_bytes(b"\xff"));
        // macOS のファイルシステムは UTF-8 でない名前を作らせない。作れなくても、期待の文字列が「作ろうとする前に断った」ことを示す。
        let made = std::fs::create_dir(&not_utf8).is_ok();
        assert!(made || cfg!(target_os = "macos"));
        assert_eq!(
            CacheScratch::create_in(&not_utf8).unwrap_err(),
            "temporary directory path is not valid UTF-8"
        );
        if made {
            assert_eq!(std::fs::read_dir(&not_utf8).unwrap().count(), 0);
        }
        assert_eq!(parent.entries(), usize::from(made));
        let err = CacheScratch::create_in(&parent.0.join("missing")).unwrap_err();
        assert!(err.starts_with("cannot create temporary directory: "));
        assert_hides(&err, &parent.0);
    }

    /// 失敗の文字列に、親のパスも置き場の名前も出ない。
    fn assert_hides(text: &str, parent: &Path) {
        assert!(!text.contains(parent.to_str().unwrap()), "{text}");
        assert!(!text.contains("fandhe-silicon-cache"), "{text}");
    }
}
