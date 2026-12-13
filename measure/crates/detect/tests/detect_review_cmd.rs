//! コマンド `detect-review` を実際に起動して、出力の行・終了コード・標準エラーを確かめる試験（TASK-1086）。
//!
//! 入力は合成の記入例と、試験ごとの一時ディレクトリに書く改変した記録だけ。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use measure_detect::review_record::{self, Bounds, Label, Presence, ProhibitedKind, ReviewRecord};
use measure_perf::jsonread::MAX_BYTES;

const EXAMPLE_M: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../docs/detection-manifest.example.json"
);
const EXAMPLE_R: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../docs/detection-review.example.json"
);

/// 試験ごとの一時ディレクトリ。破棄で消す。
struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Self {
        // 既存のディレクトリは消さない。同名があれば `create_dir` が失敗して試験が落ちる。
        let p = std::env::temp_dir().join(format!("detect-review-{}-{}", std::process::id(), name));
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
    /// 記入例の記録を改変して書く。
    fn edited(&self, f: &str, edit: impl FnOnce(&mut ReviewRecord)) -> String {
        let mut r = review_record::parse(&fs::read(EXAMPLE_R).unwrap()).unwrap();
        edit(&mut r);
        self.write(f, &r.render_json().unwrap())
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_detect-review"))
        .args(args)
        .output()
        .expect("spawn detect-review")
}

fn out(o: &Output) -> String {
    String::from_utf8(o.stdout.clone()).unwrap()
}

fn err(o: &Output) -> String {
    String::from_utf8(o.stderr.clone()).unwrap()
}

fn assert_code(args: &[&str], code: i32) -> Output {
    let o = run(args);
    assert_eq!(o.status.code(), Some(code), "args={args:?} err={}", err(&o));
    o
}

/// 記入例の一覧と、改変した記録に対して `cls-a`・`note-a` で流す。
fn check(review: &str) -> Output {
    run(&[
        "check",
        EXAMPLE_M,
        review,
        "--bounded-class",
        "cls-a",
        "--require-note",
        "note-a",
    ])
}

fn lines(o: &Output) -> Vec<String> {
    err(o).lines().map(str::to_owned).collect()
}

/// 終了コード 1 を確かめてから標準エラーの行を返す。
fn violation_lines(o: &Output) -> Vec<String> {
    assert_eq!(o.status.code(), Some(1), "err={}", err(o));
    lines(o)
}

#[test]
fn success_outputs() {
    let o = check(EXAMPLE_R);
    assert_eq!(o.status.code(), Some(0));
    assert_eq!(out(&o), "ok entries=6\n");
    assert!(o.stderr.is_empty());
    for h in ["--help", "-h"] {
        let o = assert_code(&[h], 0);
        assert!(out(&o).starts_with("usage: detect-review"));
    }
}

#[test]
fn prohibited_kinds_are_exit_one() {
    let t = Tmp::new("kinds");
    for kind in ProhibitedKind::ALL {
        let p = t.edited("k.json", |r| {
            let c = &mut r.entries[2].checks;
            match kind {
                ProhibitedKind::OutOfAllocation => c.out_of_allocation = Presence::Present,
                ProhibitedKind::NonTerminatingLoop => c.non_terminating_loop = Presence::Present,
                ProhibitedKind::DivergentBarrier => c.divergent_barrier = Presence::Present,
                ProhibitedKind::OverLimitAllocation => c.over_limit_allocation = Presence::Present,
            }
        });
        let o = check(&p);
        assert_eq!(o.status.code(), Some(1));
        assert_eq!(
            lines(&o),
            [format!("violation: prohibited-kind m-03 {}", kind.as_str())]
        );
        assert!(o.stdout.is_empty());
    }
}

#[test]
fn other_violations_are_exit_one() {
    let t = Tmp::new("violations");
    let p = t.edited("outside.json", |r| {
        r.entries[0].bounds = Some(Bounds {
            alloc_bytes: 8,
            max_end_bytes: 9,
        })
    });
    assert_eq!(
        violation_lines(&check(&p)),
        ["violation: outside-allocation m-01"]
    );

    for (secs, name) in [(0, "t0.json"), (301, "t301.json")] {
        let p = t.edited(name, |r| r.entries[3].timeout_secs = secs);
        assert_eq!(
            violation_lines(&check(&p)),
            ["violation: timeout-out-of-guard m-04"]
        );
    }

    let p = t.edited("fact.json", |r| r.notes[0].label = Label::Fact);
    assert_eq!(
        violation_lines(&check(&p)),
        ["violation: note-not-conjecture note-a"]
    );

    let o = run(&[
        "check",
        EXAMPLE_M,
        EXAMPLE_R,
        "--bounded-class",
        "cls-a",
        "--require-note",
        "note-b",
    ]);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(violation_lines(&o), ["violation: note-missing note-b"]);

    let p = t.edited("missing.json", |r| r.entries.retain(|e| e.id != "m-05"));
    assert_eq!(
        violation_lines(&check(&p)),
        ["violation: missing-review m-05"]
    );
}

#[test]
fn violations_are_listed_in_order() {
    let t = Tmp::new("order");
    let p = t.edited("multi.json", |r| {
        r.entries.retain(|e| e.id != "m-06");
        r.entries[4].checks.divergent_barrier = Presence::Present;
        r.entries[1].timeout_secs = 0;
        r.notes[0].label = Label::Fact;
    });
    assert_eq!(
        violation_lines(&check(&p)),
        [
            "violation: missing-review m-06",
            "violation: prohibited-kind m-05 divergent-barrier",
            "violation: timeout-out-of-guard m-02",
            "violation: note-not-conjecture note-a",
        ]
    );
}

#[test]
fn malformed_contents_are_exit_one() {
    let t = Tmp::new("malformed");
    for (i, b) in ["{}", "not json", "[]"].iter().enumerate() {
        let p = t.write(&format!("bad{i}.json"), b);
        let o = check(&p);
        assert_eq!(o.status.code(), Some(1));
        assert!(!err(&o).contains(&p));
        let o = run(&["check", &p, EXAMPLE_R, "--bounded-class", "cls-a"]);
        assert_eq!(o.status.code(), Some(1));
    }
}

#[test]
fn argument_misuse_is_exit_two() {
    let long = "a".repeat(33);
    let cases: Vec<Vec<&str>> = vec![
        vec![],
        vec!["bogus"],
        vec!["check"],
        vec!["check", EXAMPLE_M, "--bounded-class", "cls-a"],
        vec![
            "check",
            EXAMPLE_M,
            EXAMPLE_R,
            EXAMPLE_R,
            "--bounded-class",
            "cls-a",
        ],
        vec!["check", EXAMPLE_M, EXAMPLE_R],
        vec!["check", EXAMPLE_M, EXAMPLE_R, "--bounded-class"],
        vec![
            "check",
            EXAMPLE_M,
            EXAMPLE_R,
            "--bounded-class",
            "a",
            "--bounded-class",
            "b",
        ],
        vec!["check", EXAMPLE_M, EXAMPLE_R, "--bounded-class", &long],
        vec!["check", EXAMPLE_M, EXAMPLE_R, "--bounded-class", "a b"],
        vec!["check", EXAMPLE_M, EXAMPLE_R, "--bounded-class", ""],
        vec![
            "check",
            EXAMPLE_M,
            EXAMPLE_R,
            "--bounded-class",
            "a",
            "--require-note",
        ],
        vec![
            "check",
            EXAMPLE_M,
            EXAMPLE_R,
            "--bounded-class",
            "a",
            "--require-note",
            &long,
        ],
        vec![
            "check",
            EXAMPLE_M,
            EXAMPLE_R,
            "--bounded-class",
            "a",
            "--require-note",
            "a.b",
        ],
        vec![
            "check",
            EXAMPLE_M,
            EXAMPLE_R,
            "--bounded-class",
            "a",
            "--require-note",
            "",
        ],
        vec![
            "check",
            EXAMPLE_M,
            EXAMPLE_R,
            "--bounded-class",
            "a",
            "--require-note",
            "n",
            "--require-note",
            "n",
        ],
        vec![
            "check",
            EXAMPLE_M,
            EXAMPLE_R,
            "--bounded-class",
            "a",
            "--bogus",
            "1",
        ],
        vec!["check", EXAMPLE_M, EXAMPLE_R, "--bounded-class", "a", "-x"],
    ];
    for args in cases {
        assert_code(&args, 2);
    }
}

#[test]
fn misuse_wins_over_content_errors() {
    let t = Tmp::new("precedence");
    let bad = t.write("bad.json", "{}");
    let missing = t.path("missing.json");
    assert_code(&["check", &bad, &missing, "--bounded-class", "a b"], 2);
    assert_code(&["check", &bad, &bad, "--bounded-class", "a b"], 2);
    assert_code(&["check", &bad, &missing, "--bounded-class", "a"], 2);
}

#[test]
fn unreadable_inputs_are_exit_two_without_path() {
    let t = Tmp::new("unreadable");
    let missing = t.path("missing.json");
    let dir = t.path("sub");
    fs::create_dir(&dir).unwrap();
    for p in [&missing, &dir] {
        for args in [
            ["check", p.as_str(), EXAMPLE_R],
            ["check", EXAMPLE_M, p.as_str()],
        ] {
            let mut a = args.to_vec();
            a.extend(["--bounded-class", "cls-a"]);
            let o = assert_code(&a, 2);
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
    for first in [true, false] {
        for (p, code) in [(&at, 1), (&over, 2)] {
            let (a, b) = if first {
                (p.as_str(), EXAMPLE_R)
            } else {
                (EXAMPLE_M, p.as_str())
            };
            let o = assert_code(&["check", a, b, "--bounded-class", "cls-a"], code);
            assert!(!err(&o).contains(p.as_str()));
        }
    }
}

#[cfg(unix)]
#[test]
fn non_unicode_arguments_are_exit_two() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    let bad = OsString::from_vec(vec![0xff, 0xfe, 0x80]);
    let s = |x: &str| OsString::from(x);
    let cases = vec![
        vec![bad.clone()],
        vec![s("check"), bad.clone()],
        vec![s("check"), s(EXAMPLE_M), bad.clone()],
        vec![
            s("check"),
            s(EXAMPLE_M),
            s(EXAMPLE_R),
            s("--bounded-class"),
            bad.clone(),
        ],
    ];
    for args in cases {
        let o = Command::new(env!("CARGO_BIN_EXE_detect-review"))
            .args(args)
            .output()
            .unwrap();
        assert_eq!(o.status.code(), Some(2));
    }
}
