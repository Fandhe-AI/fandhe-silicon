//! 一覧と凍結の記録のファイルを引数で受けて、検査・凍結の記録の書き出し・照らし・差の列挙をするコマンド。
//!
//! 使い方:
//! - `detect-manifest check <manifest> [--expect <route>:<classification>=<n>]... [--expect-total <n>]`
//! - `detect-manifest freeze <manifest> --seed <u64> --harness-sha256 <hex> --on <YYYY-MM-DD>`
//! - `detect-manifest verify <manifest> <freeze>`
//! - `detect-manifest diff <old> <new>`
//!
//! 出力は `ok`（`check` は `ok entries=<n>`）、`freeze` の 1 行の JSON、`change: <kind>[ <id>]` の行、
//! 標準エラーの `violation: <kind> …` の行と `digest mismatch`。
//! 終了コード: 0 通った（`--help`・`-h` を含む） / 1 入力の違反（形・件数などの違反・不一致・差） /
//! 2 誤用（引数の形・読めないファイル・Unicode でない引数）。判定の順は引数の形、ファイルの読み込み、中身の順。
//! 読むのは通常のファイルで `MAX_BYTES` 以下のものだけ。標準エラーに入力の値は出さない（`violation:`・`change:` の ID を除く）。
//! 環境変数・時計・ネットワークは使わず、ファイルを作らない。手元でも CI でも同じ引数で流せる。

use std::ffi::OsString;
use std::process::ExitCode;

use measure_detect::freeze::{self, FreezeError, FreezeRecord};
use measure_detect::manifest::{self, Classification, Manifest, ManifestRoute};
use measure_detect::manifest_check::{self, ExpectedCount, Violation};
use measure_detect::manifest_diff;
use measure_perf::jsonread::MAX_BYTES;

const USAGE: &str = "usage: detect-manifest check <manifest> [--expect <route>:<classification>=<n>]... [--expect-total <n>]\n       detect-manifest freeze <manifest> --seed <u64> --harness-sha256 <hex> --on <YYYY-MM-DD>\n       detect-manifest verify <manifest> <freeze>\n       detect-manifest diff <old> <new>";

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

/// ASCII の数字だけの引数を `u64` として読む。空・`+`・小数・`u64` 超えは `None`。
fn parse_count(s: &str) -> Option<u64> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse::<u64>().ok()
}

/// `<route>:<classification>=<n>` を期待の件数として読む。
fn parse_expect(s: &str) -> Option<ExpectedCount> {
    let (key, n) = s.split_once('=')?;
    let (r, c) = key.split_once(':')?;
    Some(ExpectedCount {
        route: ManifestRoute::from_str_id(r)?,
        classification: Classification::from_str_id(c)?,
        count: parse_count(n)?,
    })
}

/// 読み終えた引数。
enum Cmd {
    Check {
        path: String,
        expected: Vec<ExpectedCount>,
        total: Option<u64>,
    },
    Freeze {
        path: String,
        seed: u64,
        harness: String,
        on: String,
    },
    Verify {
        manifest: String,
        freeze: String,
    },
    Diff {
        old: String,
        new: String,
    },
}

/// 位置引数とオプションに分ける。値を取るオプションは `value_opts` の名前だけ。
/// 位置引数は (引数の番号, 値)、オプションは (引数の番号, 名前, 値の引数の番号, 値)。
type Positional = (usize, String);
type Opt = (usize, String, usize, String);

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

/// 引数の番号は 1 始まりで、サブコマンドが 1。`rest` はサブコマンドの後ろ。
fn parse(args: &[String]) -> Result<Cmd, (u8, String)> {
    let Some(sub) = args.first() else {
        return Err(misuse(1, "missing subcommand"));
    };
    let rest = args.get(1..).unwrap_or(&[]);
    match sub.as_str() {
        "check" => {
            let (pos, opts) = split_args(rest, &["--expect", "--expect-total"])?;
            let mut expected: Vec<ExpectedCount> = Vec::new();
            let mut total = None;
            for (_, name, vi, v) in &opts {
                if name == "--expect" {
                    let Some(e) = parse_expect(v) else {
                        return Err(misuse(*vi, "malformed --expect value"));
                    };
                    if expected
                        .iter()
                        .any(|x| x.route == e.route && x.classification == e.classification)
                    {
                        return Err(misuse(*vi, "duplicate --expect value"));
                    }
                    expected.push(e);
                } else {
                    if total.is_some() {
                        return Err(misuse(*vi - 1, "--expect-total given more than once"));
                    }
                    let Some(n) = parse_count(v) else {
                        return Err(misuse(*vi, "malformed --expect-total value"));
                    };
                    total = Some(n);
                }
            }
            let [(_, path)] = &pos[..] else {
                return Err(misuse(1, "expected exactly one manifest path"));
            };
            Ok(Cmd::Check {
                path: path.clone(),
                expected,
                total,
            })
        }
        "freeze" => {
            let (pos, opts) = split_args(rest, &["--seed", "--harness-sha256", "--on"])?;
            let mut seed = None;
            let mut harness = None;
            let mut on = None;
            for (_, name, vi, v) in &opts {
                let dup = match name.as_str() {
                    "--seed" => seed.is_some(),
                    "--harness-sha256" => harness.is_some(),
                    _ => on.is_some(),
                };
                if dup {
                    return Err(misuse(*vi - 1, "option given more than once"));
                }
                match name.as_str() {
                    "--seed" => {
                        let Some(n) = parse_count(v) else {
                            return Err(misuse(*vi, "malformed --seed value"));
                        };
                        seed = Some(n);
                    }
                    "--harness-sha256" => harness = Some(v.clone()),
                    _ => on = Some(v.clone()),
                }
            }
            let (Some(seed), Some(harness), Some(on)) = (seed, harness, on) else {
                return Err(misuse(1, "--seed, --harness-sha256 and --on are required"));
            };
            let probe = FreezeRecord {
                manifest_sha256: "0".repeat(64),
                seed,
                harness_sha256: harness.clone(),
                frozen_on: on.clone(),
            };
            if probe.render_json().is_err() {
                return Err(misuse(1, "malformed --harness-sha256 or --on value"));
            }
            let [(_, path)] = &pos[..] else {
                return Err(misuse(1, "expected exactly one manifest path"));
            };
            Ok(Cmd::Freeze {
                path: path.clone(),
                seed,
                harness,
                on,
            })
        }
        "verify" | "diff" => {
            let (pos, _) = split_args(rest, &[])?;
            let [(_, a), (_, b)] = &pos[..] else {
                return Err(misuse(1, "expected exactly two paths"));
            };
            if sub == "verify" {
                Ok(Cmd::Verify {
                    manifest: a.clone(),
                    freeze: b.clone(),
                })
            } else {
                Ok(Cmd::Diff {
                    old: a.clone(),
                    new: b.clone(),
                })
            }
        }
        _ => Err(misuse(1, "unknown subcommand")),
    }
}

/// 通常のファイルで上限以下のものだけを読む。引数の番号は 1 始まり。
fn read_file(index: usize, path: &str) -> Result<Vec<u8>, (u8, String)> {
    let fail = || misuse(index, "cannot read file");
    let meta = std::fs::metadata(path).map_err(|_| fail())?;
    if !meta.is_file() || meta.len() > MAX_BYTES as u64 {
        return Err(fail());
    }
    std::fs::read(path).map_err(|_| fail())
}

fn bad(e: impl std::fmt::Display) -> (u8, String) {
    (1, format!("error: {e}"))
}

fn parse_manifest(bytes: &[u8]) -> Result<Manifest, (u8, String)> {
    manifest::parse(bytes).map_err(bad)
}

fn parse_freeze(bytes: &[u8]) -> Result<FreezeRecord, (u8, String)> {
    freeze::parse(bytes).map_err(bad)
}

fn violation_line(v: &Violation) -> String {
    match v {
        Violation::CountMismatch {
            route,
            classification,
            expected,
            actual,
        } => format!(
            "violation: {} {} {} expected={expected} actual={actual}",
            v.kind_str(),
            route.as_str(),
            classification.as_str()
        ),
        Violation::TotalMismatch { expected, actual } => format!(
            "violation: {} expected={expected} actual={actual}",
            v.kind_str()
        ),
        Violation::HarmlessNotReviewed { id } | Violation::ObservationInEntries { id } => {
            format!("violation: {} {id}", v.kind_str())
        }
    }
}

/// 位置引数のパスの引数の番号は、サブコマンドの後ろでの位置から決める。
/// ここでは分かりやすさのため、パスの番号はサブコマンドを 1 として数え直す。
fn run(args: &[String]) -> Result<Done, (u8, String)> {
    if args.len() == 1 && (args[0] == "--help" || args[0] == "-h") {
        return Ok(Done::ok(USAGE.to_string()));
    }
    let cmd = parse(args)?;
    match cmd {
        Cmd::Check {
            path,
            expected,
            total,
        } => {
            let m = parse_manifest(&read_file(path_index(args, &path), &path)?)?;
            let violations = manifest_check::check(&m, &expected, total).map_err(bad)?;
            if violations.is_empty() {
                Ok(Done::ok(format!("ok entries={}", m.entries.len())))
            } else {
                let lines: Vec<String> = violations.iter().map(violation_line).collect();
                Ok(Done {
                    code: 1,
                    stdout: String::new(),
                    stderr: lines.join("\n"),
                })
            }
        }
        Cmd::Freeze {
            path,
            seed,
            harness,
            on,
        } => {
            let m = parse_manifest(&read_file(path_index(args, &path), &path)?)?;
            let record = freeze::freeze(&m, seed, &harness, &on).map_err(bad)?;
            Ok(Done::ok(record.render_json().map_err(bad)?))
        }
        Cmd::Verify {
            manifest: mp,
            freeze: fp,
        } => {
            let ia = path_index(args, &mp);
            let ib = path_index_after(args, &fp, ia);
            let (ma, fb) = (read_file(ia, &mp)?, read_file(ib, &fp)?);
            let m = parse_manifest(&ma)?;
            let record = parse_freeze(&fb)?;
            match freeze::verify(&m, &record) {
                Ok(()) => Ok(Done::ok("ok".to_string())),
                Err(FreezeError::DigestMismatch) => Ok(Done {
                    code: 1,
                    stdout: String::new(),
                    stderr: "digest mismatch".to_string(),
                }),
                Err(e) => Err(bad(e)),
            }
        }
        Cmd::Diff { old, new } => {
            let ia = path_index(args, &old);
            let ib = path_index_after(args, &new, ia);
            let (ba, bb) = (read_file(ia, &old)?, read_file(ib, &new)?);
            let a = parse_manifest(&ba)?;
            let b = parse_manifest(&bb)?;
            let changes = manifest_diff::diff(&a, &b).map_err(bad)?;
            if changes.is_empty() {
                Ok(Done::ok("ok".to_string()))
            } else {
                let lines: Vec<String> = changes
                    .iter()
                    .map(|c| match c.id() {
                        Some(id) => format!("change: {} {id}", c.kind_str()),
                        None => format!("change: {}", c.kind_str()),
                    })
                    .collect();
                Ok(Done {
                    code: 1,
                    stdout: lines.join("\n"),
                    stderr: String::new(),
                })
            }
        }
    }
}

/// `path` が最初に現れる引数の番号（1 始まり）。見つからなければ 1。
fn path_index(args: &[String], path: &str) -> usize {
    path_index_after(args, path, 1)
}

/// `after` より後ろで `path` が最初に現れる引数の番号（1 始まり）。見つからなければ `after`。
fn path_index_after(args: &[String], path: &str, after: usize) -> usize {
    args.iter()
        .enumerate()
        .skip(after)
        .find(|(_, a)| a.as_str() == path)
        .map_or(after, |(i, _)| i + 1)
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
