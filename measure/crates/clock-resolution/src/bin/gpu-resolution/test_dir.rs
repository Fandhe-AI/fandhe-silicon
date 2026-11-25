//! 試験が使う一時ディレクトリの共有の部品（TASK-2950・Issue #8400 のポインタ）。
//!
//! `std::env::temp_dir()` の下に、`create_dir`（再帰なし・名前が既にあれば失敗）で新しいディレクトリを作る。名前が衝突したら
//! 通し番号を変えてやり直し、前からあったディレクトリは消さず・使わない。片づけは、自分で作れたディレクトリだけを `Drop` で行う。

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

/// 名前の通し番号（同じプロセスの中の衝突を避ける。別のプロセスは pid で分かれる）。
static SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// 名前を試す回数の上限（衝突だけで増える）。
const ATTEMPTS: u32 = 1000;

/// 自分で作った一時ディレクトリ。`Drop` で、自分が作ったこのディレクトリだけを消す。
pub(crate) struct TempDir(pub(crate) PathBuf);

impl TempDir {
    /// 新しいディレクトリを作る。名前が既にあれば別の通し番号で試し、尽きたら panic する。
    pub(crate) fn new(tag: &str) -> Self {
        for _ in 0..ATTEMPTS {
            let n = SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("fsil-{tag}-{}-{n}", std::process::id()));
            match std::fs::create_dir(&dir) {
                Ok(()) => return Self(dir),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => panic!("cannot create a temporary directory: {e}"),
            }
        }
        panic!("no unused temporary directory name");
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        // 自分で作れたディレクトリだけを消す。消せなくても試験の結果は変えない。
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
