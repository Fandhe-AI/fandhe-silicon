//! そろいの検査と合否（プロセスを起こさない）。

mod common;

use std::ffi::OsString;
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::OnceLock;

use common::{Fields, PIXELS, good, hex, line, lines, log, wrong_sha};
use fandhe_silicon_core::parity::draw_gate_inputs::{
    DrawGateArm, DrawGateRecord, DrawGateRow, DrawGateValidation, reference_image,
};
use fandhe_silicon_core::parity::pixel::T3;
use measure_draw_gate::JudgeError;
use measure_draw_gate::judge::{Point, ReferenceDigests, Verdict, judge};
use measure_draw_gate::records::{Collector, RecordKey};

const DIRECT_ARMS: [DrawGateArm; 3] = [DrawGateArm::DPlain, DrawGateArm::DInd, DrawGateArm::DIcb];

fn digests() -> &'static ReferenceDigests {
    static DIGESTS: OnceLock<ReferenceDigests> = OnceLock::new();
    DIGESTS.get_or_init(|| ReferenceDigests::compute().unwrap())
}

fn verdict_of(logs: &[&[u8]]) -> Verdict {
    let mut collector = Collector::new();
    for log in logs {
        collector.add_log(log).unwrap();
    }
    judge(&collector.finish().unwrap(), digests())
}

fn failures(verdict: &Verdict) -> Vec<(DrawGateArm, DrawGateRow, Vec<Point>)> {
    verdict
        .groups
        .iter()
        .filter(|g| !g.failed.is_empty())
        .map(|g| (g.arm, g.row, g.failed.clone()))
        .collect()
}

fn target_row() -> DrawGateRow {
    DrawGateRow::ALL[5]
}

/// 腕 `arm` の 1 行（フレーム 2、検証なし）だけを指す。
fn is_target(key: &RecordKey, arm: DrawGateArm) -> bool {
    key.arm == arm
        && key.row == target_row()
        && key.frame == 2
        && key.validation == DrawGateValidation::Disabled
}

#[test]
fn complete_correct_records_pass() {
    let verdict = verdict_of(&[&log(|_, _| {})]);
    assert_eq!(
        verdict.groups.len(),
        DrawGateArm::ALL.len() * DrawGateRow::ALL.len()
    );
    assert!(verdict.all_passed());
    assert!(!verdict.must_stop());
    let last = format!(
        "draw-gate-judge: groups={0} passed={0} must_stop=false",
        verdict.groups.len()
    );
    assert_eq!(verdict.to_string().lines().last(), Some(last.as_str()));
    // 出力を入力に混ぜても、記録の行とは読まれない。
    let mixed = [log(|_, _| {}), verdict.to_string().into_bytes()].concat();
    assert_eq!(verdict_of(&[&mixed]), verdict);
}

#[test]
fn records_are_found_across_logs_and_inside_lines() {
    let mut all = lines(|_, _| {});
    all.reverse();
    let (first, second) = all.split_at(all.len() / 3);
    let first: Vec<u8> = first
        .iter()
        .flat_map(|l| format!("test some::name ... {l}\nok\n").into_bytes())
        .collect();
    let mut second = second.join("\n").into_bytes();
    second.extend_from_slice(b"\n\xff\xfe noise\ndraw-gate-judge: groups=0\n");
    assert_eq!(
        verdict_of(&[&first, &second]),
        verdict_of(&[&log(|_, _| {})])
    );
}

#[test]
fn one_different_image_on_arm_b_fails_the_whole_row() {
    let key = RecordKey {
        arm: DrawGateArm::B,
        row: target_row(),
        frame: 2,
        validation: DrawGateValidation::Disabled,
    };
    let mut image = reference_image(key.row, key.frame).unwrap();
    image[0] ^= 1;
    let (record, _) =
        DrawGateRecord::new(key.arm, key.row, key.frame, key.validation, &image).unwrap();
    let original = line(&key, &good(&key));
    let text: Vec<String> = lines(|_, _| {})
        .into_iter()
        .map(|l| if l == original { record.to_string() } else { l })
        .collect();
    let verdict = verdict_of(&[text.join("\n").as_bytes()]);

    let failed = failures(&verdict);
    assert_eq!(failed.len(), DrawGateArm::ALL.len());
    assert!(failed.iter().all(|(_, row, _)| *row == key.row));
    for (arm, _, points) in failed {
        if arm == DrawGateArm::B {
            assert_eq!(points, [Point::Validation, Point::Drawn]);
        } else {
            assert_eq!(points, [Point::ArmB]);
        }
    }
    assert!(verdict.must_stop());
}

#[test]
fn a_single_failing_group_decides_must_stop_by_its_arm() {
    for arm in DrawGateArm::ALL
        .into_iter()
        .filter(|&a| a != DrawGateArm::B)
    {
        let verdict = verdict_of(&[&log(|key, fields| {
            if is_target(key, arm) {
                fields.sha = wrong_sha();
            }
        })]);
        let failed = failures(&verdict);
        assert_eq!(failed.len(), 1, "{}", arm.name());
        assert_eq!((failed[0].0, failed[0].1), (arm, target_row()));
        assert_eq!(verdict.must_stop(), !DIRECT_ARMS.contains(&arm));
    }
}

#[test]
fn validation_point_compares_with_and_without_validation() {
    let arm = DrawGateArm::DInd;
    let one_side = verdict_of(&[&log(|key, fields| {
        if is_target(key, arm) {
            fields.sha = wrong_sha();
        }
    })]);
    assert_eq!(
        failures(&one_side)[0].2,
        [Point::Validation, Point::ArmB, Point::Drawn]
    );
    let both_sides = verdict_of(&[&log(|key, fields| {
        if key.arm == arm && key.row == target_row() && key.frame == 2 {
            fields.sha = wrong_sha();
        }
    })]);
    assert_eq!(failures(&both_sides)[0].2, [Point::ArmB, Point::Drawn]);
}

#[test]
fn agreement_between_arms_does_not_replace_the_reference() {
    let verdict = verdict_of(&[&log(|key, fields| {
        if key.row == target_row() && key.frame == 1 {
            fields.sha = wrong_sha();
        }
    })]);
    let failed = failures(&verdict);
    assert_eq!(failed.len(), DrawGateArm::ALL.len());
    assert!(failed.iter().all(|(_, _, p)| p == &[Point::Drawn]));
    assert!(verdict.must_stop());
}

#[test]
fn counts_that_disagree_with_a_correct_sha_fail() {
    let edits: [fn(&mut Fields); 2] = [|f| f.matched -= 1, |f| f.stray = 1];
    for edit in edits {
        let verdict = verdict_of(&[&log(|key, fields| {
            if is_target(key, DrawGateArm::DPlain) {
                edit(fields);
            }
        })]);
        let failed = failures(&verdict);
        assert_eq!(failed.len(), 1);
        assert_eq!(failed[0].2, [Point::Drawn]);
    }
}

#[test]
fn t3_point_follows_the_thresholds() {
    let lower = (PIXELS * u64::from(T3.min_near_numerator()))
        .div_ceil(u64::from(T3.min_near_denominator()));
    let limit = T3.max_channel_diff();
    let run = |near: u64, max_diff: u8| {
        let verdict = verdict_of(&[&log(|key, fields| {
            if is_target(key, DrawGateArm::W2) {
                fields.near = near;
                fields.max_diff = max_diff;
            }
        })]);
        failures(&verdict)
            .into_iter()
            .map(|f| f.2)
            .collect::<Vec<_>>()
    };
    assert!(run(lower, limit).is_empty());
    assert_eq!(run(lower - 1, limit), [[Point::T3]]);
    assert_eq!(run(lower, limit + 1), [[Point::T3]]);
}

#[test]
fn a_missing_line_is_not_judged() {
    for arm in [DrawGateArm::B, DrawGateArm::DIcb] {
        for validation in [DrawGateValidation::Enabled, DrawGateValidation::Disabled] {
            let key = RecordKey {
                arm,
                row: target_row(),
                frame: 3,
                validation,
            };
            let absent = line(&key, &good(&key));
            let mut text = lines(|_, _| {});
            text.retain(|l| *l != absent);
            let mut collector = Collector::new();
            collector.add_log(text.join("\n").as_bytes()).unwrap();
            match collector.finish() {
                Err(JudgeError::Missing { count: 1, first }) => assert_eq!(first, key),
                other => panic!("unexpected: {other:?}"),
            }
        }
    }
}

fn first_line() -> String {
    let key = RecordKey::all().next().unwrap();
    line(&key, &good(&key))
}

#[test]
fn a_repeated_line_is_an_error() {
    let original = first_line();
    let different = original.replace("stray=0", "stray=1");
    for second in [&original, &different] {
        let mut same_log = Collector::new();
        let text = format!("{original}\n{second}\n");
        assert!(matches!(
            same_log.add_log(text.as_bytes()),
            Err(JudgeError::Duplicate)
        ));
        let mut two_logs = Collector::new();
        two_logs.add_log(original.as_bytes()).unwrap();
        assert!(matches!(
            two_logs.add_log(second.as_bytes()),
            Err(JudgeError::Duplicate)
        ));
    }
}

#[test]
fn a_broken_record_line_is_an_error() {
    let original = first_line();
    let mut broken = [
        original[..original.len() - 12].to_owned(),
        format!("{original} extra=1"),
        format!("{original}x"),
        original.replace("arm=B ", "arm=Z "),
        format!("{original}\r"),
        format!("prefix {}", &original[..20]),
    ]
    .map(String::into_bytes)
    .to_vec();
    broken.push([original.as_bytes(), b"\xff"].concat());
    for log in broken {
        assert!(
            matches!(Collector::new().add_log(&log), Err(JudgeError::BrokenLine)),
            "{:?}",
            hex(&log)
        );
    }
}

struct Closed;

impl Write for Closed {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::ErrorKind::BrokenPipe.into())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn an_unwritable_output_is_an_error() {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("unwritable-output.log");
    std::fs::write(&path, log(|_, _| {})).unwrap();
    let args = [OsString::from(path)];
    assert!(matches!(
        measure_draw_gate::run(&args, &mut Closed),
        Err(JudgeError::Output)
    ));
}
