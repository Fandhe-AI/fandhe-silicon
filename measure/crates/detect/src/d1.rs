//! 基準の run と変異体の run から陽性・陰性・完走しない・型で拒否を返す純粋関数。
//!
//! `cargo test` の出力の読み取りは `testout`、プロセスの取り込みは `supervise` が持つ。

use crate::classify::PairResult;
use crate::supervise::{Captured, D1Error, Ended};
use crate::testout::{ParsedTests, TestStatus, parse_tests, signal_reports};

/// 1 回の run から読んだ内容。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunReport {
    /// 終わり方。
    pub ended: Ended,
    /// 標準出力から読んだ試験の結果。
    pub tests: ParsedTests,
    /// 標準エラーから読んだ signal の番号。
    pub signals: Vec<i32>,
}

/// 取り込んだ出力から run の内容を読む。上限で切れた出力は `D1Error::OutputLimit`。
pub fn report_from(captured: &Captured) -> Result<RunReport, D1Error> {
    if captured.truncated {
        return Err(D1Error::OutputLimit);
    }
    let out = String::from_utf8_lossy(&captured.stdout);
    let err = String::from_utf8_lossy(&captured.stderr);
    Ok(RunReport {
        ended: captured.ended,
        tests: parse_tests(&out),
        signals: signal_reports(&err),
    })
}

/// 変異体の run の入力。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum D1Run {
    /// ビルドが型検査で拒否された。
    TypeRejected,
    /// 試験を流した。
    Ran(RunReport),
}

/// 陽性の理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PositiveReason {
    /// 基準で失敗していない試験が失敗した。
    TestFailed,
    /// signal の報告、または signal での終了。
    Signal,
    /// 打ち切りの時間を過ぎた。
    TimedOut,
    /// 塊が閉じない、塊の数が違う、または基準で通った試験が欠けた。
    Incomplete,
}

/// 完走しない理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotCompletedReason {
    /// 失敗も signal も無いのに終了コードが 0 でない。
    ExitedWithoutFailure,
}

/// 判定。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum D1Verdict {
    /// 陽性。
    Positive(PositiveReason),
    /// 陰性。
    Negative,
    /// 完走しない。
    NotCompleted(NotCompletedReason),
    /// 型で拒否。
    TypeRejected,
}

fn baseline_completed(b: &RunReport) -> bool {
    b.ended == Ended::Exited(0)
        && b.signals.is_empty()
        && !b.tests.complete.is_empty()
        && b.tests.complete.iter().all(|c| *c)
        && b.tests.tests.values().any(|st| *st == TestStatus::Ok)
}

/// 基準の run と変異体の run から判定を返す（MAINT-6）。
///
/// 基準が完走していなければ、変異体を見ずに `D1Error::BaselineNotCompleted`。
/// 理由は `TestFailed`・`Signal`・`TimedOut`・`Incomplete` の順で最初に当たるものを返す。
pub fn judge(baseline: &RunReport, mutant: &D1Run) -> Result<D1Verdict, D1Error> {
    if !baseline_completed(baseline) {
        return Err(D1Error::BaselineNotCompleted);
    }
    let r = match mutant {
        D1Run::TypeRejected => return Ok(D1Verdict::TypeRejected),
        D1Run::Ran(r) => r,
    };
    let failed_new = r.tests.tests.iter().any(|(k, st)| {
        *st == TestStatus::Failed && baseline.tests.tests.get(k) != Some(&TestStatus::Failed)
    });
    if failed_new {
        return Ok(D1Verdict::Positive(PositiveReason::TestFailed));
    }
    if !r.signals.is_empty() || matches!(r.ended, Ended::Signaled(_)) {
        return Ok(D1Verdict::Positive(PositiveReason::Signal));
    }
    if r.ended == Ended::TimedOut {
        return Ok(D1Verdict::Positive(PositiveReason::TimedOut));
    }
    let missing = baseline
        .tests
        .tests
        .iter()
        .any(|(k, st)| *st == TestStatus::Ok && !r.tests.tests.contains_key(k));
    if r.tests.complete.iter().any(|c| !*c)
        || r.tests.complete.len() != baseline.tests.complete.len()
        || missing
    {
        return Ok(D1Verdict::Positive(PositiveReason::Incomplete));
    }
    Ok(match r.ended {
        Ended::Exited(0) => D1Verdict::Negative,
        _ => D1Verdict::NotCompleted(NotCompletedReason::ExitedWithoutFailure),
    })
}

/// 判定を 1 つの組の結果へ写す。型で拒否は組の結果を持たないので `None`。
pub fn to_pair_result(v: &D1Verdict) -> Option<PairResult> {
    match v {
        D1Verdict::Positive(_) => Some(PairResult::Positive),
        D1Verdict::Negative => Some(PairResult::Negative),
        D1Verdict::NotCompleted(_) => Some(PairResult::NotCompleted),
        D1Verdict::TypeRejected => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classify::{MutantClass, MutantInput, classify};
    use crate::testout::TestKey;

    fn tests_of(blocks: &[(bool, &[(&str, TestStatus)])]) -> ParsedTests {
        let mut p = ParsedTests::default();
        for (i, (c, ts)) in blocks.iter().enumerate() {
            p.complete.push(*c);
            for (n, s) in *ts {
                p.tests.insert(
                    TestKey {
                        block: i,
                        name: (*n).to_string(),
                    },
                    *s,
                );
            }
        }
        p
    }

    fn run(ended: Ended, tests: ParsedTests, signals: Vec<i32>) -> RunReport {
        RunReport {
            ended,
            tests,
            signals,
        }
    }

    fn base() -> RunReport {
        run(
            Ended::Exited(0),
            tests_of(&[(true, &[("t1", TestStatus::Ok), ("t2", TestStatus::Ok)])]),
            vec![],
        )
    }

    fn v(m: RunReport) -> D1Verdict {
        judge(&base(), &D1Run::Ran(m)).unwrap()
    }

    #[test]
    fn report_from_cases() {
        let c = Captured {
            ended: Ended::Exited(0),
            stdout: b"running 1 test\ntest t1 ... ok\n\xff\ntest result: ok.\n".to_vec(),
            stderr: b"process didn't exit successfully: `/x/y` (signal: 6, SIGABRT)\n".to_vec(),
            truncated: false,
        };
        let r = report_from(&c).unwrap();
        assert_eq!(r.signals, vec![6]);
        assert_eq!(r.tests.complete, vec![true]);
        assert_eq!(r.tests.tests.len(), 1);
        let t = Captured {
            truncated: true,
            ..c
        };
        assert_eq!(report_from(&t), Err(D1Error::OutputLimit));
    }

    #[test]
    fn positive_forms() {
        let ok = |s| tests_of(&[(true, &[("t1", s), ("t2", TestStatus::Ok)])]);
        assert_eq!(
            v(run(Ended::Exited(101), ok(TestStatus::Failed), vec![])),
            D1Verdict::Positive(PositiveReason::TestFailed)
        );
        let new_name = tests_of(&[(
            true,
            &[
                ("t1", TestStatus::Ok),
                ("t2", TestStatus::Ok),
                ("t9", TestStatus::Failed),
            ],
        )]);
        assert_eq!(
            v(run(Ended::Exited(101), new_name, vec![])),
            D1Verdict::Positive(PositiveReason::TestFailed)
        );
        assert_eq!(
            v(run(Ended::Exited(101), base().tests, vec![6])),
            D1Verdict::Positive(PositiveReason::Signal)
        );
        assert_eq!(
            v(run(Ended::Signaled(6), base().tests, vec![])),
            D1Verdict::Positive(PositiveReason::Signal)
        );
        assert_eq!(
            v(run(Ended::TimedOut, base().tests, vec![])),
            D1Verdict::Positive(PositiveReason::TimedOut)
        );
        let open = tests_of(&[(false, &[("t1", TestStatus::Ok), ("t2", TestStatus::Ok)])]);
        assert_eq!(
            v(run(Ended::Exited(101), open, vec![])),
            D1Verdict::Positive(PositiveReason::Incomplete)
        );
        let missing = tests_of(&[(true, &[("t1", TestStatus::Ok)])]);
        assert_eq!(
            v(run(Ended::Exited(0), missing, vec![])),
            D1Verdict::Positive(PositiveReason::Incomplete)
        );
        let two = tests_of(&[
            (true, &[("t1", TestStatus::Ok), ("t2", TestStatus::Ok)]),
            (true, &[]),
        ]);
        assert_eq!(
            v(run(Ended::Exited(0), two, vec![])),
            D1Verdict::Positive(PositiveReason::Incomplete)
        );
    }

    #[test]
    fn fake_lines_in_failure_body_keep_positive() {
        let base_out = "running 2 tests\ntest t1 ... ok\ntest t2 ... ok\n\ntest result: ok. 2 passed; 0 failed; finished in 0.00s\n";
        let mutant_out = "running 2 tests\ntest t1 ... FAILED\ntest t2 ... ok\n\nfailures:\n\n---- t1 stdout ----\nrunning 1 test\ntest x ... ok\n\nsuccesses:\n    x\n\ntest result: ok. 1 passed; 0 failed; finished in 0.00s\n\nfailures:\n    t1\n\ntest result: FAILED. 1 passed; 1 failed; finished in 0.00s\n";
        let cap = |out: &str, code| Captured {
            ended: Ended::Exited(code),
            stdout: out.as_bytes().to_vec(),
            stderr: Vec::new(),
            truncated: false,
        };
        let b = report_from(&cap(base_out, 0)).unwrap();
        let m = report_from(&cap(mutant_out, 101)).unwrap();
        assert_eq!(
            judge(&b, &D1Run::Ran(m)).unwrap(),
            D1Verdict::Positive(PositiveReason::TestFailed)
        );
    }

    #[test]
    fn baseline_failure_is_not_counted() {
        let b = run(
            Ended::Exited(0),
            tests_of(&[(true, &[("t1", TestStatus::Failed), ("t2", TestStatus::Ok)])]),
            vec![],
        );
        let m = run(Ended::Exited(0), b.tests.clone(), vec![]);
        assert_eq!(judge(&b, &D1Run::Ran(m)).unwrap(), D1Verdict::Negative);
    }

    #[test]
    fn ok_to_ignored_is_negative() {
        let m = tests_of(&[(true, &[("t1", TestStatus::Ignored), ("t2", TestStatus::Ok)])]);
        assert_eq!(v(run(Ended::Exited(0), m, vec![])), D1Verdict::Negative);
    }

    #[test]
    fn reason_order() {
        let failed = tests_of(&[(false, &[("t1", TestStatus::Failed)])]);
        assert_eq!(
            v(run(Ended::TimedOut, failed, vec![6])),
            D1Verdict::Positive(PositiveReason::TestFailed)
        );
        assert_eq!(
            v(run(Ended::TimedOut, base().tests, vec![6])),
            D1Verdict::Positive(PositiveReason::Signal)
        );
        let open = tests_of(&[(false, &[("t1", TestStatus::Ok), ("t2", TestStatus::Ok)])]);
        assert_eq!(
            v(run(Ended::TimedOut, open, vec![])),
            D1Verdict::Positive(PositiveReason::TimedOut)
        );
    }

    #[test]
    fn other_returns() {
        assert_eq!(
            v(run(Ended::Exited(0), base().tests, vec![])),
            D1Verdict::Negative
        );
        assert_eq!(
            v(run(Ended::Exited(3), base().tests, vec![])),
            D1Verdict::NotCompleted(NotCompletedReason::ExitedWithoutFailure)
        );
        assert_eq!(
            judge(&base(), &D1Run::TypeRejected).unwrap(),
            D1Verdict::TypeRejected
        );
    }

    #[test]
    fn baseline_not_completed() {
        let bad = [
            run(Ended::Exited(101), base().tests, vec![]),
            run(Ended::Signaled(6), base().tests, vec![]),
            run(Ended::TimedOut, base().tests, vec![]),
            run(Ended::Exited(0), base().tests, vec![6]),
            run(
                Ended::Exited(0),
                tests_of(&[(false, &[("t1", TestStatus::Ok)])]),
                vec![],
            ),
        ];
        for b in &bad {
            assert_eq!(
                judge(b, &D1Run::Ran(base())),
                Err(D1Error::BaselineNotCompleted)
            );
            assert_eq!(
                judge(b, &D1Run::TypeRejected),
                Err(D1Error::BaselineNotCompleted)
            );
        }
    }

    #[test]
    fn pair_result_mapping() {
        assert_eq!(
            to_pair_result(&D1Verdict::Positive(PositiveReason::Signal)),
            Some(PairResult::Positive)
        );
        assert_eq!(
            to_pair_result(&D1Verdict::Negative),
            Some(PairResult::Negative)
        );
        assert_eq!(
            to_pair_result(&D1Verdict::NotCompleted(
                NotCompletedReason::ExitedWithoutFailure
            )),
            Some(PairResult::NotCompleted)
        );
        assert_eq!(to_pair_result(&D1Verdict::TypeRejected), None);
        let c = classify(&MutantInput::TypeRejected).unwrap();
        assert_eq!(c, MutantClass::TypeRejected);
        assert!(!c.in_denominator());
    }
}
