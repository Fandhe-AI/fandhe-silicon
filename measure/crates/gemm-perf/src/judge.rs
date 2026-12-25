//! 性能の run の行ごとの集計。腕の値・run 間の変動・2 つの比を整数で出す。spec TASK-1065 のポインタ。
//!
//! - 時間は 1/4 ns の整数で持ち、run 間の中央値は丸めないよう 2 倍して持つ。
//! - 出すのは比の値と、値を出せないときの理由だけ。
//! - 数え方・採らない理由・測り直しの条件は `docs/gemm-perf.md`。

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use fandhe_silicon_core::parity::gemm_inputs::GemmGateRow;
use fandhe_silicon_core::parity::gemm_perf::PerfSubmission;
use fandhe_silicon_core::parity::gemm_population::{GemmGateArm, GemmGateCell};
use measure_perf::gate::{self, Decision, GateInput, GateResult, GateSource, GateVerdict};
use measure_perf::jsonread;
use measure_perf::record::{Id, Name};
use measure_perf::variation::{ArmSpread, Criterion, VariationRule};

use crate::error::ToolError;
use crate::finished::{Finished, read_session};
use crate::gatelog::{self, GateTable, KernelDigests};
use crate::plan::{ARMS, PlanKind};
use crate::raw::RawCell;
use crate::session::read_bounded;

/// 出す比（分子・分母）。
pub const RATIOS: [(GemmGateArm, GemmGateArm); 2] = [
    (GemmGateArm::G1, GemmGateArm::G2),
    (GemmGateArm::G2, GemmGateArm::G5),
];

/// 集計の出力の書式の名前。
const JUDGE_SCHEMA: &str = "gemm-perf-judge/1";

const BAD_MIN: ToolError = ToolError::Judge("min taken runs is out of range");
const BAD_RUN: ToolError = ToolError::Judge("a run is invalid");
const INCOMPLETE: ToolError = ToolError::Judge("a row does not have the planned runs");
const UNKNOWN_ROW: ToolError = ToolError::Judge("a second attempt has an unknown row");
const NOT_NEEDED: ToolError = ToolError::Judge("a second attempt is not needed");
const RULE: ToolError = ToolError::Judge("the spread rule cannot be applied");
const OVERFLOW: ToolError = ToolError::Judge("arithmetic overflow");
const READ: ToolError = ToolError::Io("cannot read an input file");
const WRONG_KIND: ToolError = ToolError::Judge("a session has the wrong plan kind");
const DIFFERENT: ToolError = ToolError::Judge("the session plans do not match");

/// run 1 件の入力。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunValues {
    /// 流したセル。
    pub cell: GemmGateCell,
    /// 同じ行の同じ腕の中の通し番号（1 から）。
    pub arm_run: u32,
    /// run の ID。
    pub run_id: String,
    /// 結果。`None` は出力なし。
    pub raw: Option<RawCell>,
}

/// run の値を採らない理由（run ごと）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotTaken {
    /// 出力が参照の許容差を外れた。
    ToleranceMiss,
    /// 結果のファイルが無い。
    OutputMissing,
}

impl NotTaken {
    fn word(self) -> &'static str {
        match self {
            Self::ToleranceMiss => "tolerance-miss",
            Self::OutputMissing => "output-missing",
        }
    }
}

/// 比を出さない理由。当てる順は `docs/gemm-perf.md`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RatioReason {
    /// 関わる腕が門を通っていない。
    GateNotPassed,
    /// 関わる腕の採った run が下限に足りない。
    TooFewTakenRuns,
    /// 測り直した後も、関わる腕が変動の規則に当たる。
    RunSpreadExceeded,
    /// 関わる腕に出力のある run が無い。
    NotMeasured,
}

impl RatioReason {
    fn word(self) -> &'static str {
        match self {
            Self::GateNotPassed => "gate-not-passed",
            Self::TooFewTakenRuns => "too-few-taken-runs",
            Self::RunSpreadExceeded => "run-spread-exceeded",
            Self::NotMeasured => "not-measured",
        }
    }
}

/// 1 つの腕の結果。「2 倍」の欄は 1/4 ns の run 間の中央値の 2 倍。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArmOutcome {
    /// 腕。
    pub arm: GemmGateArm,
    /// 門を通ったか。
    pub gate_passed: bool,
    /// 出力のある run の数。
    pub measured_runs: usize,
    /// 採った run の投入から完了までの中央値（1/4 ns。`arm_run` の順）。
    pub taken: Vec<u64>,
    /// 採らなかった run の ID と理由。
    pub not_taken: Vec<(String, NotTaken)>,
    /// 投入から完了まで（2 倍）。採った run が下限に足りなければ `None`。
    pub median_x2: Option<u128>,
    /// 変動の規則に当たったか。採った run が下限に足りなければ `None`。
    pub spread_exceeded: Option<bool>,
    /// GPU の時間（2 倍）。取れない腕は `None`。
    pub gpu_median_x2: Option<u128>,
    /// エンコードの時間（2 倍）。
    pub encode_median_x2: Option<u128>,
    /// 読み戻しの時間（2 倍）。
    pub readback_median_x2: Option<u128>,
    /// 出力のある run の出力が、全部門の出力と同じか。出力のある run が無ければ `None`。
    pub output_matches_gate: Option<bool>,
}

/// 1 つの比の結果。値が `None` のときだけ理由がある。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RatioOutcome {
    /// 分子の腕。
    pub numerator: GemmGateArm,
    /// 分母の腕。
    pub denominator: GemmGateArm,
    /// 比の 10,000 倍（四捨五入）。
    pub ratio_e4: Option<u64>,
    /// 値を出さない理由。
    pub reason: Option<RatioReason>,
}

/// 行の状態。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowState {
    /// 比か、出さない理由がある。
    Judged,
    /// 行の測り直しが要る。比は持たない。
    NeedsRemeasure,
}

impl RowState {
    fn word(self) -> &'static str {
        match self {
            Self::Judged => "judged",
            Self::NeedsRemeasure => "needs-remeasure",
        }
    }
}

/// 1 行の結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowOutcome {
    /// 行。
    pub row: GemmGateRow,
    /// 状態。
    pub state: RowState,
    /// 値を取った回（1 は最初の回、2 は測り直しの回）。
    pub attempt: u8,
    /// [`ARMS`] の順の腕。
    pub arms: Vec<ArmOutcome>,
    /// [`RATIOS`] の順の比。`NeedsRemeasure` では空。
    pub ratios: Vec<RatioOutcome>,
}

/// 値の中央値の 2 倍。空は `None`。
fn median_x2(mut values: Vec<u64>) -> Option<u128> {
    values.sort_unstable();
    let upper = u128::from(*values.get(values.len() / 2)?);
    if values.len() % 2 == 1 {
        Some(upper * 2)
    } else {
        Some(upper + u128::from(*values.get(values.len() / 2 - 1)?))
    }
}

/// 1 run の中の中央値（1/4 ns）。偶数個は中央の 2 つの和の 2 倍。
fn run_quarters(values: Vec<u64>) -> Result<u64, ToolError> {
    median_x2(values)
        .and_then(|x2| x2.checked_mul(2))
        .and_then(|q| u64::try_from(q).ok())
        .ok_or(OVERFLOW)
}

/// 採った run の、計測の標本の 1 つの区間の run 間の中央値（2 倍）。取れない標本があれば `None`。
fn phase_median_x2(
    taken: &[&RawCell],
    pick: fn(&PerfSubmission) -> Option<u64>,
) -> Result<Option<u128>, ToolError> {
    let mut runs = Vec::with_capacity(taken.len());
    for raw in taken {
        let skipped = raw.counts.cold() + raw.counts.warmup();
        let values: Option<Vec<u64>> = raw.submissions.iter().skip(skipped).map(pick).collect();
        match values {
            Some(values) => runs.push(run_quarters(values)?),
            None => return Ok(None),
        }
    }
    Ok(median_x2(runs))
}

/// 共有の規則の係数で当たりを見る。run の数が設定と違う列にも使う。
fn spread_exceeded(values: &[u64]) -> Result<bool, ToolError> {
    let Criterion::MaxOverMinAtLeast { num, den } = VariationRule::Poc9.setting().criterion else {
        return Err(RULE);
    };
    let (Some(&min), Some(&max)) = (values.iter().min(), values.iter().max()) else {
        return Err(RULE);
    };
    if min == 0 {
        return Err(RULE);
    }
    let lhs = u128::from(max).checked_mul(u128::from(den));
    let rhs = u128::from(min).checked_mul(u128::from(num));
    Ok(lhs.ok_or(OVERFLOW)? >= rhs.ok_or(OVERFLOW)?)
}

/// 出力のある run を門の規則に通す。1 件でも通らなければ組ごと通らない。
fn gate_passed(runs: &[&RunValues], gate: &GateTable) -> Result<bool, ToolError> {
    let mut inputs = Vec::new();
    for run in runs {
        let Some(raw) = &run.raw else { continue };
        let matched = gate
            .get(run.cell)
            .is_some_and(|e| e.matched && e.kernel_sha256 == raw.kernel_sha256);
        inputs.push(GateInput {
            arm: Name::parse(run.cell.arm().name()).map_err(|_| BAD_RUN)?,
            row: Name::parse(run.cell.row().name()).map_err(|_| BAD_RUN)?,
            run_id: Id::parse(&run.run_id).map_err(|_| BAD_RUN)?,
            result: matched.then_some(GateResult {
                source: GateSource::ResultParity,
                verdict: GateVerdict::Match,
            }),
        });
    }
    if inputs.is_empty() {
        // 出力が無いだけの腕は、門の表にあるかだけを見る。
        return Ok(runs
            .first()
            .and_then(|r| gate.get(r.cell))
            .is_some_and(|e| e.matched));
    }
    let outcome = gate::apply(&inputs).map_err(|_| BAD_RUN)?;
    Ok(outcome
        .decisions()
        .iter()
        .all(|d| d.decision() == Decision::Taken))
}

/// 1 行の 1 つの腕の run を数える。`runs` は `arm_run` の順。
fn arm_outcome(
    arm: GemmGateArm,
    runs: &[&RunValues],
    gate: &GateTable,
    min_taken_runs: usize,
) -> Result<ArmOutcome, ToolError> {
    let passed = gate_passed(runs, gate)?;
    let mut taken = Vec::new();
    let mut taken_raw = Vec::new();
    let mut not_taken = Vec::new();
    for run in runs {
        match &run.raw {
            None => not_taken.push((run.run_id.clone(), NotTaken::OutputMissing)),
            Some(raw) if raw.exceeded != 0 || raw.non_finite != 0 => {
                not_taken.push((run.run_id.clone(), NotTaken::ToleranceMiss));
            }
            Some(raw) if passed => {
                let skipped = raw.counts.cold() + raw.counts.warmup();
                let values = raw.submissions.iter().skip(skipped);
                taken.push(run_quarters(
                    values.map(|s| s.submit_complete_ns).collect(),
                )?);
                taken_raw.push(raw);
            }
            Some(_) => {}
        }
    }
    let outputs: Vec<bool> = runs
        .iter()
        .filter_map(|r| Some((r.cell, r.raw.as_ref()?)))
        .map(|(cell, raw)| {
            gate.get(cell)
                .is_some_and(|e| e.output_sha256 == raw.output_sha256)
        })
        .collect();
    let mut outcome = ArmOutcome {
        arm,
        gate_passed: passed,
        measured_runs: outputs.len(),
        taken,
        not_taken,
        median_x2: None,
        spread_exceeded: None,
        gpu_median_x2: None,
        encode_median_x2: None,
        readback_median_x2: None,
        output_matches_gate: (!outputs.is_empty()).then(|| outputs.iter().all(|&same| same)),
    };
    if outcome.taken.len() >= min_taken_runs {
        let spread = ArmSpread::from_runs(&outcome.taken, outcome.taken.len()).map_err(|_| RULE)?;
        outcome.median_x2 = Some(spread.median_x2());
        outcome.spread_exceeded = Some(spread_exceeded(&outcome.taken)?);
        outcome.gpu_median_x2 = phase_median_x2(&taken_raw, |s| s.gpu_ns)?;
        outcome.encode_median_x2 = phase_median_x2(&taken_raw, |s| Some(s.encode_ns))?;
        let readback = taken_raw
            .iter()
            .map(|raw| raw.readback_ns.checked_mul(4).ok_or(OVERFLOW))
            .collect::<Result<Vec<_>, _>>()?;
        outcome.readback_median_x2 = median_x2(readback);
    }
    Ok(outcome)
}

/// 1 行の run が計画の 1 行分とちょうど同じかを見て、腕ごとに数える。
fn row_arms(
    row: GemmGateRow,
    runs: &[RunValues],
    gate: &GateTable,
    min_taken_runs: usize,
) -> Result<Vec<ArmOutcome>, ToolError> {
    let per_arm = VariationRule::Poc9.setting().runs;
    ARMS.into_iter()
        .map(|arm| {
            let mut mine: Vec<&RunValues> = runs
                .iter()
                .filter(|r| r.cell.row() == row && r.cell.arm() == arm)
                .collect();
            mine.sort_by_key(|r| r.arm_run);
            let numbered = mine
                .iter()
                .map(|r| usize::try_from(r.arm_run).unwrap_or(0))
                .eq(1..=per_arm);
            if !numbered {
                return Err(INCOMPLETE);
            }
            arm_outcome(arm, &mine, gate, min_taken_runs)
        })
        .collect()
}

/// 四捨五入した比の 10,000 倍。
fn ratio_e4(numerator: u128, denominator: u128) -> Result<u64, ToolError> {
    let scaled = numerator
        .checked_mul(20_000)
        .and_then(|n| n.checked_add(denominator))
        .ok_or(OVERFLOW)?;
    let divisor = denominator.checked_mul(2).ok_or(OVERFLOW)?;
    scaled
        .checked_div(divisor)
        .and_then(|q| u64::try_from(q).ok())
        .ok_or(OVERFLOW)
}

fn ratio(
    arms: &[ArmOutcome],
    numerator: GemmGateArm,
    denominator: GemmGateArm,
) -> Result<RatioOutcome, ToolError> {
    let find = |arm| arms.iter().find(|a| a.arm == arm).ok_or(INCOMPLETE);
    let pair = [find(numerator)?, find(denominator)?];
    let reason = if pair.iter().any(|a| !a.gate_passed) {
        Some(RatioReason::GateNotPassed)
    } else if pair.iter().any(|a| a.measured_runs == 0) {
        Some(RatioReason::NotMeasured)
    } else if pair.iter().any(|a| a.median_x2.is_none()) {
        Some(RatioReason::TooFewTakenRuns)
    } else if pair.iter().any(|a| a.spread_exceeded == Some(true)) {
        Some(RatioReason::RunSpreadExceeded)
    } else {
        None
    };
    let ratio_e4 = match (reason, pair[0].median_x2, pair[1].median_x2) {
        (None, Some(n), Some(d)) => Some(ratio_e4(n, d)?),
        _ => None,
    };
    Ok(RatioOutcome {
        numerator,
        denominator,
        ratio_e4,
        reason,
    })
}

/// 比に使う腕のどれかが変動の規則に当たったか。
fn needs_remeasure(arms: &[ArmOutcome]) -> bool {
    arms.iter().any(|a| {
        a.spread_exceeded == Some(true) && RATIOS.iter().any(|&(n, d)| a.arm == n || a.arm == d)
    })
}

/// セルが集計の腕のもので、run の ID が ID の形で重ならず、結果のセルが同じことを見る。
///
/// 出力の無い run の ID も [`render`] が埋め込むので、全部の run をここで確かめる。
fn check_runs(runs: &[RunValues]) -> Result<(), ToolError> {
    let mut ids = BTreeSet::new();
    for run in runs {
        let known = run.cell.is_supplementary() && ARMS.contains(&run.cell.arm());
        let same = run.raw.as_ref().is_none_or(|raw| raw.cell == run.cell);
        let formed = Id::parse(&run.run_id).is_ok();
        if !known || !same || !formed || !ids.insert(run.run_id.as_str()) {
            return Err(BAD_RUN);
        }
    }
    Ok(())
}

fn rows_of(runs: &[RunValues]) -> Vec<GemmGateRow> {
    GemmGateRow::ALL
        .into_iter()
        .filter(|&row| runs.iter().any(|r| r.cell.row() == row))
        .collect()
}

/// 最初の回の run と測り直しの回の run を、行ごとに数える。
///
/// - `second` は、最初の回で測り直しになった行だけを、行ごとに計画の 1 行分で渡す。
/// - 戻り値: 行は `GemmGateRow::ALL` の順。測り直した行は `second` の値だけで数える。
/// - エラー: run の欠けや重複、要らない測り直し、下限の数の誤り、桁あふれは
///   [`ToolError::Judge`]。
pub fn judge(
    first: &[RunValues],
    second: &[RunValues],
    gate: &GateTable,
    min_taken_runs: u32,
) -> Result<Vec<RowOutcome>, ToolError> {
    let min = usize::try_from(min_taken_runs).map_err(|_| BAD_MIN)?;
    if min == 0 || min > VariationRule::Poc9.setting().runs {
        return Err(BAD_MIN);
    }
    check_runs(first)?;
    check_runs(second)?;
    let rows = rows_of(first);
    if rows.is_empty() {
        return Err(INCOMPLETE);
    }
    let again = rows_of(second);
    if again.iter().any(|row| !rows.contains(row)) {
        return Err(UNKNOWN_ROW);
    }
    rows.into_iter()
        .map(|row| {
            let mut arms = row_arms(row, first, gate, min)?;
            let mut state = RowState::Judged;
            let mut attempt = 1;
            if again.contains(&row) {
                if !needs_remeasure(&arms) {
                    return Err(NOT_NEEDED);
                }
                arms = row_arms(row, second, gate, min)?;
                attempt = 2;
            } else if needs_remeasure(&arms) {
                state = RowState::NeedsRemeasure;
            }
            let ratios = match state {
                RowState::NeedsRemeasure => Vec::new(),
                RowState::Judged => RATIOS
                    .into_iter()
                    .map(|(n, d)| ratio(&arms, n, d))
                    .collect::<Result<_, _>>()?,
            };
            Ok(RowOutcome {
                row,
                state,
                attempt,
                arms,
                ratios,
            })
        })
        .collect()
}

fn run_values(session: &Finished) -> Vec<RunValues> {
    session
        .rows
        .iter()
        .flat_map(|row| &row.children)
        .map(|c| RunValues {
            cell: c.process.cell,
            arm_run: c.process.arm_run,
            run_id: c.child.run_id.clone(),
            raw: c.raw.clone(),
        })
        .collect()
}

/// 回のディレクトリと門の結果の指定。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JudgeConfig {
    /// 最初の回。
    pub first: PathBuf,
    /// 測り直しの回。0 個以上。
    pub second: Vec<PathBuf>,
    /// 下限の run の数。計画の値と同じ。
    pub min_taken_runs: u32,
    /// 門の run の標準出力を集めたファイル。
    pub gate_log: PathBuf,
    /// 腕に渡したカーネルのソースの sha256。
    pub digests: KernelDigests,
}

fn read_kind(path: &Path, kind: PlanKind) -> Result<Finished, ToolError> {
    let session = read_session(path, ToolError::Judge)?;
    if session.plan.kind() != kind {
        return Err(WRONG_KIND);
    }
    Ok(session)
}

/// 回のディレクトリを読んで [`judge`] に渡す。
///
/// 最初の回は `perf`、測り直しの回は `remeasure` の計画で、投入の回数と下限が全部の回で同じこと。
pub fn judge_sessions(config: &JudgeConfig) -> Result<Vec<RowOutcome>, ToolError> {
    let first = read_kind(&config.first, PlanKind::Perf)?;
    if first.plan.min_taken_runs() != config.min_taken_runs {
        return Err(DIFFERENT);
    }
    let mut second = Vec::new();
    for path in &config.second {
        let session = read_kind(path, PlanKind::Remeasure)?;
        if session.plan.counts() != first.plan.counts()
            || session.plan.min_taken_runs() != first.plan.min_taken_runs()
        {
            return Err(DIFFERENT);
        }
        second.extend(run_values(&session));
    }
    let log = read_bounded(&config.gate_log, jsonread::MAX_BYTES).map_err(|_| READ)?;
    let gate = gatelog::require_all(&gatelog::parse(&log)?, first.plan.rows(), &config.digests)?;
    judge(&run_values(&first), &second, &gate, config.min_taken_runs)
}

fn optional<T: ToString>(value: Option<T>) -> String {
    value.map_or_else(|| "null".to_owned(), |v| v.to_string())
}

fn median_object(value: Option<u128>) -> String {
    value.map_or_else(
        || "null".to_owned(),
        |v| format!(r#"{{"median_x2_quarter_ns":{v}}}"#),
    )
}

/// 埋め込む文字列は固定の語と、ID の形を確かめた run の ID だけ。
fn render_arm(arm: &ArmOutcome) -> String {
    let taken: Vec<String> = arm.taken.iter().map(u64::to_string).collect();
    let not_taken: Vec<String> = arm
        .not_taken
        .iter()
        .map(|(id, why)| format!(r#"{{"run_id":"{id}","reason":"{}"}}"#, why.word()))
        .collect();
    format!(
        concat!(
            r#"{{"arm":"{}","gate_passed":{},"measured_runs":{},"taken_quarter_ns":[{}],"#,
            r#""not_taken":[{}],"submit_complete_ns":{},"spread_exceeded":{},"#,
            r#""gpu_ns":{},"encode_ns":{},"readback_ns":{},"output_matches_gate":{}}}"#,
        ),
        arm.arm.name(),
        arm.gate_passed,
        arm.measured_runs,
        taken.join(","),
        not_taken.join(","),
        median_object(arm.median_x2),
        optional(arm.spread_exceeded),
        median_object(arm.gpu_median_x2),
        median_object(arm.encode_median_x2),
        median_object(arm.readback_median_x2),
        optional(arm.output_matches_gate),
    )
}

fn render_ratio(ratio: &RatioOutcome) -> String {
    format!(
        r#"{{"numerator":"{}","denominator":"{}","ratio_e4":{},"reason":{}}}"#,
        ratio.numerator.name(),
        ratio.denominator.name(),
        optional(ratio.ratio_e4),
        optional(ratio.reason.map(|r| format!(r#""{}""#, r.word()))),
    )
}

/// 改行と空白のない 1 行の JSON。キーの順は固定。
pub fn render(rows: &[RowOutcome]) -> String {
    let rows: Vec<String> = rows
        .iter()
        .map(|row| {
            let arms: Vec<String> = row.arms.iter().map(render_arm).collect();
            let ratios: Vec<String> = row.ratios.iter().map(render_ratio).collect();
            format!(
                r#"{{"row":"{}","state":"{}","attempt":{},"arms":[{}],"ratios":[{}]}}"#,
                row.row.name(),
                row.state.word(),
                row.attempt,
                arms.join(","),
                ratios.join(","),
            )
        })
        .collect();
    format!(
        r#"{{"schema":"{JUDGE_SCHEMA}","rows":[{}]}}"#,
        rows.join(",")
    )
}
