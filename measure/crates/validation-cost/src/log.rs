//! 試験の標準出力から測定の行を取り出し、流した組と条件がそろっているかを確かめる。spec TASK-1571 のポインタ。

use std::path::Path;

use measure_perf::jsonread;

use crate::error::ToolError;
use crate::line::{self, Arm, Kernel, Line};
use crate::read_bounded;

/// 測定の行の印。試験の名前の行に続くことがあるので、行の中の位置を問わない。
const MARK: &[u8] = b"validation-cost: ";
/// 腕の並びと逆の並びを続けて流す周回の数。
const LAPS: u64 = 3;
/// 1 つのカーネルの、腕ごとの run の数。番号は 1 から。
pub(crate) const RUNS: u64 = 2 * LAPS;

const INCOMPLETE: ToolError =
    ToolError::Log("the runs of a kernel are not the complete planned order");
const OVERLAP: ToolError = ToolError::Log("the runs are not in time order");

/// 1 つのカーネルで流す組の順。
fn plan() -> Vec<(Arm, u64)> {
    (0..LAPS)
        .flat_map(|lap| {
            let forward = Arm::ALL.map(|arm| (arm, 2 * lap + 1));
            let back = Arm::ALL.map(|arm| (arm, 2 * lap + 2));
            forward.into_iter().chain(back.into_iter().rev())
        })
        .collect()
}

/// 全部の行で同じでなければならない条件。
fn check_shared(first: &Line, line: &Line) -> Result<(), ToolError> {
    let same = [
        (first.device_name == line.device_name, "device_name"),
        (first.os_version == line.os_version, "os_version"),
        (first.xcode_version == line.xcode_version, "xcode_version"),
        (first.repo_commit == line.repo_commit, "repo_commit"),
        (
            first.program_sha256 == line.program_sha256,
            "program_sha256",
        ),
        (first.counts == line.counts, "counts"),
    ];
    differs(&same)
}

/// 1 つのカーネルの行の間で同じでなければならない条件。
fn check_kernel(first: &Line, line: &Line) -> Result<(), ToolError> {
    let same = [
        (
            first.launch_unix_ns == line.launch_unix_ns,
            "launch_unix_ns",
        ),
        (first.kernel_sha256 == line.kernel_sha256, "kernel_sha256"),
        (first.input_sha256 == line.input_sha256, "input_sha256"),
        (first.output_sha256 == line.output_sha256, "output_sha256"),
    ];
    differs(&same)
}

fn differs(same: &[(bool, &'static str)]) -> Result<(), ToolError> {
    match same.iter().find(|(same, _)| !same) {
        Some((_, condition)) => Err(ToolError::Differs(condition)),
        None => Ok(()),
    }
}

/// 試験の標準出力の測定の行を読み、出てきた順に返す。
///
/// カーネルごとに、決まった順の組がちょうど 1 回ずつ続いていること、比べる条件が同じこと、時刻が重ならない
/// ことを確かめる。片方のカーネルだけの出力も受ける。
pub fn parse(bytes: &[u8]) -> Result<Vec<Line>, ToolError> {
    let lines = bytes
        .split(|b| *b == b'\n')
        .filter_map(|text| {
            let at = text.windows(MARK.len()).position(|part| part == MARK)?;
            Some(line::parse(&text[at + MARK.len()..]))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let first = lines.first().ok_or(ToolError::Log("no result line"))?;
    for line in &lines {
        check_shared(first, line)?;
    }
    if lines.windows(2).any(|pair| pair[0].ended > pair[1].started) {
        return Err(OVERLAP);
    }
    let plan = plan();
    let mut seen: Vec<Kernel> = Vec::new();
    for runs in lines.chunks(plan.len()) {
        let kernel = runs[0].kernel;
        let order = runs.iter().map(|line| (line.arm, line.run));
        if seen.contains(&kernel)
            || runs.iter().any(|line| line.kernel != kernel)
            || !order.eq(plan.iter().copied())
        {
            return Err(INCOMPLETE);
        }
        for line in runs {
            check_kernel(&runs[0], line)?;
        }
        seen.push(kernel);
    }
    Ok(lines)
}

/// ファイルを読んで [`parse`] に渡す。
pub fn read(path: &Path) -> Result<Vec<Line>, ToolError> {
    let bytes = read_bounded(path, jsonread::MAX_BYTES)
        .map_err(|_| ToolError::Io("cannot read the log"))?;
    parse(&bytes)
}
