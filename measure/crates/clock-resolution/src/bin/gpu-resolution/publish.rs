//! 記録の 1 ファイルを、書き切ってから最終の名前へ公開する部品（TASK-2950・Issue #8400 のポインタ）。
//!
//! `gpu` module の `run_with` が記録を書くときだけ使う。共有の `measure_perf::write_new`（最終のパスへ直に
//! `create_new` する）は変えず、この bin の中だけで、書きかけのファイルが最終の名前に現れない形にする。
//!
//! 呼び手（[`crate::outdir::SecuredDir::pin`]）が検査したディレクトリへ cwd を固定した後に呼ぶ。`base` は本番では `.`
//! （固定したディレクトリ）で、操作はすべて `base` の下の **1 部品の名前**だけで行う（2 部品の名前は中間を差し替えられるので使わない）。
//! 試験は `base` に実パスを渡して、cwd を変えずに同じ処理を流す。
//!
//! 手順は、`base` の中に一時のファイルを `create_new`（`mode(0o600)`）で直に作り、書いて `sync_all` し、最終の名前へ
//! `hard_link` で公開（既にあれば失敗するので上書きしない）して、最終の名前の `symlink_metadata` の dev・ino が書いた
//! 記述子の身元と一致しリンクでないことを確かめ、最後に `base` を開いて同期する（最終の名前の項目を書き切る。できなければ
//! 最終の名前を有効な記録として残したまま失敗）。一致しなければ最終の名前は消さずに失敗にする。書いた記述子は公開の確かめが
//! 済むまで開いたまま持つ（inode の番号が再利用されない）。公開したファイルの mode は、開いた記述子に `set_permissions` で
//! 当てた `0o600`（umask に依らない。当てられなければ公開しない）。
//!
//! この部品は、名前を指定したファイルを一切消さない。一時のファイルは、成功のときも失敗のときも残す（成功のときは、記録と
//! 同じ中身のハードリンク）。消すのは実行者。身元を確かめてから名前で消す形は、確かめと消すの間に同じ uid の別のプロセスが
//! 名前を差し替えると、別のファイルを消しうるので採らない。
//!
//! 一時のファイルの名前は `.` で始まり `.json` で終わらない、衝突を避けるための 32 桁の 16 進。値の出どころは
//! `std::collections::hash_map::RandomState` のハッシュ（std が OS の乱数で作った種を使う）で、`unsafe` も依存も足さない。
//! 名前の排他は乱数の強さに頼らず、`create_new` で確保する（既にある名前なら作らずに別の名前でやり直す）。
//! 最終の名前が非 UTF-8 でも長くても、一時の側の名前で失敗しない。残った一時のファイルは次の実行を妨げない。
//! 出力先にハードリンクを作れることを要する。

use std::collections::hash_map::RandomState;
use std::ffi::{OsStr, OsString};
use std::fs::{Metadata, OpenOptions};
use std::hash::{BuildHasher, Hasher};
use std::io::{self, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

/// ハッシュの入力に混ぜる通し番号（同じプロセスの中で入力を分ける。名前の排他は `create_new` が確保する）。
static SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// 一時のファイルの名前を試す回数（名前の衝突だけで増える）。
const NAME_ATTEMPTS: u32 = 16;

/// 衝突を避けるための名前の 16 進（32 文字）。
///
/// `RandomState` の種は std が OS の乱数（Linux は `getrandom`、macOS は `CCRandomGenerateBytes`）で作る。std は同じスレッドの
/// 中で種を使い回し、呼ぶごとに鍵を変えるだけなので、2 つの `RandomState` のハッシュ（pid と通し番号を入力に加える）の
/// 64 ビットを並べても、128 ビットの乱数の強さは導けない。名前は衝突を避けるためのもので、排他は `create_new` が確保する。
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

/// 一時のファイルの名前。`.` で始まり `.json` で終わらず、最終の名前と無関係。
fn temp_name() -> OsString {
    OsString::from(format!(".t{}", random_hex()))
}

/// 作った直後に取った身元（デバイスと inode）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Identity {
    dev: u64,
    ino: u64,
}

impl Identity {
    pub(crate) fn of(meta: &Metadata) -> Self {
        Self {
            dev: meta.dev(),
            ino: meta.ino(),
        }
    }
}

/// 公開の失敗。
///
/// 呼び手は、公開の側の `AlreadyExists`（最終の名前が既にある）だけを「記録が既にある」にする。
#[derive(Debug)]
pub(crate) enum PublishError {
    /// 一時のファイルを作れない・書けない（最終の名前には何もできていない）。
    Work(io::Error),
    /// 最終の名前への公開（`hard_link`）に失敗した。
    Publish(io::Error),
    /// 公開した最終の名前の身元が、書いたファイルと一致しない（リンクに差し替わった等）。最終の名前は消さずに残す。
    Mismatch,
    /// 公開と身元の確かめの後に、ディレクトリ（最終の名前を足したもの）を同期できなかった。最終の名前は残り、中身は
    /// 書き切って同期済みで身元も確かめた後なので、有効な記録のまま。欠けるのは、障害の後に名前が残る保証だけ（障害で
    /// 名前が消えれば、記録も無くなる）。
    Sync(io::Error),
}

/// `bytes` を `base` の下の最終の名前 `name`（1 部品）へ新しいファイルとして公開する。
/// 最終の名前が既にあれば `Publish(AlreadyExists)` で、中身は変えない。一時のファイルは、どの結果でも消さずに残す。
/// 公開して身元を確かめた後に、ディレクトリを同期してから成功を返す（同期の失敗は `Sync` で、最終の名前は有効な記録として残る）。
pub(crate) fn publish_new(base: &Path, name: &OsStr, bytes: &[u8]) -> Result<(), PublishError> {
    let (temp, mut file) = create_temp(base).map_err(PublishError::Work)?;
    // 作った直後に、開いた記述子から身元を取る（パスを引き直さない）。
    let id = Identity::of(&file.metadata().map_err(PublishError::Work)?);
    restrict(&file).map_err(PublishError::Work)?;
    file.write_all(bytes)
        .and_then(|()| file.sync_all())
        .map_err(PublishError::Work)?;
    // 記述子は公開の確かめが済むまで開いたまま持つ（`file` はこの関数の終わりで閉じる）。
    link_and_verify(&base.join(&temp), &base.join(name), id)?;
    // 最終の名前を足したディレクトリの項目を同期してから成功を返す（ファイルの中身は公開の前に同期済み）。
    sync_dir(base).map_err(PublishError::Sync)
}

/// ディレクトリ `dir` を開いて同期する（項目の追加を記憶装置へ書き切る）。
fn sync_dir(dir: &Path) -> io::Result<()> {
    std::fs::File::open(dir)?.sync_all()
}

/// 開いた記述子に `0o600` を当てる（umask に依らない）。
fn restrict(file: &std::fs::File) -> io::Result<()> {
    file.set_permissions(std::fs::Permissions::from_mode(0o600))
}

/// 一時のファイルを `create_new`（`mode(0o600)`）で作る。名前が衝突したときだけ名前を変えてやり直す。
fn create_temp(base: &Path) -> io::Result<(OsString, std::fs::File)> {
    for _ in 0..NAME_ATTEMPTS {
        let name = temp_name();
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(base.join(&name))
        {
            Ok(f) => return Ok((name, f)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::from(io::ErrorKind::AlreadyExists))
}

/// 一時のファイルを最終の名前へ `hard_link` し、最終の名前の身元が `id` と一致しリンクでないことを確かめる。
///
/// 一時の名前がリンクに差し替わっていると、`hard_link` はリンクそのものを公開する環境がある。最終の名前の身元が違えば、
/// 最終の名前は消さずに [`PublishError::Mismatch`]（リンク先も触らない）。
pub(crate) fn link_and_verify(
    temp: &Path,
    final_path: &Path,
    id: Identity,
) -> Result<(), PublishError> {
    std::fs::hard_link(temp, final_path).map_err(PublishError::Publish)?;
    match std::fs::symlink_metadata(final_path) {
        Ok(meta) if !meta.file_type().is_symlink() && Identity::of(&meta) == id => Ok(()),
        _ => Err(PublishError::Mismatch),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::test_dir::TempDir;
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    use std::os::unix::fs::PermissionsExt;

    fn names(dir: &Path) -> Vec<OsString> {
        let mut v: Vec<OsString> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        v.sort();
        v
    }

    fn kind(error: &PublishError) -> (&'static str, Option<io::ErrorKind>) {
        match error {
            PublishError::Work(e) => ("work", Some(e.kind())),
            PublishError::Publish(e) => ("publish", Some(e.kind())),
            PublishError::Mismatch => ("mismatch", None),
            PublishError::Sync(e) => ("sync", Some(e.kind())),
        }
    }

    fn put(dir: &TempDir, name: &str, bytes: &[u8]) -> Result<(), PublishError> {
        publish_new(&dir.0, OsStr::new(name), bytes)
    }

    /// `dir` の中の一時のファイル（`.t` で始まる名前）だけを並べる。
    fn temps(dir: &Path) -> Vec<OsString> {
        names(dir)
            .into_iter()
            .filter(|n| n.as_bytes().starts_with(b".t"))
            .collect()
    }

    /// `dir` の中の一時のファイルでない名前を並べる。
    fn others(dir: &Path) -> Vec<OsString> {
        names(dir)
            .into_iter()
            .filter(|n| !n.as_bytes().starts_with(b".t"))
            .collect()
    }

    #[test]
    fn a_published_file_has_the_whole_content_a_private_mode_and_the_temporary_link_is_kept() {
        let dir = TempDir::new("pub-whole");
        put(&dir, "rec.json", b"whole\n").unwrap();
        let path = dir.0.join("rec.json");
        assert_eq!(std::fs::read(&path).unwrap(), b"whole\n");
        let meta = std::fs::metadata(&path).unwrap();
        assert_eq!(meta.permissions().mode() & 0o777, 0o600);
        assert_eq!(others(&dir.0), [OsString::from("rec.json")]);
        // 一時のファイルは消さずに残り、記録と同じ inode（ハードリンク）。
        let temps = temps(&dir.0);
        assert_eq!(temps.len(), 1);
        let temp = std::fs::symlink_metadata(dir.0.join(&temps[0])).unwrap();
        assert_eq!(Identity::of(&temp), Identity::of(&meta));
        assert_eq!(meta.nlink(), 2);
    }

    /// umask に依らず `0o600` になる。作るときの mode と違う権限のファイルにも、記述子から `0o600` を当てる。
    #[test]
    fn the_permissions_are_set_on_the_open_descriptor() {
        let dir = TempDir::new("pub-mode");
        let path = dir.0.join("f");
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o644)
            .open(&path)
            .unwrap();
        file.set_permissions(std::fs::Permissions::from_mode(0o644))
            .unwrap();
        restrict(&file).unwrap();
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    #[test]
    fn an_existing_final_name_is_not_overwritten_and_nothing_is_removed() {
        let dir = TempDir::new("pub-exists");
        std::fs::write(dir.0.join("rec.json"), b"first").unwrap();
        let err = put(&dir, "rec.json", b"second").unwrap_err();
        assert_eq!(kind(&err), ("publish", Some(io::ErrorKind::AlreadyExists)));
        assert_eq!(std::fs::read(dir.0.join("rec.json")).unwrap(), b"first");
        assert_eq!(others(&dir.0), [OsString::from("rec.json")]);
        // 一時のファイルは消さずに残る（消すのは実行者）。
        assert_eq!(temps(&dir.0).len(), 1);
    }

    #[test]
    fn a_failure_midway_leaves_no_final_name() {
        let dir = TempDir::new("pub-midway");
        // 出力先が無い: 一時のファイルを作れない。何もできない。
        let missing = dir.0.join("absent");
        let err = publish_new(&missing, OsStr::new("rec.json"), b"x").unwrap_err();
        assert_eq!(kind(&err), ("work", Some(io::ErrorKind::NotFound)));
        assert!(!missing.exists());
        // 最終の名前が空でないディレクトリ: 公開に失敗し、ディレクトリの中身は変わらない。一時のファイルは残る。
        std::fs::create_dir_all(dir.0.join("rec.json").join("child")).unwrap();
        let err = put(&dir, "rec.json", b"x").unwrap_err();
        assert_eq!(kind(&err), ("publish", Some(io::ErrorKind::AlreadyExists)));
        assert_eq!(others(&dir.0), [OsString::from("rec.json")]);
        assert_eq!(names(&dir.0.join("rec.json")), [OsString::from("child")]);
        assert_eq!(temps(&dir.0).len(), 1);
    }

    #[test]
    fn a_temporary_file_left_by_an_aborted_run_does_not_block_and_is_not_removed() {
        let dir = TempDir::new("pub-stale");
        let stale = dir.0.join(".tstale");
        std::fs::write(&stale, b"half").unwrap();
        put(&dir, "rec.json", b"ok").unwrap();
        assert_eq!(std::fs::read(dir.0.join("rec.json")).unwrap(), b"ok");
        assert_eq!(std::fs::read(&stale).unwrap(), b"half");
        assert_eq!(others(&dir.0), [OsString::from("rec.json")]);
        assert_eq!(temps(&dir.0).len(), 2);
    }

    #[test]
    fn a_non_utf8_final_name_can_be_written() {
        let dir = TempDir::new("pub-nonutf8");
        let name = OsString::from_vec(vec![b'r', 0xff, 0xfe, b'.', b'j']);
        assert!(OsStr::from_bytes(name.as_bytes()).to_str().is_none());
        let path = dir.0.join(&name);
        // 非 UTF-8 の名前を受け付けないファイルシステム（macOS の APFS は `EILSEQ`）では、前提が成り立たないので流さない。
        if std::fs::write(&path, b"").is_err() {
            return;
        }
        std::fs::remove_file(&path).unwrap();
        publish_new(&dir.0, &name, b"bytes").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"bytes");
        assert_eq!(others(&dir.0), [name]);
    }

    #[test]
    fn a_long_final_name_does_not_fail_on_the_temporary_side() {
        let dir = TempDir::new("pub-long");
        // 名前の上限（多くの環境で 255 バイト）ぎりぎり。一時の名前は最終の名前から作らないので、足されても超えない。
        let name = "a".repeat(250) + ".json";
        put(&dir, &name, b"long").unwrap();
        assert_eq!(std::fs::read(dir.0.join(&name)).unwrap(), b"long");
        assert_eq!(others(&dir.0), [OsString::from(name)]);
    }

    /// 一時のファイルの名前がリンクに差し替わった形で `hard_link` すると、最終の名前の身元が書いたファイルと食い違う。
    /// 最終の名前は消さずに失敗にし、リンクもリンク先も消えない。
    #[test]
    fn a_temporary_name_swapped_for_a_link_is_a_mismatch_and_nothing_is_removed() {
        let dir = TempDir::new("pub-swap-link");
        let victim = dir.0.join("victim");
        std::fs::write(&victim, b"precious").unwrap();
        // 自分が作った一時のファイル（身元を取る）。記述子は開いたまま持つ。
        let (name, file) = create_temp(&dir.0).unwrap();
        let id = Identity::of(&file.metadata().unwrap());
        let temp = dir.0.join(&name);
        // 一時の名前を、別の場所のファイルへのリンクに差し替える。
        let moved = dir.0.join("moved");
        std::fs::rename(&temp, &moved).unwrap();
        std::os::unix::fs::symlink(&victim, &temp).unwrap();
        let err = link_and_verify(&temp, &dir.0.join("rec.json"), id).unwrap_err();
        assert!(matches!(err, PublishError::Mismatch), "{err:?}");
        // 最終の名前は消さずに残る（呼び手は失敗として扱う）。一時の名前のリンクも、リンク先も残る。
        assert!(std::fs::symlink_metadata(dir.0.join("rec.json")).is_ok());
        assert!(
            std::fs::symlink_metadata(&temp)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(std::fs::read(&victim).unwrap(), b"precious");
        drop(file);
    }

    /// 公開の最後に使う、ディレクトリの同期は、実在のディレクトリで通り、無いディレクトリでは失敗を返す。
    #[test]
    fn a_directory_is_synced_after_the_publish_and_a_missing_one_fails() {
        let dir = TempDir::new("pub-sync");
        assert!(sync_dir(&dir.0).is_ok());
        assert_eq!(
            sync_dir(&dir.0.join("missing")).map_err(|e| e.kind()),
            Err(io::ErrorKind::NotFound)
        );
        put(&dir, "rec.json", b"rec").unwrap();
        assert_eq!(std::fs::read(dir.0.join("rec.json")).unwrap(), b"rec");
    }

    #[test]
    fn the_names_are_long_random_hex_start_with_a_dot_and_do_not_end_with_json() {
        let a = random_hex();
        let b = random_hex();
        assert_eq!(a.len(), 32);
        assert!(a.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')));
        assert_ne!(a, b);
        let name = temp_name();
        let name = name.to_str().unwrap();
        assert!(name.starts_with(".t") && !name.ends_with(".json"));
        // 実行者が消す対象を選ぶ形（`.t` と 32 文字の小文字の 16 進だけ）に合う。
        assert_eq!(name.len(), 34);
        assert!(
            name[2..]
                .bytes()
                .all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
        );
    }
}
