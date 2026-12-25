//! 1 行分の記録 `perf/rows/<行>.json` の書き出しと厳格な読み。spec TASK-1065 のポインタ。
//!
//! 書き出しは新しいファイルの作成だけ。読みはキーの集まりと順が違えば [`ToolError::Record`]。

use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;

use fandhe_silicon_core::parity::gemm_inputs::GemmGateRow;
use measure_perf::evidence::{EnvSnapshot, LoadAvg, PowerSource};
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

/// 行の記録の中身。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RowFile {
    pub(crate) before: EnvSnapshot,
    pub(crate) after: EnvSnapshot,
    pub(crate) children: Vec<RowChild>,
}

/// `null` は `None`。ほかは `read` で読めた値だけを受ける。
fn optional<T>(value: &Value, read: impl FnOnce(&Value) -> Option<T>) -> Option<Option<T>> {
    match value {
        Value::Null => Some(None),
        other => read(other).map(Some),
    }
}

/// 負荷平均は数の字句のまま読む（浮動小数点を通さない）。
fn loadavg(value: &Value) -> Option<LoadAvg> {
    let [a, b, c] = value.as_array()? else {
        return None;
    };
    match (a, b, c) {
        (Value::Num(a), Value::Num(b), Value::Num(c)) => {
            LoadAvg::parse(&format!("{a} {b} {c}")).ok()
        }
        _ => None,
    }
}

fn boolean(value: &Value) -> Option<bool> {
    match value {
        Value::Bool(b) => Some(*b),
        _ => None,
    }
}

fn snapshot(value: &Value) -> Option<EnvSnapshot> {
    let [utc, power, low_power, thermal, load] = fields(
        value,
        &[
            "utc",
            "power_source",
            "low_power_mode",
            "thermal_warning",
            "loadavg",
        ],
    )?;
    Some(EnvSnapshot {
        utc: optional(utc, |v| UtcTime::parse(v.as_str()?).ok())?,
        power_source: optional(power, |v| {
            let name = v.as_str()?;
            PowerSource::ALL.into_iter().find(|p| p.name() == name)
        })?,
        low_power_mode: optional(low_power, boolean)?,
        thermal_warning: optional(thermal, boolean)?,
        loadavg: optional(load, loadavg)?,
    })
}

fn read(value: &Value, row: GemmGateRow) -> Option<RowFile> {
    let [schema, name, before, after, children] =
        fields(value, &["schema", "row", "before", "after", "children"])?;
    if schema.as_str()? != ROW_SCHEMA || name.as_str()? != row.name() {
        return None;
    }
    Some(RowFile {
        before: snapshot(before)?,
        after: snapshot(after)?,
        children: children
            .as_array()?
            .iter()
            .map(child)
            .collect::<Option<_>>()?,
    })
}

/// `row` の行の記録を読む。`run_id` は ID の形を確かめた値だけ。断面の `null` は `None`。
pub(crate) fn parse(bytes: &[u8], row: GemmGateRow) -> Result<RowFile, ToolError> {
    let value = jsonread::parse(bytes).map_err(|_| INVALID)?;
    read(&value, row).ok_or(INVALID)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn written_snapshots_are_read_back() {
        let before = EnvSnapshot {
            utc: Some(UtcTime::parse("2000-01-02T03:04:05Z").unwrap()),
            power_source: Some(PowerSource::Ac),
            low_power_mode: Some(false),
            thermal_warning: Some(true),
            loadavg: Some(LoadAvg::parse("1.5 0.025 12").unwrap()),
        };
        let after = EnvSnapshot::default();
        let row = GemmGateRow::ALL[0];
        let text = to_json(row, &before, &after, &[]);
        let read = parse(text.as_bytes(), row).unwrap();
        assert_eq!((read.before, read.after), (before, after));
        assert!(read.children.is_empty());
    }
}
