//! 記録の 1 ファイルを、書き切ってから最終のパスへ公開する部品（TASK-2950・Issue #8400 のポインタ）。
//!
//! `gpu` module の `run_with` が記録を書くときだけ使う。共有の `measure_perf::write_new`（最終のパスへ直に
//! `create_new` する）は変えず、この bin の中だけで、書きかけのファイルが最終のパスに現れない形にする。
//!
//! 手順は、出力のディレクトリの中に作業用のディレクトリを作り（`mode(0o700)`・再帰しない・名前が既にあれば失敗）、
//! その中の一時のファイルへ `create_new` で書いて `sync_all` し、最終のパスへ `hard_link` で公開（既にあれば失敗する
//! ので上書きしない）してから、片づける（`remove_dir_all` は使わない）。失敗したときも同じ片づけをして、元の誤りを返す。
//!
//! 名前は最終の名前と関係のない、他に存在しえない長い乱数の 16 進（128 ビット）を `OsString` で組む（`to_str` を使わない）。
//! 乱数の出どころは `std::collections::hash_map::RandomState`（std が OS の乱数で種を作る）で、`unsafe` も依存も足さない。
//! 最終の名前が非 UTF-8 でも長くても、一時の側の名前で失敗しない。中断で残った作業用のディレクトリは、別の名前を使う
//! 次の実行を妨げず、この部品は消さない。出力先にハードリンクを作れることを要する。
//!
//! 片づけは、自分が作ったと照らせたものしか消さない。作った直後に作業用のディレクトリ（`symlink_metadata`）と一時の
//! ファイル（開いた記述子の `metadata()`）の dev・ino を取り、消す前に `symlink_metadata` で読み直して、リンクでなく
//! dev・ino が一致するときだけ消す。一致しなければ消さずに残し、誤りは元の誤りのまま返す。ファイルシステムによる持ち主・
//! 権限の強制が効かない場所で、名前を別の場所のリンクに差し替えられても、他の場所のファイルを消さない。

use std::collections::hash_map::RandomState;
use std::ffi::OsString;
use std::fs::{DirBuilder, Metadata, OpenOptions};
use std::hash::{BuildHasher, Hasher};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// 乱数の入力に混ぜる通し番号（同じプロセスの中で入力を分ける。名前の安全は乱数の側にある）。
static SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// 作業用のディレクトリの名前を試す回数（名前の衝突だけで増える）。
const NAME_ATTEMPTS: u32 = 16;

/// 128 ビットの乱数の 16 進（32 文字）。
///
/// `RandomState` の種は std が OS の乱数（Linux は `getrandom`、macOS は `CCRandomGenerateBytes`）で作る。
/// 種の違う 2 つのハッシュ（pid と通し番号を入力に加える）の 64 ビットを並べる。
fn random_hex() -> String {
    let n = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let word = |salt: u64| {
        let mut hasher = RandomState::new().build_hasher();
        hasher.write_u64(salt);
        hasher.write_u32(std::process::id());
        hasher.write_u64(n);
        hasher.finish()
    };
    format!("{:016x}{:016x}", word(0), word(1))
}

/// 作業用のディレクトリを作る親（最終のパスのディレクトリ。パスが名前だけなら今のディレクトリ）。
fn parent_of(final_path: &Path) -> PathBuf {
    match final_path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

/// 作業用のディレクトリの名前。最終の名前とは無関係で、`.w` と乱数の 16 進。
fn work_name() -> OsString {
    OsString::from(format!(".w{}", random_hex()))
}

/// 一時のファイルの名前。作業用のディレクトリの中の、乱数の 16 進。
fn temp_name() -> OsString {
    OsString::from(format!("t{}", random_hex()))
}

/// 作った直後に取った身元（デバイスと inode）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Identity {
    dev: u64,
    ino: u64,
}

impl Identity {
    fn of(meta: &Metadata) -> Self {
        Self {
            dev: meta.dev(),
            ino: meta.ino(),
        }
    }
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

/// 自分が作った作業用のディレクトリ。
#[derive(Debug)]
struct WorkDir {
    path: PathBuf,
    id: Identity,
}

/// 作業用のディレクトリを作る（`mode(0o700)`・再帰しない）。名前が衝突したときだけ名前を変えてやり直す。
fn create_work_dir(parent: &Path) -> io::Result<WorkDir> {
    create_work_dir_with(
        parent,
        std::iter::repeat_with(work_name).take(NAME_ATTEMPTS as usize),
    )
}

/// [`create_work_dir`] の、試す名前の列を引数に取る版（試験が、すべての名前が衝突する場合を作るために使う）。
fn create_work_dir_with(
    parent: &Path,
    names: impl Iterator<Item = OsString>,
) -> io::Result<WorkDir> {
    for name in names {
        let dir = parent.join(name);
        let mut builder = DirBuilder::new();
        builder.recursive(false);
        builder.mode(0o700);
        match builder.create(&dir) {
            Ok(()) => {
                // 作った直後の身元（リンクをたどらない）。
                let id = Identity::of(&std::fs::symlink_metadata(&dir)?);
                return Ok(WorkDir { path: dir, id });
            }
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

/// 確保した作業用のディレクトリの中で書いて公開し、成否に関わらず、自分が作ったと照らせたものだけを片づける。
fn publish_in(work: &WorkDir, final_path: &Path, bytes: &[u8]) -> Result<(), PublishError> {
    let temp = work.path.join(temp_name());
    let mut temp_id = None;
    let result = write_and_link(&temp, &mut temp_id, final_path, bytes);
    cleanup(work, &temp, temp_id);
    result
}

/// 一時のファイルへ書き切って `sync_all` し、最終のパスへ `hard_link` する。作った直後の身元を `temp_id` に残す。
fn write_and_link(
    temp: &Path,
    temp_id: &mut Option<Identity>,
    final_path: &Path,
    bytes: &[u8],
) -> Result<(), PublishError> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(temp)
        .map_err(PublishError::Work)?;
    // 作った直後に、開いた記述子から身元を取る（パスを引き直さない）。
    *temp_id = Some(Identity::of(&file.metadata().map_err(PublishError::Work)?));
    file.write_all(bytes).map_err(PublishError::Work)?;
    file.sync_all().map_err(PublishError::Work)?;
    drop(file);
    std::fs::hard_link(temp, final_path).map_err(PublishError::Publish)
}

/// `path` が、リンクでなく、`kind` の種別で、身元が `id` と一致するか（`symlink_metadata` で読み直す）。
fn is_ours(path: &Path, id: Identity, want_dir: bool) -> bool {
    match std::fs::symlink_metadata(path) {
        Ok(meta) => {
            let kind_ok = if want_dir {
                meta.file_type().is_dir()
            } else {
                meta.file_type().is_file()
            };
            kind_ok && !meta.file_type().is_symlink() && Identity::of(&meta) == id
        }
        Err(_) => false,
    }
}

/// 片づけ。作業用のディレクトリと一時のファイルを、身元が照らせたものだけ消す。片づけの失敗は記録の成否を変えない。
///
/// 作業用のディレクトリが自分のものと照らせなければ、何も消さない（中のファイルも、リンク先も）。一時のファイルが
/// 自分のものと照らせなければ、そのファイルは消さずに残す。`remove_dir` は空のディレクトリしか消さない。
fn cleanup(work: &WorkDir, temp: &Path, temp_id: Option<Identity>) {
    if !is_ours(&work.path, work.id, true) {
        return;
    }
    if let Some(id) = temp_id
        && is_ours(temp, id, false)
    {
        let _ = std::fs::remove_file(temp);
    }
    // 消す直前にもう一度、作業用のディレクトリを照らす。
    if is_ours(&work.path, work.id, true) {
        let _ = std::fs::remove_dir(&work.path);
    }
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
        let mode = std::fs::metadata(&work.path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
        // 親が無ければ作らずに失敗する（再帰しない）。
        let err = create_work_dir(&dir.0.join("absent")).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
    }

    /// 作業用のディレクトリと、その中の一時のファイル（中身あり）を、片づけの試験のために作る。
    fn work_with_temp(parent: &Path) -> (WorkDir, PathBuf, Identity) {
        let work = create_work_dir(parent).unwrap();
        let temp = work.path.join(temp_name());
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
            .unwrap();
        let id = Identity::of(&file.metadata().unwrap());
        (work, temp, id)
    }

    #[test]
    fn the_cleanup_removes_what_it_created_and_nothing_else() {
        let dir = TempDir::new("pub-clean");
        let (work, temp, id) = work_with_temp(&dir.0);
        cleanup(&work, &temp, Some(id));
        assert!(names(&dir.0).is_empty());
    }

    /// 作業用のディレクトリの入口が、同じ名前のファイルを持つおとりのディレクトリへのリンクに差し替わっていても、
    /// おとりのファイルを消さない。
    #[test]
    fn a_work_directory_swapped_for_a_link_does_not_remove_the_decoys_file() {
        let dir = TempDir::new("pub-swap-dir");
        let decoy_parent = TempDir::new("pub-decoy");
        let (work, temp, id) = work_with_temp(&dir.0);
        // 作った本物を退け、同じ名前をおとり（同じ名前のファイルを持つ）へのリンクにする。
        let temp_name = temp.file_name().unwrap().to_owned();
        let decoy = decoy_parent.0.join("decoy");
        std::fs::create_dir(&decoy).unwrap();
        std::fs::write(decoy.join(&temp_name), b"precious").unwrap();
        std::fs::remove_file(&temp).unwrap();
        std::fs::remove_dir(&work.path).unwrap();
        std::os::unix::fs::symlink(&decoy, &work.path).unwrap();
        cleanup(&work, &temp, Some(id));
        assert_eq!(std::fs::read(decoy.join(&temp_name)).unwrap(), b"precious");
        assert!(
            std::fs::symlink_metadata(&work.path)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert!(decoy.is_dir());
    }

    /// 作業用のディレクトリが別のディレクトリ（別の inode）に差し替わっていても、中を消さない。
    #[test]
    fn a_work_directory_replaced_by_another_directory_is_left_alone() {
        let dir = TempDir::new("pub-swap-other");
        let (work, temp, id) = work_with_temp(&dir.0);
        let temp_name = temp.file_name().unwrap().to_owned();
        // 本物を別の名前へ退けてから、同じ名前に別のディレクトリを置く（両方が同時に在るので inode は必ず違う）。
        let moved = dir.0.join("moved");
        std::fs::rename(&work.path, &moved).unwrap();
        std::fs::create_dir(&work.path).unwrap();
        std::fs::write(work.path.join(&temp_name), b"other").unwrap();
        cleanup(&work, &temp, Some(id));
        assert_eq!(std::fs::read(work.path.join(&temp_name)).unwrap(), b"other");
        assert!(moved.join(&temp_name).exists());
    }

    /// 一時のファイルを別の inode に差し替えても、消さずに残す（作業用のディレクトリは空でないので消えない）。
    #[test]
    fn a_temporary_file_replaced_by_another_inode_is_not_removed() {
        let dir = TempDir::new("pub-swap-file");
        let (work, temp, id) = work_with_temp(&dir.0);
        // 別のファイルを作ってから上に被せる（元の inode が先に解放されて番号が再利用されることを避ける）。
        let other = work.path.join("other");
        std::fs::write(&other, b"not mine").unwrap();
        std::fs::rename(&other, &temp).unwrap();
        cleanup(&work, &temp, Some(id));
        assert_eq!(std::fs::read(&temp).unwrap(), b"not mine");
        assert!(work.path.is_dir());
    }

    #[test]
    fn the_names_are_long_random_hex_and_differ_every_time() {
        let a = random_hex();
        let b = random_hex();
        assert_eq!(a.len(), 32);
        assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
        assert!(work_name().to_str().unwrap().starts_with(".w"));
        assert!(temp_name().to_str().unwrap().starts_with('t'));
    }
}
