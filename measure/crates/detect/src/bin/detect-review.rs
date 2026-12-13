//! 一覧と審査の確認の記録のファイルを引数で受けて、違反を出すコマンド。
//!
//! 使い方: `detect-review check <manifest> <review> --bounded-class <id> [--require-note <id>]...`
//!
//! 違反が無ければ標準出力に `ok entries=<n>` を 1 行出す。違反があれば標準エラーに 1 件 1 行
//! `violation: <kind> <id>` を出す（`prohibited-kind` だけ `violation: prohibited-kind <id> <kind>`）。
//! 終了コード: 0 通った（`--help`・`-h` を含む） / 1 入力の違反（形の違反・検査の違反） /
//! 2 誤用（引数の形・読めないファイル・Unicode でない引数）。判定の順は引数の形、ファイルの読み込み、中身の順。
//! 読むのは通常のファイルで `MAX_BYTES` 以下のものだけ。標準エラーに入力の値は出さない（`violation:` の ID を除く）。
//! 環境変数・時計・ネットワークは使わず、ファイルを作らない。手元でも CI でも同じ引数で流せる。

use std::ffi::OsString;
use std::io::Read;
use std::process::ExitCode;

use measure_detect::manifest;
use measure_detect::review_check::{self, CheckOptions, Finding};
use measure_detect::review_record;
use measure_perf::jsonread::MAX_BYTES;

const USAGE: &str =
    "usage: detect-review check <manifest> <review> --bounded-class <id> [--require-note <id>]...";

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
}

/// 誤用（終了コード 2）。`Err` は (終了コード, 標準エラーの文言)。
fn misuse(index: usize, what: &str) -> (u8, String) {
    (2, format!("error: arg {index}: {what}\n{USAGE}"))
}

/// `[A-Za-z0-9_-]` の 1〜32 字か。
fn is_id32(s: &str) -> bool {
    (1..=32).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

/// 読み終えた引数。
struct Cmd {
    manifest: (usize, String),
    review: (usize, String),
    bounded_class: String,
    required_notes: Vec<String>,
}

/// 位置引数は (引数の番号, 値)、オプションは (引数の番号, 名前, 値の引数の番号, 値)。
type Positional = (usize, String);
type Opt = (usize, String, usize, String);

/// 位置引数とオプションに分ける。値を取るオプションは `value_opts` の名前だけ。
fn split_args(
    args: &[String],
    value_opts: &[&str],
) -> Result<(Vec<Positional>, Vec<Opt>), (u8, String)> {
    let mut pos = Vec::new();
    let mut opts = Vec::new();
    let mut i = 0;
    while let Some(a) = args.get(i) {
        if a.starts_with('-') {
            if !value_opts.contains(&a.as_str()) {
                return Err(misuse(i + 2, "unknown option"));
            }
            let Some(v) = args.get(i + 1) else {
                return Err(misuse(i + 2, "missing value"));
            };
            opts.push((i + 2, a.clone(), i + 3, v.clone()));
            i += 2;
        } else {
            pos.push((i + 2, a.clone()));
            i += 1;
        }
    }
    Ok((pos, opts))
}

/// 引数の番号は 1 始まりで、サブコマンドが 1。
fn parse(args: &[String]) -> Result<Cmd, (u8, String)> {
    let Some(sub) = args.first() else {
        return Err(misuse(1, "missing subcommand"));
    };
    if sub != "check" {
        return Err(misuse(1, "unknown subcommand"));
    }
    let rest = args.get(1..).unwrap_or(&[]);
    let (pos, opts) = split_args(rest, &["--bounded-class", "--require-note"])?;
    let mut bounded_class: Option<String> = None;
    let mut required_notes: Vec<String> = Vec::new();
    for (_, name, vi, v) in &opts {
        if !is_id32(v) {
            return Err(misuse(*vi, "malformed option value"));
        }
        if name == "--bounded-class" {
            if bounded_class.is_some() {
                return Err(misuse(*vi - 1, "--bounded-class given more than once"));
            }
            bounded_class = Some(v.clone());
        } else {
            if required_notes.contains(v) {
                return Err(misuse(*vi, "duplicate --require-note value"));
            }
            required_notes.push(v.clone());
        }
    }
    let Some(bounded_class) = bounded_class else {
        return Err(misuse(1, "--bounded-class is required"));
    };
    let [manifest, review] = &pos[..] else {
        return Err(misuse(1, "expected exactly two paths"));
    };
    Ok(Cmd {
        manifest: manifest.clone(),
        review: review.clone(),
        bounded_class,
        required_notes,
    })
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

fn bad(e: impl std::fmt::Display) -> (u8, String) {
    (1, format!("error: {e}"))
}

fn finding_line(f: &Finding) -> String {
    match f {
        Finding::ProhibitedKind { id, kind } => {
            format!("violation: {} {id} {}", f.kind_str(), kind.as_str())
        }
        _ => format!("violation: {} {}", f.kind_str(), f.id()),
    }
}

fn run(args: &[String]) -> Result<Done, (u8, String)> {
    if let [a] = args
        && (a == "--help" || a == "-h")
    {
        return Ok(Done::ok(USAGE.to_string()));
    }
    let cmd = parse(args)?;
    let (mb, rb) = (
        read_file(cmd.manifest.0, &cmd.manifest.1)?,
        read_file(cmd.review.0, &cmd.review.1)?,
    );
    let m = manifest::parse(&mb).map_err(bad)?;
    let r = review_record::parse(&rb).map_err(bad)?;
    let opts = CheckOptions {
        bounded_class: &cmd.bounded_class,
        required_notes: &cmd.required_notes,
    };
    let findings = review_check::check(&m, &r, &opts).map_err(bad)?;
    if findings.is_empty() {
        Ok(Done::ok(format!("ok entries={}", m.entries.len())))
    } else {
        let lines: Vec<String> = findings.iter().map(finding_line).collect();
        Ok(Done {
            code: 1,
            stdout: String::new(),
            stderr: lines.join("\n"),
        })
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
