//! 出力先のディレクトリの安全確認（TASK-2950・Issue #8400 のポインタ）。
//!
//! `gpu` module の `run_steps` が、何かを書く前に 1 回だけ呼ぶ。指定されたパスを、`canonicalize` に頼らず、根から
//! 部品を 1 つずつ自前でたどって絶対の実パスにする。たどったディレクトリはすべて「自分と root 以外が名前を差し替えられない
//! 場所」であること、たどったシンボリックリンクはすべて持ち主が自分か root であること（リンクの置かれた親は、その時点で
//! 判定済み）を確かめる。通れば実パスを返し、最後のディレクトリを開いて保持する（[`hold_out_dir`]）。公開の直前に [`SecuredDir::pin`] で
//! cwd をそこへ固定し、以後の書き込みは 1 部品の相対名だけで行う（固定の後に経路を差し替えられても、検査したディレクトリの外には書かない）。
//! 指定されたパスの途中にあるリンクも、リンクの中身の途中にあるリンクも同じ規則でたどるので、たどったディレクトリとリンクは
//! 自分と root 以外には差し替えられない（`unsafe` も依存も使わない）。
//!
//! たどり方: 相対のパスは `std::env::current_dir()` を起点にし、起点のパスも根から同じ規則でたどる。部品は 1 つずつ
//! `symlink_metadata` で見る。ディレクトリなら祖先の規則で判定して進む。シンボリックリンクなら、リンク自体の持ち主を確かめ、
//! `read_link` の中身を残りの部品の前に差し込む（絶対のリンクなら根からやり直す）。`.` は飛ばし、`..` はリンクを解決した後の
//! 実パスで 1 つ上に戻る。リンクをたどる回数には上限（[`MAX_LINKS`]）を置き、超えたら拒む。最後に着いたディレクトリは、
//! 出力先の規則（sticky でも拒む）で判定し直す。
//!
//! 各ディレクトリの条件（判定は [`judge_dir`]。metadata の値を受ける純粋な関数）:
//! - ディレクトリである（実パスなのでシンボリックリンクは無い）。
//! - 持ち主が自分の uid か root（0）である。root は信頼する前提。
//! - group と other の書き込みのビット（`0o022`）が立っていない。ただし sticky（`0o1000`）が立っている**祖先**は許す
//!   （他の人が自分のエントリを改名・削除できない。`/tmp` など。祖先の下の自分のディレクトリは差し替えられない）。
//!   **出力先そのもの**には sticky の例外を当てない（sticky でも、他の人は新しい名前を作れ、記録の名前を先に置かれると
//!   測定が止まる）。Linux の POSIX ACL は mask が group のビットに表れるので、この判定で拒める。
//! - macOS では、拡張の ACL が付いていない。mode のビットに表れず std では読めないので、固定のパスの
//!   `/bin/ls -ldeq -- <dir>` を期限付きで流して判定する。
//!
//! 自分の uid は、固定のパスの `/usr/bin/id -u` を期限付きで流して読む（`unsafe` を使わない）。取れなければ拒む。

use crate::process::{TERM_GRACE, run_bounded};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// `id`・`ls` を待つ時間の上限。
const HELPER_TIMEOUT: Duration = Duration::from_secs(10);

/// たどるシンボリックリンクの回数の上限。
const MAX_LINKS: usize = 40;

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
    /// metadata を読めない・パスをたどれない。
    Unreadable,
    /// シンボリックリンクの持ち主が自分でも root でもない。
    LinkOwner,
    /// シンボリックリンクをたどる回数が上限を超えた（ループを含む）。
    LinkLoop,
    /// 検査したディレクトリと、後で見たものの身元（dev・ino）が食い違う（経路が差し替えられた）。
    Identity,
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
            DirReason::LinkOwner => "a symbolic link owned by neither the current user nor root",
            DirReason::LinkLoop => "too many symbolic links",
            DirReason::Identity => "the directory changed after the check",
            DirReason::Uid => "the current user id is unavailable",
        };
        write!(f, "{why} (directory depth {})", self.depth)
    }
}

/// 1 つのディレクトリの metadata の値から、安全かを判定する（純粋な関数）。
///
/// `mode` はファイルの種別のビットを含んでよい（見るのは権限のビット `0o7777` だけ）。`allow_sticky` は sticky の例外を
/// 当てるか（祖先は真、出力先そのものは偽）。
pub(crate) fn judge_dir(
    self_uid: u32,
    owner_uid: u32,
    mode: u32,
    is_dir: bool,
    allow_sticky: bool,
) -> Result<(), DirReason> {
    if !is_dir {
        return Err(DirReason::NotDirectory);
    }
    if owner_uid != self_uid && owner_uid != 0 {
        return Err(DirReason::Owner);
    }
    let sticky = allow_sticky && mode & 0o1000 != 0;
    if mode & 0o022 != 0 && !sticky {
        return Err(DirReason::Writable);
    }
    Ok(())
}

/// `ls -ldeq` の出力から、ディレクトリに拡張の ACL が付いているかを読む。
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

/// 自分の uid（`/usr/bin/id -u`）。試験の一時ディレクトリの確認（`test_dir`）も使う。
pub(crate) fn own_uid() -> Option<u32> {
    run_fixed("/usr/bin/id", &["-u"])?.trim().parse().ok()
}

/// macOS で、ディレクトリに拡張の ACL が付いているか（`/bin/ls -ldeq -- <dir>`。`-q` で名前の中の改行などの制御文字を
/// `?` にして、名前の一部を ACL の行と取り違えない）。
#[cfg(target_os = "macos")]
pub(crate) fn dir_has_acl(dir: &Path) -> Result<bool, DirReason> {
    let dir = dir.to_str().ok_or(DirReason::AclCheck)?;
    let output = run_fixed("/bin/ls", &["-ldeq", "--", dir]).ok_or(DirReason::AclCheck)?;
    Ok(ls_output_has_acl(&output))
}

/// macOS 以外では ACL の判定を足さない（Linux の POSIX ACL は mask が group のビットに表れ、[`judge_dir`] で拒める）。
#[cfg(not(target_os = "macos"))]
pub(crate) fn dir_has_acl(_dir: &Path) -> Result<bool, DirReason> {
    Ok(false)
}

/// 検査して開いたまま保持した出力先のディレクトリ。公開の直前に [`SecuredDir::pin`] で cwd を固定する。
///
/// 検査したディレクトリの記述子を bin の終わりまで保持する（inode の番号の再利用も防ぐ）。cwd は inode に結びつくので、
/// 固定の後に経路（リンク・改名・マウント）を差し替えられても、1 部品の相対名の操作は検査したディレクトリの外へ出ない。
#[derive(Debug)]
pub(crate) struct SecuredDir {
    real: PathBuf,
    held: std::fs::File,
    id: (u64, u64),
    uid: u32,
}

fn id_of(meta: &std::fs::Metadata) -> (u64, u64) {
    (meta.dev(), meta.ino())
}

/// 出力先を [`secure_out_dir_checked`] で確かめ、最後のディレクトリを開いて保持する。
///
/// 開いた記述子の種別・持ち主・mode を出力先の規則（sticky でも拒む）で判定し直し、開いた記述子の dev・ino が
/// 経路の確認の最後の判定で見たもの（[`secure_out_dir_checked`] が返す）と一致することを確かめる（確かめてから開くまでの
/// 間に、同じ持ち主・mode の別のディレクトリへ差し替えられたときに拒む）。出力先が無いときは `Err(None)`。
pub(crate) fn hold_out_dir(path: &Path) -> Result<SecuredDir, Option<DirFault>> {
    let uid = own_uid().ok_or(Some(DirFault {
        depth: 0,
        reason: DirReason::Uid,
    }))?;
    let (real, checked) = secure_out_dir_checked(path)?;
    hold_checked(uid, real, checked)
}

/// [`hold_out_dir`] の、経路の確認の結果（実パスと、最後の判定で見た dev・ino）を受けて開く部分。
pub(crate) fn hold_checked(
    uid: u32,
    real: PathBuf,
    checked: (u64, u64),
) -> Result<SecuredDir, Option<DirFault>> {
    let depth = depth_of(&real);
    let fault = |reason| Some(DirFault { depth, reason });
    // 確かめた後に FIFO へ差し替えられても `open` で止まらないよう、`O_NONBLOCK` を付ける target ではそれを付けて開き、
    // 種別と身元は開いた記述子で判定する（付けない target では、その差し替えだけは `open` が止まりうる）。
    let held = measure_metal_gemm_arm::source::open_for_read(&real)
        .map_err(|_| fault(DirReason::Unreadable))?;
    let meta = held.metadata().map_err(|_| fault(DirReason::Unreadable))?;
    judge_dir(
        uid,
        meta.uid(),
        meta.mode(),
        meta.file_type().is_dir(),
        false,
    )
    .map_err(fault)?;
    if id_of(&meta) != checked {
        return Err(fault(DirReason::Identity));
    }
    Ok(SecuredDir {
        real,
        held,
        id: id_of(&meta),
        uid,
    })
}

impl SecuredDir {
    /// 検査した実パス。
    pub(crate) fn real(&self) -> &Path {
        &self.real
    }

    fn fault(&self, reason: DirReason) -> DirFault {
        DirFault {
            depth: depth_of(&self.real),
            reason,
        }
    }

    /// 経路が、保持した記述子と同じディレクトリを指すか（cwd は変えない）。食い違えば拒む。
    pub(crate) fn check_path_identity(&self) -> Result<(), DirFault> {
        let now = std::fs::metadata(&self.real).map_err(|_| self.fault(DirReason::Unreadable))?;
        if id_of(&now) != self.id {
            return Err(self.fault(DirReason::Identity));
        }
        Ok(())
    }

    /// cwd を検査した実パスへ固定し、`.` の身元が保持した記述子と一致することを確かめて、所有者・mode（macOS は ACL も）を
    /// 判定し直す。以後は 1 部品の相対名だけで操作する。
    ///
    /// cwd はプロセス全体の状態なので、固定の前に起動する子（probe・機種の確認・`ps`・`id`）には継がせない。呼ぶのは測定と
    /// 後の probe が終わり、ほかの子を起動しない公開の直前（`ls` だけは固定の後に起動する）。
    /// 何かが食い違えば何も書かずに失敗にする。
    pub(crate) fn pin(&self) -> Result<(), DirFault> {
        // 経路が違うものを指していれば、cwd を変えずに拒む。
        self.check_path_identity()?;
        std::env::set_current_dir(&self.real).map_err(|_| self.fault(DirReason::Unreadable))?;
        // 固定した後の `.` が保持した記述子と同じ inode であること（確認から固定までの間の差し替えを拒む）。
        let dot = std::fs::metadata(".").map_err(|_| self.fault(DirReason::Unreadable))?;
        if id_of(&dot) != self.id {
            return Err(self.fault(DirReason::Identity));
        }
        let meta = self
            .held
            .metadata()
            .map_err(|_| self.fault(DirReason::Unreadable))?;
        judge_dir(
            self.uid,
            meta.uid(),
            meta.mode(),
            meta.file_type().is_dir(),
            false,
        )
        .map_err(|r| self.fault(r))?;
        if dir_has_acl(Path::new(".")).map_err(|r| self.fault(r))? {
            return Err(self.fault(DirReason::Acl));
        }
        Ok(())
    }
}

/// たどる途中のパスの部品。
#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    /// 根（絶対のパスの先頭）。
    Root,
    /// `.`。
    Cur,
    /// `..`。
    Parent,
    /// 名前。
    Name(std::ffi::OsString),
}

/// パスを部品の列にする（先頭から順）。
fn parts_of(path: &Path) -> Vec<Part> {
    use std::path::Component;
    path.components()
        .map(|c| match c {
            Component::RootDir | Component::Prefix(_) => Part::Root,
            Component::CurDir => Part::Cur,
            Component::ParentDir => Part::Parent,
            Component::Normal(n) => Part::Name(n.to_os_string()),
        })
        .collect()
}

/// 深さ（根が 0）。
fn depth_of(resolved: &Path) -> usize {
    resolved
        .components()
        .filter(|c| matches!(c, std::path::Component::Normal(_)))
        .count()
}

/// 出力先を、根から自前でたどって絶対の実パスにし、たどったものがすべて安全であることを確かめて、実パスを返す。
///
/// 相対のパスは今のディレクトリを起点にする。出力先が無いときは `Err(None)`（呼び手が既存の「出力先が無い」の誤りにする）。
/// 安全でなければ `Err(Some(DirFault))`。実パスだけを返す版で、試験が使う（bin の経路は [`hold_out_dir`]）。
#[cfg(test)]
pub(crate) fn secure_out_dir(path: &Path) -> Result<PathBuf, Option<DirFault>> {
    secure_out_dir_checked(path).map(|(real, _)| real)
}

/// `secure_out_dir`（試験だけの版）の、最後に着いたディレクトリの判定で見た dev・ino も返す版（[`hold_out_dir`] が開いた記述子と照らす）。
pub(crate) fn secure_out_dir_checked(
    path: &Path,
) -> Result<(PathBuf, (u64, u64)), Option<DirFault>> {
    let base = if path.is_absolute() {
        None
    } else {
        Some(std::env::current_dir().map_err(|_| {
            Some(DirFault {
                depth: 0,
                reason: DirReason::Unreadable,
            })
        })?)
    };
    secure_out_dir_checked_in(base.as_deref(), path)
}

/// `secure_out_dir` の、相対のパスの起点を引数に取る版（試験が今のディレクトリを変えずに使う）。
#[cfg(test)]
pub(crate) fn secure_out_dir_in(
    base: Option<&Path>,
    path: &Path,
) -> Result<PathBuf, Option<DirFault>> {
    secure_out_dir_checked_in(base, path).map(|(real, _)| real)
}

/// [`secure_out_dir_checked`] の、相対のパスの起点を引数に取る版。
fn secure_out_dir_checked_in(
    base: Option<&Path>,
    path: &Path,
) -> Result<(PathBuf, (u64, u64)), Option<DirFault>> {
    let uid = own_uid().ok_or(Some(DirFault {
        depth: 0,
        reason: DirReason::Uid,
    }))?;
    // 残りの部品（先頭が次にたどるもの）。起点のパスも根から同じ規則でたどる。
    let mut pending: std::collections::VecDeque<Part> = std::collections::VecDeque::new();
    if let Some(base) = base {
        pending.extend(parts_of(base));
    }
    pending.extend(parts_of(path));
    let mut resolved = PathBuf::from("/");
    let mut links = 0_usize;
    // 根自体も祖先の規則で判定する。
    check_dir(uid, &resolved, true)?;
    while let Some(part) = pending.pop_front() {
        match part {
            Part::Root => {
                resolved = PathBuf::from("/");
            }
            Part::Cur => {}
            // リンクを解決した後の実パスで 1 つ上に戻る（根では動かない）。戻った先は判定済み。
            // OS は `<今のディレクトリ>/..` を、今のディレクトリを経由して検索する（検索の権限が要る）ので、
            // 戻る前に、今の実パスのディレクトリで検索が成り立つことを確かめる（`symlink_metadata("<今>/.")`）。
            // 成り立たなければ、OS では解決できないパスを `<親>` として通してしまうので拒む。
            Part::Parent => {
                if std::fs::symlink_metadata(resolved.join(".")).is_err() {
                    return Err(Some(DirFault {
                        depth: depth_of(&resolved),
                        reason: DirReason::Unreadable,
                    }));
                }
                resolved.pop();
            }
            Part::Name(name) => {
                let candidate = resolved.join(&name);
                let fault = |reason| {
                    Some(DirFault {
                        depth: depth_of(&resolved),
                        reason,
                    })
                };
                let meta = match std::fs::symlink_metadata(&candidate) {
                    Ok(m) => m,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(None),
                    Err(_) => return Err(fault(DirReason::Unreadable)),
                };
                if meta.file_type().is_symlink() {
                    links += 1;
                    if links > MAX_LINKS {
                        return Err(fault(DirReason::LinkLoop));
                    }
                    // リンクの置かれた親（`resolved`）は判定済み。リンク自体の持ち主が自分か root であること。
                    if meta.uid() != uid && meta.uid() != 0 {
                        return Err(fault(DirReason::LinkOwner));
                    }
                    let target =
                        std::fs::read_link(&candidate).map_err(|_| fault(DirReason::Unreadable))?;
                    // 中身を残りの部品の前に差し込む。絶対なら、先頭の根で根からやり直す。
                    for part in parts_of(&target).into_iter().rev() {
                        pending.push_front(part);
                    }
                } else {
                    resolved = candidate;
                    check_dir(uid, &resolved, true)?;
                }
            }
        }
    }
    // 最後に着いたディレクトリは、出力先の規則（sticky でも拒む）で判定し直し、判定で見た dev・ino を返す。
    let checked = check_dir(uid, &resolved, false)?;
    Ok((resolved, checked))
}

/// 実パス `dir`（シンボリックリンクを含まない）が安全なディレクトリかを確かめ、判定したものの dev・ino を返す。
/// `ancestor` は祖先か（出力先でないか）。
///
/// mode の判定と ACL の判定が同じディレクトリに当たったことを、ACL を見た後に dev・ino を見直して確かめる
/// （食い違えば拒む）。
fn check_dir(uid: u32, dir: &Path, ancestor: bool) -> Result<(u64, u64), Option<DirFault>> {
    let fault = |reason| {
        Some(DirFault {
            depth: depth_of(dir),
            reason,
        })
    };
    let meta = std::fs::symlink_metadata(dir).map_err(|_| fault(DirReason::Unreadable))?;
    judge_dir(
        uid,
        meta.uid(),
        meta.mode(),
        meta.file_type().is_dir(),
        ancestor,
    )
    .map_err(fault)?;
    if dir_has_acl(dir).map_err(fault)? {
        return Err(fault(DirReason::Acl));
    }
    let after = std::fs::symlink_metadata(dir).map_err(|_| fault(DirReason::Unreadable))?;
    if id_of(&after) != id_of(&meta) {
        return Err(fault(DirReason::Identity));
    }
    Ok(id_of(&meta))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TempDir;

    const ME: u32 = 501;

    #[test]
    fn the_judgement_table_over_owner_mode_kind_and_position() {
        // (自分の uid, 持ち主, mode, ディレクトリか, sticky の例外を当てるか（祖先なら真）, 期待)
        let table = [
            (ME, ME, 0o040700, true, true, Ok(())),
            (ME, ME, 0o040755, true, false, Ok(())),
            (ME, 0, 0o040755, true, true, Ok(())),
            // sticky の祖先は許す。出力先そのもの（偽）は sticky でも拒む。
            (ME, 0, 0o041777, true, true, Ok(())),
            (ME, ME, 0o041777, true, true, Ok(())),
            (ME, 0, 0o041777, true, false, Err(DirReason::Writable)),
            (ME, ME, 0o041777, true, false, Err(DirReason::Writable)),
            (ME, ME, 0o040777, true, true, Err(DirReason::Writable)),
            (ME, ME, 0o040777, true, false, Err(DirReason::Writable)),
            (ME, ME, 0o040770, true, true, Err(DirReason::Writable)),
            (ME, ME, 0o040707, true, true, Err(DirReason::Writable)),
            (ME, 0, 0o040775, true, true, Err(DirReason::Writable)),
            (ME, 502, 0o040755, true, true, Err(DirReason::Owner)),
            (ME, 502, 0o041777, true, true, Err(DirReason::Owner)),
            (ME, ME, 0o100644, false, true, Err(DirReason::NotDirectory)),
            (ME, 0, 0o120777, false, false, Err(DirReason::NotDirectory)),
            // root が自分のときは、持ち主が root の場合だけ。
            (0, 502, 0o040755, true, true, Err(DirReason::Owner)),
        ];
        for (me, owner, mode, is_dir, allow_sticky, expected) in table {
            assert_eq!(
                judge_dir(me, owner, mode, is_dir, allow_sticky),
                expected,
                "me={me} owner={owner} mode={mode:o} dir={is_dir} ancestor={allow_sticky}"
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

        /// 自分が持つ `0o700` の一時ディレクトリ。
        fn private(tag: &str) -> TempDir {
            let dir = TempDir::new(tag);
            mode(&dir.0, 0o700);
            dir
        }

        fn mode(dir: &Path, mode: u32) {
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode)).unwrap();
        }

        fn depth_of(dir: &Path) -> usize {
            std::fs::canonicalize(dir).unwrap().ancestors().count() - 1
        }

        #[test]
        fn a_private_directory_of_the_current_user_is_accepted() {
            let _serial = crate::process_tests::real_process_guard();
            let dir = private("od-private");
            let real = secure_out_dir(&dir.0).unwrap();
            assert_eq!(real, std::fs::canonicalize(&dir.0).unwrap());
        }

        #[test]
        fn the_checked_identity_is_returned_and_a_directory_swapped_before_the_open_is_refused() {
            let _serial = crate::process_tests::real_process_guard();
            let checked = private("od-checked");
            let other = private("od-swapped-in");
            let (real, id) = secure_out_dir_checked(&checked.0).unwrap();
            assert_eq!(id, id_of(&std::fs::metadata(&checked.0).unwrap()));
            let uid = std::fs::metadata(&checked.0).unwrap().uid();
            // 同じ持ち主・mode の別のディレクトリが、確かめた後・開く前にその実パスに来た形: 開いた記述子の身元が
            // 確かめたときの身元と違うので拒む。
            let swapped = std::fs::canonicalize(&other.0).unwrap();
            assert_eq!(
                hold_checked(uid, swapped, id)
                    .unwrap_err()
                    .map(|f| f.reason),
                Some(DirReason::Identity)
            );
            // 確かめたディレクトリそのものなら通る。
            assert!(hold_checked(uid, real, id).is_ok());
        }

        /// 確かめた後・開く前に出力先が FIFO へ差し替わった形でも、開く操作で止まらずに拒む。
        ///
        /// 条件は、開く部品（`measure_metal_gemm_arm::source::open_for_read`）が `O_NONBLOCK` を付ける target と同じ
        /// （macOS と、値を確かめた Linux の arch）。それ以外の target では、この差し替えで `open` が止まりうる。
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
        fn a_fifo_swapped_in_before_the_open_is_refused_without_blocking() {
            let _serial = crate::process_tests::real_process_guard();
            let checked = private("od-fifo-checked");
            let (_, id) = secure_out_dir_checked(&checked.0).unwrap();
            let uid = std::fs::metadata(&checked.0).unwrap().uid();
            let fifo = std::fs::canonicalize(&checked.0).unwrap().join("swapped");
            let made = std::process::Command::new("mkfifo")
                .arg(&fifo)
                .status()
                .unwrap();
            assert!(made.success(), "mkfifo must work for this test");
            let (tx, rx) = std::sync::mpsc::channel();
            let target = fifo.clone();
            std::thread::spawn(move || {
                let _ = tx.send(hold_checked(uid, target, id).is_err());
            });
            let refused = rx.recv_timeout(std::time::Duration::from_secs(10));
            let _ = std::fs::remove_file(&fifo);
            assert_eq!(refused, Ok(true), "the open must not block and must refuse");
        }

        #[test]
        fn a_symlinked_path_is_checked_and_returned_as_the_real_path() {
            let _serial = crate::process_tests::real_process_guard();
            let target = private("od-link-target");
            let holder = private("od-link-holder");
            let link = holder.0.join("via");
            symlink(&target.0, &link).unwrap();
            let real = secure_out_dir(&link).unwrap();
            assert_eq!(real, std::fs::canonicalize(&target.0).unwrap());
            assert!(
                !std::fs::symlink_metadata(&real)
                    .unwrap()
                    .file_type()
                    .is_symlink()
            );
        }

        #[test]
        fn a_world_writable_output_directory_is_refused_at_the_deepest_depth() {
            let _serial = crate::process_tests::real_process_guard();
            let dir = private("od-o777");
            mode(&dir.0, 0o777);
            assert_eq!(
                secure_out_dir(&dir.0),
                Err(Some(DirFault {
                    depth: depth_of(&dir.0),
                    reason: DirReason::Writable
                }))
            );
        }

        #[test]
        fn a_world_writable_directory_above_the_output_directory_is_refused() {
            let _serial = crate::process_tests::real_process_guard();
            let top = private("od-mid");
            let inner = top.0.join("inner");
            std::fs::create_dir(&inner).unwrap();
            mode(&inner, 0o700);
            mode(&top.0, 0o777);
            assert_eq!(
                secure_out_dir(&inner),
                Err(Some(DirFault {
                    depth: depth_of(&top.0),
                    reason: DirReason::Writable
                }))
            );
            mode(&top.0, 0o700);
        }

        /// sticky の例外は祖先にだけ当たる。出力先そのものが `0o1777` なら拒む。
        #[test]
        fn a_sticky_world_writable_output_directory_itself_is_refused() {
            let _serial = crate::process_tests::real_process_guard();
            let dir = private("od-sticky-target");
            mode(&dir.0, 0o1777);
            assert_eq!(
                secure_out_dir(&dir.0),
                Err(Some(DirFault {
                    depth: depth_of(&dir.0),
                    reason: DirReason::Writable
                }))
            );
        }

        /// 祖先が `0o1777`（sticky）で、出力先が自分の `0o700` なら書ける（`/tmp` の下に自分で作ったディレクトリ）。
        #[test]
        fn a_private_output_directory_under_a_sticky_world_writable_ancestor_is_accepted() {
            let _serial = crate::process_tests::real_process_guard();
            let top = private("od-sticky-parent");
            let inner = top.0.join("mine");
            std::fs::create_dir(&inner).unwrap();
            mode(&inner, 0o700);
            mode(&top.0, 0o1777);
            assert!(secure_out_dir(&inner).is_ok());
            mode(&top.0, 0o700);
        }

        /// 安全な親の中に置いた自分のリンク越しなら書ける（リンクの先は実パスで返る）。
        #[test]
        fn a_link_owned_by_the_current_user_in_a_safe_parent_is_followed() {
            let _serial = crate::process_tests::real_process_guard();
            let target = private("od-lk-target");
            let holder = private("od-lk-holder");
            symlink(&target.0, holder.0.join("via")).unwrap();
            let real = secure_out_dir(&holder.0.join("via")).unwrap();
            assert_eq!(real, std::fs::canonicalize(&target.0).unwrap());
        }

        /// `0o777`（sticky なし）の親の中に置いたリンク越しなら拒む（リンクを付け替えられうる）。
        #[test]
        fn a_link_inside_a_world_writable_parent_is_refused() {
            let _serial = crate::process_tests::real_process_guard();
            let target = private("od-lw-target");
            let holder = private("od-lw-holder");
            symlink(&target.0, holder.0.join("via")).unwrap();
            mode(&holder.0, 0o777);
            assert_eq!(
                secure_out_dir(&holder.0.join("via")),
                Err(Some(DirFault {
                    depth: depth_of(&holder.0),
                    reason: DirReason::Writable
                }))
            );
            mode(&holder.0, 0o700);
        }

        /// リンクの中にさらにリンクがあり、途中のディレクトリが安全でなければ拒む。
        #[test]
        fn a_chain_of_links_through_an_unsafe_directory_is_refused() {
            let _serial = crate::process_tests::real_process_guard();
            let safe = private("od-chain-safe");
            let unsafe_dir = private("od-chain-unsafe");
            let inner = unsafe_dir.0.join("inner");
            std::fs::create_dir(&inner).unwrap();
            mode(&inner, 0o700);
            // l1 -> l2（安全な親の中）、l2 -> 安全でない親の下のディレクトリ。
            let l2 = safe.0.join("l2");
            symlink(&inner, &l2).unwrap();
            let l1 = safe.0.join("l1");
            symlink(&l2, &l1).unwrap();
            mode(&unsafe_dir.0, 0o777);
            assert_eq!(
                secure_out_dir(&l1),
                Err(Some(DirFault {
                    depth: depth_of(&unsafe_dir.0),
                    reason: DirReason::Writable
                }))
            );
            mode(&unsafe_dir.0, 0o700);
        }

        /// 相対のリンクと `.`・`..` が、リンクを解決した後の実パスで正しく解決される。
        #[test]
        fn relative_links_dot_and_dotdot_resolve_through_the_real_path() {
            let _serial = crate::process_tests::real_process_guard();
            let top = private("od-rel");
            let real = std::fs::canonicalize(&top.0).unwrap();
            std::fs::create_dir_all(real.join("a/b")).unwrap();
            std::fs::create_dir_all(real.join("c")).unwrap();
            for d in ["a", "a/b", "c"] {
                mode(&real.join(d), 0o700);
            }
            // `link` -> `a/b`（相対）。`link/..` は、リンクを解決した後の実パスで 1 つ上の `a`。
            symlink("a/b", real.join("link")).unwrap();
            assert_eq!(
                secure_out_dir_in(None, &real.join("link").join("..")).unwrap(),
                real.join("a")
            );
            // `.` は飛ばし、`..` は 1 つ上に戻る。
            assert_eq!(
                secure_out_dir_in(None, &real.join("./a/./b/../../c")).unwrap(),
                real.join("c")
            );
            // 相対のパスは起点から。起点自体も同じ規則でたどる（起点がリンクを含んでもよい）。
            assert_eq!(
                secure_out_dir_in(Some(&real.join("link")), Path::new("../../c")).unwrap(),
                real.join("c")
            );
            // 相対のリンクの中の `..`。
            symlink("../c", real.join("a").join("up")).unwrap();
            assert_eq!(
                secure_out_dir_in(None, &real.join("a/up")).unwrap(),
                real.join("c")
            );
        }

        /// 検索の権限が無いディレクトリ（自分が持つ `0o600`）を経由した `..` は拒む。OS では解決できない。
        /// 通常の `..` は今までどおり通る。
        #[test]
        fn a_dotdot_through_a_directory_without_search_permission_is_refused() {
            let _serial = crate::process_tests::real_process_guard();
            let top = private("od-dd");
            let closed = top.0.join("closed");
            std::fs::create_dir(&closed).unwrap();
            mode(&closed, 0o600);
            // 権限を無視する実行者（root など）では前提が成り立たないので流さない。
            if std::fs::symlink_metadata(closed.join(".")).is_ok() {
                mode(&closed, 0o700);
                return;
            }
            let result = secure_out_dir(&closed.join(".."));
            mode(&closed, 0o700);
            assert_eq!(
                result,
                Err(Some(DirFault {
                    depth: depth_of(&closed),
                    reason: DirReason::Unreadable
                }))
            );
            // 通常の `..`（検索できるディレクトリを経由する）は通る。
            std::fs::create_dir(top.0.join("open")).unwrap();
            mode(&top.0.join("open"), 0o700);
            assert_eq!(
                secure_out_dir(&top.0.join("open").join("..")).unwrap(),
                std::fs::canonicalize(&top.0).unwrap()
            );
        }

        /// リンクがループしていたら拒む。
        #[test]
        fn a_link_loop_is_refused() {
            let _serial = crate::process_tests::real_process_guard();
            let top = private("od-loop");
            symlink("self", top.0.join("self")).unwrap();
            symlink("b", top.0.join("a")).unwrap();
            symlink("a", top.0.join("b")).unwrap();
            for name in ["self", "a"] {
                assert_eq!(
                    secure_out_dir(&top.0.join(name)),
                    Err(Some(DirFault {
                        depth: depth_of(&top.0),
                        reason: DirReason::LinkLoop
                    }))
                );
            }
        }

        /// macOS の `/var` -> `private/var` のような root のリンク越しでも通る。
        #[cfg(target_os = "macos")]
        #[test]
        fn a_root_owned_link_in_the_path_is_followed() {
            let _serial = crate::process_tests::real_process_guard();
            let dir = private("od-rootlink");
            let real = std::fs::canonicalize(&dir.0).unwrap();
            let via_var = real
                .strip_prefix("/private")
                .map(|rest| Path::new("/").join(rest))
                .expect("a temporary directory under /private on macOS");
            assert_eq!(secure_out_dir(&via_var).unwrap(), real);
        }

        #[test]
        fn a_missing_output_directory_is_reported_as_missing() {
            let _serial = crate::process_tests::real_process_guard();
            let dir = private("od-missing");
            assert_eq!(secure_out_dir(&dir.0.join("absent")), Err(None));
        }

        /// macOS で、出力先に ACL を付けると拒む。
        #[cfg(target_os = "macos")]
        #[test]
        fn a_directory_with_an_extended_acl_is_refused_on_macos() {
            let _serial = crate::process_tests::real_process_guard();
            let dir = private("od-acl");
            let status = std::process::Command::new("/bin/chmod")
                .args(["+a", "everyone allow add_file"])
                .arg(&dir.0)
                .status()
                .unwrap();
            assert!(status.success(), "chmod +a must work for this test");
            assert_eq!(
                secure_out_dir(&dir.0),
                Err(Some(DirFault {
                    depth: depth_of(&dir.0),
                    reason: DirReason::Acl
                }))
            );
        }
    }
}
