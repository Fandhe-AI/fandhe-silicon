//! `scripts/metal-session.sh probe` が出す JSON から環境の断面 [`EnvSnapshot`] を作る部品。
//!
//! 測定の bin が、測定の直前・直後に流した probe の標準出力のバイト列を渡して使う（TASK-2950・
//! Issue #8488 のポインタ）。OS に依らず、probe を起動する処理は持たない。
//! 読みは `jsonread`（厳格・数は字句のまま）で行い、`loadavg` は字句のまま [`LoadAvg::parse`] に渡す。
//! probe が `unavailable` を非空で返す（終了コード 1 の）出力は、5 つの値が有効でも失敗にする。
//! 失敗は固定の種類だけを返し、環境の値・`unavailable` の中身は埋め込まない。

use crate::evidence::{EnvSnapshot, LoadAvg, PowerSource};
use crate::jsonread::{self, Value};
use crate::record::UtcTime;
use std::fmt;

/// 断面を作れない理由の種類（値は含めない）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ProbeError {
    /// JSON として読めない。
    Json,
    /// 必須のキーが無い、または null。
    Missing,
    /// 値の型が合わない。
    WrongType,
    /// 値の形が合わない（時刻・電源の綴り・負荷平均の字句）。
    InvalidValue,
    /// `unavailable` が空の配列でない（キーの欠け・配列でない値・非空を含む）。
    Unavailable,
}

impl fmt::Display for ProbeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Json => "probe output is not valid json",
            Self::Missing => "probe output lacks a required key",
            Self::WrongType => "probe output has a value of the wrong type",
            Self::InvalidValue => "probe output has a malformed value",
            Self::Unavailable => "probe reported unavailable values",
        })
    }
}

impl std::error::Error for ProbeError {}

/// 必須のキーの値。無い・null なら [`ProbeError::Missing`]。
fn required<'a>(root: &'a Value, key: &str) -> Result<&'a Value, ProbeError> {
    match root.get(key) {
        None | Some(Value::Null) => Err(ProbeError::Missing),
        Some(v) => Ok(v),
    }
}

fn required_bool(root: &Value, key: &str) -> Result<bool, ProbeError> {
    match required(root, key)? {
        Value::Bool(b) => Ok(*b),
        _ => Err(ProbeError::WrongType),
    }
}

/// 負荷平均: 数 3 つの配列の字句を空白 1 つで連結して [`LoadAvg::parse`] に渡す（`f64` を経由しない）。
fn load_avg(v: &Value) -> Result<LoadAvg, ProbeError> {
    let items = v.as_array().ok_or(ProbeError::WrongType)?;
    if items.len() != 3 {
        return Err(ProbeError::InvalidValue);
    }
    let mut text = String::new();
    for (i, item) in items.iter().enumerate() {
        let Value::Num(lexeme) = item else {
            return Err(ProbeError::WrongType);
        };
        if i > 0 {
            text.push(' ');
        }
        text.push_str(lexeme);
    }
    LoadAvg::parse(&text).map_err(|_| ProbeError::InvalidValue)
}

/// probe の JSON のバイト列から環境の断面を作る。
///
/// `utc`・`power_source`・`low_power_mode`・`thermal_warning`・`loadavg` を読み、5 つとも埋めて返す。
/// `unavailable` は空の配列のときだけ通す。`reference`・`not_probed` は読まない。
pub fn env_snapshot_from_probe(json: &[u8]) -> Result<EnvSnapshot, ProbeError> {
    let root = jsonread::parse(json).map_err(|_| ProbeError::Json)?;
    if !matches!(root, Value::Object(_)) {
        return Err(ProbeError::WrongType);
    }
    match root.get("unavailable").and_then(Value::as_array) {
        Some([]) => {}
        _ => return Err(ProbeError::Unavailable),
    }
    env_snapshot_from_value(&root)
}

/// 読んだ JSON の object から、断面の 5 つの値を作る。記録の `environment` の `before`・`after` にも使える。
///
/// 5 つとも要る。欄の順とほかの欄は見ない。
pub fn env_snapshot_from_value(root: &Value) -> Result<EnvSnapshot, ProbeError> {
    let utc = required(root, "utc")?
        .as_str()
        .ok_or(ProbeError::WrongType)?;
    let power = required(root, "power_source")?
        .as_str()
        .ok_or(ProbeError::WrongType)?;
    let low_power_mode = required_bool(root, "low_power_mode")?;
    let thermal_warning = required_bool(root, "thermal_warning")?;
    let loadavg = load_avg(required(root, "loadavg")?)?;
    Ok(EnvSnapshot {
        utc: Some(UtcTime::parse(utc).map_err(|_| ProbeError::InvalidValue)?),
        power_source: Some(
            PowerSource::ALL
                .into_iter()
                .find(|p| p.name() == power)
                .ok_or(ProbeError::InvalidValue)?,
        ),
        low_power_mode: Some(low_power_mode),
        thermal_warning: Some(thermal_warning),
        loadavg: Some(loadavg),
    })
}
