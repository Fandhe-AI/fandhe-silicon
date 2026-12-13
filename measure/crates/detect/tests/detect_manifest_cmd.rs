//! コマンド `detect-manifest` を実際に起動して、出力の行・終了コード・標準エラーを確かめる試験（TASK-1085）。
//!
//! 入力は合成の記入例と、試験ごとの一時ディレクトリに書く改変した一覧だけ。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use measure_detect::manifest;
use measure_perf::jsonread::MAX_BYTES;

const EXAMPLE_M: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../docs/detection-manifest.example.json"
);
const EXAMPLE_F: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../docs/detection-freeze.example.json"
);
const H9: &str = "9999999999999999999999999999999999999999999999999999999999999999";

/// 試験ごとの一時ディレクトリ。破棄で消す。
struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Self {
        // 既存のディレクトリは消さない。同名があれば `create_dir` が失敗して試験が落ちる。
        let p =
            std::env::temp_dir().join(format!("detect-manifest-{}-{}", std::process::id(), name));
        fs::create_dir(&p).unwrap();
        Self(p)
    }
    fn path(&self, f: &str) -> String {
        self.0.join(f).to_str().unwrap().to_owned()
    }
    fn write(&self, f: &str, body: &str) -> String {
        fs::write(self.0.join(f), body).unwrap();
        self.path(f)
    }
    /// 記入例を改変して書く。
    fn edited(&self, f: &str, edit: impl FnOnce(&mut manifest::Manifest)) -> String {
        let mut m = manifest::parse(&fs::read(EXAMPLE_M).unwrap()).unwrap();
        edit(&mut m);
        self.write(f, &m.render_json().unwrap())
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_detect-manifest"))
        .args(args)
        .output()
        .expect("spawn detect-manifest")
}

fn out(o: &Output) -> String {
    String::from_utf8(o.stdout.clone()).unwrap()
}

fn err(o: &Output) -> String {
    String::from_utf8(o.stderr.clone()).unwrap()
}

const EXPECT6: [&str; 13] = [
    "--expect",
    "metal:valid=1",
    "--expect",
    "vulkan:unknown=1",
    "--expect",
    "cuda:equivalent=1",
    "--expect",
    "interop:harmless=1",
    "--expect",
    "metal:harmless=1",
    "--expect",
    "cuda:valid=1",
    "--expect-total",
];

fn check_args<'a>(path: &'a str, total: &'a str) -> Vec<&'a str> {
    let mut v = vec!["check", path];
    v.extend(EXPECT6);
    v.push(total);
    v
}

fn assert_code(args: &[&str], code: i32) -> Output {
    let o = run(args);
    assert_eq!(o.status.code(), Some(code), "args={args:?} err={}", err(&o));
    o
}

#[test]
fn success_outputs() {
    let o = assert_code(&check_args(EXAMPLE_M, "6"), 0);
    assert_eq!(out(&o), "ok entries=6\n");
    assert!(o.stderr.is_empty());

    let o = assert_code(
        &[
            "freeze",
            EXAMPLE_M,
            "--seed",
            "0",
            "--harness-sha256",
            H9,
            "--on",
            "2000-01-01",
        ],
        0,
    );
    assert_eq!(out(&o), fs::read_to_string(EXAMPLE_F).unwrap());
    assert!(o.stderr.is_empty());

    for args in [
        ["verify", EXAMPLE_M, EXAMPLE_F],
        ["diff", EXAMPLE_M, EXAMPLE_M],
    ] {
        let o = assert_code(&args, 0);
        assert_eq!(out(&o), "ok\n");
        assert!(o.stderr.is_empty());
    }
    for h in ["--help", "-h"] {
        let o = assert_code(&[h], 0);
        assert!(out(&o).starts_with("usage: detect-manifest"));
    }
}

#[test]
fn verify_mismatch_is_exit_one() {
    let t = Tmp::new("verify-mismatch");
    let p = t.edited("m.json", |m| m.entries[0].feature = "feat-w".into());
    let o = assert_code(&["verify", &p, EXAMPLE_F], 1);
    assert_eq!(err(&o).trim_end(), "digest mismatch");
    assert!(o.stdout.is_empty());
}

#[test]
fn check_violations_are_exit_one() {
    let t = Tmp::new("check-violations");
    let o = assert_code(&check_args(EXAMPLE_M, "7"), 1);
    assert_eq!(
        err(&o).trim_end(),
        "violation: total-mismatch expected=7 actual=6"
    );

    let o = assert_code(&["check", EXAMPLE_M, "--expect", "metal:valid=2"], 1);
    assert!(
        err(&o)
            .lines()
            .any(|l| l == "violation: count-mismatch metal valid expected=2 actual=1"),
        "{}",
        err(&o)
    );

    let p = t.edited("unreviewed.json", |m| m.entries[3].review_recorded = false);
    let o = assert_code(&["check", &p], 1);
    assert!(
        err(&o)
            .lines()
            .any(|l| l == "violation: harmless-not-reviewed m-04")
    );

    let p = t.edited("obs.json", |m| m.observations.push("m-01".into()));
    let o = assert_code(&["check", &p], 1);
    assert!(
        err(&o)
            .lines()
            .any(|l| l == "violation: observation-in-entries m-01")
    );
}

#[test]
fn diff_changes_are_exit_one() {
    let t = Tmp::new("diff-changes");
    let p = t.edited("added.json", |m| {
        let mut e = m.entries[0].clone();
        e.id = "m-07".into();
        m.entries.push(e);
    });
    let o = assert_code(&["diff", EXAMPLE_M, &p], 1);
    assert_eq!(out(&o).lines().collect::<Vec<_>>(), ["change: added m-07"]);
    assert!(o.stderr.is_empty());

    let p = t.edited("header.json", |m| m.schema = "example-schema-2".into());
    let o = assert_code(&["diff", EXAMPLE_M, &p], 1);
    assert_eq!(
        out(&o).lines().collect::<Vec<_>>(),
        ["change: header-changed"]
    );
}

#[test]
fn malformed_contents_are_exit_one() {
    let t = Tmp::new("malformed");
    let bodies = ["{}", "not json", "[]"];
    for (i, b) in bodies.iter().enumerate() {
        let p = t.write(&format!("bad{i}.json"), b);
        assert_code(&["check", &p], 1);
        assert_code(&["verify", &p, EXAMPLE_F], 1);
        assert_code(&["diff", &p, EXAMPLE_M], 1);
        assert!(!err(&run(&["check", &p])).contains(&p));
    }
    let f = t.write("badfreeze.json", "{\"seed\":0}");
    assert_code(&["verify", EXAMPLE_M, &f], 1);
    assert!(!err(&run(&["verify", EXAMPLE_M, &f])).contains(&f));
}

#[test]
fn argument_misuse_is_exit_two() {
    let cases: Vec<Vec<&str>> = vec![
        vec![],
        vec!["bogus"],
        vec!["check"],
        vec!["check", EXAMPLE_M, EXAMPLE_M],
        vec!["freeze"],
        vec!["verify", EXAMPLE_M],
        vec!["verify", EXAMPLE_M, EXAMPLE_F, EXAMPLE_F],
        vec!["diff", EXAMPLE_M],
        vec!["check", EXAMPLE_M, "--bogus", "1"],
        vec!["check", EXAMPLE_M, "-x"],
        vec!["verify", "-x", EXAMPLE_F],
        vec!["check", EXAMPLE_M, "--expect"],
        vec!["check", EXAMPLE_M, "--expect-total"],
        vec!["check", EXAMPLE_M, "--expect", "nope:valid=1"],
        vec!["check", EXAMPLE_M, "--expect", "metal:nope=1"],
        vec!["check", EXAMPLE_M, "--expect", "metal:valid=+1"],
        vec!["check", EXAMPLE_M, "--expect", "metal:valid="],
        vec!["check", EXAMPLE_M, "--expect", "metal:valid=1.5"],
        vec![
            "check",
            EXAMPLE_M,
            "--expect",
            "metal:valid=18446744073709551616",
        ],
        vec!["check", EXAMPLE_M, "--expect", "metalvalid=1"],
        vec!["check", EXAMPLE_M, "--expect", "metal:valid1"],
        vec![
            "check",
            EXAMPLE_M,
            "--expect",
            "metal:valid=1",
            "--expect",
            "metal:valid=1",
        ],
        vec![
            "check",
            EXAMPLE_M,
            "--expect-total",
            "1",
            "--expect-total",
            "1",
        ],
        vec!["check", EXAMPLE_M, "--expect-total", "x"],
        vec![
            "freeze",
            EXAMPLE_M,
            "--harness-sha256",
            H9,
            "--on",
            "2000-01-01",
        ],
        vec!["freeze", EXAMPLE_M, "--seed", "0", "--on", "2000-01-01"],
        vec!["freeze", EXAMPLE_M, "--seed", "0", "--harness-sha256", H9],
        vec![
            "freeze",
            EXAMPLE_M,
            "--seed",
            "0",
            "--seed",
            "1",
            "--harness-sha256",
            H9,
            "--on",
            "2000-01-01",
        ],
        vec![
            "freeze",
            EXAMPLE_M,
            "--seed",
            "-1",
            "--harness-sha256",
            H9,
            "--on",
            "2000-01-01",
        ],
        vec![
            "freeze",
            EXAMPLE_M,
            "--seed",
            "0",
            "--harness-sha256",
            &H9[1..],
            "--on",
            "2000-01-01",
        ],
        vec![
            "freeze",
            EXAMPLE_M,
            "--seed",
            "0",
            "--harness-sha256",
            "ABCDEFABCDEFABCDEFABCDEFABCDEFABCDEFABCDEFABCDEFABCDEFABCDEFABCD",
            "--on",
            "2000-01-01",
        ],
        vec![
            "freeze",
            EXAMPLE_M,
            "--seed",
            "0",
            "--harness-sha256",
            H9,
            "--on",
            "2000-13-01",
        ],
        vec![
            "freeze",
            EXAMPLE_M,
            "--seed",
            "0",
            "--harness-sha256",
            H9,
            "--on",
            "2000-01-32",
        ],
        vec![
            "freeze",
            EXAMPLE_M,
            "--seed",
            "0",
            "--harness-sha256",
            H9,
            "--on",
            "2000/01/01",
        ],
    ];
    for args in cases {
        assert_code(&args, 2);
    }
}

#[test]
fn unreadable_inputs_are_exit_two_without_path() {
    let t = Tmp::new("unreadable");
    let missing = t.path("missing.json");
    let dir = t.path("sub");
    fs::create_dir(&dir).unwrap();
    for p in [&missing, &dir] {
        for args in [
            vec!["check", p.as_str()],
            vec!["verify", p.as_str(), EXAMPLE_F],
            vec!["verify", EXAMPLE_M, p.as_str()],
            vec!["diff", EXAMPLE_M, p.as_str()],
        ] {
            let o = assert_code(&args, 2);
            assert!(!err(&o).contains(p.as_str()), "{}", err(&o));
        }
    }
}

fn sized(t: &Tmp, name: &str, len: u64) -> String {
    let p = t.path(name);
    fs::File::create(Path::new(&p))
        .unwrap()
        .set_len(len)
        .unwrap();
    p
}

#[test]
fn size_limit_boundary() {
    let t = Tmp::new("size");
    let at = sized(&t, "at.bin", MAX_BYTES as u64);
    let over = sized(&t, "over.bin", MAX_BYTES as u64 + 1);
    assert_code(&["check", &at], 1);
    let o = assert_code(&["check", &over], 2);
    assert!(!err(&o).contains(&over));
}

#[test]
fn misuse_wins_over_content_errors() {
    let t = Tmp::new("order");
    let bad = t.write("bad.json", "{}");
    assert_code(&["check", &bad, "--bogus", "1"], 2);
    assert_code(&["verify", &bad, &t.path("missing.json")], 2);
    assert_code(
        &[
            "freeze",
            &bad,
            "--seed",
            "0",
            "--harness-sha256",
            "zz",
            "--on",
            "2000-01-01",
        ],
        2,
    );
}

#[cfg(unix)]
#[test]
fn non_unicode_arguments_are_exit_two() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    let bad = OsString::from_vec(vec![0xff, 0xfe, 0x80]);
    let run_os = |args: Vec<OsString>| {
        Command::new(env!("CARGO_BIN_EXE_detect-manifest"))
            .args(args)
            .output()
            .unwrap()
    };
    let s = |x: &str| OsString::from(x);
    let cases = vec![
        vec![bad.clone()],
        vec![s("check"), bad.clone()],
        vec![s("verify"), s(EXAMPLE_M), bad.clone()],
        vec![s("check"), s(EXAMPLE_M), s("--expect"), bad.clone()],
        vec![
            s("freeze"),
            s(EXAMPLE_M),
            s("--seed"),
            s("0"),
            s("--harness-sha256"),
            s(H9),
            s("--on"),
            bad.clone(),
        ],
    ];
    for args in cases {
        let o = run_os(args);
        assert_eq!(o.status.code(), Some(2));
    }
}

#[test]
fn arg_number_ignores_option_values_equal_to_path() {
    // 先行するオプション値 `0` と同じ名前のパスでも、番号は位置から決まる（--seed 0 は arg 2・3、パスは arg 8）。
    let o = run(&[
        "freeze",
        "--seed",
        "0",
        "--harness-sha256",
        H9,
        "--on",
        "2026-01-01",
        "0",
    ]);
    assert_eq!(o.status.code(), Some(2));
    assert!(
        String::from_utf8(o.stderr)
            .unwrap()
            .contains("arg 8: cannot read file"),
    );
}
