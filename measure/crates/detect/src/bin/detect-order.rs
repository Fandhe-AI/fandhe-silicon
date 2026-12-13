//! 順序の記録と一覧と凍結の記録のファイル、または作業の場の記録と規則のファイルを引数で受けて、違反を出すコマンド。
//!
//! 使い方:
//! - `detect-order order <manifest> <freeze> <order>`
//! - `detect-order view <view> <rules>`
//!
//! 違反が無ければ標準出力に `ok stages=<n>`（`order`）または `ok files=<n>`（`view`）を 1 行出す。
//! 違反があれば標準エラーに 1 件 1 行 `finding: <kind>` を出す。`order` は段があれば ` <stage>`、
//! 一覧の `id` があれば ` <id>` を足し、`view` は ` file=<添字>` を足す。
//! 終了コード: 0 通った（`--help`・`-h` を含む） / 1 入力の違反（形の違反・検査の違反） /
//! 2 誤用（引数の形・読めないファイル・Unicode でない引数）。
//! 判定の順は引数の形、全ファイルの読み込み（位置引数の順）、各ファイルの形（位置の順）、検査の順。
//! オプションは受けない。読むのは通常のファイルで `MAX_BYTES` 以下のものだけ。
//! 標準エラーにパスと入力の値は出さない（`finding:` の段・ID・添字を除く）。
//! 環境変数・時計・ネットワークは使わず、ファイルを作らない。手元でも CI でも同じ引数で流せる。

use std::ffi::OsString;
use std::io::Read;
use std::process::ExitCode;

use measure_detect::order_check::{self, OrderFinding};
use measure_detect::view_check::{self, ViewFinding};
use measure_detect::{freeze, manifest, order_record};
use measure_perf::jsonread::MAX_BYTES;

const USAGE: &str = "usage: detect-order order <manifest> <freeze> <order>\n       detect-order view <view> <rules>";

/// 終了コードと、標準出力・標準エラーに出す文字列。
struct Done {
    code: u8,
    stdout: String,
    stderr: String,
}

impl Done {
    fn ok(stdout: String) -> Self {
        Self {
            code: 0,
            stdout,
            stderr: String::new(),
        }
    }

    fn findings(lines: Vec<String>) -> Self {
        Self {
            code: 1,
            stdout: String::new(),
            stderr: lines.join("\n"),
        }
    }
}

/// 誤用（終了コード 2）。`Err` は (終了コード, 標準エラーの文言)。
fn misuse(index: usize, what: &str) -> (u8, String) {
    (2, format!("error: arg {index}: {what}\n{USAGE}"))
}

fn bad(e: impl std::fmt::Display) -> (u8, String) {
    (1, format!("error: {e}"))
}

/// 通常のファイルで上限以下のものだけを読む。引数の番号は 1 始まり。
fn read_file(index: usize, path: &str) -> Result<Vec<u8>, (u8, String)> {
    let fail = || misuse(index, "cannot read file");
    // FIFO などは open が書き手を待って止まるので、開く前にも種類を確かめる。
    let before = std::fs::metadata(path).map_err(|_| fail())?;
    if !before.is_file() {
        return Err(fail());
    }
    let file = std::fs::File::open(path).map_err(|_| fail())?;
    let meta = file.metadata().map_err(|_| fail())?;
    if !meta.is_file() || meta.len() > MAX_BYTES as u64 {
        return Err(fail());
    }
    // 取得後に伸びたファイルも上限を 1 バイト超えた所で読むのをやめて拒む。
    let mut buf = Vec::new();
    file.take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut buf)
        .map_err(|_| fail())?;
    if buf.len() > MAX_BYTES {
        return Err(fail());
    }
    Ok(buf)
}

/// 位置引数の数を確かめ、引数の番号（サブコマンドが 1）つきでファイルを順に読む。
fn read_all(rest: &[String], count: usize) -> Result<Vec<Vec<u8>>, (u8, String)> {
    if let Some(i) = rest.iter().position(|a| a.starts_with('-')) {
        return Err(misuse(i + 2, "unknown option"));
    }
    if rest.len() != count {
        return Err(misuse(1, "wrong number of paths"));
    }
    rest.iter()
        .enumerate()
        .map(|(i, p)| read_file(i + 2, p))
        .collect()
}

fn order_line(f: &OrderFinding) -> String {
    let mut line = format!("finding: {}", f.kind_str());
    if let Some(s) = f.stage() {
        line.push(' ');
        line.push_str(s.as_str());
    }
    if let Some(id) = f.id() {
        line.push(' ');
        line.push_str(id);
    }
    line
}

fn view_line(f: &ViewFinding) -> String {
    format!("finding: {} file={}", f.kind_str(), f.index())
}

fn run_order(rest: &[String]) -> Result<Done, (u8, String)> {
    let bytes = read_all(rest, 3)?;
    let [mb, fb, ob] = &bytes[..] else {
        return Err(misuse(1, "wrong number of paths"));
    };
    let m = manifest::parse(mb).map_err(bad)?;
    let fr = freeze::parse(fb).map_err(bad)?;
    let rec = order_record::parse(ob).map_err(bad)?;
    let findings = order_check::check_order(&rec, &m, &fr).map_err(bad)?;
    if findings.is_empty() {
        Ok(Done::ok(format!("ok stages={}", rec.stages.len())))
    } else {
        Ok(Done::findings(findings.iter().map(order_line).collect()))
    }
}

fn run_view(rest: &[String]) -> Result<Done, (u8, String)> {
    let bytes = read_all(rest, 2)?;
    let [vb, rb] = &bytes[..] else {
        return Err(misuse(1, "wrong number of paths"));
    };
    let rec = view_check::parse_record(vb).map_err(bad)?;
    let rules = view_check::parse_rules(rb).map_err(bad)?;
    let findings = view_check::check_view(&rec, &rules).map_err(bad)?;
    if findings.is_empty() {
        Ok(Done::ok(format!("ok files={}", rec.files.len())))
    } else {
        Ok(Done::findings(findings.iter().map(view_line).collect()))
    }
}

fn run(args: &[String]) -> Result<Done, (u8, String)> {
    if let [a] = args
        && (a == "--help" || a == "-h")
    {
        return Ok(Done::ok(USAGE.to_string()));
    }
    let Some(sub) = args.first() else {
        return Err(misuse(1, "missing subcommand"));
    };
    let rest = args.get(1..).unwrap_or(&[]);
    match sub.as_str() {
        "order" => run_order(rest),
        "view" => run_view(rest),
        _ => Err(misuse(1, "unknown subcommand")),
    }
}

fn main() -> ExitCode {
    let mut args = Vec::new();
    for (i, a) in std::env::args_os().skip(1).enumerate() {
        match OsString::into_string(a) {
            Ok(s) => args.push(s),
            Err(_) => {
                eprintln!(
                    "error: arg {}: argument is not valid unicode\n{USAGE}",
                    i + 1
                );
                return ExitCode::from(2);
            }
        }
    }
    match run(&args) {
        Ok(done) => {
            if !done.stdout.is_empty() {
                println!("{}", done.stdout);
            }
            if !done.stderr.is_empty() {
                eprintln!("{}", done.stderr);
            }
            ExitCode::from(done.code)
        }
        Err((code, msg)) => {
            eprintln!("{msg}");
            ExitCode::from(code)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOCS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../docs");

    fn doc(name: &str) -> String {
        format!("{DOCS}/{name}")
    }

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    fn order_args() -> Vec<String> {
        vec![
            "order".to_string(),
            doc("detection-manifest.example.json"),
            doc("detection-freeze.example.json"),
            doc("detection-order.example.json"),
        ]
    }

    fn view_args() -> Vec<String> {
        vec![
            "view".to_string(),
            doc("detection-view.example.json"),
            doc("detection-view-rules.example.json"),
        ]
    }

    #[test]
    fn order_example_reports_rebuilt_after_freeze() {
        let done = run(&order_args()).unwrap();
        assert_eq!(done.code, 1);
        assert_eq!(done.stderr, "finding: rebuilt-after-freeze m-05");
        assert!(done.stdout.is_empty());
    }

    #[test]
    fn view_example_passes() {
        let done = run(&view_args()).unwrap();
        assert_eq!(done.code, 0);
        assert_eq!(done.stdout, "ok files=3");
    }

    #[test]
    fn examples_are_in_canonical_form() {
        for name in ["detection-order", "detection-view", "detection-view-rules"] {
            let text = std::fs::read_to_string(doc(&format!("{name}.example.json"))).unwrap();
            let rendered = match name {
                "detection-order" => order_record::parse(text.as_bytes())
                    .unwrap()
                    .render_json()
                    .unwrap(),
                "detection-view" => view_check::parse_record(text.as_bytes())
                    .unwrap()
                    .render_json()
                    .unwrap(),
                _ => view_check::parse_rules(text.as_bytes())
                    .unwrap()
                    .render_json()
                    .unwrap(),
            };
            assert_eq!(text.trim_end_matches('\n'), rendered, "{name}");
        }
    }

    #[test]
    fn misuse_exits_with_two() {
        let dir = DOCS.to_string();
        let missing = doc("no-such-file.json");
        let cases: Vec<Vec<String>> = vec![
            args(&[]),
            args(&["bogus"]),
            args(&["order", "a", "b"]),
            args(&["view", "a", "b", "c"]),
            args(&["view", "--x", "b"]),
            vec!["view".into(), missing, doc("detection-view.example.json")],
            vec!["view".into(), dir, doc("detection-view.example.json")],
        ];
        for c in cases {
            let e = run(&c).err().expect("misuse");
            assert_eq!(e.0, 2, "{c:?}");
            assert!(!e.1.contains("no-such-file"), "{c:?}");
        }
    }

    #[test]
    fn help_exits_zero() {
        for flag in ["--help", "-h"] {
            let done = run(&args(&[flag])).unwrap();
            assert_eq!(done.code, 0);
            assert_eq!(done.stdout, USAGE);
        }
    }
}
