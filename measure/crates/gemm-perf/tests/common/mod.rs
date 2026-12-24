//! `tests/*.rs` が共有する作業ディレクトリ。
//!
//! `CARGO_TARGET_TMPDIR` の下に新しく作る（名前が在れば通し番号を変える）。予測できる名前を
//! 再帰で消さないので、作ったディレクトリは残す（`cargo clean` が片づける）。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

static SEQUENCE: AtomicU32 = AtomicU32::new(0);

/// mode 0700 で 1 段のディレクトリを作る。
#[cfg(unix)]
fn create_private_dir(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new().mode(0o700).create(path)
}

/// mode の無い環境では指定せずに作る。
#[cfg(not(unix))]
fn create_private_dir(path: &Path) -> std::io::Result<()> {
    std::fs::create_dir(path)
}

/// 試験ごとに新しい空のディレクトリを作って返す。
pub fn work_dir(tag: &str) -> PathBuf {
    let parent = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    std::fs::create_dir_all(&parent).unwrap();
    for _ in 0..1000 {
        let n = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let dir = parent.join(format!("gemm-perf-{tag}-{}-{n}", std::process::id()));
        match create_private_dir(&dir) {
            Ok(()) => return dir,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => panic!("cannot create a work directory: {e}"),
        }
    }
    panic!("no free work directory name");
}
