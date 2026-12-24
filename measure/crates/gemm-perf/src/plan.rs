//! 性能の run の計画。流すプロセスの順を組み、1 行の JSON にして sha256 で固定する。
//!
//! 回数・上限・待ち・下限の run の数は呼び出し側が渡す。周回の数は
//! `VariationRule::Poc9` の run の数の半分。spec TASK-1065 のポインタ。

use fandhe_silicon_core::hash::sha256_bytes;
use fandhe_silicon_core::parity::gemm_inputs::GemmGateRow;
use fandhe_silicon_core::parity::gemm_perf::PerfCounts;
use fandhe_silicon_core::parity::gemm_population::{
    GemmGateArm, GemmGateCell, supplementary_cells,
};
use measure_perf::jsonread::{self, Value};
use measure_perf::variation::VariationRule;

use crate::error::ToolError;
use crate::{hex, row_from_name};

/// 流す腕。この順と逆順で 1 周になる。
pub const ARMS: [GemmGateArm; 4] = [
    GemmGateArm::G1,
    GemmGateArm::G2,
    GemmGateArm::G5,
    GemmGateArm::G7,
];

/// 計画の書式の名前。
const PLAN_SCHEMA: &str = "gemm-perf-plan/1";

const INVALID: ToolError = ToolError::Plan("invalid plan");
/// 行の指定の誤り。
pub(crate) const BAD_ROWS: ToolError = ToolError::Plan("rows must be non-empty and unique");
/// 下限の run の数の範囲の外。
pub(crate) const BAD_MIN_TAKEN_RUNS: ToolError = ToolError::Plan("min taken runs is out of range");
/// 上限と行の不一致。
pub(crate) const BAD_LIMITS: ToolError = ToolError::Plan("limits do not match the rows");

/// 計画の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanKind {
    /// 通しの確かめ。行ごとに各腕 1 回。
    Rehearsal,
    /// 性能の run。
    Perf,
    /// 測り直し。順は [`Self::Perf`] と同じ。
    Remeasure,
}

impl PlanKind {
    /// 綴り。
    pub fn name(self) -> &'static str {
        match self {
            Self::Rehearsal => "rehearsal",
            Self::Perf => "perf",
            Self::Remeasure => "remeasure",
        }
    }

    /// 綴りと完全一致する種類。
    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Rehearsal, Self::Perf, Self::Remeasure]
            .into_iter()
            .find(|k| k.name() == name)
    }
}

/// 計画の中の 1 プロセス。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlannedProcess {
    /// 流す順（0 から）。
    pub index: u32,
    /// 行。
    pub row: GemmGateRow,
    /// 周（1 から）。
    pub lap: u32,
    /// 同じ行の同じ腕の中の通し番号（1 から）。
    pub arm_run: u32,
    /// 流すセル。
    pub cell: GemmGateCell,
}

/// 計画を組む指定。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanSpec {
    /// 種類。
    pub kind: PlanKind,
    /// 1 プロセスの投入の回数。
    pub counts: PerfCounts,
    /// 腕の値に要る採った run の数の下限。
    pub min_taken_runs: u32,
    /// 温度の待ちの秒。
    pub thermal_wait_secs: u64,
    /// 行ごとの時間の上限（秒）。
    pub limits: Vec<(GemmGateRow, u64)>,
    /// 流す行。順は問わない。
    pub rows: Vec<GemmGateRow>,
}

/// 検査を通った計画。[`build_plan`] か [`Plan::parse`] だけが作る。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    spec: PlanSpec,
    processes: Vec<PlannedProcess>,
}

/// 周回の数。
pub fn laps() -> Result<u32, ToolError> {
    let runs = VariationRule::Poc9.setting().runs;
    if !runs.is_multiple_of(2) {
        return Err(ToolError::Plan("the number of runs is odd"));
    }
    u32::try_from(runs / 2).map_err(|_| INVALID)
}

/// 行を `GemmGateRow::ALL` の順に並べる。空と重複は断る。
fn ordered_rows(rows: &[GemmGateRow]) -> Result<Vec<GemmGateRow>, ToolError> {
    let ordered: Vec<GemmGateRow> = GemmGateRow::ALL
        .into_iter()
        .filter(|r| rows.contains(r))
        .collect();
    if rows.is_empty() || ordered.len() != rows.len() {
        return Err(BAD_ROWS);
    }
    Ok(ordered)
}

/// 流すプロセスの順。行は `GemmGateRow::ALL` の順にまとめる。
///
/// `Rehearsal` は行ごとに [`ARMS`] を 1 回。ほかは [`ARMS`] とその逆順を [`laps`] 回。
pub fn process_order(
    kind: PlanKind,
    rows: &[GemmGateRow],
) -> Result<Vec<PlannedProcess>, ToolError> {
    let sequence: Vec<(u32, usize)> = match kind {
        PlanKind::Rehearsal => (0..ARMS.len()).map(|arm| (1, arm)).collect(),
        PlanKind::Perf | PlanKind::Remeasure => (1..=laps()?)
            .flat_map(|lap| {
                (0..ARMS.len())
                    .chain((0..ARMS.len()).rev())
                    .map(move |arm| (lap, arm))
            })
            .collect(),
    };
    let cells = supplementary_cells();
    let mut processes = Vec::new();
    let mut index = 0_u32;
    for row in ordered_rows(rows)? {
        let mut arm_runs = [0_u32; ARMS.len()];
        for &(lap, position) in &sequence {
            let arm = ARMS[position];
            let cell = cells
                .iter()
                .copied()
                .find(|c| c.arm() == arm && c.row() == row)
                .ok_or(ToolError::Plan("a cell is missing"))?;
            arm_runs[position] += 1;
            processes.push(PlannedProcess {
                index,
                row,
                lap,
                arm_run: arm_runs[position],
                cell,
            });
            index += 1;
        }
    }
    Ok(processes)
}

/// 指定を検査して計画を組む。
///
/// `min_taken_runs` は 1 以上 run の数以下、`limits` は `rows` と同じ行の集まりで各 1 秒以上。
/// 組んだ計画の `rows` と `limits` は `GemmGateRow::ALL` の順にそろえる。
pub fn build_plan(spec: PlanSpec) -> Result<Plan, ToolError> {
    let processes = process_order(spec.kind, &spec.rows)?;
    let rows = ordered_rows(&spec.rows)?;
    let runs = VariationRule::Poc9.setting().runs;
    let min = usize::try_from(spec.min_taken_runs).map_err(|_| INVALID)?;
    if min == 0 || min > runs {
        return Err(BAD_MIN_TAKEN_RUNS);
    }
    if spec.limits.len() != rows.len() {
        return Err(BAD_LIMITS);
    }
    // 件数が同じで全部の行が見つかれば、重複も余りも無い。
    let limits = rows
        .iter()
        .map(|&row| {
            spec.limits
                .iter()
                .find(|(r, secs)| *r == row && *secs > 0)
                .copied()
                .ok_or(BAD_LIMITS)
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Plan {
        spec: PlanSpec {
            limits,
            rows,
            ..spec
        },
        processes,
    })
}

impl Plan {
    /// 種類。
    pub fn kind(&self) -> PlanKind {
        self.spec.kind
    }

    /// 1 プロセスの投入の回数。
    pub fn counts(&self) -> PerfCounts {
        self.spec.counts
    }

    /// 腕の値に要る採った run の数の下限。
    pub fn min_taken_runs(&self) -> u32 {
        self.spec.min_taken_runs
    }

    /// 温度の待ちの秒。
    pub fn thermal_wait_secs(&self) -> u64 {
        self.spec.thermal_wait_secs
    }

    /// 行ごとの時間の上限（秒）。
    pub fn limits(&self) -> &[(GemmGateRow, u64)] {
        &self.spec.limits
    }

    /// 流す行。
    pub fn rows(&self) -> &[GemmGateRow] {
        &self.spec.rows
    }

    /// 流す順のプロセス。
    pub fn processes(&self) -> &[PlannedProcess] {
        &self.processes
    }

    /// 改行と空白のない 1 行の JSON。キーの順は固定。
    ///
    /// 埋め込む文字列は固定の語と識別名だけなので、エスケープはしない。
    pub fn to_json(&self) -> String {
        let counts = self.spec.counts;
        let limits: Vec<String> = self
            .spec
            .limits
            .iter()
            .map(|(row, secs)| format!(r#"{{"row":"{}","secs":{secs}}}"#, row.name()))
            .collect();
        let rows: Vec<String> = self
            .spec
            .rows
            .iter()
            .map(|row| format!(r#""{}""#, row.name()))
            .collect();
        let processes: Vec<String> = self
            .processes
            .iter()
            .map(|p| {
                format!(
                    r#"{{"index":{},"row":"{}","lap":{},"arm_run":{},"cell":"{}"}}"#,
                    p.index,
                    p.row.name(),
                    p.lap,
                    p.arm_run,
                    p.cell.id()
                )
            })
            .collect();
        format!(
            concat!(
                r#"{{"schema":"{}","kind":"{}","#,
                r#""counts":{{"cold":{},"warmup":{},"measured":{}}},"#,
                r#""min_taken_runs":{},"thermal_wait_secs":{},"#,
                r#""limits":[{}],"rows":[{}],"processes":[{}]}}"#,
            ),
            PLAN_SCHEMA,
            self.spec.kind.name(),
            counts.cold(),
            counts.warmup(),
            counts.measured(),
            self.spec.min_taken_runs,
            self.spec.thermal_wait_secs,
            limits.join(","),
            rows.join(","),
            processes.join(","),
        )
    }

    /// 計画を読む。末尾の改行は 1 つまで。
    ///
    /// 読んだ指定から組み直した [`Self::to_json`] とバイト一致しなければ `Plan`。
    pub fn parse(bytes: &[u8]) -> Result<Self, ToolError> {
        let body = bytes.strip_suffix(b"\n").unwrap_or(bytes);
        let value = jsonread::parse(body).map_err(|_| INVALID)?;
        let plan = build_plan(read_spec(&value).ok_or(INVALID)?)?;
        if plan.to_json().as_bytes() != body {
            return Err(ToolError::Plan("the plan does not match its own inputs"));
        }
        Ok(plan)
    }

    /// [`Self::to_json`] のバイト列の sha256（64 桁の小文字の 16 進）。
    pub fn sha256_hex(&self) -> String {
        hex(&sha256_bytes(self.to_json().as_bytes()))
    }
}

/// `processes` を除く欄を読む。書式の残りの違いは呼び出し側のバイト一致で落ちる。
fn read_spec(value: &Value) -> Option<PlanSpec> {
    let counts = value.get("counts")?;
    let count = |key: &str| usize::try_from(counts.get(key)?.as_u64()?).ok();
    let limits = value
        .get("limits")?
        .as_array()?
        .iter()
        .map(|l| {
            let row = row_from_name(l.get("row")?.as_str()?)?;
            Some((row, l.get("secs")?.as_u64()?))
        })
        .collect::<Option<Vec<_>>>()?;
    let rows = value
        .get("rows")?
        .as_array()?
        .iter()
        .map(|r| row_from_name(r.as_str()?))
        .collect::<Option<Vec<_>>>()?;
    Some(PlanSpec {
        kind: PlanKind::from_name(value.get("kind")?.as_str()?)?,
        counts: PerfCounts::new(count("cold")?, count("warmup")?, count("measured")?)?,
        min_taken_runs: u32::try_from(value.get("min_taken_runs")?.as_u64()?).ok()?,
        thermal_wait_secs: value.get("thermal_wait_secs")?.as_u64()?,
        limits,
        rows,
    })
}
