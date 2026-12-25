//! 完了した回（`perf/finished.json` がある回）の読み。`record` と `judge` が共有し、`estimate` は
//! 完了の確かめだけを使う。spec TASK-1065 のポインタ。
//!
//! 入力は信頼しない。結果のファイルが無い子だけを「出力なし」として返し、ほかの読みの失敗・
//! 書式の違い・計画との違いは全体の失敗にする。失敗の種類は呼び手が渡す。

use std::io::ErrorKind;
use std::path::Path;

use fandhe_silicon_core::parity::gemm_inputs::GemmGateRow;
use fandhe_silicon_core::parity::gemm_population::GemmGateArm;
use measure_perf::evidence::EnvSnapshot;
use measure_perf::jsonread;

use crate::error::ToolError;
use crate::plan::{Plan, PlannedProcess};
use crate::raw::{self, RawCell, fields};
use crate::rowfile::{self, RowChild};
use crate::session::{FINISHED, FINISHED_SCHEMA, PERF_DIR, PLAN_COPY, read_bounded};

/// 完了の記録を照らし、子の数と行の数の値を返す。完了していなければ `not_finished`。
pub(crate) fn finished_counts(
    perf: &Path,
    not_finished: ToolError,
) -> Result<[Option<u64>; 2], ToolError> {
    let bytes =
        read_bounded(&perf.join(FINISHED), jsonread::MAX_BYTES).map_err(|_| not_finished)?;
    let value = jsonread::parse(&bytes).map_err(|_| not_finished)?;
    let [schema, children, rows] =
        fields(&value, &["schema", "children", "rows"]).ok_or(not_finished)?;
    if schema.as_str() == Some(FINISHED_SCHEMA) {
        Ok([children.as_u64(), rows.as_u64()])
    } else {
        Err(not_finished)
    }
}

/// 子 1 つの計画・行の記録・結果。
pub(crate) struct FinishedChild {
    pub(crate) process: PlannedProcess,
    pub(crate) child: RowChild,
    /// `None` は結果のファイルが無い。
    pub(crate) raw: Option<RawCell>,
}

/// 1 行分の断面と子。
pub(crate) struct FinishedRow {
    pub(crate) before: EnvSnapshot,
    pub(crate) after: EnvSnapshot,
    pub(crate) children: Vec<FinishedChild>,
}

/// 完了した回の中身。
pub(crate) struct Finished {
    pub(crate) plan: Plan,
    pub(crate) rows: Vec<FinishedRow>,
}

fn read_raw(
    perf: &Path,
    plan: &Plan,
    process: &PlannedProcess,
    run_id: &str,
    error: fn(&'static str) -> ToolError,
) -> Result<Option<RawCell>, ToolError> {
    // `run_id` は行の記録の読みが ID の形を確かめた値なので、パスの区切りは入らない。
    let path = perf.join("raw").join(format!("{run_id}.json"));
    let bytes = match read_bounded(&path, jsonread::MAX_BYTES) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(error("cannot read a result file")),
    };
    let cell = raw::parse(&bytes).map_err(|_| error("a result file is invalid"))?;
    let timed = !matches!(process.cell.arm(), GemmGateArm::G1 | GemmGateArm::G2);
    if cell.cell != process.cell
        || cell.counts != plan.counts()
        || cell.submissions.iter().any(|s| s.gpu_ns.is_some() != timed)
    {
        return Err(error("a result does not match its plan"));
    }
    Ok(Some(cell))
}

fn read_row(
    perf: &Path,
    plan: &Plan,
    row: GemmGateRow,
    error: fn(&'static str) -> ToolError,
) -> Result<FinishedRow, ToolError> {
    let path = perf.join("rows").join(format!("{}.json", row.name()));
    let bytes =
        read_bounded(&path, jsonread::MAX_BYTES).map_err(|_| error("cannot read a row file"))?;
    let file = rowfile::parse(&bytes, row).map_err(|_| error("a row file is invalid"))?;
    let processes: Vec<&PlannedProcess> =
        plan.processes().iter().filter(|p| p.row == row).collect();
    let mismatch = error("a row file does not match its plan");
    if processes.len() != file.children.len() {
        return Err(mismatch);
    }
    let mut children = Vec::new();
    for (process, child) in processes.into_iter().zip(file.children) {
        let suffix = format!("-{}-r{}", process.cell.id(), process.arm_run);
        if child.index != process.index || !child.run_id.ends_with(&suffix) {
            return Err(mismatch);
        }
        let raw = read_raw(perf, plan, process, &child.run_id, error)?;
        children.push(FinishedChild {
            process: *process,
            child,
            raw,
        });
    }
    Ok(FinishedRow {
        before: file.before,
        after: file.after,
        children,
    })
}

/// 回のディレクトリを読む。`error` は呼び手の失敗の種類。
pub(crate) fn read_session(
    session_dir: &Path,
    error: fn(&'static str) -> ToolError,
) -> Result<Finished, ToolError> {
    let perf = session_dir.join(PERF_DIR);
    let counts = finished_counts(&perf, error("the session is not finished"))?;
    let bytes = read_bounded(&perf.join(PLAN_COPY), jsonread::MAX_BYTES)
        .map_err(|_| error("cannot read the session plan"))?;
    let plan = Plan::parse(&bytes).map_err(|_| error("the session plan is invalid"))?;
    let planned = [plan.processes().len(), plan.rows().len()].map(|n| u64::try_from(n).ok());
    if counts != planned {
        return Err(error("the finished counts do not match the plan"));
    }
    let rows = plan
        .rows()
        .iter()
        .map(|&row| read_row(&perf, &plan, row, error))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Finished { plan, rows })
}
