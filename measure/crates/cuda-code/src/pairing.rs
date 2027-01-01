//! 機械語の記録を、run の記録と結び付けてよいか（[`match_run`]）、別の機械語の記録と比べてよいか
//! （[`match_records`]）を照らす。副命令 `match-run`・`match-records` が呼ぶ。
//!
//! 照らすのは並べてよいかだけで、件数の増減は見ない。違えば、違った条件の名前を返す。

use measure_perf::jsonread::{self, Value};
use measure_perf::runs::{AcrossError, run_input};

use crate::error::ToolError;
use crate::record::Record;

const RUN: ToolError = ToolError::Record("a run record is invalid");

/// `run`（run の記録のファイルの中身）を、`record` と結び付けてよいかを照らす。
///
/// 測った run の記録だけを受ける。次の全部を満たすときに成功する。背後実装が `cuda`。
/// `evidence.artifact_sha256` の `cubin` が記録の cubin の SHA-256 と同じで、`ptx` が無い。
/// `evidence.kernel_sha256` が表で、値が全部ソースの SHA-256 の中にある（空の表はよい）。
pub fn match_run(record: &Record, run: &[u8]) -> Result<(), ToolError> {
    let root = jsonread::parse(run).map_err(|_| RUN)?;
    run_input(&root).map_err(|e| match e {
        AcrossError::NotMeasured => ToolError::Record("a run record was not measured"),
        _ => RUN,
    })?;
    let evidence = root.get("evidence").ok_or(RUN)?;
    if evidence.get("adapter_backend").and_then(Value::as_str) != Some("cuda") {
        return Err(ToolError::Differs("adapter_backend"));
    }
    let artifact = evidence.get("artifact_sha256");
    let cubin = artifact
        .and_then(|a| a.get("cubin"))
        .and_then(Value::as_str);
    if cubin != Some(record.cubin_sha256.as_str()) {
        return Err(ToolError::Differs("cubin"));
    }
    if artifact.and_then(|a| a.get("ptx")).is_some() {
        return Err(ToolError::Differs("ptx"));
    }
    let Some(Value::Object(kernels)) = evidence.get("kernel_sha256") else {
        return Err(ToolError::Differs("kernel_sha256"));
    };
    let is_source = |value: &Value| {
        record
            .source_sha256
            .values()
            .any(|hash| value.as_str() == Some(hash.as_str()))
    };
    if !kernels.iter().all(|(_, value)| is_source(value)) {
        return Err(ToolError::Differs("kernel_sha256"));
    }
    Ok(())
}

/// 2 つの記録の件数を並べてよいかを照らす。
///
/// 対象の `sm_XX`、通した道具の並びとそれぞれの版、`nvdisasm` の版と選択肢、入口の名前の組が
/// 同じであることを求める。指定（`options`）と cubin の SHA-256 は問わない。
pub fn match_records(before: &Record, after: &Record) -> Result<(), ToolError> {
    let steps = |r: &Record| -> Vec<_> {
        r.compile_steps
            .iter()
            .map(|s| (s.tool, s.version.clone()))
            .collect()
    };
    let entries =
        |r: &Record| -> Vec<String> { r.entries.iter().map(|f| f.name.clone()).collect() };
    let conditions = [
        ("target", before.target == after.target),
        ("compile_steps", steps(before) == steps(after)),
        (
            "nvdisasm_version",
            before.nvdisasm_version == after.nvdisasm_version,
        ),
        ("nvdisasm_options", before.annotations == after.annotations),
        ("entries", entries(before) == entries(after)),
    ];
    match conditions.iter().find(|(_, same)| !same) {
        Some((name, _)) => Err(ToolError::Differs(name)),
        None => Ok(()),
    }
}
