//! 基準と変異体の作業ツリーで `cargo test` を流し、判定を 1 行の JSON で標準出力に出すコマンド（Unix のみ）。
//!
//! 使い方は `detect-d1 --group <名前> --baseline <作業ツリー> --mutant <作業ツリー> [-- <cargo test の引数>...]`。
//! `--group` は `[a-z0-9-]{1,64}`。各オプションはちょうど 1 回、値つきで受ける。
//! 出力のキーは `means`（`"d1"`）・`group`・`result`（`positive`・`negative`・`not-completed`・`type-rejected`）・
//! `reason`（陽性と完走しないときだけ固定の文字列、ほかは `null`）・`rebuild`（型で拒否のときだけ `true`）。
//!
//! 終了コード: 0 判定を出した / 2 誤用・引数の不備・実行器の失敗（JSON は出さない）。
//! 標準エラーには固定の英語 1 行だけを出し、入力の値・パスは出さない。
//! 環境変数は `D1Config::default` が読む `CARGO` だけ。打ち切りの長さを変える口は無い。

#[cfg(unix)]
mod unix {
    use std::ffi::OsString;
    use std::path::PathBuf;
    use std::process::ExitCode;

    use measure_detect::d1::{
        D1Config, D1Verdict, NotCompletedReason, PositiveReason, is_rebuild_target, run_d1,
    };

    /// 解析した引数。
    #[derive(Debug, PartialEq, Eq)]
    pub(super) struct Args {
        pub group: String,
        pub baseline: PathBuf,
        pub mutant: PathBuf,
        pub test_args: Vec<String>,
    }

    /// `--group` の値が `[a-z0-9-]{1,64}` か。
    pub(super) fn valid_group(s: &str) -> bool {
        (1..=64).contains(&s.len())
            && s.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    }

    /// 引数を読む。`Err` は標準エラーに出す固定の文言。
    pub(super) fn parse_args(args: &[OsString]) -> Result<Args, String> {
        let mut group: Option<String> = None;
        let mut baseline: Option<PathBuf> = None;
        let mut mutant: Option<PathBuf> = None;
        let mut test_args = Vec::new();
        let mut i = 0;
        while i < args.len() {
            let a = &args[i];
            let n = i + 1;
            if a == "--" {
                for (j, t) in args[i + 1..].iter().enumerate() {
                    let s = t
                        .to_str()
                        .ok_or_else(|| format!("error: arg {}: not valid UTF-8", n + 1 + j))?;
                    test_args.push(s.to_string());
                }
                break;
            }
            let key = a.to_str().unwrap_or("");
            if !matches!(key, "--group" | "--baseline" | "--mutant") {
                return Err(format!("error: arg {n}: unknown option"));
            }
            let Some(v) = args.get(i + 1) else {
                return Err(format!("error: arg {n}: missing value"));
            };
            let dup = || format!("error: arg {n}: duplicate option");
            match key {
                "--group" => {
                    if group.is_some() {
                        return Err(dup());
                    }
                    let s = v
                        .to_str()
                        .filter(|s| valid_group(s))
                        .ok_or_else(|| format!("error: arg {}: invalid group", n + 1))?;
                    group = Some(s.to_string());
                }
                "--baseline" => {
                    if baseline.is_some() {
                        return Err(dup());
                    }
                    baseline = Some(PathBuf::from(v));
                }
                _ => {
                    if mutant.is_some() {
                        return Err(dup());
                    }
                    mutant = Some(PathBuf::from(v));
                }
            }
            i += 2;
        }
        match (group, baseline, mutant) {
            (Some(group), Some(baseline), Some(mutant)) => Ok(Args {
                group,
                baseline,
                mutant,
                test_args,
            }),
            _ => Err("error: missing required option".to_string()),
        }
    }

    /// 判定を `(result, reason)` の文字列へ写す。
    pub(super) fn describe(v: &D1Verdict) -> (&'static str, Option<&'static str>) {
        match v {
            D1Verdict::Positive(PositiveReason::TestFailed) => ("positive", Some("test-failed")),
            D1Verdict::Positive(PositiveReason::Signal) => ("positive", Some("signal")),
            D1Verdict::Positive(PositiveReason::TimedOut) => ("positive", Some("timed-out")),
            D1Verdict::Negative => ("negative", None),
            D1Verdict::NotCompleted(NotCompletedReason::Incomplete) => {
                ("not-completed", Some("incomplete"))
            }
            D1Verdict::NotCompleted(NotCompletedReason::ExitedWithoutFailure) => {
                ("not-completed", Some("exited-without-failure"))
            }
            D1Verdict::TypeRejected => ("type-rejected", None),
        }
    }

    /// 出力の 1 行を組む。`group` は検査済みの文字だけなので逃がしは要らない。
    pub(super) fn render(group: &str, v: &D1Verdict) -> String {
        let (result, reason) = describe(v);
        let reason = reason.map_or_else(|| "null".to_string(), |r| format!("\"{r}\""));
        format!(
            "{{\"means\":\"d1\",\"group\":\"{group}\",\"result\":\"{result}\",\"reason\":{reason},\"rebuild\":{}}}",
            is_rebuild_target(v)
        )
    }

    pub(super) fn real_main() -> ExitCode {
        // `args()` は非 Unicode で panic するので `args_os()` で取る。
        let raw: Vec<OsString> = std::env::args_os().skip(1).collect();
        let args = match parse_args(&raw) {
            Ok(a) => a,
            Err(m) => {
                eprintln!("{m}");
                return ExitCode::from(2);
            }
        };
        if !args.baseline.is_dir() {
            eprintln!("error: --baseline is not a directory");
            return ExitCode::from(2);
        }
        if !args.mutant.is_dir() {
            eprintln!("error: --mutant is not a directory");
            return ExitCode::from(2);
        }
        let cfg = D1Config {
            test_args: args.test_args,
            ..D1Config::default()
        };
        match run_d1(&args.baseline, &args.mutant, &cfg) {
            Ok(v) => {
                println!("{}", render(&args.group, &v));
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("error: {e}");
                ExitCode::from(2)
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn os(v: &[&str]) -> Vec<OsString> {
            v.iter().map(OsString::from).collect()
        }

        const BASE: [&str; 6] = ["--group", "g1", "--baseline", "/b", "--mutant", "/m"];

        #[test]
        fn describe_covers_every_verdict() {
            let all = [
                (
                    D1Verdict::Positive(PositiveReason::TestFailed),
                    "positive",
                    Some("test-failed"),
                ),
                (
                    D1Verdict::Positive(PositiveReason::Signal),
                    "positive",
                    Some("signal"),
                ),
                (
                    D1Verdict::Positive(PositiveReason::TimedOut),
                    "positive",
                    Some("timed-out"),
                ),
                (D1Verdict::Negative, "negative", None),
                (
                    D1Verdict::NotCompleted(NotCompletedReason::Incomplete),
                    "not-completed",
                    Some("incomplete"),
                ),
                (
                    D1Verdict::NotCompleted(NotCompletedReason::ExitedWithoutFailure),
                    "not-completed",
                    Some("exited-without-failure"),
                ),
                (D1Verdict::TypeRejected, "type-rejected", None),
            ];
            for (v, r, why) in all {
                assert_eq!(describe(&v), (r, why));
            }
        }

        #[test]
        fn render_lines() {
            assert_eq!(
                render("a-1", &D1Verdict::Negative),
                r#"{"means":"d1","group":"a-1","result":"negative","reason":null,"rebuild":false}"#
            );
            assert_eq!(
                render("x", &D1Verdict::TypeRejected),
                r#"{"means":"d1","group":"x","result":"type-rejected","reason":null,"rebuild":true}"#
            );
            assert_eq!(
                render(
                    "x",
                    &D1Verdict::NotCompleted(NotCompletedReason::Incomplete)
                ),
                r#"{"means":"d1","group":"x","result":"not-completed","reason":"incomplete","rebuild":false}"#
            );
        }

        #[test]
        fn group_bounds() {
            assert!(!valid_group(""));
            assert!(valid_group(&"a".repeat(64)));
            assert!(!valid_group(&"a".repeat(65)));
            assert!(valid_group("a-0"));
            assert!(!valid_group("A"));
            assert!(!valid_group("a_b"));
        }

        #[test]
        fn parses_basic_and_rest() {
            let a = parse_args(&os(&BASE)).unwrap();
            assert_eq!(a.group, "g1");
            assert!(a.test_args.is_empty());
            let mut v = BASE.to_vec();
            v.extend(["--", "--lib", "--group"]);
            let a = parse_args(&os(&v)).unwrap();
            assert_eq!(a.test_args, vec!["--lib", "--group"]);
        }

        #[cfg(unix)]
        #[test]
        fn non_utf8_rest_arg_reports_its_own_position() {
            use std::os::unix::ffi::OsStringExt;
            let mut v = os(&BASE);
            v.extend(os(&["--", "ok"]));
            v.push(OsString::from_vec(vec![0xff, 0xfe]));
            // BASE は 6 個、"--" が 7、"ok" が 8、不正な引数が 9。
            assert_eq!(
                parse_args(&v).err().as_deref(),
                Some("error: arg 9: not valid UTF-8")
            );
        }

        #[test]
        fn rejects_misuse() {
            assert!(parse_args(&[]).is_err());
            assert!(parse_args(&os(&BASE[..4])).is_err());
            let mut dup = BASE.to_vec();
            dup.extend(["--mutant", "/n"]);
            assert!(parse_args(&os(&dup)).is_err());
            let mut unk = BASE.to_vec();
            unk.extend(["--timeout-secs", "1"]);
            assert!(parse_args(&os(&unk)).is_err());
            let mut pos = BASE.to_vec();
            pos.push("x");
            assert!(parse_args(&os(&pos)).is_err());
            assert!(parse_args(&os(&["--group", "g", "--baseline"])).is_err());
            assert!(parse_args(&os(&["--group=g1"])).is_err());
            assert!(
                parse_args(&os(&[
                    "--group",
                    "Bad_Name",
                    "--baseline",
                    "/b",
                    "--mutant",
                    "/m"
                ]))
                .is_err()
            );
        }
    }
}

#[cfg(unix)]
fn main() -> std::process::ExitCode {
    unix::real_main()
}

#[cfg(not(unix))]
fn main() -> std::process::ExitCode {
    eprintln!("error: detect-d1 requires a Unix target");
    std::process::ExitCode::from(2)
}
