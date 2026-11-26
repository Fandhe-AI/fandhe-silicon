//! 試験が使う一時ディレクトリの共有の部品（TASK-2950・Issue #8400 のポインタ）。
//!
//! `std::env::temp_dir()` の実パスの下に、`DirBuilder`（再帰なし・名前が既にあれば失敗・作成時から mode `0o700`）で
//! 新しいディレクトリを作る。名前が衝突したら通し番号を変えてやり直し、前からあったディレクトリは消さず・使わない。
//!
//! 作る前に、親（一時ディレクトリの実パス）とその祖先がすべて、自分と root 以外に名前を差し替えられない場所であることを
//! 出力先の祖先と同じ規則（`outdir::judge_dir`。持ち主が自分か root、group・other の書き込みのビットが無いか sticky）で
//! 確かめ、満たさなければ panic する。これで、作ったディレクトリを他人が改名して同じ名前に別のものを置くことはできない。
//! macOS では、拡張の ACL が付いていないことも出力先の確認と同じ部品（`outdir::dir_has_acl`）で確かめる。
//! 片づけは `Drop` で、そのパスがまだ作ったときのディレクトリ（同じ dev・inode）のときだけ再帰で消す。

use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

/// 名前の通し番号（同じプロセスの中の衝突を避ける。別のプロセスは pid で分かれる）。
static SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// 名前を試す回数の上限（衝突だけで増える）。
const ATTEMPTS: u32 = 1000;

/// 自分で作った一時ディレクトリ。`Drop` で、自分が作ったこのディレクトリだけを消す。
pub(crate) struct TempDir(pub(crate) PathBuf, (u64, u64));

/// 一時ディレクトリの実パスを返す。そのパスと祖先が、自分と root 以外に名前を差し替えられない場所でなければ panic する。
///
/// 確かめるのはプロセスで 1 回だけ。uid（`outdir::own_uid`）と macOS の拡張の ACL（`outdir::dir_has_acl`）は出力先の確認と
/// 同じ部品で読み、どちらも子を起動するので、子を起動する試験の錠（`process_tests::real_process_guard`）の中で行う。
/// 錠は初期化に入る前に取る（錠を持つスレッドが初期化の完了を待ち、初期化する側が錠を待つ形にしない）。
fn safe_parent() -> PathBuf {
    static PARENT: OnceLock<PathBuf> = OnceLock::new();
    if let Some(parent) = PARENT.get() {
        return parent.clone();
    }
    let _serial = crate::process_tests::real_process_guard();
    PARENT
        .get_or_init(|| {
            let parent = std::fs::canonicalize(std::env::temp_dir())
                .expect("cannot resolve the temporary directory");
            let uid = crate::outdir::own_uid().expect("cannot read the own uid");
            for dir in parent.ancestors() {
                let meta =
                    std::fs::symlink_metadata(dir).expect("cannot inspect the temporary directory");
                crate::outdir::judge_dir(uid, meta.uid(), meta.mode(), meta.is_dir(), true)
                    .unwrap_or_else(|reason| {
                        panic!("the temporary directory is not safe: {reason:?}")
                    });
                let acl = crate::outdir::dir_has_acl(dir).unwrap_or_else(|reason| {
                    panic!("cannot check the temporary directory: {reason:?}")
                });
                assert!(!acl, "the temporary directory has an extended ACL");
            }
            parent
        })
        .clone()
}

/// ディレクトリの身元（dev・inode）。
fn id_of(path: &Path) -> Option<(u64, u64)> {
    std::fs::symlink_metadata(path)
        .ok()
        .filter(std::fs::Metadata::is_dir)
        .map(|m| (m.dev(), m.ino()))
}

impl TempDir {
    /// 新しいディレクトリを作る。名前が既にあれば別の通し番号で試し、尽きたら panic する。
    pub(crate) fn new(tag: &str) -> Self {
        let parent = safe_parent();
        for _ in 0..ATTEMPTS {
            let n = SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let dir = parent.join(format!("fsil-{tag}-{}-{n}", std::process::id()));
            match std::fs::DirBuilder::new().mode(0o700).create(&dir) {
                Ok(()) => {
                    let id = id_of(&dir).expect("cannot inspect the created directory");
                    return Self(dir, id);
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => panic!("cannot create a temporary directory: {e}"),
            }
        }
        panic!("no unused temporary directory name");
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        // 作ったときと同じディレクトリのときだけ消す。消せなくても試験の結果は変えない。
        if id_of(&self.0) == Some(self.1) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

#[test]
fn a_temporary_directory_is_private_from_creation() {
    let dir = TempDir::new("mode");
    let meta = std::fs::symlink_metadata(&dir.0).unwrap();
    assert!(meta.is_dir());
    assert_eq!(meta.mode() & 0o7777, 0o700);
    // uid を読む子の起動も、子を起動する試験の錠の中で行う。
    let _serial = crate::process_tests::real_process_guard();
    assert_eq!(Some(meta.uid()), crate::outdir::own_uid());
}

#[test]
fn a_directory_put_in_place_of_the_created_one_is_not_removed() {
    // 元の名前も移動先も、この試験が新しく作った親の中に置く（前からあるエントリに触れない）。
    let outer = TempDir::new("swap");
    let path = outer.0.join("made");
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&path)
        .unwrap();
    let dir = TempDir(path.clone(), id_of(&path).unwrap());
    let moved = outer.0.join("moved");
    std::fs::rename(&path, &moved).unwrap();
    std::fs::create_dir(&path).unwrap();
    std::fs::write(path.join("keep"), b"keep").unwrap();
    drop(dir);
    // 置かれた別のディレクトリは消さない（作ったディレクトリとは身元が違う）。
    assert_eq!(std::fs::read(path.join("keep")).unwrap(), b"keep");
    assert!(moved.is_dir());
}
