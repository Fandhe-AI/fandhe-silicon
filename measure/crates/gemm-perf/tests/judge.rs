//! 行ごとの集計の試験（TASK-1065 のポインタ）。値は合成で、device には触れない。

mod common;
// 用意の一部は `tests/session.rs` だけが使う。
#[cfg(unix)]
#[allow(dead_code)]
#[path = "common/fixture.rs"]
mod fixture;

use std::convert::Infallible;
use std::ffi::OsString;

use fandhe_silicon_core::parity::gemm_gate::{GateOutput, ValidationLayerSetting, run_cell};
use fandhe_silicon_core::parity::gemm_inputs::{GemmGateRow, generate_f32, reference_for};
use fandhe_silicon_core::parity::gemm_perf::{PerfCounts, PerfSubmission};
use fandhe_silicon_core::parity::gemm_population::{GemmGateArm, GemmGateCell};
use measure_gemm_perf::error::ToolError;
use measure_gemm_perf::gatelog::{self, GateTable, KernelDigests};
use measure_gemm_perf::judge::{
    NotTaken, RATIOS, RatioReason, RowOutcome, RowState, RunValues, judge, render,
};
use measure_gemm_perf::plan::ARMS;
use measure_gemm_perf::raw::RawCell;
use measure_perf::variation::{ArmSpread, VariationRule, check_arm};

const ROW: &str = "odd37x41x53";
const WGSL: [u8; 32] = [0x11; 32];
const MSL: [u8; 32] = [0x22; 32];
const LIB: [u8; 32] = [0x33; 32];
/// 変動の無い回の、腕ごとの 1 投入の時間（ns）。比は 2 つとも 0.5。
const FLAT: [[u64; 6]; 4] = [[100; 6], [200; 6], [400; 6], [800; 6]];

fn cell(arm: GemmGateArm, row: &str) -> GemmGateCell {
    GemmGateCell::from_id(&format!("{}-{row}-f16acc", arm.name())).unwrap()
}

fn kernel(arm: GemmGateArm) -> [u8; 32] {
    match arm {
        GemmGateArm::G1 | GemmGateArm::G2 => WGSL,
        GemmGateArm::G5 => MSL,
        _ => LIB,
    }
}

/// 4 腕の門の結果。出力は参照と同じ。
fn gate() -> GateTable {
    gate_for(ROW)
}

/// [`gate`] の行を選べる形。
fn gate_for(row: &str) -> GateTable {
    let base = cell(GemmGateArm::G1, row);
    let inputs = generate_f32(base.row()).unwrap();
    let reference = reference_for(base.row(), base.dtype(), &inputs)
        .unwrap()
        .values()
        .to_vec();
    let setting = ValidationLayerSetting::from_lookup(|_| Some(OsString::from("1")));
    let line = run_cell(base, setting, |_| {
        Ok::<_, Infallible>(GateOutput::F32(reference.clone()))
    })
    .unwrap()
    .to_string();
    let hex = |d: [u8; 32]| d.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let log: String = ARMS
        .into_iter()
        .map(|arm| {
            let line = line.replace(&base.id(), &cell(arm, row).id());
            let prefix = if arm == GemmGateArm::G7 {
                "metallib"
            } else {
                "source"
            };
            format!("{line}\n{prefix}_sha256={}\n", hex(kernel(arm)))
        })
        .collect();
    let digests = KernelDigests {
        wgsl: WGSL,
        msl: MSL,
    };
    gatelog::require_all(
        &gatelog::parse(log.as_bytes()).unwrap(),
        &[base.row()],
        &digests,
    )
    .unwrap()
}

/// 計測の標本が `measured` の結果。cold と warmup は大きい値。
fn raw(gate: &GateTable, arm: GemmGateArm, measured: &[u64]) -> RawCell {
    let timed = !matches!(arm, GemmGateArm::G1 | GemmGateArm::G2);
    let submission = |ns: u64| PerfSubmission {
        submit_complete_ns: ns,
        encode_ns: 10,
        gpu_ns: timed.then_some(20),
    };
    let mut submissions = vec![submission(900_000), submission(800_000)];
    submissions.extend(measured.iter().map(|&ns| submission(ns)));
    let cell = cell(arm, ROW);
    RawCell {
        cell,
        counts: PerfCounts::new(1, 1, measured.len()).unwrap(),
        submissions,
        readback_ns: 7,
        compared: 1,
        exceeded: 0,
        non_finite: 0,
        bit_mismatches: 0,
        output_sha256: gate.get(cell).unwrap().output_sha256,
        reference_sha256: [0; 32],
        input_a_sha256: [0; 32],
        input_b_sha256: [0; 32],
        kernel_sha256: kernel(arm),
        device_name: "fake device".to_owned(),
    }
}

/// 腕ごとに 6 run。`values[腕][run]` がその run の全部の計測の値。
fn attempt(gate: &GateTable, tag: &str, values: [[u64; 6]; 4]) -> Vec<RunValues> {
    ARMS.into_iter()
        .zip(values)
        .flat_map(|(arm, runs)| {
            runs.into_iter().zip(1_u32..).map(move |(ns, arm_run)| {
                let raw = raw(gate, arm, &[ns, ns, ns]);
                RunValues {
                    cell: raw.cell,
                    arm_run,
                    run_id: format!("{tag}-{}-r{arm_run}", arm.name()),
                    raw: Some(raw),
                }
            })
        })
        .collect()
}

fn edit(runs: &mut [RunValues], id: &str, change: impl FnOnce(&mut RawCell)) {
    let run = runs.iter_mut().find(|r| r.run_id == id).unwrap();
    change(run.raw.as_mut().unwrap());
}

fn one_row(gate: &GateTable, first: &[RunValues], second: &[RunValues]) -> RowOutcome {
    judge(first, second, gate, 5).unwrap().remove(0)
}

/// 比の値と理由。[`RATIOS`] の順。
fn ratios(row: &RowOutcome) -> Vec<(Option<u64>, Option<RatioReason>)> {
    row.ratios.iter().map(|r| (r.ratio_e4, r.reason)).collect()
}

const HALF: (Option<u64>, Option<RatioReason>) = (Some(5000), None);

fn not_judged(reason: RatioReason) -> (Option<u64>, Option<RatioReason>) {
    (None, Some(reason))
}

/// 1 腕の 1 run だけが離れた値。
fn spread(arm: usize, ns: u64) -> [[u64; 6]; 4] {
    let mut values = FLAT;
    values[arm][5] = ns;
    values
}

#[test]
fn median_of_twenty_is_exact_in_quarters() {
    let gate = gate();
    let mut runs = attempt(&gate, "a", FLAT);
    // 順を崩した 20 件。中央の 2 つは 101 と 102。
    let mut values: Vec<u64> = (92..=101).collect();
    values.extend(102..=111);
    values.reverse();
    for run in runs.iter_mut().filter(|r| r.cell.arm() == GemmGateArm::G1) {
        run.raw = Some(raw(&gate, GemmGateArm::G1, &values));
    }
    let row = one_row(&gate, &runs, &[]);
    assert_eq!(row.arms[0].taken, [406; 6]);
    assert_eq!(row.arms[0].median_x2, Some(812));
    assert_eq!(row.arms[0].gpu_median_x2, None);
    assert_eq!(row.arms[0].encode_median_x2, Some(80));
    assert_eq!(row.arms[0].readback_median_x2, Some(56));
    assert_eq!(row.arms[2].gpu_median_x2, Some(160));
    assert_eq!(row.arms[0].output_matches_gate, Some(true));
}

#[test]
fn six_runs_agree_with_the_shared_rule() {
    let gate = gate();
    for column in [
        [100, 100, 100, 100, 100, 130],
        [100, 100, 100, 100, 100, 129],
        [500, 90, 300, 310, 320, 330],
        [300, 310, 320, 330, 340, 350],
    ] {
        let mut values = FLAT;
        values[3] = column;
        let row = one_row(&gate, &attempt(&gate, "a", values), &[]);
        let quarters = column.map(|ns: u64| ns * 4);
        let shared = check_arm(
            VariationRule::Poc9,
            &ArmSpread::from_runs(&quarters, 6).unwrap(),
        )
        .unwrap();
        assert_eq!(row.arms[3].spread_exceeded, Some(shared), "{column:?}");
    }
}

#[test]
fn boundary_of_the_spread_rule_hits() {
    let gate = gate();
    let exceeded = |ns| {
        let mut values = FLAT;
        values[3] = [1000, 1000, 1000, 1000, 1000, ns];
        one_row(&gate, &attempt(&gate, "a", values), &[]).arms[3].spread_exceeded
    };
    assert_eq!(exceeded(1299), Some(false));
    assert_eq!(exceeded(1300), Some(true));
    assert_eq!(exceeded(1301), Some(true));
}

#[test]
fn five_taken_runs_are_judged() {
    let gate = gate();
    let mut runs = attempt(&gate, "a", FLAT);
    edit(&mut runs, "a-g1-r2", |raw| raw.exceeded = 1);
    let row = one_row(&gate, &runs, &[]);
    assert_eq!(row.arms[0].taken, [400; 5]);
    assert_eq!(ratios(&row), [HALF, HALF]);
    // 5 run でも同じ係数で当たる。
    edit(&mut runs, "a-g1-r6", |raw| {
        raw.submissions
            .iter_mut()
            .for_each(|s| s.submit_complete_ns = 130);
    });
    assert_eq!(one_row(&gate, &runs, &[]).state, RowState::NeedsRemeasure);
}

#[test]
fn four_taken_runs_are_indeterminate() {
    let gate = gate();
    let mut runs = attempt(&gate, "a", FLAT);
    edit(&mut runs, "a-g1-r2", |raw| raw.exceeded = 1);
    edit(&mut runs, "a-g1-r3", |raw| raw.non_finite = 1);
    let row = one_row(&gate, &runs, &[]);
    assert_eq!(row.arms[0].median_x2, None);
    assert_eq!(row.arms[0].spread_exceeded, None);
    assert_eq!(
        ratios(&row),
        [not_judged(RatioReason::TooFewTakenRuns), HALF]
    );
}

#[test]
fn tolerance_miss_drops_only_that_run() {
    let gate = gate();
    let mut runs = attempt(&gate, "a", FLAT);
    edit(&mut runs, "a-g2-r4", |raw| raw.non_finite = 3);
    edit(&mut runs, "a-g2-r5", |raw| raw.output_sha256 = [0x55; 32]);
    let row = one_row(&gate, &runs, &[]);
    assert_eq!(row.arms[1].output_matches_gate, Some(false));
    assert!(row.arms[1].gate_passed);
    assert_eq!(row.arms[1].taken.len(), 5);
    assert_eq!(
        row.arms[1].not_taken,
        [("a-g2-r4".to_owned(), NotTaken::ToleranceMiss)]
    );
}

#[test]
fn gate_failure_drops_the_whole_pair() {
    let gate = gate();
    let mut runs = attempt(&gate, "a", FLAT);
    edit(&mut runs, "a-g1-r6", |raw| raw.kernel_sha256 = [0x44; 32]);
    let row = one_row(&gate, &runs, &[]);
    assert!(!row.arms[0].gate_passed);
    assert!(row.arms[0].taken.is_empty());
    assert!(row.arms[1].gate_passed);
    assert_eq!(ratios(&row), [not_judged(RatioReason::GateNotPassed), HALF]);
    // 門の表に無い行は、どの腕も通らない。
    let other = gate_for(other_row().name());
    let row = one_row(&other, &attempt(&gate, "a", FLAT), &[]);
    assert!(
        row.arms
            .iter()
            .all(|a| !a.gate_passed && a.taken.is_empty())
    );
    let missing = not_judged(RatioReason::GateNotPassed);
    assert_eq!(ratios(&row), [missing, missing]);
    // 出力のある run が無い腕も、門を通らなければ理由は門が先。
    let mut runs = attempt(&gate, "a", FLAT);
    for run in runs.iter_mut().filter(|r| r.cell.arm() == GemmGateArm::G5) {
        run.raw = None;
    }
    let row = one_row(&other, &runs, &[]);
    assert!(!row.arms[2].gate_passed);
    assert_eq!(row.arms[2].measured_runs, 0);
    assert_eq!(ratios(&row), [missing, missing]);
}

fn other_row() -> GemmGateRow {
    GemmGateRow::ALL
        .into_iter()
        .find(|r| r.name() != ROW)
        .unwrap()
}

#[test]
fn arm_without_any_output_is_not_measured() {
    let gate = gate();
    let mut runs = attempt(&gate, "a", FLAT);
    for run in runs.iter_mut().filter(|r| r.cell.arm() == GemmGateArm::G5) {
        run.raw = None;
    }
    let row = one_row(&gate, &runs, &[]);
    assert!(row.arms[2].gate_passed);
    assert_eq!(row.arms[2].output_matches_gate, None);
    assert_eq!(row.arms[2].not_taken.len(), 6);
    assert_eq!(row.arms[2].not_taken[0].1, NotTaken::OutputMissing);
    assert_eq!(ratios(&row), [HALF, not_judged(RatioReason::NotMeasured)]);
}

#[test]
fn exceeded_ratio_arm_needs_a_remeasure() {
    let gate = gate();
    for (arm, ns) in [(0, 130), (1, 260), (2, 520)] {
        let row = one_row(&gate, &attempt(&gate, "a", spread(arm, ns)), &[]);
        assert_eq!(row.state, RowState::NeedsRemeasure, "{arm}");
        assert_eq!(row.attempt, 1);
        assert!(row.ratios.is_empty());
    }
}

#[test]
fn exceeded_g7_does_not_need_a_remeasure() {
    let gate = gate();
    let row = one_row(&gate, &attempt(&gate, "a", spread(3, 2000)), &[]);
    assert_eq!(row.state, RowState::Judged);
    assert_eq!(row.arms[3].spread_exceeded, Some(true));
    assert_eq!(ratios(&row), [HALF, HALF]);
}

#[test]
fn second_attempt_replaces_the_first() {
    let gate = gate();
    let first = attempt(&gate, "a", spread(0, 200));
    let mut values = FLAT;
    values[0] = [50; 6];
    let row = one_row(&gate, &first, &attempt(&gate, "b", values));
    assert_eq!((row.state, row.attempt), (RowState::Judged, 2));
    assert_eq!(ratios(&row), [(Some(2500), None), HALF]);
}

#[test]
fn second_attempt_still_exceeded_is_indeterminate() {
    let gate = gate();
    let first = attempt(&gate, "a", spread(0, 200));
    let exceeded = not_judged(RatioReason::RunSpreadExceeded);
    let row = one_row(&gate, &first, &attempt(&gate, "b", spread(0, 200)));
    assert_eq!(ratios(&row), [exceeded, HALF]);
    let row = one_row(&gate, &first, &attempt(&gate, "b", spread(1, 400)));
    assert_eq!(ratios(&row), [exceeded, exceeded]);
}

#[test]
fn second_attempt_on_a_clean_row_is_rejected() {
    let gate = gate();
    let result = judge(
        &attempt(&gate, "a", FLAT),
        &attempt(&gate, "b", FLAT),
        &gate,
        5,
    );
    assert!(matches!(result, Err(ToolError::Judge(_))));
}

#[test]
fn malformed_attempts_are_rejected() {
    let gate = gate();
    let first = attempt(&gate, "a", spread(0, 200));
    let rejected = |second: &[RunValues]| {
        let result = judge(&first, second, &gate, 5);
        assert!(matches!(result, Err(ToolError::Judge(_))));
    };
    let mut twice = attempt(&gate, "b", FLAT);
    twice.extend(attempt(&gate, "c", FLAT));
    rejected(&twice);
    let mut short = attempt(&gate, "b", FLAT);
    short.pop();
    rejected(&short);
    rejected(&[RunValues {
        cell: cell(GemmGateArm::G1, other_row().name()),
        arm_run: 1,
        run_id: "b-other".to_owned(),
        raw: None,
    }]);
    for min in [0, 7] {
        assert!(matches!(
            judge(&first, &[], &gate, min),
            Err(ToolError::Judge(_))
        ));
    }
}

#[test]
fn run_id_without_output_must_have_the_id_shape() {
    let gate = gate();
    let judged = |id: &str| {
        let mut runs = attempt(&gate, "a", FLAT);
        runs[0].raw = None;
        runs[0].run_id = id.to_owned();
        judge(&runs, &[], &gate, 5).map(|rows| rows.len())
    };
    assert_eq!(judged("a-renamed"), Ok(1));
    assert_eq!(
        judged(r#"a-"-renamed"#),
        Err(ToolError::Judge("a run is invalid"))
    );
}

#[test]
fn only_two_ratios_are_rendered() {
    let gate = gate();
    assert_eq!(
        RATIOS,
        [
            (GemmGateArm::G1, GemmGateArm::G2),
            (GemmGateArm::G2, GemmGateArm::G5)
        ]
    );
    let line = render(&judge(&attempt(&gate, "a", FLAT), &[], &gate, 5).unwrap());
    assert!(line.starts_with(r#"{"schema":"gemm-perf-judge/1","rows":["#));
    assert!(line.ends_with(concat!(
        r#""ratios":[{"numerator":"g1","denominator":"g2","ratio_e4":5000,"reason":null},"#,
        r#"{"numerator":"g2","denominator":"g5","ratio_e4":5000,"reason":null}]}]}"#
    )));
    assert_eq!(line.matches(r#""numerator""#).count(), 2);
    // GPU の時間が無い 2 腕だけが null。
    assert_eq!(line.matches(r#""gpu_ns":null"#).count(), 2);
    assert!(!line.contains('\n'));
}

#[test]
fn ratio_is_rounded_with_integers() {
    let gate = gate();
    let ratio = |numerator, denominator| {
        let mut values = FLAT;
        values[0] = [numerator; 6];
        values[1] = [denominator; 6];
        one_row(&gate, &attempt(&gate, "a", values), &[]).ratios[0].ratio_e4
    };
    assert_eq!(ratio(100, 300), Some(3333));
    assert_eq!(ratio(200, 300), Some(6667));
    assert_eq!(ratio(1, 20_000), Some(1));
    assert_eq!(ratio(1, 20_001), Some(0));
}

#[test]
fn rendered_line_has_no_class_words() {
    let gate = gate();
    let mut runs = attempt(&gate, "a", FLAT);
    edit(&mut runs, "a-g1-r1", |raw| raw.exceeded = 1);
    edit(&mut runs, "a-g1-r2", |raw| raw.exceeded = 1);
    let line = render(&judge(&runs, &[], &gate, 5).unwrap());
    let words: Vec<&str> = line.split(|c: char| !c.is_ascii_alphanumeric()).collect();
    for word in [
        "ok",
        "ng",
        "pass",
        "fail",
        "equivalent",
        "different",
        "threshold",
    ] {
        assert!(!words.contains(&word), "{word}");
    }
}

/// 回のディレクトリから読む入口。偽の子と偽の probe で回を作る。
#[cfg(unix)]
mod sessions {
    use std::ffi::OsString;
    use std::fs;

    use measure_gemm_perf::error::ToolError;
    use measure_gemm_perf::plan::PlanKind;

    use crate::fixture::{Fixture, ROW, cell_id, hex, serial};

    fn session(tag: &str, kind: PlanKind) -> Fixture {
        let f = Fixture::new(tag, kind);
        f.run().0.unwrap();
        f
    }

    /// 1 つの run の計測の値を大きくする。
    fn disturb(f: &Fixture, arm: &str) {
        let path = f.perf(&format!("raw/t-{}-r1.json", cell_id(arm)));
        let line = fs::read_to_string(&path).unwrap();
        let edited = line
            .replace("[103,13,", "[990,13,")
            .replace("[104,14,", "[991,14,");
        assert_ne!(edited, line);
        fs::write(path, edited).unwrap();
    }

    /// 回の計画の写しと、同じ字句を持つ結果を書き換える。
    fn replace(f: &Fixture, from: &str, to: &str) {
        let mut paths = vec![f.perf("plan.json")];
        paths.extend(
            fs::read_dir(f.perf("raw"))
                .unwrap()
                .map(|e| e.unwrap().path()),
        );
        for path in paths {
            let text = fs::read_to_string(&path).unwrap();
            fs::write(path, text.replace(from, to)).unwrap();
        }
    }

    fn judge_command(
        first: &Fixture,
        second: &[&Fixture],
        min: &str,
    ) -> (Result<(), ToolError>, String) {
        let mut args: Vec<OsString> = vec![
            "judge".into(),
            "--first".into(),
            first.config.session_dir.clone().into(),
            "--min-taken-runs".into(),
            min.into(),
            "--gate-log".into(),
            first.config.gate_log.clone().into(),
            "--wgsl-sha256".into(),
            hex(&first.config.wgsl_sha256).into(),
            "--msl-sha256".into(),
            hex(&first.config.msl_sha256).into(),
        ];
        for f in second {
            args.push("--second".into());
            args.push(f.config.session_dir.clone().into());
        }
        let mut out = Vec::new();
        let result = measure_gemm_perf::run(&args, &mut out);
        (result, String::from_utf8(out).unwrap())
    }

    fn rejected(first: &Fixture, second: &[&Fixture], min: &str) {
        let (result, out) = judge_command(first, second, min);
        assert!(matches!(result, Err(ToolError::Judge(_))));
        assert!(out.is_empty());
    }

    #[test]
    fn unfinished_session_is_rejected() {
        let _guard = serial();
        let first = session("judge-unfinished", PlanKind::Perf);
        fs::remove_file(first.perf("finished.json")).unwrap();
        rejected(&first, &[], "5");
    }

    /// 門の表が 1 セル欠けると、集計を続けずに断り、何も出さない。
    #[test]
    fn incomplete_gate_log_is_rejected() {
        let _guard = serial();
        let first = session("judge-gate", PlanKind::Perf);
        judge_command(&first, &[], "5").0.unwrap();
        // 門の結果は 1 セルが 2 行。末尾の 1 セルを落とす。
        let log = fs::read_to_string(&first.config.gate_log).unwrap();
        let lines: Vec<&str> = log.lines().collect();
        let kept = format!("{}\n", lines[..lines.len() - 2].join("\n"));
        fs::write(&first.config.gate_log, kept).unwrap();
        let (result, out) = judge_command(&first, &[], "5");
        assert!(matches!(result, Err(ToolError::Gate(_))));
        assert!(out.is_empty());
    }

    #[test]
    fn two_sessions_are_judged_together() {
        let _guard = serial();
        let first = session("judge-first", PlanKind::Perf);
        let (result, out) = judge_command(&first, &[], "5");
        result.unwrap();
        assert!(out.contains(r#""state":"judged","attempt":1"#));
        // 出力の無い run は、その run だけを採らない。
        fs::remove_file(first.perf(&format!("raw/t-{}-r2.json", cell_id("g2")))).unwrap();
        disturb(&first, "g1");
        let (result, out) = judge_command(&first, &[], "5");
        result.unwrap();
        assert!(out.contains(r#""state":"needs-remeasure","attempt":1"#));
        assert!(out.contains(r#""reason":"output-missing""#));

        let second = session("judge-second", PlanKind::Remeasure);
        let (result, out) = judge_command(&first, &[&second], "5");
        result.unwrap();
        assert!(out.contains(r#""state":"judged","attempt":2"#));
        assert!(out.ends_with("}\n"));

        let again = session("judge-again", PlanKind::Remeasure);
        rejected(&first, &[&second, &again], "5");
        rejected(&first, &[&second], "4");
        let other_kind = session("judge-kind", PlanKind::Perf);
        rejected(&first, &[&other_kind], "5");
        // 最初の回は `perf` の計画に限る。
        rejected(&second, &[], "5");
        // 下限と投入の回数は回の間で同じ。
        replace(&second, "\"min_taken_runs\":5", "\"min_taken_runs\":4");
        rejected(&first, &[&second], "5");
        replace(&again, "\"cold\":1,\"warmup\":2", "\"cold\":2,\"warmup\":1");
        rejected(&first, &[&again], "5");
    }

    /// 1 つのファイルを書き換えた回が `message` で断られることを見て、元に戻す。
    fn rejected_after(
        f: &Fixture,
        name: &str,
        change: impl FnOnce(&str) -> String,
        message: &'static str,
    ) {
        let path = f.perf(name);
        let original = fs::read_to_string(&path).unwrap();
        let edited = change(&original);
        assert_ne!(edited, original, "the edit did not apply: {name}");
        fs::write(&path, edited).unwrap();
        let (result, out) = judge_command(f, &[], "5");
        assert_eq!(result, Err(ToolError::Judge(message)), "{name}");
        assert!(out.is_empty());
        fs::write(&path, original).unwrap();
    }

    const COUNTS: &str = "the finished counts do not match the plan";
    const ROW_FILE: &str = "a row file does not match its plan";
    const RESULT: &str = "a result does not match its plan";

    #[test]
    fn files_that_differ_from_the_plan_are_rejected() {
        let _guard = serial();
        let f = session("judge-mismatch", PlanKind::Perf);
        judge_command(&f, &[], "5").0.unwrap();
        let swap = |from: &'static str, to: &'static str| move |t: &str| t.replacen(from, to, 1);

        let finished = "finished.json";
        rejected_after(
            &f,
            finished,
            swap("\"children\":24", "\"children\":23"),
            COUNTS,
        );
        rejected_after(&f, finished, swap("\"rows\":1", "\"rows\":2"), COUNTS);

        let row = format!("rows/{ROW}.json");
        rejected_after(&f, &row, swap("\"index\":", "\"index\":10"), ROW_FILE);
        rejected_after(&f, &row, swap("-r1\"", "-r9\""), ROW_FILE);
        let drop_last = |t: &str| format!("{}]}}", &t[..t.rfind(",{\"index\":").unwrap()]);
        rejected_after(&f, &row, drop_last, ROW_FILE);

        let g1 = format!("raw/t-{}-r1.json", cell_id("g1"));
        let g5 = format!("raw/t-{}-r1.json", cell_id("g5"));
        let other =
            fs::read_to_string(f.perf(&format!("raw/t-{}-r1.json", cell_id("g2")))).unwrap();
        rejected_after(&f, &g1, |_| other.clone(), RESULT);
        let counts = swap("\"cold\":1,\"warmup\":2", "\"cold\":2,\"warmup\":1");
        rejected_after(&f, &g1, counts, RESULT);
        rejected_after(&f, &g1, |t| t.replace(",null]", ",5]"), RESULT);
        rejected_after(&f, &g5, |t| t.replace(",5]", ",null]"), RESULT);

        judge_command(&f, &[], "5").0.unwrap();
    }

    #[test]
    fn judge_command_needs_its_arguments() {
        let mut out = Vec::new();
        let result = measure_gemm_perf::run(&["judge".into()], &mut out);
        assert_eq!(result.unwrap_err().exit_code(), 2);
        assert!(out.is_empty());
    }
}
