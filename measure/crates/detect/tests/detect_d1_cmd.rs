//! コマンド `detect-d1` を見本の作業ツリーで流し、出力の 1 行と終了コードを確かめる試験。

#![cfg(unix)]

use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_detect-d1");

fn lib(op: char, body: &str) -> String {
    format!(
        "pub fn add(a: u32, b: u32) -> u32 {{\n    a {op} b\n}}\n\n#[cfg(test)]\nmod tests {{\n    #[test]\n    fn adds() {{\n        {body}\n    }}\n}}\n"
    )
}

const OK_BODY: &str = "assert_eq!(super::add(1, 2), 3);";
const TYPE_ERROR: &str =
    "pub fn add(a: u32, b: u32) -> u32 {\n    let x: u32 = \"a\";\n    a + b + x\n}\n";

/// 試験ごとの作業ディレクトリ。作る前に消し、落とすときにも消す。
struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let p = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("d1-cmd-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }

    fn tree(&self, name: &str, lib_rs: &str) -> PathBuf {
        let dir = self.0.join(name);
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname = \"d1-sample\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n",
        )
        .unwrap();
        fs::write(dir.join("src/lib.rs"), lib_rs).unwrap();
        let st = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
            .args(["generate-lockfile", "--offline"])
            .current_dir(&dir)
            .env_remove("CARGO_TARGET_DIR")
            .status()
            .unwrap();
        assert!(st.success());
        dir
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run(args: &[&OsStr]) -> Output {
    Command::new(BIN).args(args).output().unwrap()
}

fn run_s(args: &[&str]) -> Output {
    let v: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
    run(&v)
}

fn check_line(name: &str, group: &str, mutant_lib: &str, expected: &str) {
    let d = Dir::new(name);
    let base = d.tree("base", &lib('+', OK_BODY));
    let m = d.tree("mutant", mutant_lib);
    let out = run(&[
        OsStr::new("--group"),
        OsStr::new(group),
        OsStr::new("--baseline"),
        base.as_os_str(),
        OsStr::new("--mutant"),
        m.as_os_str(),
    ]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        format!("{expected}\n")
    );
    assert!(out.stderr.is_empty());
}

#[test]
fn negative_line() {
    check_line(
        "neg",
        "s1",
        &lib('+', OK_BODY),
        r#"{"means":"d1","group":"s1","result":"negative","reason":null,"rebuild":false}"#,
    );
}

#[test]
fn test_failed_line() {
    check_line(
        "fail",
        "s2",
        &lib('-', OK_BODY),
        r#"{"means":"d1","group":"s2","result":"positive","reason":"test-failed","rebuild":false}"#,
    );
}

#[test]
fn signal_line() {
    check_line(
        "sig",
        "s3",
        &lib('+', "std::process::abort();"),
        r#"{"means":"d1","group":"s3","result":"positive","reason":"signal","rebuild":false}"#,
    );
}

#[test]
fn type_rejected_line() {
    check_line(
        "type",
        "s5",
        TYPE_ERROR,
        r#"{"means":"d1","group":"s5","result":"type-rejected","reason":null,"rebuild":true}"#,
    );
}

fn assert_misuse(out: &Output, secrets: &[&str]) {
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(err.lines().count(), 1, "stderr: {err}");
    for s in secrets {
        assert!(!err.contains(s), "stderr leaks input");
    }
}

#[test]
fn misuse_exits_with_2() {
    let d = Dir::new("misuse");
    let a = d.0.join("a");
    let b = d.0.join("b");
    fs::create_dir_all(&a).unwrap();
    fs::create_dir_all(&b).unwrap();
    let (a, b) = (a.to_str().unwrap(), b.to_str().unwrap());
    let long = "a".repeat(65);
    let missing = d.0.join("no-such-tree-7f3a");
    let missing = missing.to_str().unwrap();
    let cases: Vec<Vec<&str>> = vec![
        vec![],
        vec!["--group", "Bad_Name", "--baseline", a, "--mutant", b],
        vec!["--group", &long, "--baseline", a, "--mutant", b],
        vec!["--baseline", a],
        vec![
            "--group",
            "g",
            "--baseline",
            a,
            "--mutant",
            b,
            "--bogus",
            "x",
        ],
        vec![
            "--group",
            "g",
            "--baseline",
            a,
            "--mutant",
            b,
            "--timeout-secs",
            "1",
        ],
        vec!["--group", "g", "--baseline", a, "--mutant", b, "stray"],
        vec![
            "--group",
            "g",
            "--group",
            "h",
            "--baseline",
            a,
            "--mutant",
            b,
        ],
        vec!["--group", "g", "--baseline", missing, "--mutant", b],
        vec!["--group", "g", "--baseline", a, "--mutant", missing],
        vec![
            "--group",
            "g",
            "--baseline",
            a,
            "--mutant",
            b,
            "--",
            "--target-dir",
            "x",
        ],
    ];
    for c in &cases {
        let out = run_s(c);
        assert_misuse(
            &out,
            &[a, b, "Bad_Name", "no-such-tree-7f3a", "stray", "bogus"],
        );
    }
}

#[test]
fn non_utf8_group_exits_with_2() {
    let d = Dir::new("non-utf8");
    let a = d.0.join("a");
    fs::create_dir_all(&a).unwrap();
    let bad = OsStr::from_bytes(b"g\xff");
    let out = run(&[
        OsStr::new("--group"),
        bad,
        OsStr::new("--baseline"),
        a.as_os_str(),
        OsStr::new("--mutant"),
        a.as_os_str(),
    ]);
    assert_misuse(&out, &[]);
}
