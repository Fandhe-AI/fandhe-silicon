//! 1 セルの枠（core の `gemm_perf`）が書く 1 行の JSON を厳格に読む。spec TASK-1065 のポインタ。
//!
//! 入力は信頼しない。キーの集まり・順・型が違えば [`ToolError::Record`] にする。

use fandhe_silicon_core::parity::gemm_perf::{PERF_CELL_SCHEMA, PerfCounts, PerfSubmission};
use fandhe_silicon_core::parity::gemm_population::GemmGateCell;
use measure_perf::jsonread::{self, Value};

use crate::error::ToolError;
use crate::parse_digest;

/// 結果の 1 行のキー。この順。
const KEYS: [&str; 16] = [
    "schema",
    "cell",
    "build",
    "counts",
    "submissions",
    "readback_ns",
    "compared",
    "exceeded",
    "non_finite",
    "bit_mismatches",
    "output_sha256",
    "reference_sha256",
    "input_a_sha256",
    "input_b_sha256",
    "kernel_sha256",
    "device_name",
];
const COUNT_KEYS: [&str; 3] = ["cold", "warmup", "measured"];
/// device の名前の長さの上限（バイト）。枠と同じ。
const MAX_DEVICE_NAME_LEN: usize = 128;

const INVALID: ToolError = ToolError::Record("the cell result line is invalid");

/// 1 セルの結果の 1 行。`schema` と `build` は固定の値なので持たない。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawCell {
    /// 流したセル。
    pub cell: GemmGateCell,
    /// 投入の回数。
    pub counts: PerfCounts,
    /// cold・warmup・計測の順の投入の時間。
    pub submissions: Vec<PerfSubmission>,
    /// 読み戻しの時間（ns）。
    pub readback_ns: u64,
    /// 比べた要素の数。
    pub compared: u64,
    /// 許容差を外れた要素の数。
    pub exceeded: u64,
    /// 非有限の要素の数。
    pub non_finite: u64,
    /// 参照とビット列が違う要素の数。
    pub bit_mismatches: u64,
    /// 出力の sha256。
    pub output_sha256: [u8; 32],
    /// 参照のファイルの sha256。
    pub reference_sha256: [u8; 32],
    /// 入力 A の sha256。
    pub input_a_sha256: [u8; 32],
    /// 入力 B の sha256。
    pub input_b_sha256: [u8; 32],
    /// カーネルの sha256。
    pub kernel_sha256: [u8; 32],
    /// device の名前。
    pub device_name: String,
}

/// `value` が `keys` とちょうど同じ順のキーを持つ object なら、値を順に返す。
pub(crate) fn fields<'a, const N: usize>(
    value: &'a Value,
    keys: &[&str; N],
) -> Option<[&'a Value; N]> {
    let Value::Object(entries) = value else {
        return None;
    };
    if !entries
        .iter()
        .map(|(k, _)| k.as_str())
        .eq(keys.iter().copied())
    {
        return None;
    }
    let values: Vec<&Value> = entries.iter().map(|(_, v)| v).collect();
    values.try_into().ok()
}

fn digest(value: &Value) -> Option<[u8; 32]> {
    parse_digest(value.as_str()?)
}

fn submission(value: &Value) -> Option<PerfSubmission> {
    let [submit, encode, gpu] = value.as_array()? else {
        return None;
    };
    Some(PerfSubmission {
        submit_complete_ns: submit.as_u64()?,
        encode_ns: encode.as_u64()?,
        gpu_ns: match gpu {
            Value::Null => None,
            number => Some(number.as_u64()?),
        },
    })
}

fn counts(value: &Value) -> Option<PerfCounts> {
    let [cold, warmup, measured] = fields(value, &COUNT_KEYS)?;
    let count = |v: &Value| usize::try_from(v.as_u64()?).ok();
    PerfCounts::new(count(cold)?, count(warmup)?, count(measured)?)
}

fn device_name(value: &Value) -> Option<String> {
    let name = value.as_str()?;
    let printable = name
        .bytes()
        .all(|b| (b == b' ' || b.is_ascii_graphic()) && b != b'"' && b != b'\\');
    (!name.is_empty() && name.len() <= MAX_DEVICE_NAME_LEN && printable).then(|| name.to_owned())
}

fn read_cell(root: &Value) -> Option<RawCell> {
    let [
        schema,
        cell,
        build,
        count_object,
        submissions,
        readback_ns,
        compared,
        exceeded,
        non_finite,
        bit_mismatches,
        output_sha256,
        reference_sha256,
        input_a_sha256,
        input_b_sha256,
        kernel_sha256,
        name,
    ] = fields(root, &KEYS)?;
    if schema.as_str()? != PERF_CELL_SCHEMA || build.as_str()? != "release" {
        return None;
    }
    let cell = GemmGateCell::from_id(cell.as_str()?).filter(|c| c.is_supplementary())?;
    let counts = counts(count_object)?;
    // 比べた件数は出力の全要素（行数と列数の積）。
    let elements = u64::try_from(cell.row().m().checked_mul(cell.row().n())?).ok()?;
    if compared.as_u64()? != elements {
        return None;
    }
    let submissions = submissions
        .as_array()?
        .iter()
        .map(submission)
        .collect::<Option<Vec<_>>>()?;
    let with_gpu = submissions.iter().filter(|s| s.gpu_ns.is_some()).count();
    if submissions.len() != counts.total() || (with_gpu != 0 && with_gpu != submissions.len()) {
        return None;
    }
    Some(RawCell {
        cell,
        counts,
        submissions,
        readback_ns: readback_ns.as_u64()?,
        compared: compared.as_u64()?,
        exceeded: exceeded.as_u64()?,
        non_finite: non_finite.as_u64()?,
        bit_mismatches: bit_mismatches.as_u64()?,
        output_sha256: digest(output_sha256)?,
        reference_sha256: digest(reference_sha256)?,
        input_a_sha256: digest(input_a_sha256)?,
        input_b_sha256: digest(input_b_sha256)?,
        kernel_sha256: digest(kernel_sha256)?,
        device_name: device_name(name)?,
    })
}

/// 1 行の JSON を読む。
///
/// キーの集まりと順、書式の名前、`release` のビルド、流すセル、`compared` が行数と列数の積と
/// 同じこと、投入の数が回数の合計と同じこと、`gpu_ns` が全部 `null` か全部整数であることを確かめる。
pub fn parse(bytes: &[u8]) -> Result<RawCell, ToolError> {
    let root = jsonread::parse(bytes).map_err(|_| INVALID)?;
    read_cell(&root).ok_or(INVALID)
}
