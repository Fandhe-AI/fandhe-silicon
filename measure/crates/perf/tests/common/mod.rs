//! `measure-perf` の結合試験が共有する、試験ごとの作業のディレクトリ（`record.rs`・`repeat.rs` が `mod common;` で使う）。
//!
//! 共有の一時の領域でも、作ってから消すまでの間に、ほかの人が経路を差し替えて別の場所へ書かせたり消させたりできない
//! ことを、作る前に確かめる。
//! - 一時の領域はリンクを解いてから使う。
//! - 一時の領域とその祖先は、どれも持ち主が実行者か root である。
//! - group・other が書けないか、sticky（ほかの人が実行者の項目の名前を変えられない）である。
//! - macOS では拡張の ACL も付いていない。
//!
//! 満たさなければ何も作らずに落とす。作業のディレクトリは mode `0o700` で排他的に作り（既にある名前は使わない）、消す
//! ときは作った実体（dev と inode）と同じであることを確かめてからだけ消す。
#![allow(dead_code)]

use std::path::{Path, PathBuf};

/// 試験ごとの作業のディレクトリ。落とすときに、作った実体だけを消す。
pub struct WorkDir {
    path: PathBuf,
    #[cfg(unix)]
    id: (u64, u64),
}

impl WorkDir {
    /// 一時の領域の直下に、`measure-perf-<tag>-<pid>-<n>` の名前で新しく作る。
    pub fn new(tag: &str) -> WorkDir {
        #[cfg(unix)]
        {
            use std::os::unix::fs::{DirBuilderExt, MetadataExt};
            let me = euid();
            let base = std::fs::canonicalize(std::env::temp_dir()).unwrap();
            // ルートから順に確かめる。確かめ終えた祖先はほかの人が差し替えられないので、次の要素の lstat も同じ実体を見る。
            let mut chain: Vec<&Path> = base.ancestors().collect();
            chain.reverse();
            for a in chain {
                assert!(
                    path_only_mine_or_sticky(a, me),
                    "the temp dir path can be changed by others: {}",
                    a.display()
                );
            }
            for n in 0..1000u32 {
                let d = base.join(format!("measure-perf-{tag}-{}-{n}", std::process::id()));
                match std::fs::DirBuilder::new().mode(0o700).create(&d) {
                    Ok(()) => {
                        let m = std::fs::symlink_metadata(&d).unwrap();
                        assert!(m.is_dir() && m.uid() == me);
                        return WorkDir {
                            path: d,
                            id: (m.dev(), m.ino()),
                        };
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                    Err(e) => panic!("cannot create a work directory: {e}"),
                }
            }
            panic!("no free work directory name");
        }
        #[cfg(not(unix))]
        {
            let base = std::env::temp_dir();
            for n in 0..1000u32 {
                let d = base.join(format!("measure-perf-{tag}-{}-{n}", std::process::id()));
                match std::fs::DirBuilder::new().create(&d) {
                    Ok(()) => return WorkDir { path: d },
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                    Err(e) => panic!("cannot create a work directory: {e}"),
                }
            }
            panic!("no free work directory name");
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            // 作った実体と同じディレクトリのときだけ消す（祖先は差し替えられないと確かめてあるが、念のため照らす）。
            match std::fs::symlink_metadata(&self.path) {
                Ok(m) if m.is_dir() && (m.dev(), m.ino()) == self.id => {}
                _ => return,
            }
        }
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// 実行者の実効の UID（`id -u`。std に口が無いので、作業のディレクトリの持ち主から引き直さずに独立に取る）。
#[cfg(unix)]
fn euid() -> u32 {
    let out = std::process::Command::new("id")
        .arg("-u")
        .output()
        .expect("id is required");
    assert!(out.status.success());
    String::from_utf8(out.stdout)
        .unwrap()
        .trim()
        .parse()
        .unwrap()
}

/// `a` がディレクトリで、持ち主が実行者 `me` か root で、group・other が書けないか sticky で、macOS では拡張の ACL が
/// 付いていないか。Linux の ACL は、group の書き込みのビットがその上限（mask）を表すので mode のビットで足りる。
#[cfg(unix)]
fn path_only_mine_or_sticky(a: &Path, me: u32) -> bool {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let Ok(m) = std::fs::symlink_metadata(a) else {
        return false;
    };
    let mode = m.permissions().mode();
    m.is_dir()
        && (m.uid() == me || m.uid() == 0)
        && (mode & 0o022 == 0 || mode & 0o1000 != 0)
        && !has_extended_acl(a)
}

/// macOS で `a` に拡張の ACL が付いているか（`/bin/ls -ldeq -- a`。確かめられなければ付いているものとして扱う）。
/// macOS 以外は偽。`-q` で名前の中の改行などの制御文字を `?` にして、名前の一部を ACL の項目の行と取り違えない。
#[cfg(unix)]
fn has_extended_acl(a: &Path) -> bool {
    if !cfg!(target_os = "macos") {
        return false;
    }
    let Ok(out) = std::process::Command::new("/bin/ls")
        .arg("-ldeq")
        .arg("--")
        .arg(a)
        .output()
    else {
        return true;
    };
    if !out.status.success() {
        return true;
    }
    let Ok(text) = String::from_utf8(out.stdout) else {
        return true;
    };
    if text.is_empty() {
        return true;
    }
    ls_output_has_acl(&text)
}

/// `ls -ldeq` の出力から、拡張の ACL が付いているかを読む。1 行目の最初の項目が `+` で終わる、または 2 行目以降に ACL の
/// 項目の行（`<番号>: ...`）がある。拡張属性が付くと `ls` は `+` の代わりに `@` を出すので、`-e` が出す項目の行も見る。
#[cfg(unix)]
pub fn ls_output_has_acl(output: &str) -> bool {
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
