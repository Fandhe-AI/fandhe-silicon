//! `cargo test` の出力を読む純粋関数。
//!
//! 標準出力から試験ごとの結果と、対象ごとの塊が終わりの行まで流れたかを読み、
//! 標準エラーから signal による終了の報告の番号を読む。読めない行は黙って飛ばし、panic しない。

use std::collections::BTreeMap;

/// 試験の鍵。標準出力の中の塊の番号（0 から）と試験の名前の組。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TestKey {
    /// `running N tests` の行で始まる塊の番号。
    pub block: usize,
    /// 試験の名前。
    pub name: String,
}

/// 試験 1 件の結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TestStatus {
    /// 通った。
    Ok,
    /// 失敗した。
    Failed,
    /// 無視された。
    Ignored,
}

/// 標準出力から読んだ結果。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ParsedTests {
    /// 鍵ごとの結果。
    pub tests: BTreeMap<TestKey, TestStatus>,
    /// 塊ごとに、`test result:` の行で閉じたとき真（添字が塊の番号）。
    pub complete: Vec<bool>,
}

fn is_running_line(line: &str) -> bool {
    let Some(rest) = line.strip_prefix("running ") else {
        return false;
    };
    match rest {
        "1 test" => true,
        _ => rest
            .strip_suffix(" tests")
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())),
    }
}

/// ハーネス末尾の集計行（`test result: ok. N passed; ...; finished in Ts`）の形か。
fn is_summary_line(line: &str) -> bool {
    (line.starts_with("test result: ok. ") || line.starts_with("test result: FAILED. "))
        && line.contains(" passed; ")
        && line.contains("finished in ")
}

/// `running N test(s)` の行の N。
fn declared_count(line: &str) -> usize {
    line.strip_prefix("running ")
        .and_then(|r| r.split_whitespace().next())
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

/// 集計行の `N passed; M failed; K ignored; L measured` の合計。桁あふれする行は読めない行として `None`。
fn summary_total(line: &str) -> Option<usize> {
    let mut total = 0usize;
    for seg in line.split(';') {
        let seg = seg.trim();
        let seg = seg.rsplit_once(". ").map_or(seg, |(_, r)| r);
        let Some((n, word)) = seg.split_once(' ') else {
            continue;
        };
        if !matches!(word, "passed" | "failed" | "ignored" | "measured") {
            continue;
        }
        if let Ok(n) = n.parse::<usize>() {
            total = total.checked_add(n)?;
        }
    }
    Some(total)
}

/// 詳細の末尾の名前の一覧の進み具合（見出し → 字下げの名前 → 空行）。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tail {
    None,
    Header,
    List,
    Blank,
}

fn status_of(word: &str) -> Option<TestStatus> {
    match word.trim_end_matches(',') {
        "ok" => Some(TestStatus::Ok),
        "FAILED" => Some(TestStatus::Failed),
        "ignored" => Some(TestStatus::Ignored),
        _ => None,
    }
}

/// `cargo test` の標準出力から試験ごとの結果と塊の終わりを読む。
///
/// 同じ鍵が 2 回出たとき、先に `Failed` があればそれを残し、ほかは後の行で上書きする。
/// 塊の中で `failures:`・`successes:` の行を見た後は、ハーネス末尾の集計行まで試験の行を読まない
/// （詳細の本文にある `test result:` や `running` の行では塊を閉じも開きもしない）。
/// 詳細の中で塊を閉じるのは、末尾の名前の一覧（見出し・字下げの名前・空行）の直後にあり、
/// 件数の合計が `running` の行の件数と合い、後ろに同じ件数の同形の集計行が無い集計行だけ。
/// 本文が構造ごと似せた出力では、最後の同形の集計行を本物とみなす（次の塊が同じ件数の
/// 詳細つきの塊だと、その塊と合わさって読まれる限界がある）。
pub fn parse_tests(stdout: &str) -> ParsedTests {
    let mut out = ParsedTests::default();
    let mut open = false;
    let mut in_detail = false;
    let mut tail = Tail::None;
    let mut declared = 0usize;
    let lines: Vec<&str> = stdout.lines().map(|l| l.trim_end_matches('\r')).collect();
    // 末尾の名前の一覧の直後に続く、形の整った集計行の位置と件数の合計。
    let shaped: Vec<Option<usize>> = (0..lines.len())
        .map(|j| {
            (j >= 2
                && is_summary_line(lines[j])
                && lines[j - 1].is_empty()
                && lines[j - 2].starts_with("    "))
            .then(|| summary_total(lines[j]))
            .flatten()
        })
        .collect();
    for (i, &line) in lines.iter().enumerate() {
        if !in_detail && is_running_line(line) {
            out.complete.push(false);
            open = true;
            in_detail = false;
            tail = Tail::None;
            declared = declared_count(line);
            continue;
        }
        if !open {
            continue;
        }
        // 詳細の中では、後ろに同じ件数の形の整った集計行がもう無いときだけ閉じる
        // （本文が似せた行より、最後の行を本物とみなす）。
        let closes = !in_detail
            || (tail == Tail::Blank
                && is_summary_line(line)
                && summary_total(line) == Some(declared)
                && !shaped[i + 1..].contains(&Some(declared)));
        if line.starts_with("test result:") && closes {
            if let Some(last) = out.complete.last_mut() {
                *last = true;
            }
            open = false;
            in_detail = false;
            continue;
        }
        if line.starts_with("failures:") || line.starts_with("successes:") {
            in_detail = true;
            tail = Tail::Header;
            continue;
        }
        if in_detail {
            tail = match (tail, line) {
                (Tail::Header | Tail::List, l) if l.starts_with("    ") => Tail::List,
                (Tail::List, "") => Tail::Blank,
                _ => Tail::None,
            };
            continue;
        }
        let Some(rest) = line.strip_prefix("test ") else {
            continue;
        };
        let Some((name, status)) = rest.rsplit_once(" ... ") else {
            continue;
        };
        let word = status.split_whitespace().next().unwrap_or("");
        let Some(st) = status_of(word) else {
            continue;
        };
        let key = TestKey {
            block: out.complete.len() - 1,
            name: name.to_string(),
        };
        if out.tests.get(&key) == Some(&TestStatus::Failed) {
            continue;
        }
        out.tests.insert(key, st);
    }
    out
}

/// `cargo test` の標準エラーから、signal で終わった報告の signal の番号を出た順に読む。
///
/// 番号が `i32` に読めない行は報告として数えず捨てる。
pub fn signal_reports(stderr: &str) -> Vec<i32> {
    let mut v = Vec::new();
    for line in stderr.lines() {
        if !line.contains("process didn't exit successfully") {
            continue;
        }
        let Some(pos) = line.rfind("(signal: ") else {
            continue;
        };
        let digits: String = line[pos + "(signal: ".len()..]
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        if let Ok(n) = digits.parse::<i32>() {
            v.push(n);
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(block: usize, name: &str) -> TestKey {
        TestKey {
            block,
            name: name.to_string(),
        }
    }

    #[test]
    fn mixed_statuses() {
        let s = "running 4 tests\ntest t1 ... ok\ntest t2 ... FAILED\ntest t3 ... ignored\ntest t4 ... ignored, why\n\ntest result: FAILED. 1 passed\n";
        let p = parse_tests(s);
        assert_eq!(p.complete, vec![true]);
        assert_eq!(p.tests[&key(0, "t1")], TestStatus::Ok);
        assert_eq!(p.tests[&key(0, "t2")], TestStatus::Failed);
        assert_eq!(p.tests[&key(0, "t3")], TestStatus::Ignored);
        assert_eq!(p.tests[&key(0, "t4")], TestStatus::Ignored);
    }

    #[test]
    fn singular_and_same_name_in_two_blocks() {
        let s = "running 1 test\ntest t1 ... ok\ntest result: ok.\nrunning 1 test\ntest t1 ... FAILED\ntest result: FAILED.\n";
        let p = parse_tests(s);
        assert_eq!(p.complete, vec![true, true]);
        assert_eq!(p.tests[&key(0, "t1")], TestStatus::Ok);
        assert_eq!(p.tests[&key(1, "t1")], TestStatus::Failed);
    }

    #[test]
    fn doctest_name_splits_at_last_separator() {
        let s = "running 1 test\ntest src/lib.rs - f (line 3) ... ok\ntest result: ok.\n";
        let p = parse_tests(s);
        assert_eq!(p.tests[&key(0, "src/lib.rs - f (line 3)")], TestStatus::Ok);
    }

    #[test]
    fn running_line_inside_detail_does_not_open_block() {
        let s = "running 1 test\ntest t1 ... ok\n\nsuccesses:\n\n---- t1 stdout ----\nrunning 1 test\n\nsuccesses:\n    t1\n\ntest result: ok. 1 passed; 0 failed; finished in 0.00s\n";
        let p = parse_tests(s);
        assert_eq!(p.complete, vec![true]);
        assert_eq!(p.tests[&key(0, "t1")], TestStatus::Ok);
    }

    #[test]
    fn result_line_inside_detail_does_not_close_block() {
        let s = "running 1 test\ntest t1 ... ok\n\nsuccesses:\n\n---- t1 stdout ----\ntest result: ok. fake\nrunning 1 test\ntest fake ... ok\n\nsuccesses:\n    t1\n\ntest result: ok. 1 passed; 0 failed; finished in 0.00s\n";
        let p = parse_tests(s);
        assert_eq!(p.complete, vec![true]);
        assert_eq!(p.tests.len(), 1);
        assert_eq!(p.tests[&key(0, "t1")], TestStatus::Ok);
    }

    #[test]
    fn full_summary_line_inside_detail_does_not_close_block() {
        let s = "running 1 test\ntest t1 ... ok\n\nsuccesses:\n\n---- t1 stdout ----\ntest result: ok. 1 passed; 0 failed; finished in 0.00s\nrunning 1 test\n\nsuccesses:\n    t1\n\ntest result: ok. 1 passed; 0 failed; finished in 0.00s\n";
        let p = parse_tests(s);
        assert_eq!(p.complete, vec![true]);
        assert_eq!(p.tests[&key(0, "t1")], TestStatus::Ok);
    }

    #[test]
    fn names_and_summary_inside_detail_do_not_close_block() {
        let s = "running 1 test\ntest t1 ... ok\n\nsuccesses:\n\n---- t1 stdout ----\nsuccesses:\n    t1\n\ntest result: ok. 1 passed; 0 failed; finished in 0.00s\nrunning 1 test\n\nsuccesses:\n    t1\n\ntest result: ok. 1 passed; 0 failed; finished in 0.00s\n";
        let p = parse_tests(s);
        assert_eq!(p.complete, vec![true]);
        assert_eq!(p.tests[&key(0, "t1")], TestStatus::Ok);
    }

    #[test]
    fn overflowing_summary_is_rejected_without_panic() {
        let s = "running 1 test\ntest t1 ... ok\n\nsuccesses:\n\n---- t1 stdout ----\nx\n\nsuccesses:\n    t1\n\ntest result: ok. 18446744073709551615 passed; 2 failed; finished in 0.00s\n";
        let p = parse_tests(s);
        assert_eq!(p.complete, vec![false]);
        assert_eq!(
            summary_total("test result: ok. 18446744073709551615 passed; 2 failed"),
            None
        );
        assert_eq!(
            summary_total("test result: ok. 1 passed; 2 failed"),
            Some(3)
        );
    }

    #[test]
    fn unclosed_block_then_next() {
        let s = "running 2 tests\ntest t1 ... ok\nrunning 1 test\ntest t2 ... ok\ntest result: ok.\nrunning 1 test\n";
        let p = parse_tests(s);
        assert_eq!(p.complete, vec![false, true, false]);
    }

    #[test]
    fn lines_after_failures_are_not_keys() {
        let s = "running 1 test\ntest t1 ... FAILED\n\nfailures:\n\n---- t1 stdout ----\ntest fake ... ok\n\nfailures:\n    t1\n\ntest result: FAILED. 0 passed; 1 failed; finished in 0.00s\n";
        let p = parse_tests(s);
        assert_eq!(p.tests.len(), 1);
        assert_eq!(p.tests[&key(0, "t1")], TestStatus::Failed);
        assert_eq!(p.complete, vec![true]);
    }

    #[test]
    fn unreadable_lines_are_skipped() {
        let s = "test before ... ok\nrunning 2 tests\ntest t1 ... \ntest t2 ... weird\nnoise\ntest t3 ... ok\n";
        let p = parse_tests(s);
        assert_eq!(p.tests.len(), 1);
        assert_eq!(p.tests[&key(0, "t3")], TestStatus::Ok);
        assert_eq!(parse_tests(""), ParsedTests::default());
    }

    #[test]
    fn crlf_lines() {
        let s = "running 1 test\r\ntest t1 ... ok\r\ntest result: ok.\r\n";
        let p = parse_tests(s);
        assert_eq!(p.tests[&key(0, "t1")], TestStatus::Ok);
        assert_eq!(p.complete, vec![true]);
    }

    #[test]
    fn failed_is_kept_on_duplicate() {
        let s = "running 2 tests\ntest t1 ... FAILED\ntest t1 ... ok\ntest t2 ... ok\ntest t2 ... FAILED\ntest result: x\n";
        let p = parse_tests(s);
        assert_eq!(p.tests[&key(0, "t1")], TestStatus::Failed);
        assert_eq!(p.tests[&key(0, "t2")], TestStatus::Failed);
    }

    #[test]
    fn observed_shape() {
        let s = "\nrunning 2 tests\n\nrunning 2 tests\n\nrunning 1 test\ntest src/lib.rs - add (line 1) ... ok\n\ntest result: ok. 1 passed; 0 failed\n\n";
        let p = parse_tests(s);
        assert_eq!(p.complete, vec![false, false, true]);
        assert_eq!(p.tests.len(), 1);
        assert_eq!(
            p.tests[&key(2, "src/lib.rs - add (line 1)")],
            TestStatus::Ok
        );
    }

    #[test]
    fn signals() {
        let one = "error: test failed\nprocess didn't exit successfully: `/x/y` (signal: 6, SIGABRT: process abort signal)\n";
        assert_eq!(signal_reports(one), vec![6]);
        let two = "process didn't exit successfully: `/x/y` (signal: 6, SIGABRT)\nprocess didn't exit successfully: `/x/z` (signal: 11, SIGSEGV)\n";
        assert_eq!(signal_reports(two), vec![6, 11]);
        assert!(
            signal_reports("process didn't exit successfully: `/x/y` (exit status: 3)\n")
                .is_empty()
        );
        assert!(signal_reports("got a signal: 9 somewhere\n").is_empty());
    }
}
