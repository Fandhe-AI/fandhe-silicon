//! 出力先のディレクトリの安全確認（TASK-2950・Issue #8400 のポインタ）。
//!
//! `gpu` module の `run_steps` が、何かを書く前に 1 回だけ呼ぶ。出力先を `std::fs::canonicalize` で絶対の実パスにし、
//! 実パスの根から出力先まで、各ディレクトリが「自分と root 以外が名前を差し替えられない場所」であることを確かめる。
//! 通れば実パスを返し、以降の操作（事前確認・作業用ディレクトリ・公開・片づけ）はすべてその実パスで行う。
//! 安全な場所にしか書かないので、パスによる操作は差し替えられない（`unsafe` も依存も使わない）。
//!
//! 各ディレクトリの条件（判定は [`judge_dir`]。metadata の値を受ける純粋な関数）:
//! - ディレクトリである（実パスなのでシンボリックリンクは無い）。
//! - 持ち主が自分の uid か root（0）である。root は信頼する前提。
//! - group と other の書き込みのビット（`0o022`）が立っていない。ただし sticky（`0o1000`）が立っていれば許す
//!   （他の人が自分のエントリを改名・削除できない。`/tmp` など）。Linux の POSIX ACL は mask が group のビットに
//!   表れるので、この判定で拒める。
//! - macOS では、拡張の ACL が付いていない。mode のビットに表れず std では読めないので、固定のパスの
//!   `/bin/ls -lde -- <dir>` を期限付きで流して判定する。
//!
//! 自分の uid は、固定のパスの `/usr/bin/id -u` を期限付きで流して読む（`unsafe` を使わない）。取れなければ拒む。

use crate::process::{TERM_GRACE, run_bounded};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// `id`・`ls` を待つ時間の上限。
const HELPER_TIMEOUT: Duration = Duration::from_secs(10);

/// 出力先のディレクトリを拒む理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DirReason {
    /// ディレクトリでない。
    NotDirectory,
    /// 持ち主が自分でも root でもない。
    Owner,
    /// 自分と root 以外が書き込める（group・other の書き込みのビットが立ち、sticky でもない）。
    Writable,
    /// 拡張の ACL が付いている（macOS）。
    Acl,
    /// ACL の有無を確かめられない（macOS）。
    AclCheck,
    /// metadata を読めない・実パスにできない。
    Unreadable,
    /// 自分の uid を取れない。
    Uid,
}

/// 安全確認に通らなかったディレクトリ。パスは含めず、根から数えた深さ（根が 0）と理由だけを持つ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DirFault {
    /// 実パスの根から数えたディレクトリの深さ（根が 0、出力先が最も深い）。
    pub(crate) depth: usize,
    /// 拒む理由。
    pub(crate) reason: DirReason,
}

impl std::fmt::Display for DirFault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let why = match self.reason {
            DirReason::NotDirectory => "not a directory",
            DirReason::Owner => "owned by neither the current user nor root",
            DirReason::Writable => "writable by others without the sticky bit",
            DirReason::Acl => "has an extended ACL",
            DirReason::AclCheck => "the ACL could not be checked",
            DirReason::Unreadable => "cannot be inspected",
            DirReason::Uid => "the current user id is unavailable",
        };
        write!(f, "{why} (directory depth {})", self.depth)
    }
}

/// 1 つのディレクトリの metadata の値から、安全かを判定する（純粋な関数）。
///
/// `mode` はファイルの種別のビットを含んでよい（見るのは権限のビット `0o7777` だけ）。
pub(crate) fn judge_dir(
    self_uid: u32,
    owner_uid: u32,
    mode: u32,
    is_dir: bool,
) -> Result<(), DirReason> {
    if !is_dir {
        return Err(DirReason::NotDirectory);
    }
    if owner_uid != self_uid && owner_uid != 0 {
        return Err(DirReason::Owner);
    }
    let sticky = mode & 0o1000 != 0;
    if mode & 0o022 != 0 && !sticky {
        return Err(DirReason::Writable);
    }
    Ok(())
}

/// `ls -lde` の出力から、ディレクトリに拡張の ACL が付いているかを読む。
///
/// 1 行目の最初の項目が `+` で終わる、または 2 行目以降に ACL の項目の行（`<番号>: ...`）がある。拡張属性（`@`）が付くと
/// `ls` は `+` の代わりに `@` を出すので、`-e` が出す ACL の項目の行も見る。
pub(crate) fn ls_output_has_acl(output: &str) -> bool {
    let mut lines = output.lines();
    let first_has_plus = lines
        .next()
        .and_then(|l| l.split_whitespace().next())
        .is_some_and(|t| t.ends_with('+'));
    first_has_plus
        || lines.any(|l| {
            let t = l.trim_start();
            let digits = t.chars().take_while(char::is_ascii_digit).count();
            digits > 0 && t[digits..].starts_with(':')
        })
}

/// 固定のパスのコマンドを期限付きで流し、標準出力を文字列で返す。
fn run_fixed(program: &str, args: &[&str]) -> Option<String> {
    let bytes = run_bounded(
        Path::new(program),
        args,
        HELPER_TIMEOUT,
        TERM_GRACE,
        1 << 16,
    )
    .ok()?;
    String::from_utf8(bytes).ok()
}

/// 自分の uid（`/usr/bin/id -u`）。
fn own_uid() -> Option<u32> {
    run_fixed("/usr/bin/id", &["-u"])?.trim().parse().ok()
}

/// macOS で、ディレクトリに拡張の ACL が付いているか（`/bin/ls -lde -- <dir>`）。
#[cfg(target_os = "macos")]
fn dir_has_acl(dir: &Path) -> Result<bool, DirReason> {
    let dir = dir.to_str().ok_or(DirReason::AclCheck)?;
    let output = run_fixed("/bin/ls", &["-lde", "--", dir]).ok_or(DirReason::AclCheck)?;
    Ok(ls_output_has_acl(&output))
}

/// macOS 以外では ACL の判定を足さない（Linux の POSIX ACL は mask が group のビットに表れ、[`judge_dir`] で拒める）。
#[cfg(not(target_os = "macos"))]
fn dir_has_acl(_dir: &Path) -> Result<bool, DirReason> {
    Ok(false)
}

/// 出力先を実パスにし、根から出力先までのすべてのディレクトリが安全であることを確かめて、実パスを返す。
///
/// 出力先が無いときは `Err(None)`（呼び手が既存の「出力先が無い」の誤りにする）。安全でなければ `Err(Some(DirFault))`。
pub(crate) fn secure_out_dir(path: &Path) -> Result<PathBuf, Option<DirFault>> {
    let real = match std::fs::canonicalize(path) {
        Ok(p) => p,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(None),
        Err(_) => {
            return Err(Some(DirFault {
                depth: 0,
                reason: DirReason::Unreadable,
            }));
        }
    };
    let uid = own_uid().ok_or(Some(DirFault {
        depth: 0,
        reason: DirReason::Uid,
    }))?;
    let mut chain: Vec<&Path> = real.ancestors().collect();
    chain.reverse();
    for (depth, dir) in chain.into_iter().enumerate() {
        let fault = |reason| Some(DirFault { depth, reason });
        let meta = std::fs::symlink_metadata(dir).map_err(|_| fault(DirReason::Unreadable))?;
        judge_dir(uid, meta.uid(), meta.mode(), meta.file_type().is_dir()).map_err(fault)?;
        if dir_has_acl(dir).map_err(fault)? {
            return Err(fault(DirReason::Acl));
        }
    }
    Ok(real)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: u32 = 501;

    #[test]
    fn the_judgement_table_over_owner_mode_and_kind() {
        // (自分の uid, 持ち主, mode, ディレクトリか, 期待)
        let table = [
            (ME, ME, 0o040700, true, Ok(())),
            (ME, ME, 0o040755, true, Ok(())),
            (ME, 0, 0o040755, true, Ok(())),
            (ME, 0, 0o041777, true, Ok(())),
            (ME, ME, 0o041777, true, Ok(())),
            (ME, ME, 0o040777, true, Err(DirReason::Writable)),
            (ME, ME, 0o040770, true, Err(DirReason::Writable)),
            (ME, ME, 0o040707, true, Err(DirReason::Writable)),
            (ME, 0, 0o040775, true, Err(DirReason::Writable)),
            (ME, 502, 0o040755, true, Err(DirReason::Owner)),
            (ME, 502, 0o041777, true, Err(DirReason::Owner)),
            (ME, ME, 0o100644, false, Err(DirReason::NotDirectory)),
            (ME, 0, 0o120777, false, Err(DirReason::NotDirectory)),
            // root が自分のときは、持ち主が root の場合だけ。
            (0, 502, 0o040755, true, Err(DirReason::Owner)),
        ];
        for (me, owner, mode, is_dir, expected) in table {
            assert_eq!(
                judge_dir(me, owner, mode, is_dir),
                expected,
                "me={me} owner={owner} mode={mode:o} dir={is_dir}"
            );
        }
    }

    #[test]
    fn an_acl_is_read_from_the_ls_output() {
        assert!(ls_output_has_acl(
            "drwx------+ 5 me staff 160 Nov 1 00:00 /d\n"
        ));
        // 拡張属性が付くと `+` の代わりに `@` が出るので、ACL の項目の行を見る。
        assert!(ls_output_has_acl(
            "drwxr-x---@ 128 me staff 4096 Nov 1 00:00 /d\n 0: group:everyone deny delete\n"
        ));
        assert!(!ls_output_has_acl(
            "drwx------@ 19 me staff 632 Nov 1 00:00 /d/\n"
        ));
        assert!(!ls_output_has_acl(
            "drwx------ 5 me staff 160 Nov 1 00:00 /d\n"
        ));
        assert!(!ls_output_has_acl(""));
    }

    mod real {
        use super::*;
        use std::os::unix::fs::{PermissionsExt, symlink};

        fn scratch(tag: &str) -> PathBuf {
            let dir = std::env::temp_dir().join(format!("outdir-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
            dir
        }

        fn mode(dir: &Path, mode: u32) {
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode)).unwrap();
        }

        #[test]
        fn a_private_directory_of_the_current_user_is_accepted() {
            let _serial = crate::process_tests::real_process_guard();
            let dir = scratch("private");
            let real = secure_out_dir(&dir).unwrap();
            assert_eq!(real, std::fs::canonicalize(&dir).unwrap());
            std::fs::remove_dir_all(&dir).unwrap();
        }

        #[test]
        fn a_symlinked_path_is_checked_and_returned_as_the_real_path() {
            let _serial = crate::process_tests::real_process_guard();
            let dir = scratch("link-target");
            let link = scratch("link-holder").join("via");
            symlink(&dir, &link).unwrap();
            let real = secure_out_dir(&link).unwrap();
            assert_eq!(real, std::fs::canonicalize(&dir).unwrap());
            assert!(
                !std::fs::symlink_metadata(&real)
                    .unwrap()
                    .file_type()
                    .is_symlink()
            );
            std::fs::remove_dir_all(&dir).unwrap();
            std::fs::remove_dir_all(link.parent().unwrap()).unwrap();
        }

        #[test]
        fn a_world_writable_output_directory_is_refused_at_the_deepest_depth() {
            let _serial = crate::process_tests::real_process_guard();
            let dir = scratch("o777");
            mode(&dir, 0o777);
            let depth = std::fs::canonicalize(&dir).unwrap().ancestors().count() - 1;
            assert_eq!(
                secure_out_dir(&dir),
                Err(Some(DirFault {
                    depth,
                    reason: DirReason::Writable
                }))
            );
            std::fs::remove_dir_all(&dir).unwrap();
        }

        #[test]
        fn a_world_writable_directory_above_the_output_directory_is_refused() {
            let _serial = crate::process_tests::real_process_guard();
            let top = scratch("mid");
            let inner = top.join("inner");
            std::fs::create_dir(&inner).unwrap();
            mode(&inner, 0o700);
            mode(&top, 0o777);
            let top_depth = std::fs::canonicalize(&top).unwrap().ancestors().count() - 1;
            assert_eq!(
                secure_out_dir(&inner),
                Err(Some(DirFault {
                    depth: top_depth,
                    reason: DirReason::Writable
                }))
            );
            mode(&top, 0o700);
            std::fs::remove_dir_all(&top).unwrap();
        }

        #[test]
        fn a_sticky_world_writable_output_directory_is_accepted() {
            let _serial = crate::process_tests::real_process_guard();
            let dir = scratch("sticky");
            mode(&dir, 0o1777);
            assert!(secure_out_dir(&dir).is_ok());
            std::fs::remove_dir_all(&dir).unwrap();
        }

        #[test]
        fn a_missing_output_directory_is_reported_as_missing() {
            let _serial = crate::process_tests::real_process_guard();
            let dir = scratch("missing");
            assert_eq!(secure_out_dir(&dir.join("absent")), Err(None));
            std::fs::remove_dir_all(&dir).unwrap();
        }

        /// macOS で、出力先に ACL を付けると拒む。
        #[cfg(target_os = "macos")]
        #[test]
        fn a_directory_with_an_extended_acl_is_refused_on_macos() {
            let _serial = crate::process_tests::real_process_guard();
            let dir = scratch("acl");
            let status = std::process::Command::new("/bin/chmod")
                .args(["+a", "everyone allow add_file"])
                .arg(&dir)
                .status()
                .unwrap();
            assert!(status.success(), "chmod +a must work for this test");
            let depth = std::fs::canonicalize(&dir).unwrap().ancestors().count() - 1;
            assert_eq!(
                secure_out_dir(&dir),
                Err(Some(DirFault {
                    depth,
                    reason: DirReason::Acl
                }))
            );
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }
}
