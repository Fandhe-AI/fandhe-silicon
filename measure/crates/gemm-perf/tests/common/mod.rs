//! `tests/*.rs` が共有する作業ディレクトリ。
//!
//! `CARGO_TARGET_TMPDIR` の下に新しく作る（名前が在れば通し番号を変える）。予測できる名前を
//! 再帰で消さないので、作ったディレクトリは残す（`cargo clean` が片づける）。

use std::os::unix::fs::DirBuilderExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

static SEQUENCE: AtomicU32 = AtomicU32::new(0);

/// 試験ごとに新しい空のディレクトリを作って返す。
pub fn work_dir(tag: &str) -> PathBuf {
    let parent = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    std::fs::create_dir_all(&parent).unwrap();
    for _ in 0..1000 {
        let n = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let dir = parent.join(format!("gemm-perf-{tag}-{}-{n}", std::process::id()));
        match std::fs::DirBuilder::new().mode(0o700).create(&dir) {
            Ok(()) => return dir,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => panic!("cannot create a work directory: {e}"),
        }
    }
    panic!("no free work directory name");
}
