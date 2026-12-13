//! コマンド `detect-order` を実際に起動して、出力の行・終了コード・標準エラーを確かめる試験（TASK-1087）。
//!
//! 入力は合成の記入例と、試験ごとの一時ディレクトリに書く改変した記録だけ。

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

use measure_detect::freeze;
use measure_detect::manifest::{self, Manifest};
use measure_detect::order_record::{self, OrderRecord, Stage};
use measure_detect::view_check::{self, ViewRecord, ViewRules};
use measure_perf::jsonread::MAX_BYTES;

const DOCS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../docs");

fn doc(name: &str) -> String {
    format!("{DOCS}/{name}")
}

fn manifest_ex() -> String {
    doc("detection-manifest.example.json")
}
fn freeze_ex() -> String {
    doc("detection-freeze.example.json")
}
fn order_ex() -> String {
    doc("detection-order.example.json")
}
fn view_ex() -> String {
    doc("detection-view.example.json")
}
fn rules_ex() -> String {
    doc("detection-view-rules.example.json")
}

fn h(c: char) -> String {
    c.to_string().repeat(64)
}

/// 試験ごとの一時ディレクトリ。破棄で消す。
struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Self {
        // 既存のディレクトリは消さない。同名があれば `create_dir` が失敗して試験が落ちる。
        let p = std::env::temp_dir().join(format!("detect-order-{}-{}", std::process::id(), name));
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
    /// 記入例の順序の記録を改変して書く。
    fn edited_order(&self, f: &str, edit: impl FnOnce(&mut OrderRecord)) -> String {
        let mut r = order_record::parse(&fs::read(order_ex()).unwrap()).unwrap();
        edit(&mut r);
        self.write(f, &r.render_json().unwrap())
    }
    /// 記入例の作業の場の記録を改変して書く。
    fn edited_view(&self, f: &str, edit: impl FnOnce(&mut ViewRecord)) -> String {
        let mut r = view_check::parse_record(&fs::read(view_ex()).unwrap()).unwrap();
        edit(&mut r);
        self.write(f, &r.render_json().unwrap())
    }
    /// 作り直しの印を外した一覧とその凍結の記録と、合わせた順序の記録を書く。
    fn aligned(&self) -> (String, String, String) {
        let mut m: Manifest = manifest::parse(&fs::read(manifest_ex()).unwrap()).unwrap();
        for e in &mut m.entries {
            e.deviation = None;
        }
        let fr = freeze::freeze(&m, 0, &h('9'), "2000-01-01").unwrap();
        let digest = fr.manifest_sha256.clone();
        let o = self.edited_order("aligned-order.json", |r| rechain(r, &digest));
        (
            self.write("aligned-manifest.json", &m.render_json().unwrap()),
            self.write("aligned-freeze.json", &fr.render_json().unwrap()),
            o,
        )
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn stage_mut(
    rec: &mut OrderRecord,
    stage: Stage,
) -> &mut measure_detect::order_record::StageRecord {
    rec.stages.iter_mut().find(|s| s.stage == stage).unwrap()
}

fn rechain(rec: &mut OrderRecord, digest: &str) {
    stage_mut(rec, Stage::ManifestFreeze).sha256 = digest.to_owned();
    stage_mut(rec, Stage::RunStart).after_sha256 = Some(digest.to_owned());
}

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_detect-order"))
        .args(args)
        .output()
        .expect("spawn detect-order")
}

fn out(o: &Output) -> String {
    String::from_utf8(o.stdout.clone()).unwrap()
}

fn err(o: &Output) -> String {
    String::from_utf8(o.stderr.clone()).unwrap()
}

fn lines(o: &Output) -> Vec<String> {
    err(o).lines().map(str::to_owned).collect()
}

fn assert_code(args: &[&str], code: i32) -> Output {
    let o = run(args);
    assert_eq!(o.status.code(), Some(code), "args={args:?} err={}", err(&o));
    o
}

/// 記入例の一覧と凍結の記録に、順序の記録だけを差し替えて流す。
fn order_with(o: &str) -> Output {
    assert_code(&["order", &manifest_ex(), &freeze_ex(), o], 1)
}

fn view_with(v: &str) -> Output {
    run(&["view", v, &rules_ex()])
}

const REBUILT: &str = "finding: rebuilt-after-freeze m-05";

#[test]
fn success_outputs() {
    let o = assert_code(&["view", &view_ex(), &rules_ex()], 0);
    assert_eq!(out(&o), "ok files=3\n");
    assert!(o.stderr.is_empty());

    let t = Tmp::new("success");
    let (m, f, r) = t.aligned();
    let o = assert_code(&["order", &m, &f, &r], 0);
    assert_eq!(out(&o), "ok stages=6\n");
    assert!(o.stderr.is_empty());

    let o = assert_code(&["order", &manifest_ex(), &freeze_ex(), &order_ex()], 1);
    assert_eq!(lines(&o), vec![REBUILT]);
    assert!(o.stdout.is_empty());

    for flag in ["--help", "-h"] {
        let o = assert_code(&[flag], 0);
        assert!(out(&o).starts_with("usage: detect-order"), "{flag}");
    }
}

#[test]
fn order_violations_are_exit_one() {
    let t = Tmp::new("order-violations");

    let p = t.edited_order("reversed.json", |r| {
        stage_mut(r, Stage::HarnessFreeze).on = "1999-12-29".into();
        stage_mut(r, Stage::MutantCreation).on = "1999-12-28".into();
    });
    assert_eq!(
        lines(&assert_code(
            &["order", &manifest_ex(), &freeze_ex(), &p],
            1
        )),
        vec!["finding: date-reversed mutant-creation", REBUILT]
    );

    let p = t.edited_order("broken.json", |r| {
        stage_mut(r, Stage::Review).after_sha256 = Some(h('0'));
    });
    assert_eq!(
        lines(&order_with(&p)),
        vec!["finding: chain-broken review", REBUILT]
    );

    let p = t.edited_order("missing.json", |r| {
        r.stages.retain(|s| s.stage != Stage::RunStart);
    });
    assert_eq!(
        lines(&order_with(&p)),
        vec!["finding: stage-missing run-start", REBUILT]
    );

    let p = t.edited_order("harness.json", |r| {
        stage_mut(r, Stage::HarnessFreeze).sha256 = h('0');
        stage_mut(r, Stage::MutantCreation).after_sha256 = Some(h('0'));
    });
    assert_eq!(
        lines(&order_with(&p)),
        vec!["finding: harness-digest-mismatch", REBUILT]
    );

    let p = t.edited_order("freeze-date.json", |r| {
        stage_mut(r, Stage::ManifestFreeze).on = "1999-12-31".into();
    });
    assert_eq!(
        lines(&order_with(&p)),
        vec!["finding: freeze-date-mismatch", REBUILT]
    );
}

#[test]
fn view_violations_are_exit_one() {
    let t = Tmp::new("view-violations");

    let p = t.edited_view("path.json", |r| {
        r.files.push(view_check::ViewFile {
            path: "forbidden/x.txt".into(),
            sha256: h('1'),
        });
    });
    let o = assert_code(&["view", &p, &rules_ex()], 1);
    assert_eq!(lines(&o), vec!["finding: forbidden-path file=3"]);
    assert!(!err(&o).contains("forbidden/x.txt"));

    let p = t.edited_view("hash.json", |r| {
        r.files.push(view_check::ViewFile {
            path: "example/dir/copy.txt".into(),
            sha256: h('5'),
        });
    });
    let o = view_with(&p);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(lines(&o), vec!["finding: forbidden-hash file=0"]);
    assert!(!err(&o).contains("copy.txt"));

    let p = t.edited_view("reviewer.json", |r| {
        r.role = view_check::Role::Reviewer;
        r.files.push(view_check::ViewFile {
            path: "example/dir/extra.txt".into(),
            sha256: h('1'),
        });
    });
    let o = view_with(&p);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(lines(&o), vec!["finding: not-allowed file=0"]);
    assert!(!err(&o).contains("extra.txt"));
}

#[test]
fn malformed_contents_are_exit_one() {
    let t = Tmp::new("malformed");
    for (i, body) in ["{}", "not json", "[]"].iter().enumerate() {
        let bad = t.write(&format!("bad-{i}.json"), body);
        let cases: Vec<Vec<String>> = vec![
            vec!["order".into(), bad.clone(), freeze_ex(), order_ex()],
            vec!["order".into(), manifest_ex(), bad.clone(), order_ex()],
            vec!["order".into(), manifest_ex(), freeze_ex(), bad.clone()],
            vec!["view".into(), bad.clone(), rules_ex()],
            vec!["view".into(), view_ex(), bad.clone()],
        ];
        for c in cases {
            let a: Vec<&str> = c.iter().map(String::as_str).collect();
            let o = assert_code(&a, 1);
            assert!(!err(&o).contains(&t.path("")), "{a:?}");
        }
    }

    let rules = ViewRules {
        schema: "example-view-rules-1".into(),
        forbidden_prefixes: vec![],
        forbidden_sha256: vec![],
        allowed_sha256: vec![h('6')],
    };
    let p = t.write("empty-rules.json", &rules.render_json().unwrap());
    assert_code(&["view", &view_ex(), &p], 1);
}

#[test]
fn argument_misuse_is_exit_two() {
    let (a, b, c, d) = (manifest_ex(), freeze_ex(), order_ex(), view_ex());
    let cases: Vec<Vec<&str>> = vec![
        vec![],
        vec!["bogus"],
        vec!["order"],
        vec!["order", &a, &b],
        vec!["order", &a, &b, &c, &d],
        vec!["view", &d],
        vec!["view", &d, &a, &b],
        vec!["view", "--x", &d],
        vec!["order", &a, "-x", &c],
        vec!["--help", "x"],
    ];
    for args in cases {
        assert_code(&args, 2);
    }
}

#[test]
fn misuse_wins_over_content_errors() {
    let t = Tmp::new("misuse-order");
    let bad = t.write("bad.json", "not json");
    let missing = t.path("absent.json");
    assert_code(&["view", &bad, &missing], 2);
    assert_code(&["order", &bad, &freeze_ex()], 2);
}

#[test]
fn unreadable_inputs_are_exit_two_without_path() {
    let t = Tmp::new("unreadable");
    let missing = t.path("absent.json");
    let dir = t.path("");
    for target in [&missing, &dir] {
        let order = [
            ["order", target.as_str(), &freeze_ex(), &order_ex()],
            ["order", &manifest_ex(), target.as_str(), &order_ex()],
            ["order", &manifest_ex(), &freeze_ex(), target.as_str()],
        ];
        let view = [
            ["view", target.as_str(), &rules_ex()],
            ["view", &view_ex(), target.as_str()],
        ];
        for a in order
            .iter()
            .map(|a| &a[..])
            .chain(view.iter().map(|a| &a[..]))
        {
            let o = assert_code(a, 2);
            assert!(!err(&o).contains(t.path("").as_str()), "{a:?}");
        }
    }
}

#[test]
fn size_limit_boundary() {
    let t = Tmp::new("size");
    for (name, len, code) in [
        ("exact.json", MAX_BYTES as u64, 1),
        ("over.json", MAX_BYTES as u64 + 1, 2),
    ] {
        let p = t.path(name);
        let f = fs::File::create(&p).unwrap();
        f.set_len(len).unwrap();
        drop(f);
        let cases: Vec<Vec<String>> = vec![
            vec!["order".into(), p.clone(), freeze_ex(), order_ex()],
            vec!["order".into(), manifest_ex(), p.clone(), order_ex()],
            vec!["order".into(), manifest_ex(), freeze_ex(), p.clone()],
            vec!["view".into(), p.clone(), rules_ex()],
            vec!["view".into(), view_ex(), p.clone()],
        ];
        for c in cases {
            let a: Vec<&str> = c.iter().map(String::as_str).collect();
            let o = assert_code(&a, code);
            assert!(!err(&o).contains(&t.path("")), "{a:?}");
        }
    }
}

#[cfg(unix)]
#[test]
fn non_unicode_arguments_are_exit_two() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    let bad = OsString::from_vec(vec![0xff, 0xfe, 0x80]);
    let cases: Vec<Vec<OsString>> = vec![
        vec![bad.clone()],
        vec![
            "order".into(),
            bad.clone(),
            freeze_ex().into(),
            order_ex().into(),
        ],
        vec!["view".into(), view_ex().into(), bad.clone()],
    ];
    for args in cases {
        let o = Command::new(env!("CARGO_BIN_EXE_detect-order"))
            .args(&args)
            .output()
            .unwrap();
        assert_eq!(o.status.code(), Some(2), "{args:?}");
        assert!(
            err(&o).contains("argument is not valid unicode"),
            "{args:?} {}",
            err(&o)
        );
    }
}
