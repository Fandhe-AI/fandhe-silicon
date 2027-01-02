//! 行列積の性能の run の 1 セルを流す共通の枠（spec TASK-1065）。
//!
//! 腕の試験から呼ばれ、セルの選択と実行条件の検査・参照のファイルの照らし・腕の呼び出し（1 回）・
//! 出力と参照の比べ・1 行の JSON の書き出しを持つ。device には触れず、時計も持たない
//! （時間は腕が ns の整数で返す）。
//!
//! - 1 プロセスで流すセルは [`PERF_CELL_ENV`] で 1 つだけ選ぶ。
//! - 環境変数の値は信頼しない入力として扱い、エラー・表示には出さない。
//! - 検査の順と環境変数の表は `docs/gemm-perf.md`。

use std::ffi::OsString;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use super::cpu_reference::ReferenceError;
use super::gemm_gate::{DEBUG_LAYER_ENV, GateInputs, GateSelection, SHADER_VALIDATION_ENV};
use super::gemm_inputs::{GemmGateRow, generate_f32};
use super::gemm_population::GemmGateCell;
use super::tolerance::{CompareError, Comparison, T1, compare_f32};
use crate::hash::sha256_bytes;

/// 性能の run で流す 1 セルの識別名。
pub const PERF_CELL_ENV: &str = "FANDHE_SILICON_GEMM_PERF_CELL";
/// 投入の回数。`<cold>,<warmup>,<measured>` の 10 進 3 つ。
pub const PERF_COUNTS_ENV: &str = "FANDHE_SILICON_GEMM_PERF_COUNTS";
/// 参照のファイルの絶対パス。
pub const PERF_REFERENCE_ENV: &str = "FANDHE_SILICON_GEMM_PERF_REFERENCE";
/// 参照のファイルの sha256（64 桁の小文字の 16 進）。
pub const PERF_REFERENCE_SHA256_ENV: &str = "FANDHE_SILICON_GEMM_PERF_REFERENCE_SHA256";
/// 結果を書く新しいファイルの絶対パス。
pub const PERF_OUTPUT_ENV: &str = "FANDHE_SILICON_GEMM_PERF_OUTPUT";
/// 1 プロセスの投入の合計の上限。
pub const MAX_PERF_SUBMISSIONS: usize = 4096;
/// 結果の 1 行の書式の名前。
pub const PERF_CELL_SCHEMA: &str = "gemm-perf-cell/1";

/// 回数の 1 欄の桁数の上限。
const MAX_COUNT_DIGITS: usize = 4;
/// device の名前の長さの上限（バイト）。
const MAX_DEVICE_NAME_LEN: usize = 128;

/// 同じプロセスで選択つきの入口が走ったか。
static RAN_IN_PROCESS: AtomicBool = AtomicBool::new(false);

/// 呼び出し側の試験のビルドの種類。枠は自分では判定しない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PerfBuild {
    /// release のビルド。
    Release,
    /// debug のビルド。枠は断る。
    Debug,
}

/// 1 プロセスの投入の回数。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PerfCounts {
    cold: usize,
    warmup: usize,
    measured: usize,
}

impl PerfCounts {
    /// `measured` が 0、合計が [`MAX_PERF_SUBMISSIONS`] を超える、または桁あふれなら `None`。
    pub fn new(cold: usize, warmup: usize, measured: usize) -> Option<Self> {
        let total = cold.checked_add(warmup)?.checked_add(measured)?;
        (measured > 0 && total <= MAX_PERF_SUBMISSIONS).then_some(Self {
            cold,
            warmup,
            measured,
        })
    }

    /// `<cold>,<warmup>,<measured>` を読む。
    ///
    /// 各欄は ASCII の数字 1〜4 桁。空白・符号・先頭の 0（`"0"` だけは可）は `None`。
    /// 値の条件は [`Self::new`] と同じ。
    pub fn parse(text: &str) -> Option<Self> {
        fn field(part: &str) -> Option<usize> {
            let digits = (1..=MAX_COUNT_DIGITS).contains(&part.len())
                && part.bytes().all(|b| b.is_ascii_digit());
            if !digits || (part.len() > 1 && part.starts_with('0')) {
                return None;
            }
            part.parse().ok()
        }
        let mut parts = text.split(',');
        let cold = field(parts.next()?)?;
        let warmup = field(parts.next()?)?;
        let measured = field(parts.next()?)?;
        if parts.next().is_some() {
            return None;
        }
        Self::new(cold, warmup, measured)
    }

    /// cold の回数。
    pub fn cold(self) -> usize {
        self.cold
    }

    /// warmup の回数。
    pub fn warmup(self) -> usize {
        self.warmup
    }

    /// 計測の回数。
    pub fn measured(self) -> usize {
        self.measured
    }

    /// 投入の合計。
    pub fn total(self) -> usize {
        // `new` が桁あふれと上限を検査した値だけを持つ。
        self.cold + self.warmup + self.measured
    }
}

/// 1 回の投入の時間（ns）。区間の取り方は腕が持つ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PerfSubmission {
    /// 投入から完了まで。
    pub submit_complete_ns: u64,
    /// コマンドの組み立て。
    pub encode_ns: u64,
    /// GPU の上の時間。測らない腕は `None`。
    pub gpu_ns: Option<u64>,
}

/// 腕が返す 1 プロセス分の結果。
#[derive(Debug, Clone, PartialEq)]
pub struct PerfSeries {
    /// cold・warmup・計測の順の投入。
    pub submissions: Vec<PerfSubmission>,
    /// 読み戻しの時間（ns）。
    pub readback_ns: u64,
    /// 最後の投入の出力（行優先の M×N）。
    pub output: Vec<f32>,
    /// 腕が使ったカーネルの sha256。
    pub kernel_sha256: [u8; 32],
    /// device の名前。1〜128 バイトの ASCII の印字文字で、`"` と `\` を含まない。
    pub device_name: String,
}

/// 参照のファイルを読めなかった理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ReferenceReadError {
    /// 通常のファイルでない、開けない、読めない、または領域を確保できない。
    Unreadable,
    /// 長さが M×N×4 バイトと違う。
    Length,
    /// sha256 が違う。
    Digest,
}

impl fmt::Display for ReferenceReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unreadable => "the reference file cannot be read",
            Self::Length => "the reference file has the wrong length",
            Self::Digest => "the reference file digest does not match",
        })
    }
}

impl std::error::Error for ReferenceReadError {}

/// 枠が失敗した理由。`E` は腕のエラー。値・パス・環境変数の中身は持たない。
#[derive(Debug)]
pub enum PerfCellError<E> {
    /// 環境変数でセルが選ばれていない。
    NotSelected,
    /// セルの識別名が不正。
    InvalidSelection,
    /// このプロセスでは既に 1 回呼ばれた。
    AlreadyRanInProcess,
    /// この枠で流すセルでない。
    UnsupportedCell,
    /// debug のビルド。
    DebugBuild,
    /// 検証レイヤーの環境変数が未設定でも `"0"` でもない。
    ValidationLayerEnabled,
    /// 投入の回数が不正。
    InvalidCounts,
    /// 参照か結果のパスが絶対パスでない。
    InvalidPath,
    /// 結果のパスに何かが在る。
    OutputExists,
    /// 参照のファイルを読めない。
    ReferenceUnreadable,
    /// 参照のファイルの長さが違う。
    ReferenceLength,
    /// 参照の sha256 が違う、または指定の綴りが不正。
    ReferenceDigest,
    /// 入力の生成や作業の領域の確保に失敗した。
    Reference(ReferenceError),
    /// 腕が失敗した。
    Arm(E),
    /// 投入の数が指定の合計と違う。
    SubmissionCount,
    /// `gpu_ns` の有無が投入の間で混ざっている。
    GpuTimeMixed,
    /// 出力の要素数が M×N と違う。
    OutputLength,
    /// device の名前が条件に合わない。
    DeviceName,
    /// 列の比べができなかった。
    Compare(CompareError),
    /// 結果を書けなかった。途中まで書いたファイルが残りうる。
    WriteFailed,
}

impl<E> From<ReferenceReadError> for PerfCellError<E> {
    fn from(error: ReferenceReadError) -> Self {
        match error {
            ReferenceReadError::Unreadable => Self::ReferenceUnreadable,
            ReferenceReadError::Length => Self::ReferenceLength,
            ReferenceReadError::Digest => Self::ReferenceDigest,
        }
    }
}

impl<E: fmt::Display> fmt::Display for PerfCellError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotSelected => write!(f, "no performance cell is selected"),
            Self::InvalidSelection => write!(f, "the selected performance cell is invalid"),
            Self::AlreadyRanInProcess => {
                write!(f, "a performance cell already ran in this process")
            }
            Self::UnsupportedCell => write!(f, "the selected cell is not supported"),
            Self::DebugBuild => write!(f, "performance cells need a release build"),
            Self::ValidationLayerEnabled => write!(f, "the validation layer must be off"),
            Self::InvalidCounts => write!(f, "the submission counts are invalid"),
            Self::InvalidPath => write!(f, "a path is not absolute"),
            Self::OutputExists => write!(f, "the output path already exists"),
            Self::ReferenceUnreadable => ReferenceReadError::Unreadable.fmt(f),
            Self::ReferenceLength => ReferenceReadError::Length.fmt(f),
            Self::ReferenceDigest => ReferenceReadError::Digest.fmt(f),
            Self::Reference(e) => write!(f, "reference failed: {e}"),
            Self::Arm(e) => write!(f, "arm failed: {e}"),
            Self::SubmissionCount => write!(f, "the number of submissions is wrong"),
            Self::GpuTimeMixed => write!(f, "gpu times are only partly present"),
            Self::OutputLength => write!(f, "the output has the wrong length"),
            Self::DeviceName => write!(f, "the device name is invalid"),
            Self::Compare(e) => write!(f, "comparison failed: {e}"),
            Self::WriteFailed => write!(f, "failed to write the result"),
        }
    }
}

impl<E: fmt::Debug + fmt::Display> std::error::Error for PerfCellError<E> {}

/// 1 セルの結果。[`run_perf_selected_from_lookup`] が書き出しに成功したときだけ返る。
#[derive(Debug, Clone, PartialEq)]
pub struct PerfCellReport {
    cell: GemmGateCell,
    counts: PerfCounts,
    submissions: Vec<PerfSubmission>,
    readback_ns: u64,
    comparison: Comparison,
    bit_mismatches: usize,
    output_sha256: [u8; 32],
    reference_sha256: [u8; 32],
    input_sha256: [[u8; 32]; 2],
    kernel_sha256: [u8; 32],
    device_name: String,
}

impl PerfCellReport {
    /// 流したセル。
    pub fn cell(&self) -> GemmGateCell {
        self.cell
    }

    /// 投入の回数。
    pub fn counts(&self) -> PerfCounts {
        self.counts
    }

    /// cold・warmup・計測の順の投入の時間。
    pub fn submissions(&self) -> &[PerfSubmission] {
        &self.submissions
    }

    /// 読み戻しの時間（ns）。
    pub fn readback_ns(&self) -> u64 {
        self.readback_ns
    }

    /// `T1` での比べの集計。外れがあっても結果は返る。
    pub fn comparison(&self) -> &Comparison {
        &self.comparison
    }

    /// 参照とビット列が違う要素の数。
    pub fn bit_mismatches(&self) -> usize {
        self.bit_mismatches
    }

    /// 出力（リトルエンディアンの f32 の列）の sha256。
    pub fn output_sha256(&self) -> [u8; 32] {
        self.output_sha256
    }

    /// 参照のファイルの sha256。
    pub fn reference_sha256(&self) -> [u8; 32] {
        self.reference_sha256
    }

    /// 入力 A・B（リトルエンディアンの binary16 の列）の sha256。この順。
    pub fn input_sha256(&self) -> [[u8; 32]; 2] {
        self.input_sha256
    }

    /// 腕が返したカーネルの sha256。
    pub fn kernel_sha256(&self) -> [u8; 32] {
        self.kernel_sha256
    }

    /// device の名前。
    pub fn device_name(&self) -> &str {
        &self.device_name
    }

    /// 結果の 1 行の JSON（改行なし・空白なし・ASCII だけ）。キーの順は固定。
    ///
    /// 埋め込む文字列は固定の語・セルの識別名・16 進・検査を通った device の名前だけなので、
    /// エスケープはしない。
    pub fn to_json_line(&self) -> String {
        let submissions: Vec<String> = self
            .submissions
            .iter()
            .map(|s| {
                let gpu = s
                    .gpu_ns
                    .map_or_else(|| "null".to_owned(), |v| v.to_string());
                format!("[{},{},{gpu}]", s.submit_complete_ns, s.encode_ns)
            })
            .collect();
        format!(
            concat!(
                r#"{{"schema":"{}","cell":"{}","build":"release","#,
                r#""counts":{{"cold":{},"warmup":{},"measured":{}}},"#,
                r#""submissions":[{}],"readback_ns":{},"#,
                r#""compared":{},"exceeded":{},"non_finite":{},"bit_mismatches":{},"#,
                r#""output_sha256":"{}","reference_sha256":"{}","#,
                r#""input_a_sha256":"{}","input_b_sha256":"{}","#,
                r#""kernel_sha256":"{}","device_name":"{}"}}"#,
            ),
            PERF_CELL_SCHEMA,
            self.cell.id(),
            self.counts.cold,
            self.counts.warmup,
            self.counts.measured,
            submissions.join(","),
            self.readback_ns,
            self.comparison.compared(),
            self.comparison.exceeded(),
            self.comparison.non_finite(),
            self.bit_mismatches,
            hex(&self.output_sha256),
            hex(&self.reference_sha256),
            hex(&self.input_sha256[0]),
            hex(&self.input_sha256[1]),
            hex(&self.kernel_sha256),
            self.device_name,
        )
    }
}

pub(super) fn hex(digest: &[u8; 32]) -> String {
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// 64 桁の小文字の 16 進だけを読む。
pub(super) fn parse_digest(text: &str) -> Option<[u8; 32]> {
    fn nibble(c: u8) -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            _ => None,
        }
    }
    let bytes = text.as_bytes();
    if bytes.len() != 64 {
        return None;
    }
    let mut out = [0_u8; 32];
    for (o, pair) in out.iter_mut().zip(bytes.as_chunks::<2>().0) {
        *o = (nibble(pair[0])? << 4) | nibble(pair[1])?;
    }
    Some(out)
}

/// `values` をリトルエンディアンで並べた列の sha256。
fn digest_le<const N: usize, T: Copy>(
    values: &[T],
    to_le: impl Fn(T) -> [u8; N],
) -> Result<[u8; 32], ReferenceError> {
    let len = values
        .len()
        .checked_mul(N)
        .ok_or(ReferenceError::SizeOverflow)?;
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(len)?;
    for &v in values {
        bytes.extend_from_slice(&to_le(v));
    }
    Ok(sha256_bytes(&bytes))
}

/// 参照のファイル（リトルエンディアンの f32、行優先の M×N）を読み、長さと sha256 を照らす。
///
/// 通常のファイルでなければ開かない。長さが違えば中身を読まずに [`ReferenceReadError::Length`]。
pub fn read_reference(
    path: &Path,
    row: GemmGateRow,
    sha256: [u8; 32],
) -> Result<Vec<f32>, ReferenceReadError> {
    read_checked(path, row, Some(sha256))
}

/// `sha256` が `None`（指定の綴りが不正）なら、長さの検査の後に `Digest` を返す。
fn read_checked(
    path: &Path,
    row: GemmGateRow,
    sha256: Option<[u8; 32]>,
) -> Result<Vec<f32>, ReferenceReadError> {
    use ReferenceReadError::{Digest, Length, Unreadable};

    let metadata = fs::metadata(path).map_err(|_| Unreadable)?;
    if !metadata.is_file() {
        return Err(Unreadable);
    }
    let len = row
        .m()
        .checked_mul(row.n())
        .and_then(|count| count.checked_mul(4))
        .ok_or(Length)?;
    let len_u64 = u64::try_from(len).map_err(|_| Length)?;
    if metadata.len() != len_u64 {
        return Err(Length);
    }
    // 1 バイト余分に読める上限にして、検査の後に伸びたファイルを長さの違いにする。
    let limit = len.checked_add(1).ok_or(Length)?;
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(limit).map_err(|_| Unreadable)?;
    File::open(path)
        .map_err(|_| Unreadable)?
        .take(len_u64.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|_| Unreadable)?;
    if bytes.len() != len {
        return Err(Length);
    }
    if sha256 != Some(sha256_bytes(&bytes)) {
        return Err(Digest);
    }
    let mut values = Vec::new();
    values.try_reserve_exact(len / 4).map_err(|_| Unreadable)?;
    values.extend(
        bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&c| f32::from_le_bytes(c)),
    );
    Ok(values)
}

/// 腕を呼ぶ前の検査を通った指定。
struct Request {
    cell: GemmGateCell,
    counts: PerfCounts,
    output: PathBuf,
    reference: Vec<f32>,
    reference_sha256: [u8; 32],
}

fn absolute_path<F>(lookup: &F, name: &str) -> Option<PathBuf>
where
    F: Fn(&str) -> Option<OsString>,
{
    lookup(name).map(PathBuf::from).filter(|p| p.is_absolute())
}

/// 環境変数の検査と参照の読み込み。順は `docs/gemm-perf.md` の「検査の順」。
fn check_request<E, F>(lookup: &F, build: PerfBuild) -> Result<Request, PerfCellError<E>>
where
    F: Fn(&str) -> Option<OsString>,
{
    let cell = match GateSelection::from_lookup_named(lookup, PERF_CELL_ENV) {
        GateSelection::Unset => return Err(PerfCellError::NotSelected),
        GateSelection::Invalid => return Err(PerfCellError::InvalidSelection),
        GateSelection::Cell(c) => c,
    };
    if RAN_IN_PROCESS.swap(true, Ordering::SeqCst) {
        return Err(PerfCellError::AlreadyRanInProcess);
    }
    if !cell.is_supplementary() {
        return Err(PerfCellError::UnsupportedCell);
    }
    if build == PerfBuild::Debug {
        return Err(PerfCellError::DebugBuild);
    }
    let layer_off = [DEBUG_LAYER_ENV, SHADER_VALIDATION_ENV]
        .iter()
        .all(|name| lookup(name).is_none_or(|v| v == "0"));
    if !layer_off {
        return Err(PerfCellError::ValidationLayerEnabled);
    }
    let counts = lookup(PERF_COUNTS_ENV)
        .and_then(|v| v.to_str().and_then(PerfCounts::parse))
        .ok_or(PerfCellError::InvalidCounts)?;
    let reference_path =
        absolute_path(lookup, PERF_REFERENCE_ENV).ok_or(PerfCellError::InvalidPath)?;
    let output = absolute_path(lookup, PERF_OUTPUT_ENV).ok_or(PerfCellError::InvalidPath)?;
    // 切れたシンボリックリンクも「在る」に数える。
    if fs::symlink_metadata(&output).is_ok() {
        return Err(PerfCellError::OutputExists);
    }
    let wanted = lookup(PERF_REFERENCE_SHA256_ENV).and_then(|v| v.to_str().and_then(parse_digest));
    let reference = read_checked(&reference_path, cell.row(), wanted)?;
    let reference_sha256 = wanted.ok_or(PerfCellError::ReferenceDigest)?;
    Ok(Request {
        cell,
        counts,
        output,
        reference,
        reference_sha256,
    })
}

/// 腕の戻り値の形を検査する。
fn check_series<E>(
    series: &PerfSeries,
    counts: PerfCounts,
    expected: usize,
) -> Result<(), PerfCellError<E>> {
    if series.submissions.len() != counts.total() {
        return Err(PerfCellError::SubmissionCount);
    }
    let with_gpu = series
        .submissions
        .iter()
        .filter(|s| s.gpu_ns.is_some())
        .count();
    if with_gpu != 0 && with_gpu != series.submissions.len() {
        return Err(PerfCellError::GpuTimeMixed);
    }
    if series.output.len() != expected {
        return Err(PerfCellError::OutputLength);
    }
    let name = series.device_name.as_bytes();
    let printable = name
        .iter()
        .all(|&b| (b == b' ' || b.is_ascii_graphic()) && b != b'"' && b != b'\\');
    if name.is_empty() || name.len() > MAX_DEVICE_NAME_LEN || !printable {
        return Err(PerfCellError::DeviceName);
    }
    Ok(())
}

/// 新しいファイルにだけ 1 行を書く。
fn write_line(path: &Path, mut line: String) -> std::io::Result<()> {
    line.push('\n');
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(line.as_bytes())?;
    file.sync_all()
}

/// 環境変数で選ばれた 1 セルを、このプロセスで 1 回だけ流して結果を書く。
///
/// - 検査に落ちたら `run` を呼ばない。`run` はセル・binary16 の入力・回数を受けて 1 回だけ呼ばれる。
/// - `T1` を外れてもエラーにせず、件数を結果に書く。
/// - `Ok` は結果のファイルを書けたことを表す。エラーのときのファイルは結果として扱わない。
pub fn run_perf_selected_from_lookup<E, F>(
    lookup: F,
    build: PerfBuild,
    run: impl FnOnce(GemmGateCell, &GateInputs, PerfCounts) -> Result<PerfSeries, E>,
) -> Result<PerfCellReport, PerfCellError<E>>
where
    F: Fn(&str) -> Option<OsString>,
{
    let request = check_request(&lookup, build)?;
    let cell = request.cell;
    let expected = cell
        .row()
        .m()
        .checked_mul(cell.row().n())
        .ok_or(PerfCellError::Reference(ReferenceError::SizeOverflow))?;
    let half = generate_f32(cell.row())
        .and_then(|inputs| inputs.to_binary16())
        .map_err(PerfCellError::Reference)?;
    let input_sha256 = [
        digest_le(half.a(), u16::to_le_bytes).map_err(PerfCellError::Reference)?,
        digest_le(half.b(), u16::to_le_bytes).map_err(PerfCellError::Reference)?,
    ];
    let inputs = GateInputs::Binary16(half);
    let series = run(cell, &inputs, request.counts).map_err(PerfCellError::Arm)?;
    check_series(&series, request.counts, expected)?;
    let comparison =
        compare_f32(&request.reference, &series.output, T1).map_err(PerfCellError::Compare)?;
    let bit_mismatches = series
        .output
        .iter()
        .zip(&request.reference)
        .filter(|(a, r)| a.to_bits() != r.to_bits())
        .count();
    let output_sha256 =
        digest_le(&series.output, f32::to_le_bytes).map_err(PerfCellError::Reference)?;
    let report = PerfCellReport {
        cell,
        counts: request.counts,
        submissions: series.submissions,
        readback_ns: series.readback_ns,
        comparison,
        bit_mismatches,
        output_sha256,
        reference_sha256: request.reference_sha256,
        input_sha256,
        kernel_sha256: series.kernel_sha256,
        device_name: series.device_name,
    };
    write_line(&request.output, report.to_json_line()).map_err(|_| PerfCellError::WriteFailed)?;
    Ok(report)
}

/// [`run_perf_selected_from_lookup`] へ `std::env::var_os` を渡すだけの入口。
pub fn run_perf_selected_from_env<E>(
    build: PerfBuild,
    run: impl FnOnce(GemmGateCell, &GateInputs, PerfCounts) -> Result<PerfSeries, E>,
) -> Result<PerfCellReport, PerfCellError<E>> {
    run_perf_selected_from_lookup(|name| std::env::var_os(name), build, run)
}
