//! 1 行分の記録 `perf/rows/<行>.json` の書き出しと厳格な読み。spec TASK-1065 のポインタ。
//!
//! 書き出しは新しいファイルの作成だけ。読みはキーの集まりと順が違えば [`ToolError::Record`]。

use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;

use fandhe_silicon_core::parity::gemm_inputs::GemmGateRow;
use measure_perf::evidence::EnvSnapshot;
use measure_perf::json::{push_milli, push_opt_bool, push_string};
use measure_perf::jsonread::{self, Value};
use measure_perf::record::{Id, UtcTime};

use crate::error::ToolError;
use crate::raw::fields;

/// 行の記録の書式の名前。
const ROW_SCHEMA: &str = "gemm-perf-row/1";

const INVALID: ToolError = ToolError::Record("the row file is invalid");

/// 行の記録の中の子 1 つ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RowChild {
    pub(crate) index: u32,
    pub(crate) run_id: String,
    pub(crate) started_utc: UtcTime,
    pub(crate) ended_utc: UtcTime,
    pub(crate) wall_ns: u64,
}

fn push_text(out: &mut String, value: Option<&str>) {
    match value {
        Some(text) => push_string(out, text),
        None => out.push_str("null"),
    }
}

fn push_snapshot(out: &mut String, snapshot: &EnvSnapshot) {
    out.push_str(r#"{"utc":"#);
    push_text(out, snapshot.utc.as_ref().map(UtcTime::as_str));
    out.push_str(r#","power_source":"#);
    push_text(out, snapshot.power_source.map(|p| p.name()));
    out.push_str(r#","low_power_mode":"#);
    push_opt_bool(out, snapshot.low_power_mode);
    out.push_str(r#","thermal_warning":"#);
    push_opt_bool(out, snapshot.thermal_warning);
    out.push_str(r#","loadavg":"#);
    match snapshot.loadavg {
        Some(load) => {
            for (i, value) in load.as_milli().into_iter().enumerate() {
                out.push(if i == 0 { '[' } else { ',' });
                push_milli(out, value);
            }
            out.push(']');
        }
        None => out.push_str("null"),
    }
    out.push('}');
}

fn to_json(
    row: GemmGateRow,
    before: &EnvSnapshot,
    after: &EnvSnapshot,
    children: &[RowChild],
) -> String {
    let mut out = format!(
        r#"{{"schema":"{ROW_SCHEMA}","row":"{}","before":"#,
        row.name()
    );
    push_snapshot(&mut out, before);
    out.push_str(r#","after":"#);
    push_snapshot(&mut out, after);
    let children: Vec<String> = children
        .iter()
        .map(|c| {
            format!(
                r#"{{"index":{},"run_id":"{}","started_utc":"{}","ended_utc":"{}","wall_ns":{}}}"#,
                c.index,
                c.run_id,
                c.started_utc.as_str(),
                c.ended_utc.as_str(),
                c.wall_ns
            )
        })
        .collect();
    out.push_str(&format!(r#","children":[{}]}}"#, children.join(",")));
    out
}

/// 行の記録を新しいファイルに書いて同期する。
pub(crate) fn write(
    path: &Path,
    row: GemmGateRow,
    before: &EnvSnapshot,
    after: &EnvSnapshot,
    children: &[RowChild],
) -> std::io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(to_json(row, before, after, children).as_bytes())?;
    file.sync_all()
}

fn child(value: &Value) -> Option<RowChild> {
    let [index, run_id, started, ended, wall] = fields(
        value,
        &["index", "run_id", "started_utc", "ended_utc", "wall_ns"],
    )?;
    let run_id = Id::parse(run_id.as_str()?).ok()?;
    Some(RowChild {
        index: u32::try_from(index.as_u64()?).ok()?,
        run_id: run_id.as_str().to_owned(),
        started_utc: UtcTime::parse(started.as_str()?).ok()?,
        ended_utc: UtcTime::parse(ended.as_str()?).ok()?,
        wall_ns: wall.as_u64()?,
    })
}

fn read(value: &Value, row: GemmGateRow) -> Option<Vec<RowChild>> {
    let [schema, name, before, after, children] =
        fields(value, &["schema", "row", "before", "after", "children"])?;
    if schema.as_str()? != ROW_SCHEMA || name.as_str()? != row.name() {
        return None;
    }
    let keys = [
        "utc",
        "power_source",
        "low_power_mode",
        "thermal_warning",
        "loadavg",
    ];
    fields(before, &keys)?;
    fields(after, &keys)?;
    children.as_array()?.iter().map(child).collect()
}

/// `row` の行の記録を読み、子の並びを返す。`run_id` は ID の形を確かめた値だけ。
pub(crate) fn parse(bytes: &[u8], row: GemmGateRow) -> Result<Vec<RowChild>, ToolError> {
    let value = jsonread::parse(bytes).map_err(|_| INVALID)?;
    read(&value, row).ok_or(INVALID)
}
