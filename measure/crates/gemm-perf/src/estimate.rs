//! 空打ちの回の結果から、別の計画の所要時間を行ごとに見積もる。spec TASK-1065 のポインタ。
//!
//! 入力は `perf/finished.json` がある `rehearsal` の回だけ。式と出す行は `docs/gemm-perf.md`。

use std::io::Write;
use std::path::Path;

use fandhe_silicon_core::parity::gemm_inputs::GemmGateRow;
use measure_perf::jsonread;

use crate::error::ToolError;
use crate::plan::{Plan, PlanKind, PlannedProcess};
use crate::raw::{self, fields};
use crate::rowfile::{self, RowChild};
use crate::session::{FINISHED, FINISHED_SCHEMA, PERF_DIR, PLAN_COPY, read_bounded};

const READ: ToolError = ToolError::Io("cannot read a session file");
const NOT_FINISHED: ToolError = ToolError::Session("the rehearsal session is not finished");
const NOT_REHEARSAL: ToolError = ToolError::Plan("the session plan is not a rehearsal");
const IS_REHEARSAL: ToolError = ToolError::Plan("the target plan is a rehearsal");
const MISSING: ToolError = ToolError::Record("a rehearsal result is missing");
const MISMATCH: ToolError = ToolError::Record("a rehearsal result does not match its plan");
const FEWER: ToolError = ToolError::Plan("the target plan has fewer submissions");
const OVERFLOW: ToolError = ToolError::Session("the estimate overflows");
const OVER_LIMIT: ToolError = ToolError::Session("a child estimate exceeds the limit");
const OUTPUT: ToolError = ToolError::Io("cannot write to standard output");

const NS_PER_SEC: u128 = 1_000_000_000;

fn read(path: &Path) -> Result<Vec<u8>, ToolError> {
    read_bounded(path, jsonread::MAX_BYTES).map_err(|_| READ)
}

fn check_finished(perf: &Path) -> Result<(), ToolError> {
    let bytes = read(&perf.join(FINISHED)).map_err(|_| NOT_FINISHED)?;
    let value = jsonread::parse(&bytes).map_err(|_| NOT_FINISHED)?;
    let [schema, _, _] = fields(&value, &["schema", "children", "rows"]).ok_or(NOT_FINISHED)?;
    if schema.as_str() == Some(FINISHED_SCHEMA) {
        Ok(())
    } else {
        Err(NOT_FINISHED)
    }
}

/// 空打ちの 1 つの子の、時間と投入の時間の最大。
#[derive(Debug, Clone, Copy)]
struct Sample {
    wall_ns: u64,
    max_submission_ns: u128,
}

fn sample(
    perf: &Path,
    plan: &Plan,
    children: &[RowChild],
    process: &PlannedProcess,
) -> Result<Sample, ToolError> {
    let child = children
        .iter()
        .find(|c| c.index == process.index)
        .ok_or(MISSING)?;
    let path = perf.join("raw").join(format!("{}.json", child.run_id));
    let cell = raw::parse(&read(&path)?)?;
    if cell.cell != process.cell || cell.counts != plan.counts() {
        return Err(MISMATCH);
    }
    let skipped = cell.counts.cold() + cell.counts.warmup();
    let max_submission_ns = cell
        .submissions
        .iter()
        .skip(skipped)
        .map(|s| u128::from(s.encode_ns) + u128::from(s.submit_complete_ns))
        .max()
        .ok_or(MISSING)?;
    Ok(Sample {
        wall_ns: child.wall_ns,
        max_submission_ns,
    })
}

/// 行の見積もりの合計（ns）と、上限を超える子があるか。
fn row_estimate(
    perf: &Path,
    rehearsal: &Plan,
    target: &Plan,
    row: GemmGateRow,
    extra: u128,
) -> Result<(u128, bool), ToolError> {
    let path = perf.join("rows").join(format!("{}.json", row.name()));
    let children = rowfile::parse(&read(&path).map_err(|_| MISSING)?, row)?;
    let limit_ns = target
        .limits()
        .iter()
        .find(|(r, _)| *r == row)
        .and_then(|&(_, secs)| u128::from(secs).checked_mul(NS_PER_SEC))
        .ok_or(OVERFLOW)?;
    let mut total = 0_u128;
    let mut over = false;
    for process in target.processes().iter().filter(|p| p.row == row) {
        let measured = rehearsal
            .processes()
            .iter()
            .find(|p| p.cell == process.cell)
            .ok_or(MISSING)?;
        let sample = sample(perf, rehearsal, &children, measured)?;
        let child = extra
            .checked_mul(sample.max_submission_ns)
            .and_then(|ns| ns.checked_add(u128::from(sample.wall_ns)))
            .ok_or(OVERFLOW)?;
        over |= child > limit_ns;
        total = total.checked_add(child).ok_or(OVERFLOW)?;
    }
    Ok((total, over))
}

/// `session_dir` の空打ちの結果から、`plan` のファイルの所要時間を見積もって `out` に書く。
///
/// - 出力: 行ごとの `row=<名> secs=<n>`、超えた行の `over_limit row=<名>`、`total secs=<n>`。
///   秒は切り上げ。
/// - エラー: 子 1 つの見積もりが計画の上限を超える行があれば、全部の行を書いた後に失敗。
pub fn run_estimate(session_dir: &Path, plan: &Path, out: &mut dyn Write) -> Result<(), ToolError> {
    let perf = session_dir.join(PERF_DIR);
    check_finished(&perf)?;
    let rehearsal = Plan::parse(&read(&perf.join(PLAN_COPY))?)?;
    if rehearsal.kind() != PlanKind::Rehearsal {
        return Err(NOT_REHEARSAL);
    }
    let target = Plan::parse(&read(plan)?)?;
    if target.kind() == PlanKind::Rehearsal {
        return Err(IS_REHEARSAL);
    }
    let extra = target
        .counts()
        .total()
        .checked_sub(rehearsal.counts().total())
        .and_then(|n| u128::try_from(n).ok())
        .ok_or(FEWER)?;
    // 全部の行を計算できてから書く。
    let rows = target
        .rows()
        .iter()
        .map(|&row| {
            row_estimate(&perf, &rehearsal, &target, row, extra).map(|(ns, over)| (row, ns, over))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let total = rows
        .iter()
        .try_fold(0_u128, |sum, r| sum.checked_add(r.1))
        .ok_or(OVERFLOW)?;
    for &(row, ns, _) in &rows {
        writeln!(out, "row={} secs={}", row.name(), ns.div_ceil(NS_PER_SEC)).map_err(|_| OUTPUT)?;
    }
    for (row, _, _) in rows.iter().filter(|r| r.2) {
        writeln!(out, "over_limit row={}", row.name()).map_err(|_| OUTPUT)?;
    }
    writeln!(out, "total secs={}", total.div_ceil(NS_PER_SEC)).map_err(|_| OUTPUT)?;
    if rows.iter().any(|r| r.2) {
        return Err(OVER_LIMIT);
    }
    Ok(())
}
