//! 門の run の標準出力を集めたファイルを読み、流す行の全部のセルがそろって合うことを照らす。
//! spec TASK-1065 のポインタ。読む行の書式と断る条件は `docs/gemm-perf.md`。
//!
//! 入力は信頼しない。読む行の欠け・重複・綴りの誤り・余りは [`ToolError::Gate`] にする。

use fandhe_silicon_core::parity::gemm_inputs::GemmGateRow;
use fandhe_silicon_core::parity::gemm_population::{
    GemmGateArm, GemmGateCell, supplementary_cells,
};

use crate::args::number;
use crate::error::ToolError;
use crate::parse_digest;
use crate::plan::ARMS;

const RESULT_MARK: &[u8] = b"cell=";
const SOURCE_PREFIX: &[u8] = b"source_sha256=";
const METALLIB_PREFIX: &[u8] = b"metallib_sha256=";

const BAD_LINE: ToolError = ToolError::Gate("a result line is malformed");
const BAD_DIGEST: ToolError = ToolError::Gate("a kernel digest line is missing or malformed");
const DUPLICATE: ToolError = ToolError::Gate("a cell appears more than once");
const NOT_PASSED: ToolError = ToolError::Gate("a required cell is missing or did not match");
const WRONG_KERNEL: ToolError = ToolError::Gate("a kernel digest does not match");

/// 1 セルの門の結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GateEntry {
    /// セル。
    pub cell: GemmGateCell,
    /// カーネル（`g7` は metallib）の sha256。
    pub kernel_sha256: [u8; 32],
    /// 出力の sha256。
    pub output_sha256: [u8; 32],
    /// 外れと非有限が 0 件で、検証レイヤーが有効だったか。
    pub matched: bool,
}

/// 腕に渡すカーネルのソースの sha256。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KernelDigests {
    /// `g1`・`g2` のソース。
    pub wgsl: [u8; 32],
    /// `g5` のソース。
    pub msl: [u8; 32],
}

/// 照らしを通ったセルの表。[`require_all`] だけが作る。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateTable {
    entries: Vec<GateEntry>,
}

impl GateTable {
    /// セルの門の結果。照らした行に無いセルは `None`。
    pub fn get(&self, cell: GemmGateCell) -> Option<&GateEntry> {
        self.entries.iter().find(|e| e.cell == cell)
    }
}

/// カーネルの行を待っている結果の行。
struct Pending {
    cell: GemmGateCell,
    output_sha256: [u8; 32],
    matched: bool,
}

/// 結果の行を、書式の順のキーで読む。`text` は `cell=` から行末まで。
fn result_line(text: &str) -> Result<Pending, ToolError> {
    let mut tokens = text.split(' ');
    let mut field = |key: &str| {
        tokens
            .next()
            .and_then(|t| t.strip_prefix(key))
            .and_then(|t| t.strip_prefix('='))
            .ok_or(BAD_LINE)
    };
    let count = |value: &str| number::<u64>(value).map_err(|_| BAD_LINE);
    let cell = GemmGateCell::from_id(field("cell")?).ok_or(BAD_LINE)?;
    // 比べた件数は出力の全要素（行数と列数の積）。一部だけを比べた行は受けない。
    let elements = cell.row().m().checked_mul(cell.row().n()).ok_or(BAD_LINE)?;
    let compared = count(field("compared")?)?;
    if usize::try_from(compared).ok() != Some(elements) {
        return Err(BAD_LINE);
    }
    let exceeded = count(field("exceeded")?)?;
    let non_finite = count(field("non_finite")?)?;
    count(field("bit_mismatches")?)?;
    let max_abs_diff = field("max_abs_diff")?;
    let value: f64 = max_abs_diff.parse().map_err(|_| BAD_LINE)?;
    // 書き直して同じ字句になる値だけを受ける。
    if !value.is_finite() || value.is_sign_negative() || format!("{value:e}") != max_abs_diff {
        return Err(BAD_LINE);
    }
    let output_sha256 = parse_digest(field("sha256")?).ok_or(BAD_LINE)?;
    let validation = match field("validation")? {
        "on" => true,
        "off" => false,
        _ => return Err(BAD_LINE),
    };
    if tokens.next().is_some() {
        return Err(BAD_LINE);
    }
    Ok(Pending {
        cell,
        output_sha256,
        matched: exceeded == 0 && non_finite == 0 && validation,
    })
}

/// `line` がカーネルの行なら、`arm` の種類であることを確かめて sha256 を返す。ほかの行は `None`。
fn digest_line(line: &[u8], arm: GemmGateArm) -> Result<Option<[u8; 32]>, ToolError> {
    let (value, is_metallib) = if let Some(value) = line.strip_prefix(SOURCE_PREFIX) {
        (value, false)
    } else if let Some(value) = line.strip_prefix(METALLIB_PREFIX) {
        (value, true)
    } else {
        return Ok(None);
    };
    if is_metallib != (arm == GemmGateArm::G7) {
        return Err(BAD_DIGEST);
    }
    std::str::from_utf8(value)
        .ok()
        .and_then(parse_digest)
        .map(Some)
        .ok_or(BAD_DIGEST)
}

/// 門の run の標準出力を読み、流すセル（`g1`・`g2`・`g5`・`g7` の `f16acc`）の結果を出た順に返す。
///
/// 読むのは `cell=` を含む行と、その後の最初のカーネルの行だけ。ほかのセルの行は書式を見て飛ばす。
pub fn parse(bytes: &[u8]) -> Result<Vec<GateEntry>, ToolError> {
    let mut entries: Vec<GateEntry> = Vec::new();
    let mut pending: Option<Pending> = None;
    for line in bytes.split(|&b| b == b'\n') {
        let mut marks = line
            .windows(RESULT_MARK.len())
            .enumerate()
            .filter(|(_, w)| *w == RESULT_MARK)
            .map(|(at, _)| at);
        let Some(at) = marks.next() else {
            if let Some(waiting) = &pending
                && let Some(kernel_sha256) = digest_line(line, waiting.cell.arm())?
            {
                entries.push(GateEntry {
                    cell: waiting.cell,
                    kernel_sha256,
                    output_sha256: waiting.output_sha256,
                    matched: waiting.matched,
                });
                pending = None;
            }
            continue;
        };
        if marks.next().is_some() {
            return Err(BAD_LINE);
        }
        if pending.is_some() {
            return Err(BAD_DIGEST);
        }
        let text = std::str::from_utf8(&line[at..]).map_err(|_| BAD_LINE)?;
        let result = result_line(text)?;
        if !result.cell.is_supplementary() {
            continue;
        }
        if entries.iter().any(|e| e.cell == result.cell) {
            return Err(DUPLICATE);
        }
        pending = Some(result);
    }
    if pending.is_some() {
        return Err(BAD_DIGEST);
    }
    Ok(entries)
}

/// `rows` の全部の行の [`ARMS`] のセルが、1 件ずつあって合うことを照らす。
///
/// `g1`・`g2` の sha256 は `digests.wgsl`、`g5` は `digests.msl` と同じで、`g7` は行の間で
/// 1 つの値であること。`rows` が空なら断る。
pub fn require_all(
    entries: &[GateEntry],
    rows: &[GemmGateRow],
    digests: &KernelDigests,
) -> Result<GateTable, ToolError> {
    if rows.is_empty() {
        return Err(NOT_PASSED);
    }
    let cells = supplementary_cells();
    let mut table = Vec::new();
    let mut metallib: Option<[u8; 32]> = None;
    for &row in rows {
        for arm in ARMS {
            let cell = cells
                .iter()
                .copied()
                .find(|c| c.arm() == arm && c.row() == row)
                .ok_or(NOT_PASSED)?;
            let mut found = entries.iter().filter(|e| e.cell == cell);
            let (Some(&entry), None) = (found.next(), found.next()) else {
                return Err(NOT_PASSED);
            };
            if !entry.matched {
                return Err(NOT_PASSED);
            }
            let wanted = match arm {
                GemmGateArm::G1 | GemmGateArm::G2 => digests.wgsl,
                GemmGateArm::G5 => digests.msl,
                _ => *metallib.get_or_insert(entry.kernel_sha256),
            };
            if entry.kernel_sha256 != wanted {
                return Err(WRONG_KERNEL);
            }
            table.push(entry);
        }
    }
    Ok(GateTable { entries: table })
}
