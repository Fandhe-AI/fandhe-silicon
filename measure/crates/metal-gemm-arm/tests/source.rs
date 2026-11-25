//! `source` module の純粋な関数と定数の試験（TASK-1008 のポインタ）。値は合成のものだけ。

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use fandhe_silicon_core::hash::sha256_bytes;
use measure_metal_gemm_arm::source::{
    GEMM_SOURCE_PATH, GEMM_SOURCE_SHA256, MAX_SOURCE_BYTES, SOURCE_REV, SourceError, load_source,
    load_source_against, verify_source, verify_source_against,
};

/// 名前の通し番号（同じプロセスの中の衝突を避ける。別のプロセスは pid で分かれる）。
static SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// 試験ごとの専用のディレクトリ。`CARGO_TARGET_TMPDIR` の実パスの下に、既にある名前を使わずに新しく作る（`create_dir`。
/// 名前が既にあれば通し番号を変えてやり直す）。フィクスチャはこの中だけに作る。
///
/// Unix では、作った後に、親（`CARGO_TARGET_TMPDIR` の実パス）とその祖先がすべて、持ち主が自分（作ったディレクトリの
/// 持ち主）か root で、group・other の書き込みのビットが無いか sticky であること（自分と root 以外に名前を差し替えられない
/// 場所）を確かめ、満たさなければ作ったディレクトリだけを消して panic する。
/// `Drop` は、パスがまだ作ったときのディレクトリ（Unix では同じ dev・inode）のときだけ、[`Fixture::path`] で払い出した
/// 名前を 1 つずつ（再帰せずに）消してから、空のディレクトリを消す（試験が作っていないものは消さない）。
struct Fixture {
    dir: PathBuf,
    id: Option<(u64, u64)>,
    names: RefCell<Vec<String>>,
}

/// ディレクトリの身元（Unix は dev・inode。ほかの OS は見分けない）。
fn dir_id(path: &Path) -> Option<(u64, u64)> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        fs::symlink_metadata(path)
            .ok()
            .filter(fs::Metadata::is_dir)
            .map(|m| (m.dev(), m.ino()))
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        None
    }
}

/// 親とその祖先が、自分と root 以外に名前を差し替えられない場所か（Unix だけ。ほかの OS は確かめない）。
fn parent_is_safe(parent: &Path, created: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let Ok(me) = fs::symlink_metadata(created).map(|m| m.uid()) else {
            return false;
        };
        parent.ancestors().all(|dir| {
            fs::symlink_metadata(dir).is_ok_and(|m| {
                m.is_dir()
                    && (m.uid() == me || m.uid() == 0)
                    && (m.mode() & 0o022 == 0 || m.mode() & 0o1000 != 0)
            })
        })
    }
    #[cfg(not(unix))]
    {
        let _ = (parent, created);
        true
    }
}

impl Fixture {
    fn new(tag: &str) -> Self {
        let base = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
        fs::create_dir_all(&base).unwrap();
        let base = fs::canonicalize(&base).unwrap();
        for _ in 0..1000 {
            let n = SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let dir = base.join(format!("source-{tag}-{}-{n}", std::process::id()));
            match fs::create_dir(&dir) {
                Ok(()) => {
                    if !parent_is_safe(&base, &dir) {
                        let _ = fs::remove_dir(&dir);
                        panic!("the fixture parent can be replaced by others");
                    }
                    return Self {
                        id: dir_id(&dir),
                        dir,
                        names: RefCell::new(Vec::new()),
                    };
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => panic!("cannot create a fixture directory: {e}"),
            }
        }
        panic!("no unused fixture directory name");
    }

    /// この試験の専用のディレクトリの中のパス。名前を覚えておき、`Drop` でその名前だけを消す。
    fn path(&self, name: &str) -> PathBuf {
        self.names.borrow_mut().push(name.to_owned());
        self.dir.join(name)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // 作ったときと同じディレクトリでなければ何も消さない。消せなくても試験の結果は変えない。
        if dir_id(&self.dir) != self.id {
            return;
        }
        for name in self.names.borrow().iter() {
            let path = self.dir.join(name);
            if fs::remove_file(&path).is_err() {
                let _ = fs::remove_dir(&path);
            }
        }
        let _ = fs::remove_dir(&self.dir);
    }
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
        load_source(&Fixture::new("missing").path("never-created")),
        Err(SourceError::Unreadable)
    );
}

#[test]
fn load_source_directory_is_unreadable() {
    let fixture = Fixture::new("dir");
    let dir = fixture.path("dir");
    fs::create_dir(&dir).unwrap();
    assert_eq!(load_source(&dir), Err(SourceError::Unreadable));
}

#[test]
fn load_source_synthetic_content_mismatches() {
    let fixture = Fixture::new("synthetic");
    let p = fixture.path("synthetic-file");
    fs::write(&p, b"synthetic content").unwrap();
    assert_eq!(load_source(&p), Err(SourceError::DigestMismatch));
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

    let fixture = Fixture::new("fifo");
    let path = fixture.path("fifo");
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
    let (against, plain) = got.expect("opening a FIFO must not block");
    assert_eq!(against, Err(SourceError::Unreadable));
    assert_eq!(plain, Err(SourceError::Unreadable));
}

/// ディレクトリ・無いパスは拒む（開いた後の記述子の種別の検査を正にしても変わらない）。
#[test]
fn a_directory_and_a_missing_path_are_unreadable() {
    let fixture = Fixture::new("a-directory");
    let dir = fixture.path("a-directory");
    fs::create_dir(&dir).unwrap();
    assert_eq!(
        load_source_against(&dir, &GEMM_SOURCE_SHA256),
        Err(SourceError::Unreadable)
    );
    assert_eq!(load_source(&dir), Err(SourceError::Unreadable));
    assert_eq!(
        load_source_against(&fixture.path("never-created"), &GEMM_SOURCE_SHA256),
        Err(SourceError::Unreadable)
    );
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
    use measure_metal_gemm_arm::source::{ensure_regular_file, open_for_read};
    use std::process::Command;
    use std::sync::mpsc;
    use std::time::Duration;

    let fixture = Fixture::new("fifo-recheck");
    let path = fixture.path("fifo");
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
    let opened = got.expect("opening a FIFO with O_NONBLOCK must not block");
    let rechecked =
        opened.expect("the FIFO must be opened so that the recheck runs on its descriptor");
    assert_eq!(rechecked, Err(SourceError::Unreadable));
}

/// 試験の専用のディレクトリが別のディレクトリに置き換わっていたら、片づけは何も消さない。
#[cfg(unix)]
#[test]
fn a_fixture_directory_put_in_place_of_the_created_one_is_not_removed() {
    let fixture = Fixture::new("swap");
    let path = fixture.dir.clone();
    let named = fixture.path("keep");
    let moved = path.with_file_name(format!(
        "{}-moved",
        path.file_name().unwrap().to_str().unwrap()
    ));
    fs::rename(&path, &moved).unwrap();
    fs::create_dir(&path).unwrap();
    fs::write(&named, b"keep").unwrap();
    drop(fixture);
    // 置かれた別のディレクトリと、その中の払い出した名前のファイルは消さない。
    assert_eq!(fs::read(&named).unwrap(), b"keep");
    fs::remove_file(&named).unwrap();
    fs::remove_dir(&path).unwrap();
    fs::remove_dir(&moved).unwrap();
}
