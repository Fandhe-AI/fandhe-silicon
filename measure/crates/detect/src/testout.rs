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

fn status_of(word: &str) -> Option<TestStatus> {
    match word.trim_end_matches(',') {
        "ok" => Some(TestStatus::Ok),
        "FAILED" => Some(TestStatus::Failed),
        "ignored" => Some(TestStatus::Ignored),
        _ => None,
    }
}

/// 標準出力を読む位置。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// 塊の外。`running N test(s)` の行だけを見る。
    Outside,
    /// 塊の中で、試験ごとの行を読む。
    Results,
    /// `failures:`・`successes:` の後の詳細本文。行は全部読み捨てる。
    Detail,
    /// 詳細の後ろの名前の一覧。`failures:`・`successes:` の行の後で、字下げした名前の行と空行が続く間だけ。
    /// この状態の `test result:` の行でだけ塊を閉じる。
    List,
}

/// `cargo test` の標準出力から試験ごとの結果と塊の終わりを読む。
///
/// 1 行ずつ `Outside`・`Results`・`Detail` の状態を遷移する。
/// `Results` では試験の行を記録し、`failures:`・`successes:` の行で `Detail` へ移り、
/// `test result:` で始まる行で塊を完走として閉じる。
/// `Detail` では行を読み捨て（取り込まれた試験の出力の `test result:`・`running` の行を含む）、
/// `failures:`・`successes:` の行の後の名前の一覧（字下げした行と空行）を `List` として読む。
/// 塊を閉じるのは `List` の中の `test result:` の行だけで、かつ一覧の名前がその塊で読んだ
/// 同じ結果の試験の名前と一致するときに限る（本文が似せた一覧では閉じない）。一覧でない行が来たら `Detail` へ戻る。
/// `Results` で `test result:` の無いまま `running` の行が来たとき、また出力の終わりで
/// 閉じていない塊は、完走していない塊として残す。
/// 同じ鍵が 2 回出たとき、先に `Failed` があればそれを残し、ほかは後の行で上書きする。
pub fn parse_tests(stdout: &str) -> ParsedTests {
    let mut out = ParsedTests::default();
    let mut phase = Phase::Outside;
    let mut list: Option<(TestStatus, Vec<String>)> = None;
    for line in stdout.lines().map(|l| l.trim_end_matches('\r')) {
        match phase {
            Phase::Outside => {
                if is_running_line(line) {
                    out.complete.push(false);
                    phase = Phase::Results;
                }
                continue;
            }
            Phase::Detail | Phase::List => {
                if let Some(kind) = list_header(line) {
                    list = Some((kind, Vec::new()));
                    phase = Phase::List;
                } else if phase == Phase::List && line.starts_with("test result:") {
                    let ok = list
                        .take()
                        .is_some_and(|(kind, names)| list_matches(&out, kind, names));
                    if ok {
                        close_block(&mut out);
                        phase = Phase::Outside;
                    } else {
                        phase = Phase::Detail;
                    }
                } else if phase == Phase::List && line.is_empty() {
                    // 名前の一覧の続き。
                } else if let (Phase::List, Some(name), Some((_, names))) =
                    (phase, line.strip_prefix("    "), list.as_mut())
                {
                    names.push(name.to_string());
                } else {
                    phase = Phase::Detail;
                }
                continue;
            }
            Phase::Results => {}
        }
        if is_running_line(line) {
            // 前の塊は `test result:` が無いまま終わった。完走していない塊のまま新しい塊を始める。
            out.complete.push(false);
            continue;
        }
        if line.starts_with("test result:") {
            close_block(&mut out);
            phase = Phase::Outside;
            continue;
        }
        if line.starts_with("failures:") || line.starts_with("successes:") {
            phase = Phase::Detail;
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

/// `failures:`・`successes:` の行なら、その一覧が挙げる結果の種類を返す。
fn list_header(line: &str) -> Option<TestStatus> {
    if line.starts_with("failures:") {
        Some(TestStatus::Failed)
    } else if line.starts_with("successes:") {
        Some(TestStatus::Ok)
    } else {
        None
    }
}

/// 一覧の名前が、いまの塊で読んだ同じ結果の試験の名前と過不足なく一致するとき真。
fn list_matches(out: &ParsedTests, kind: TestStatus, mut names: Vec<String>) -> bool {
    let block = out.complete.len().saturating_sub(1);
    let mut known: Vec<&str> = out
        .tests
        .iter()
        .filter(|(k, st)| k.block == block && **st == kind)
        .map(|(k, _)| k.name.as_str())
        .collect();
    known.sort_unstable();
    names.sort_unstable();
    known.len() == names.len() && known.iter().zip(&names).all(|(a, b)| *a == b)
}

/// いまの塊を完走として記録する。
fn close_block(out: &mut ParsedTests) {
    if let Some(last) = out.complete.last_mut() {
        *last = true;
    }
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
        let s = "running 1 test\ntest t1 ... ok\n\nsuccesses:\n\n---- t1 stdout ----\nrunning 1 test\ntest y ... ok\n\nsuccesses:\n    t1\n\ntest result: ok. 1 passed; 0 failed; finished in 0.00s\n";
        let p = parse_tests(s);
        assert_eq!(p.complete, vec![true]);
        assert_eq!(p.tests.len(), 1);
        assert_eq!(p.tests[&key(0, "t1")], TestStatus::Ok);
    }

    #[test]
    fn two_single_test_blocks_with_show_output_both_complete() {
        let one = |n: &str| {
            format!(
                "running 1 test\ntest {n} ... ok\n\nsuccesses:\n\n---- {n} stdout ----\nout\n\nsuccesses:\n    {n}\n\ntest result: ok. 1 passed; 0 failed; finished in 0.00s\n\n"
            )
        };
        let p = parse_tests(&(one("a") + &one("b")));
        assert_eq!(p.complete, vec![true, true]);
        assert_eq!(p.tests.len(), 2);
        assert_eq!(p.tests[&key(0, "a")], TestStatus::Ok);
        assert_eq!(p.tests[&key(1, "b")], TestStatus::Ok);
    }

    #[test]
    fn two_failing_blocks_with_same_count_both_complete() {
        let one = |n: &str| {
            format!(
                "running 1 test\ntest {n} ... FAILED\n\nfailures:\n\n---- {n} stdout ----\nboom\n\nfailures:\n    {n}\n\ntest result: FAILED. 0 passed; 1 failed; finished in 0.00s\n\n"
            )
        };
        let p = parse_tests(&(one("x") + &one("y")));
        assert_eq!(p.complete, vec![true, true]);
        assert_eq!(p.tests[&key(0, "x")], TestStatus::Failed);
        assert_eq!(p.tests[&key(1, "y")], TestStatus::Failed);
    }

    #[test]
    fn test_result_and_running_inside_detail_body_do_not_close_block() {
        let s = "running 1 test\ntest t1 ... ok\n\nsuccesses:\n\n---- t1 stdout ----\ntest result: ok. 0 passed\nrunning 1 test\ntest z ... ok\n\nsuccesses:\n    t1\n\ntest result: ok. 1 passed; 0 failed; finished in 0.00s\n\nrunning 1 test\ntest t2 ... ok\n\ntest result: ok. 1 passed\n";
        let p = parse_tests(s);
        assert_eq!(p.complete, vec![true, true]);
        assert_eq!(p.tests.len(), 2);
        assert_eq!(p.tests[&key(0, "t1")], TestStatus::Ok);
        assert_eq!(p.tests[&key(1, "t2")], TestStatus::Ok);
    }

    #[test]
    fn fake_list_and_result_in_detail_body_do_not_close_block() {
        let s = "running 1 test\ntest t1 ... ok\n\nsuccesses:\n\n---- t1 stdout ----\nsuccesses:\n    inner\n\ntest result: ok.\nrunning 1 test\n\nsuccesses:\n    t1\n\ntest result: ok. 1 passed; 0 failed; finished in 0.00s\n";
        let p = parse_tests(s);
        assert_eq!(p.complete, vec![true]);
        assert_eq!(p.tests.len(), 1);
    }

    #[test]
    fn detail_lines_that_look_like_tests_are_ignored() {
        let s = "running 1 test\ntest t1 ... ok\n\nsuccesses:\n\n---- t1 stdout ----\nrunning 1 test\ntest y ... ok\n\nsuccesses:\n    t1\n\ntest result: ok. 1 passed; 0 failed; finished in 0.00s\n";
        let p = parse_tests(s);
        assert_eq!(p.complete, vec![true]);
        assert!(!p.tests.contains_key(&key(0, "y")));
        assert!(!p.tests.contains_key(&key(1, "y")));
    }

    #[test]
    fn block_without_result_before_next_running_is_incomplete() {
        let s = "running 1 test\ntest a ... ok\nrunning 1 test\ntest b ... ok\ntest result: ok.\n";
        let p = parse_tests(s);
        assert_eq!(p.complete, vec![false, true]);
        assert_eq!(p.tests[&key(0, "a")], TestStatus::Ok);
        assert_eq!(p.tests[&key(1, "b")], TestStatus::Ok);
    }

    #[test]
    fn block_open_at_end_of_output_is_incomplete() {
        let in_results = "running 1 test\ntest a ... ok\n";
        assert_eq!(parse_tests(in_results).complete, vec![false]);
        let in_detail = "running 1 test\ntest a ... ok\n\nsuccesses:\n\n---- a stdout ----\nx\n";
        assert_eq!(parse_tests(in_detail).complete, vec![false]);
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
