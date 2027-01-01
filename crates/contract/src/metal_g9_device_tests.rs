//! 数学モード `Safe`・関数の精度 `Precise`・function constant 18 個を付けた特殊化の GEMM（門の run の `G9` の腕）を、
//! 門の枠の 10 セルで流す device の要る試験と、その純粋な部品（TASK-774 のポインタ）。
//!
//! 契約の crate の単体試験のビルドの中にだけ置く。実行時に受ける `gemm.metal` の全文を、一覧の sha256 で device を作る前に
//! 照らして読み、`MslSpecializedWithOptions` でパイプラインにして `dispatch_ex` で 1 回投入し、`wait_blocking(token, None)` で
//! 待つ。入力・参照・判定は共通の枠（`parity::gemm_gate::run_cell`）が持つ。このファイルが持つのは、行ごとの起動の値の表
//! （スレッド数・threadgroup 数・threadgroup のメモリ長・function constant・8 の倍数への詰め物）と、結果の 1 行の組み立てである。
//! 非整列の行は、8 の倍数に詰めた大きさで投入し、出力は元の大きさに切り出す（`G6` の腕と同じ詰め方と起動の値）。
//! 起動の値の表・詰め物・バイト列の変換・結果の行は、どの OS でも流れる純粋な部分である。
//! device の部分は macOS で `native-blocking-wait` を有効にしたビルドの `device` module にあり、`#[ignore]` 付きである。
//! 同じ起動の値で、特殊値の 13 ケースを置いた入力（`parity::gemm_special_inputs`）も行と dtype ごとに 1 回流す
//! （TASK-1014 のポインタ）。
//! エラーは固定の英語の文言で、値・パス・ソースを含めない。

use std::fmt;
use std::path::Path;

use fandhe_silicon_core::execution::{FunctionConstant, FunctionConstantValue};
use fandhe_silicon_core::parity::gemm_gate::{GateCellResult, GateInputs};
use fandhe_silicon_core::parity::gemm_inputs::{GemmGateRow, GemmInputDtype};
use fandhe_silicon_core::parity::gemm_population::{GemmGateArm, GemmGateCell, gate_cells};
use fandhe_silicon_core::test_frame::Subject;

use crate::metal_flow_device_tests::{
    DIR_ENV, FlowError, MANIFEST_ENV, MAX_SOURCE_BYTES, ManifestLine, Mode, read_limited,
    read_manifest, verify_source,
};

/// f32 の入口名。
const ENTRY_F32: &str = "gemm_simdgroup_tiled";
/// 入出力が binary16 で累積が f32 の入口名。
const ENTRY_F16_ACC: &str = "gemm_simdgroup_tiled_f16";

/// function constant の個数。番号は 0 から `CONSTANT_COUNT - 1` まで。
const CONSTANT_COUNT: usize = 18;

/// 1 つのセルの結果の行に出す、数学モードの名前。
const MATH_MODE_NAME: &str = "Safe";
/// 1 つのセルの結果の行に出す、関数の精度の名前。
const FLOAT_FUNCTIONS_NAME: &str = "Precise";

/// この module の部品の失敗。文言は固定で、値・パス・ソースを含まない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum G9Error {
    /// 一覧のパスかディレクトリが与えられていない・一覧を読めない・一覧の形が不正。
    Manifest(FlowError),
    /// 入口が一覧に無い。
    EntryNotListed,
    /// 入口が一覧に 2 回以上ある。
    EntryListedTwice,
    /// 一覧の行の `mode` が `specialized` でない。
    ModeMismatch,
    /// ソースを読めない・照合に通らない。
    SourceUnreadable,
    /// 2 つの入口が同じファイルの同じ sha256 を指していない。
    SourcesDiffer,
    /// 腕が `G9` でないセル。
    NotG9Cell,
    /// 大きさの計算か変換が収まらない。
    SizeOverflow,
    /// 列の長さ・実効の次元・入力の型がセルと合わない。
    LengthMismatch,
}

impl fmt::Display for G9Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Manifest(e) => write!(f, "manifest: {e}"),
            Self::EntryNotListed => f.write_str("entry is not in the manifest"),
            Self::EntryListedTwice => f.write_str("entry is listed more than once"),
            Self::ModeMismatch => f.write_str("manifest mode is not specialized"),
            Self::SourceUnreadable => f.write_str("source cannot be read or verified"),
            Self::SourcesDiffer => f.write_str("the two entries do not share one source file"),
            Self::NotG9Cell => f.write_str("not a G9 cell"),
            Self::SizeOverflow => f.write_str("size overflow"),
            Self::LengthMismatch => f.write_str("length mismatch"),
        }
    }
}

impl std::error::Error for G9Error {}

/// 照合を通った `gemm.metal` の全文と、その sha256。2 つの入口で同じものを使う。
#[derive(Clone, PartialEq, Eq)]
struct G9Source {
    text: String,
    sha256: [u8; 32],
}

impl fmt::Debug for G9Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("G9Source").finish_non_exhaustive()
    }
}

/// 一覧の中で、入口名がちょうど 1 行に当たり、`mode` が `specialized` の行を返す。
fn listed_row<'m>(lines: &'m [ManifestLine], entry: &str) -> Result<&'m ManifestLine, G9Error> {
    let mut hits = lines.iter().filter(|l| l.entry == entry);
    let row = hits.next().ok_or(G9Error::EntryNotListed)?;
    if hits.next().is_some() {
        return Err(G9Error::EntryListedTwice);
    }
    if row.mode != Mode::Specialized {
        return Err(G9Error::ModeMismatch);
    }
    Ok(row)
}

impl G9Source {
    /// 2 つの入口の行を引き、同じファイルの同じ sha256 であることを確かめてから、ソースを読んで照合する。
    fn load(lines: &[ManifestLine], dir: &Path) -> Result<Self, G9Error> {
        let f32_row = listed_row(lines, ENTRY_F32)?;
        let f16_row = listed_row(lines, ENTRY_F16_ACC)?;
        if f32_row.file_name != f16_row.file_name || f32_row.sha256 != f16_row.sha256 {
            return Err(G9Error::SourcesDiffer);
        }
        let bytes = read_limited(&dir.join(&f32_row.file_name), MAX_SOURCE_BYTES)
            .map_err(|_| G9Error::SourceUnreadable)?;
        let text = verify_source(&bytes, &f32_row.sha256).map_err(|_| G9Error::SourceUnreadable)?;
        Ok(Self {
            text,
            sha256: f32_row.sha256,
        })
    }

    /// 一覧のファイルとソースのディレクトリを差し替え口から受けて、そろえる。
    fn from_lookup(lookup: &dyn Fn(&str) -> Option<std::ffi::OsString>) -> Result<Self, G9Error> {
        let manifest = lookup(MANIFEST_ENV)
            .filter(|v| !v.is_empty())
            .ok_or(G9Error::Manifest(FlowError::ManifestPathMissing))?;
        let dir = lookup(DIR_ENV)
            .filter(|v| !v.is_empty())
            .ok_or(G9Error::Manifest(FlowError::DirMissing))?;
        let lines = read_manifest(Path::new(&manifest)).map_err(G9Error::Manifest)?;
        Self::load(&lines, Path::new(&dir))
    }
}

/// tile の形。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Tile {
    bm: u32,
    bn: u32,
    bk: u32,
    wm: u32,
    wn: u32,
    /// threadgroup のメモリに tile を段にして置くか。
    staged: bool,
}

/// 行ごとの値。f32 と f16 で tile・スレッド数・threadgroup 数は同じで、メモリ長だけが違う。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RowSpec {
    /// 詰めた後の (M, N, K)。
    eff: (usize, usize, usize),
    tile: Tile,
    threads: u32,
    /// threadgroup 数の (幅, 高さ)。
    groups: (u32, u32),
    mem_f32: u32,
    mem_f16: u32,
}

const fn tile(bm: u32, bn: u32, bk: u32, wm: u32, wn: u32, staged: bool) -> Tile {
    Tile {
        bm,
        bn,
        bk,
        wm,
        wn,
        staged,
    }
}

/// 行ごとの起動の値。`G6` の腕の表と同じ値を、この crate の試験の側に書き直したもの。
///
/// `measure/crates/metal-gemm-arm/src/launch.rs` の `G6` の値の写しである。そちらを変えるときはこの表も直す。
fn row_spec(row: GemmGateRow) -> RowSpec {
    match row {
        GemmGateRow::Sq512 => RowSpec {
            eff: (512, 512, 512),
            tile: tile(64, 32, 32, 2, 2, true),
            threads: 128,
            groups: (16, 8),
            mem_f32: 13824,
            mem_f16: 15104,
        },
        GemmGateRow::Sq2048 => RowSpec {
            eff: (2048, 2048, 2048),
            tile: tile(64, 32, 16, 2, 2, true),
            threads: 128,
            groups: (64, 32),
            mem_f32: 7424,
            mem_f16: 11904,
        },
        GemmGateRow::Sq4096 => RowSpec {
            eff: (4096, 4096, 4096),
            tile: tile(32, 64, 16, 2, 2, true),
            threads: 128,
            groups: (64, 128),
            mem_f32: 6912,
            mem_f16: 11648,
        },
        GemmGateRow::Rect4096x1024x4096 => RowSpec {
            eff: (4096, 1024, 4096),
            tile: tile(64, 32, 16, 2, 2, true),
            threads: 128,
            groups: (32, 64),
            mem_f32: 7424,
            mem_f16: 11904,
        },
        GemmGateRow::Odd37x41x53 => RowSpec {
            eff: (40, 48, 56),
            tile: tile(8, 8, 8, 1, 1, false),
            threads: 32,
            groups: (6, 5),
            mem_f32: 16,
            mem_f16: 256,
        },
    }
}

const fn fc_u32(index: u32, v: u32) -> FunctionConstant {
    FunctionConstant {
        index,
        value: FunctionConstantValue::U32(v),
    }
}

const fn fc_bool(index: u32, v: bool) -> FunctionConstant {
    FunctionConstant {
        index,
        value: FunctionConstantValue::Bool(v),
    }
}

/// tile の形から、function constant 18 個を番号の昇順に作る。
fn function_constants(t: Tile) -> Vec<FunctionConstant> {
    vec![
        fc_u32(0, t.bm),
        fc_u32(1, t.bn),
        fc_u32(2, t.bk),
        fc_u32(3, t.wm),
        fc_u32(4, t.wn),
        fc_bool(5, t.staged),
        fc_u32(6, if t.staged { 4 } else { 0 }),
        fc_bool(7, false),
        fc_bool(8, false),
        fc_bool(9, false),
        fc_bool(10, false),
        fc_bool(11, false),
        fc_bool(12, false),
        fc_u32(13, 1),
        fc_u32(14, 0),
        fc_u32(15, 0),
        fc_bool(16, false),
        fc_u32(17, 0),
    ]
}

fn to_u32(x: usize) -> Result<u32, G9Error> {
    u32::try_from(x).map_err(|_| G9Error::SizeOverflow)
}

/// `u32` の列をネイティブエンディアンのバイト列にする。
fn u32_ne_bytes(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_ne_bytes()).collect()
}

/// 1 セルの起動の形。
#[derive(Debug, Clone)]
struct G9Launch {
    /// カーネルの入口名。
    entry: &'static str,
    /// 入出力が binary16 か。
    binary16: bool,
    function_constants: Vec<FunctionConstant>,
    /// threadgroup あたりのスレッド数。
    threads: [u32; 3],
    /// threadgroup の数。
    groups: [u32; 3],
    /// 束縛と定数の slot の並び。
    layout: Vec<u32>,
    /// 定数の slot とネイティブエンディアンのバイト列。
    constants: Vec<(u32, Vec<u8>)>,
    /// threadgroup のメモリの index とバイト数。
    threadgroup_memory: (u32, u32),
    /// 詰めた後の (M, N, K)。
    eff: (usize, usize, usize),
}

/// セルの起動の形。腕が `G9` でないセルは `Err`。
///
/// f32 は束縛の slot が 0〜6 で、定数は slot 3〜6（大きさ・刻み・領域・K の分割）。
/// binary16 は slot が 0〜3 で、定数は slot 3（大きさ）だけ。
fn g9_launch(cell: GemmGateCell) -> Result<G9Launch, G9Error> {
    if cell.arm() != GemmGateArm::G9 {
        return Err(G9Error::NotG9Cell);
    }
    let spec = row_spec(cell.row());
    let (m, n, k) = (
        to_u32(spec.eff.0)?,
        to_u32(spec.eff.1)?,
        to_u32(spec.eff.2)?,
    );
    let (width, height) = spec.groups;
    let dims = (3, u32_ne_bytes(&[m, n, k]));
    let (entry, binary16, layout, constants, memory) = match cell.dtype() {
        GemmInputDtype::F32 => (
            ENTRY_F32,
            false,
            (0..=6).collect(),
            vec![
                dims,
                (4, u32_ne_bytes(&[k, n, 0, 0])),
                (5, u32_ne_bytes(&[0, 0, height, width])),
                (6, u32_ne_bytes(&[1, k, 0, 0])),
            ],
            spec.mem_f32,
        ),
        GemmInputDtype::F16Acc => (
            ENTRY_F16_ACC,
            true,
            (0..=3).collect(),
            vec![dims],
            spec.mem_f16,
        ),
    };
    Ok(G9Launch {
        entry,
        binary16,
        function_constants: function_constants(spec.tile),
        threads: [spec.threads, 1, 1],
        groups: [width, height, 1],
        layout,
        constants,
        threadgroup_memory: (0, memory),
        eff: spec.eff,
    })
}

/// 次元を 8 の倍数へ切り上げる。あふれたら `Err`。
fn pad8_dim(x: usize) -> Result<usize, G9Error> {
    let up = x.checked_add(7).ok_or(G9Error::SizeOverflow)?;
    Ok(up / 8 * 8)
}

/// 行優先の `rows × cols` を、左上に写した `eff_rows × eff_cols` の行列にする。余りは `zero` で埋める。
fn pad_matrix<T: Copy>(
    src: &[T],
    rows: usize,
    cols: usize,
    eff_rows: usize,
    eff_cols: usize,
    zero: T,
) -> Result<Vec<T>, G9Error> {
    let expected = rows.checked_mul(cols).ok_or(G9Error::SizeOverflow)?;
    let total = eff_rows
        .checked_mul(eff_cols)
        .ok_or(G9Error::SizeOverflow)?;
    if src.len() != expected || eff_rows < rows || eff_cols < cols {
        return Err(G9Error::LengthMismatch);
    }
    let mut out = vec![zero; total];
    if cols == 0 {
        return Ok(out);
    }
    for (r, line) in src.chunks_exact(cols).enumerate() {
        let start = r * eff_cols;
        out[start..start + cols].copy_from_slice(line);
    }
    Ok(out)
}

/// 行優先の `eff_rows × eff_cols` から、先頭の `rows` 行の先頭の `cols` 要素を取り出す。
fn crop_matrix<T: Copy>(
    src: &[T],
    eff_rows: usize,
    eff_cols: usize,
    rows: usize,
    cols: usize,
) -> Result<Vec<T>, G9Error> {
    let expected = eff_rows
        .checked_mul(eff_cols)
        .ok_or(G9Error::SizeOverflow)?;
    if src.len() != expected || rows > eff_rows || cols > eff_cols {
        return Err(G9Error::LengthMismatch);
    }
    let mut out = Vec::with_capacity(rows.checked_mul(cols).ok_or(G9Error::SizeOverflow)?);
    for r in 0..rows {
        let start = r * eff_cols;
        out.extend_from_slice(&src[start..start + cols]);
    }
    Ok(out)
}

/// セルの行の大きさが、起動の表の詰めた大きさと合うか確かめる（device に触る前の検査）。
fn check_padding(cell: GemmGateCell, launch: &G9Launch) -> Result<(), G9Error> {
    let row = cell.row();
    let eff = (pad8_dim(row.m())?, pad8_dim(row.n())?, pad8_dim(row.k())?);
    if eff == launch.eff {
        Ok(())
    } else {
        Err(G9Error::LengthMismatch)
    }
}

/// `f32` の列をネイティブエンディアンのバイト列にする。
fn f32_ne_bytes(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_ne_bytes()).collect()
}

/// `u16` の列をネイティブエンディアンのバイト列にする。
fn u16_ne_bytes(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_ne_bytes()).collect()
}

/// バイト列を `f32` の列に戻す。長さが 4 の倍数でなければ `Err`。
fn f32s_from_ne_bytes(bytes: &[u8]) -> Result<Vec<f32>, G9Error> {
    match bytes.as_chunks::<4>() {
        (words, []) => Ok(words.iter().map(|w| f32::from_ne_bytes(*w)).collect()),
        _ => Err(G9Error::LengthMismatch),
    }
}

/// バイト列を `u16` の列に戻す。長さが 2 の倍数でなければ `Err`。
fn u16s_from_ne_bytes(bytes: &[u8]) -> Result<Vec<u16>, G9Error> {
    match bytes.as_chunks::<2>() {
        (words, []) => Ok(words.iter().map(|w| u16::from_ne_bytes(*w)).collect()),
        _ => Err(G9Error::LengthMismatch),
    }
}

/// 入力を詰めて、A・B のバイト列にする。入力の型が起動の形と合わなければ `Err`。
fn padded_operands(
    cell: GemmGateCell,
    launch: &G9Launch,
    inputs: &GateInputs,
) -> Result<(Vec<u8>, Vec<u8>), G9Error> {
    let row = cell.row();
    let (eff_m, eff_n, eff_k) = launch.eff;
    match (launch.binary16, inputs) {
        (false, GateInputs::F32(i)) => Ok((
            f32_ne_bytes(&pad_matrix(i.a(), row.m(), row.k(), eff_m, eff_k, 0.0)?),
            f32_ne_bytes(&pad_matrix(i.b(), row.k(), row.n(), eff_k, eff_n, 0.0)?),
        )),
        (true, GateInputs::Binary16(i)) => Ok((
            u16_ne_bytes(&pad_matrix(i.a(), row.m(), row.k(), eff_m, eff_k, 0)?),
            u16_ne_bytes(&pad_matrix(i.b(), row.k(), row.n(), eff_k, eff_n, 0)?),
        )),
        _ => Err(G9Error::LengthMismatch),
    }
}

/// 出力のバッファ（詰めた大きさ）のバイト数。
fn output_bytes(launch: &G9Launch) -> Result<u64, G9Error> {
    let elems = launch
        .eff
        .0
        .checked_mul(launch.eff.1)
        .ok_or(G9Error::SizeOverflow)?;
    let width = if launch.binary16 { 2 } else { 4 };
    let bytes = elems.checked_mul(width).ok_or(G9Error::SizeOverflow)?;
    u64::try_from(bytes).map_err(|_| G9Error::SizeOverflow)
}

/// 定数を `番号=型:値` で `,` 区切りにした文字列。
fn constants_text(constants: &[FunctionConstant]) -> String {
    constants
        .iter()
        .map(|c| match c.value {
            FunctionConstantValue::U32(v) => format!("{}=u32:{v}", c.index),
            FunctionConstantValue::Bool(v) => format!("{}=bool:{v}", c.index),
            _ => format!("{}=other", c.index),
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// 1 セルの結果の 1 行。門の枠の結果の行に、MSL の sha256・オプション・定数・共有メモリ長・dispatch 数を続ける。
///
/// 後の比べ（出力の sha256 が `G6` と同じか、入力の MSL・オプション・定数・共有メモリ長・dispatch 数が同じか）に使うので、
/// 欄の名前と順は変えない。
fn g9_line(
    result: &GateCellResult,
    launch: &G9Launch,
    msl_sha256: &[u8; 32],
    dispatches: usize,
) -> String {
    format!(
        "g9 {result} msl_sha256={} math_mode={MATH_MODE_NAME} float_functions={FLOAT_FUNCTIONS_NAME} constants={} threadgroup_memory={} threads={} groups={}x{} dispatches={dispatches}",
        hex(msl_sha256),
        constants_text(&launch.function_constants),
        launch.threadgroup_memory.1,
        launch.threads[0],
        launch.groups[0],
        launch.groups[1],
    )
}

/// 門の run の `G9` のセル 10 個（腕 → 行 → dtype の順）。
fn g9_cells() -> Vec<GemmGateCell> {
    gate_cells()
        .into_iter()
        .filter(|c| c.arm() == GemmGateArm::G9)
        .collect()
}

/// 行と dtype から `G9` のセルを引く。
fn g9_cell(row: GemmGateRow, dtype: GemmInputDtype) -> Option<GemmGateCell> {
    g9_cells()
        .into_iter()
        .find(|c| c.row() == row && c.dtype() == dtype)
}

/// 試験の枠に宣言する対象。試験の ID はセルの識別名の `-` を `_` にしたもの。
fn g9_subject(cell: GemmGateCell) -> Subject {
    let id = format!("gemm_{}", cell.id().replace('-', "_"));
    Subject::from_parts(&id, &["COMP-20"], &["t-1"]).expect("subject")
}

/// 特殊値の入力を流す試験の対象。試験の ID は `gemm_special_` にセルの識別名の `-` を `_` にしたものを続けたもの。
fn g9_special_subject(cell: GemmGateCell) -> Subject {
    let id = format!("gemm_special_{}", cell.id().replace('-', "_"));
    Subject::from_parts(&id, &["PARITY-41"], &["t-1"]).expect("subject")
}

/// 特殊値の結果の行の後に続ける、流した形の 1 行。欄は [`g9_line`] の後半と同じ。
fn g9_special_facts_line(
    cell: GemmGateCell,
    launch: &G9Launch,
    msl_sha256: &[u8; 32],
    dispatches: usize,
    validation_layer: bool,
) -> String {
    format!(
        "g9-special cell={} msl_sha256={} math_mode={MATH_MODE_NAME} float_functions={FLOAT_FUNCTIONS_NAME} constants={} threadgroup_memory={} threads={} groups={}x{} dispatches={dispatches} validation={}",
        cell.id(),
        hex(msl_sha256),
        constants_text(&launch.function_constants),
        launch.threadgroup_memory.1,
        launch.threads[0],
        launch.groups[0],
        launch.groups[1],
        if validation_layer { "on" } else { "off" },
    )
}

/// device に投入して待ち、出力を読む部分と、それを使う `#[ignore]` 付きの試験。
#[cfg(all(target_os = "macos", feature = "native-blocking-wait"))]
mod device {
    use std::sync::mpsc;
    use std::time::Duration;

    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{
        Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
    };
    use fandhe_silicon_core::error::{CompletionState, ContractError};
    use fandhe_silicon_core::execution::{
        Binding, BindingLayout, ConstantBinding, MslFloatFunctions, MslMathMode, PipelineHandle,
        PipelineInput, ThreadgroupMemory,
    };
    use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
    use fandhe_silicon_core::parity::gemm_gate::{
        GateInputs, GateOutput, ValidationLayerSetting, run_cell,
    };
    use fandhe_silicon_core::parity::gemm_inputs::{GemmGateRow, GemmInputDtype};
    use fandhe_silicon_core::parity::gemm_population::GemmGateCell;
    use fandhe_silicon_core::parity::gemm_special_inputs::run_special;
    use fandhe_silicon_core::test_frame::{
        Declaration, Label, MachineCombination, RunResult, RunSetting, Subject, Verdict,
        judge_and_export,
    };

    use super::{
        G9Error, G9Launch, G9Source, check_padding, crop_matrix, f32s_from_ne_bytes, g9_cell,
        g9_launch, g9_line, g9_special_facts_line, g9_special_subject, g9_subject, output_bytes,
        padded_operands, u16s_from_ne_bytes,
    };
    use crate::backend_metal::MetalDeviceProvider;

    /// 各試験の本体の上限。4096 の行の CPU の参照を作る時間を含むので長くとる。
    const LIMIT: Duration = Duration::from_secs(3600);

    /// `body` を別のスレッドで流し、`LIMIT` を過ぎたら失敗とする。`body` の panic はそのまま送り直す。
    fn within(body: impl FnOnce() + Send + 'static) {
        let (sender, receiver) = mpsc::channel();
        let handle = std::thread::spawn(move || {
            body();
            let _ = sender.send(());
        });
        match receiver.recv_timeout(LIMIT) {
            Ok(()) => {
                let _ = handle.join();
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                if let Err(payload) = handle.join() {
                    std::panic::resume_unwind(payload);
                }
                panic!("the test body ended without reporting");
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                panic!("the test body did not end within {LIMIT:?}")
            }
        }
    }

    /// 失敗した手順と、契約のエラーを写した固定の種類の文字列。
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct RunError {
        step: &'static str,
        kind: &'static str,
    }

    impl std::fmt::Display for RunError {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "run failed: step={} kind={}", self.step, self.kind)
        }
    }

    fn err(step: &'static str, kind: &'static str) -> RunError {
        RunError { step, kind }
    }

    fn part(step: &'static str, e: G9Error) -> RunError {
        let kind = match e {
            G9Error::SizeOverflow => "size-overflow",
            G9Error::LengthMismatch => "length-mismatch",
            G9Error::NotG9Cell => "not-g9-cell",
            _ => "invalid-setup",
        };
        err(step, kind)
    }

    /// 契約のエラーを、値を含まない固定の種類の文字列に写す。
    fn error_kind(e: &ContractError) -> &'static str {
        match e {
            ContractError::InvalidCombination(_) => "invalid-combination",
            ContractError::DeviceUnavailable(_) => "device-unavailable",
            ContractError::DeviceLost { .. } => "device-lost",
            ContractError::DeviceMismatch => "device-mismatch",
            ContractError::InvalidArgument(_) => "invalid-argument",
            ContractError::AllocationFailed { .. } => "allocation-failed",
            ContractError::ArtifactRejected { kind, .. } => match *kind {
                "msl" => "artifact-rejected-msl",
                "compute-pipeline" => "artifact-rejected-pipeline",
                _ => "artifact-rejected",
            },
            ContractError::ValidationFailed(_) => "validation-failed",
            ContractError::Timeout => "timeout",
            ContractError::Unsupported { .. } => "unsupported",
            ContractError::CapabilityInsufficient { .. } => "capability-insufficient",
            ContractError::DeviceIdentityMismatch { .. } => "device-identity-mismatch",
            ContractError::UnsupportedExtensionDefault { .. } => "unsupported-extension-default",
            ContractError::BackendFailure { .. } => "backend-failure",
            ContractError::CapacityExceeded { .. } => "capacity-exceeded",
            _ => "other",
        }
    }

    /// Metal の device を 1 つ作る（ComputeOnly・ProductIndependent）。
    fn open_device() -> Result<Box<dyn Device>, RunError> {
        MetalDeviceProvider::request(DeviceRequest {
            backend: BackendKind::Metal,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .map_err(|e| err("request", error_kind(&e)))
    }

    /// 1 回の投入の事実。
    struct Facts {
        /// 投入した dispatch の数。
        dispatches: usize,
    }

    /// `launch` の起動の形で、数学モード `Safe`・関数の精度 `Precise`・function constant を付けた入力。
    fn g9_input<'a>(launch: &'a G9Launch, source: &'a G9Source) -> PipelineInput<'a> {
        PipelineInput::MslSpecializedWithOptions {
            source: &source.text,
            entry_point: launch.entry,
            function_constants: &launch.function_constants,
            math_mode: MslMathMode::Safe,
            float_functions: MslFloatFunctions::Precise,
        }
    }

    fn g9_pipeline(
        device: &dyn Device,
        launch: &G9Launch,
        source: &G9Source,
    ) -> Result<PipelineHandle, RunError> {
        device
            .compute()
            .ok_or_else(|| err("compute", "no-compute"))?
            .create_pipeline(
                g9_input(launch, source),
                &BindingLayout::new(launch.layout.clone()),
            )
            .map_err(|e| err("pipeline", error_kind(&e)))
    }

    /// 確保した 3 つのバッファ（A・B・出力）を `held` に積んだまま、1 回の投入を流して出力のバイト列を返す。
    /// 解放は呼ぶ側の `run_with` が成否に関わらず行う。
    fn run_held(
        device: &dyn Device,
        launch: &G9Launch,
        pipeline: &PipelineHandle,
        operands: (&[u8], &[u8]),
        out_bytes: u64,
        held: &mut Vec<BufferHandle>,
    ) -> Result<Vec<u8>, RunError> {
        let memory = device.memory();
        let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
        let lens = [
            u64::try_from(operands.0.len()).map_err(|_| err("allocate", "size-overflow"))?,
            u64::try_from(operands.1.len()).map_err(|_| err("allocate", "size-overflow"))?,
            out_bytes,
        ];
        for len in lens {
            let handle = memory
                .allocate(len, usage)
                .map_err(|e| err("allocate", error_kind(&e)))?;
            held.push(handle);
        }
        memory
            .upload(&held[0], 0, operands.0)
            .map_err(|e| err("upload", error_kind(&e)))?;
        memory
            .upload(&held[1], 0, operands.1)
            .map_err(|e| err("upload", error_kind(&e)))?;
        let zeros =
            vec![0u8; usize::try_from(out_bytes).map_err(|_| err("allocate", "size-overflow"))?];
        memory
            .upload(&held[2], 0, &zeros)
            .map_err(|e| err("upload", error_kind(&e)))?;

        let queue = device.queue();
        let mut encoder = queue.create_encoder();
        let bindings = [
            Binding::new(0, &held[0], 0),
            Binding::new(1, &held[1], 0),
            Binding::new(2, &held[2], 0),
        ];
        let constants: Vec<ConstantBinding<'_>> = launch
            .constants
            .iter()
            .map(|(slot, bytes)| ConstantBinding::new(*slot, bytes))
            .collect();
        queue
            .dispatch_ex(
                &mut encoder,
                pipeline,
                &bindings,
                &constants,
                launch.groups,
                launch.threads,
                &[ThreadgroupMemory::new(
                    launch.threadgroup_memory.0,
                    launch.threadgroup_memory.1,
                )],
            )
            .map_err(|e| err("dispatch", error_kind(&e)))?;
        let token = queue
            .submit(encoder, &[])
            .map_err(|e| err("submit", error_kind(&e)))?;
        queue
            .wait_blocking(token, None)
            .map_err(|e| err("wait", error_kind(&e)))?;
        if queue.poll(token) != CompletionState::Complete {
            return Err(err("poll", "not-complete"));
        }
        memory
            .download_blocking(&held[2], 0, out_bytes)
            .map_err(|e| err("download", error_kind(&e)))
    }

    /// セルを 1 回の投入で流し、出力（M×N、行優先）と投入の事実を返す。確保したバッファは成否に関わらず解放する。
    fn run_g9(
        device: &dyn Device,
        cell: GemmGateCell,
        inputs: &GateInputs,
        source: &G9Source,
    ) -> Result<(GateOutput, Facts), RunError> {
        let launch = g9_launch(cell).map_err(|e| part("check", e))?;
        let pipeline = g9_pipeline(device, &launch, source)?;
        let output = run_with(device, cell, inputs, &launch, &pipeline)?;
        Ok((output, Facts { dispatches: 1 }))
    }

    /// `pipeline` を `launch` の起動の形で 1 回投入し、出力（M×N、行優先）を返す。確保したバッファは成否に関わらず解放する。
    fn run_with(
        device: &dyn Device,
        cell: GemmGateCell,
        inputs: &GateInputs,
        launch: &G9Launch,
        pipeline: &PipelineHandle,
    ) -> Result<GateOutput, RunError> {
        check_padding(cell, launch).map_err(|e| part("check", e))?;
        let (a, b) = padded_operands(cell, launch, inputs).map_err(|e| part("check", e))?;
        let out_bytes = output_bytes(launch).map_err(|e| part("check", e))?;
        let row = cell.row();
        let mut held: Vec<BufferHandle> = Vec::new();
        let raw = run_held(device, launch, pipeline, (&a, &b), out_bytes, &mut held);
        for buffer in held {
            device.memory().free(buffer);
        }
        let raw = raw?;
        let (eff_m, eff_n, _) = launch.eff;
        Ok(if launch.binary16 {
            let padded = u16s_from_ne_bytes(&raw).map_err(|e| part("convert", e))?;
            GateOutput::Binary16(
                crop_matrix(&padded, eff_m, eff_n, row.m(), row.n())
                    .map_err(|e| part("convert", e))?,
            )
        } else {
            let padded = f32s_from_ne_bytes(&raw).map_err(|e| part("convert", e))?;
            GateOutput::F32(
                crop_matrix(&padded, eff_m, eff_n, row.m(), row.n())
                    .map_err(|e| part("convert", e))?,
            )
        })
    }

    /// 試験の枠で判定して書き出し、OK でなければ失敗にする。
    fn judge(subject: &Subject, body: impl FnOnce() -> Verdict) {
        let declaration =
            Declaration::from_parts(&[MachineCombination::MetalMacMini], &[]).expect("declaration");
        let setting = RunSetting::from_env();
        let outcome = judge_and_export(subject, &declaration, &setting, |_| {
            RunResult::Verdict(body())
        })
        .expect("export failed");
        assert_eq!(outcome.label(), &Label::Ok);
    }

    /// 1 セルを流し、門の枠の結果の行に続けて事実を標準出力に出す。T-1 で参照と一致したときだけ `Match`。
    fn cell_case(row: GemmGateRow, dtype: GemmInputDtype) {
        let cell = g9_cell(row, dtype).expect("g9 cell");
        let source = G9Source::from_lookup(&|n| std::env::var_os(n))
            .unwrap_or_else(|e| panic!("kernel setup failed: {e}"));
        let launch = g9_launch(cell).expect("launch");
        within(move || {
            judge(&g9_subject(cell), || {
                let device = match open_device() {
                    Ok(d) => d,
                    Err(e) => {
                        println!("{e}");
                        return Verdict::Mismatch;
                    }
                };
                let mut facts = None;
                let outcome = run_cell(cell, ValidationLayerSetting::from_env(), |inputs| {
                    let (out, f) = run_g9(&*device, cell, inputs, &source)?;
                    facts = Some(f);
                    Ok::<_, RunError>(out)
                });
                match (outcome, facts) {
                    (Ok(result), Some(facts)) => {
                        println!(
                            "{}",
                            g9_line(&result, &launch, &source.sha256, facts.dispatches)
                        );
                        if result.comparison().is_match() {
                            Verdict::Match
                        } else {
                            Verdict::Mismatch
                        }
                    }
                    (Err(e), _) => {
                        println!("{e}");
                        Verdict::Mismatch
                    }
                    (Ok(_), None) => {
                        println!("run failed: step=facts kind=missing");
                        Verdict::Mismatch
                    }
                }
            });
        });
    }

    // 項目 ID のポインタ: COMP-20。腕 `G9` の 10 セルを、セルごとに 1 本で流す。

    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn g9_sq512_f32_matches_reference() {
        cell_case(GemmGateRow::Sq512, GemmInputDtype::F32);
    }

    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn g9_sq512_f16acc_matches_reference() {
        cell_case(GemmGateRow::Sq512, GemmInputDtype::F16Acc);
    }

    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn g9_sq2048_f32_matches_reference() {
        cell_case(GemmGateRow::Sq2048, GemmInputDtype::F32);
    }

    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn g9_sq2048_f16acc_matches_reference() {
        cell_case(GemmGateRow::Sq2048, GemmInputDtype::F16Acc);
    }

    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn g9_sq4096_f32_matches_reference() {
        cell_case(GemmGateRow::Sq4096, GemmInputDtype::F32);
    }

    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn g9_sq4096_f16acc_matches_reference() {
        cell_case(GemmGateRow::Sq4096, GemmInputDtype::F16Acc);
    }

    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn g9_rect4096x1024x4096_f32_matches_reference() {
        cell_case(GemmGateRow::Rect4096x1024x4096, GemmInputDtype::F32);
    }

    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn g9_rect4096x1024x4096_f16acc_matches_reference() {
        cell_case(GemmGateRow::Rect4096x1024x4096, GemmInputDtype::F16Acc);
    }

    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn g9_odd37x41x53_f32_matches_reference() {
        cell_case(GemmGateRow::Odd37x41x53, GemmInputDtype::F32);
    }

    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn g9_odd37x41x53_f16acc_matches_reference() {
        cell_case(GemmGateRow::Odd37x41x53, GemmInputDtype::F16Acc);
    }

    /// 特殊値の 13 ケースを置いた入力を 1 回流し、全要素の行・ケースの 13 行・流した形の 1 行を標準出力に出す。
    /// 全要素が規則どおり一致し、参照の区分も設計のとおりのときだけ `Match`。
    fn special_case(row: GemmGateRow, dtype: GemmInputDtype) {
        let cell = g9_cell(row, dtype).expect("g9 cell");
        let source = G9Source::from_lookup(&|n| std::env::var_os(n))
            .unwrap_or_else(|e| panic!("kernel setup failed: {e}"));
        let launch = g9_launch(cell).expect("launch");
        within(move || {
            judge(&g9_special_subject(cell), || {
                let device = match open_device() {
                    Ok(d) => d,
                    Err(e) => {
                        println!("{e}");
                        return Verdict::Mismatch;
                    }
                };
                let mut dispatches = 0;
                let outcome = run_special(row, dtype, |inputs| {
                    let (out, f) = run_g9(&*device, cell, inputs, &source)?;
                    dispatches = f.dispatches;
                    Ok::<_, RunError>(out)
                });
                match outcome {
                    Ok(result) => {
                        println!("{result}");
                        println!(
                            "{}",
                            g9_special_facts_line(
                                cell,
                                &launch,
                                &source.sha256,
                                dispatches,
                                ValidationLayerSetting::from_env().is_enabled()
                            )
                        );
                        if result.is_match() {
                            Verdict::Match
                        } else {
                            Verdict::Mismatch
                        }
                    }
                    Err(e) => {
                        println!("{e}");
                        Verdict::Mismatch
                    }
                }
            });
        });
    }

    // 項目 ID のポインタ: PARITY-41。行と dtype ごとに 1 本で流す。

    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn g9_special_sq512_f32_matches_reference() {
        special_case(GemmGateRow::Sq512, GemmInputDtype::F32);
    }

    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn g9_special_sq512_f16acc_matches_reference() {
        special_case(GemmGateRow::Sq512, GemmInputDtype::F16Acc);
    }

    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn g9_special_sq2048_f32_matches_reference() {
        special_case(GemmGateRow::Sq2048, GemmInputDtype::F32);
    }

    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn g9_special_sq2048_f16acc_matches_reference() {
        special_case(GemmGateRow::Sq2048, GemmInputDtype::F16Acc);
    }

    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn g9_special_sq4096_f32_matches_reference() {
        special_case(GemmGateRow::Sq4096, GemmInputDtype::F32);
    }

    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn g9_special_sq4096_f16acc_matches_reference() {
        special_case(GemmGateRow::Sq4096, GemmInputDtype::F16Acc);
    }

    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn g9_special_rect4096x1024x4096_f32_matches_reference() {
        special_case(GemmGateRow::Rect4096x1024x4096, GemmInputDtype::F32);
    }

    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn g9_special_rect4096x1024x4096_f16acc_matches_reference() {
        special_case(GemmGateRow::Rect4096x1024x4096, GemmInputDtype::F16Acc);
    }

    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn g9_special_odd37x41x53_f32_matches_reference() {
        special_case(GemmGateRow::Odd37x41x53, GemmInputDtype::F32);
    }

    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn g9_special_odd37x41x53_f16acc_matches_reference() {
        special_case(GemmGateRow::Odd37x41x53, GemmInputDtype::F16Acc);
    }

    /// 作成済みの GEMM のパイプラインの中身の差し替え（TASK-1772 のポインタ）。
    ///
    /// 定数つきで作って流し、必須の定数を渡さない差し替えが断られた後と、定数つきの差し替えの後に、同じ handle で流し直す。
    /// 3 回の出力は、どれも `run_cell` が CPU の参照と T-1 で比べる。前の出力とのビットの一致は標準出力に出すだけにする。
    #[cfg(feature = "hot-reload")]
    mod replace {
        use super::super::function_constant_precheck::{
            is_missing_required_reason, unspecialized_msl, unspecialized_msl_safe,
        };
        use super::*;

        fn is_missing_constant(result: &Result<(), ContractError>) -> bool {
            matches!(
                result,
                Err(ContractError::ArtifactRejected { kind: "msl", reason })
                    if is_missing_required_reason(reason)
            )
        }

        /// 差し替えの返しを、値を含まない固定の語に写す。
        fn kind_of(result: &Result<(), ContractError>) -> &'static str {
            result.as_ref().map_or_else(error_kind, |()| "ok")
        }

        fn bits(output: &GateOutput) -> Vec<u32> {
            match output {
                GateOutput::F32(values) => values.iter().map(|v| v.to_bits()).collect(),
                GateOutput::Binary16(values) => values.iter().map(|v| u32::from(*v)).collect(),
            }
        }

        fn replaced_case(dtype: GemmInputDtype) {
            let cell = g9_cell(GemmGateRow::Sq512, dtype).expect("g9 cell");
            let source = G9Source::from_lookup(&|n| std::env::var_os(n))
                .unwrap_or_else(|e| panic!("kernel setup failed: {e}"));
            let launch = g9_launch(cell).expect("launch");
            within(move || {
                let device = open_device().unwrap_or_else(|e| panic!("{e}"));
                let compute = device.compute().expect("compute");
                let mut pipeline =
                    g9_pipeline(&*device, &launch, &source).unwrap_or_else(|e| panic!("{e}"));
                // 1 回流して CPU の参照と比べ、出力のビットを返す。
                let run = |step: &str, pipeline: &PipelineHandle| {
                    let mut output = Vec::new();
                    let result = run_cell(cell, ValidationLayerSetting::from_env(), |inputs| {
                        let out = run_with(&*device, cell, inputs, &launch, pipeline)?;
                        output = bits(&out);
                        Ok::<_, RunError>(out)
                    })
                    .unwrap_or_else(|e| panic!("{step}: {e}"));
                    assert!(result.comparison().is_match(), "{step}: mismatch");
                    output
                };
                let before = run("before", &pipeline);

                for input in [
                    unspecialized_msl(&source.text, &launch),
                    unspecialized_msl_safe(&source.text, &launch),
                ] {
                    let refused = compute.replace_pipeline(&mut pipeline, input);
                    assert!(
                        is_missing_constant(&refused),
                        "not rejected as a missing required constant: kind={}",
                        kind_of(&refused)
                    );
                }
                assert_eq!(compute.pending_pipeline_release_count(), Some(0));
                let kept = run("after the rejections", &pipeline);

                let replaced = compute.replace_pipeline(&mut pipeline, g9_input(&launch, &source));
                assert_eq!(kind_of(&replaced), "ok");
                assert_eq!(compute.pending_pipeline_release_count(), Some(0));
                let after = run("after the replacement", &pipeline);
                println!(
                    "g9_replace dtype={dtype:?} kept_bitwise_equal={} replaced_bitwise_equal={}",
                    before == kept,
                    before == after
                );
            });
        }

        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn a_gemm_f32_without_its_constants_is_not_replaced() {
            replaced_case(GemmInputDtype::F32);
        }

        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn a_gemm_f16_without_its_constants_is_not_replaced() {
            replaced_case(GemmInputDtype::F16Acc);
        }
    }
}

#[cfg(test)]
mod pure_tests {
    use super::*;
    use fandhe_silicon_core::hash::sha256_bytes;
    use fandhe_silicon_core::parity::binary16::round_slice_to_binary16;
    use fandhe_silicon_core::parity::cpu_reference::{reference_gemm_f16acc, reference_gemm_f32};
    use fandhe_silicon_core::parity::gemm_gate::{GateOutput, ValidationLayerSetting, run_cell};
    use fandhe_silicon_core::parity::gemm_inputs::{GemmGateRow, generate_f32, reference_for};
    use fandhe_silicon_core::parity::gemm_special_inputs::run_special;
    use std::ffi::OsString;
    use std::path::PathBuf;

    /// 試験ごとに一意の一時ディレクトリ。`Drop` で消す。
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos());
            let dir = std::env::temp_dir().join(format!(
                "metal-g9-tests-{tag}-{}-{}-{nanos}",
                std::process::id(),
                SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            ));
            std::fs::create_dir(&dir).expect("dir");
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const SRC: &str = "// synthetic gemm\nkernel void gemm_simdgroup_tiled() {}\nkernel void gemm_simdgroup_tiled_f16() {}\n";

    /// 合成の 1 ファイルを書き、2 つの入口を `specialized` で並べた一覧のテキストを返す。
    fn write_fixture(dir: &Path, mode: &str) -> String {
        std::fs::write(dir.join("gemm.metal"), SRC).expect("write");
        let rev = hex(&sha256_bytes(b"rev"))[..40].to_owned();
        let h = hex(&sha256_bytes(SRC.as_bytes()));
        [
            format!("{rev} v/gemm.metal {h} {mode} {ENTRY_F32}"),
            format!("{rev} v/gemm.metal {h} {mode} {ENTRY_F16_ACC}"),
        ]
        .join("\n")
    }

    fn cell(row: GemmGateRow, dtype: GemmInputDtype) -> GemmGateCell {
        g9_cell(row, dtype).expect("cell")
    }

    fn as_u32s(bytes: &[u8]) -> Vec<u32> {
        bytes
            .chunks(4)
            .map(|c| u32::from_ne_bytes([c[0], c[1], c[2], c[3]]))
            .collect()
    }

    fn const_at(launch: &G9Launch, slot: u32) -> Vec<u32> {
        let (_, b) = launch
            .constants
            .iter()
            .find(|(s, _)| *s == slot)
            .expect("slot");
        as_u32s(b)
    }

    #[test]
    fn g9_has_ten_cells_of_five_rows_and_two_dtypes() {
        let cells = g9_cells();
        assert_eq!(cells.len(), 10);
        for row in GemmGateRow::ALL {
            for dtype in [GemmInputDtype::F32, GemmInputDtype::F16Acc] {
                let c = g9_cell(row, dtype).expect("cell");
                assert_eq!((c.arm(), c.row(), c.dtype()), (GemmGateArm::G9, row, dtype));
                assert!(cells.contains(&c));
            }
        }
        assert!(g9_cell(GemmGateRow::Sq512, GemmInputDtype::F32).is_some());
    }

    #[test]
    fn every_cell_has_a_subject_the_frame_accepts() {
        for c in g9_cells() {
            let s = g9_subject(c);
            assert_eq!(s.behaviors().len(), 1);
            assert_eq!(s.thresholds().len(), 1);
        }
    }

    /// 10 セルの起動の値を、リテラルで固定する（定数を落とす・詰め方を変えると落ちる）。
    #[test]
    fn launch_table_pins_every_row_and_dtype() {
        use GemmGateRow::{Odd37x41x53, Rect4096x1024x4096, Sq512, Sq2048, Sq4096};
        // (行, スレッド数, threadgroup 数, f32 のメモリ長, f16 のメモリ長, 詰めた (M, N, K), tile の 5 値と staged)
        let table = [
            (
                Sq512,
                128,
                [16, 8],
                13824,
                15104,
                (512, 512, 512),
                (64, 32, 32, 2, 2, true),
            ),
            (
                Sq2048,
                128,
                [64, 32],
                7424,
                11904,
                (2048, 2048, 2048),
                (64, 32, 16, 2, 2, true),
            ),
            (
                Sq4096,
                128,
                [64, 128],
                6912,
                11648,
                (4096, 4096, 4096),
                (32, 64, 16, 2, 2, true),
            ),
            (
                Rect4096x1024x4096,
                128,
                [32, 64],
                7424,
                11904,
                (4096, 1024, 4096),
                (64, 32, 16, 2, 2, true),
            ),
            (
                Odd37x41x53,
                32,
                [6, 5],
                16,
                256,
                (40, 48, 56),
                (8, 8, 8, 1, 1, false),
            ),
        ];
        for (row, threads, groups, mem32, mem16, eff, t) in table {
            for (dtype, memory) in [
                (GemmInputDtype::F32, mem32),
                (GemmInputDtype::F16Acc, mem16),
            ] {
                let l = g9_launch(cell(row, dtype)).expect("launch");
                assert_eq!(l.threads, [threads, 1, 1]);
                assert_eq!(l.groups, [groups[0], groups[1], 1]);
                assert_eq!(l.threadgroup_memory, (0, memory));
                assert_eq!(l.eff, eff);
                assert_eq!(
                    constants_text(&l.function_constants),
                    constants_text(&function_constants(tile(t.0, t.1, t.2, t.3, t.4, t.5)))
                );
                assert!(check_padding(cell(row, dtype), &l).is_ok());
            }
        }
    }

    #[test]
    fn f32_and_f16_differ_in_entry_layout_and_constants() {
        let m = 40u32;
        let row = GemmGateRow::Odd37x41x53;
        let f32l = g9_launch(cell(row, GemmInputDtype::F32)).expect("f32");
        assert_eq!(f32l.entry, "gemm_simdgroup_tiled");
        assert!(!f32l.binary16);
        assert_eq!(f32l.layout, vec![0, 1, 2, 3, 4, 5, 6]);
        assert_eq!(
            f32l.constants.iter().map(|(s, _)| *s).collect::<Vec<_>>(),
            vec![3, 4, 5, 6]
        );
        assert_eq!(const_at(&f32l, 3), vec![m, 48, 56]);
        assert_eq!(const_at(&f32l, 4), vec![56, 48, 0, 0]);
        assert_eq!(const_at(&f32l, 5), vec![0, 0, 5, 6]);
        assert_eq!(const_at(&f32l, 6), vec![1, 56, 0, 0]);

        let f16l = g9_launch(cell(row, GemmInputDtype::F16Acc)).expect("f16");
        assert_eq!(f16l.entry, "gemm_simdgroup_tiled_f16");
        assert!(f16l.binary16);
        assert_eq!(f16l.layout, vec![0, 1, 2, 3]);
        assert_eq!(f16l.constants.len(), 1);
        assert_eq!(const_at(&f16l, 3), vec![m, 48, 56]);
        // 18 個の定数は dtype に依らない。
        assert_eq!(
            constants_text(&f32l.function_constants),
            constants_text(&f16l.function_constants)
        );
    }

    #[test]
    fn eighteen_constants_are_in_index_order_and_follow_the_tile() {
        for row in GemmGateRow::ALL {
            let l = g9_launch(cell(row, GemmInputDtype::F32)).expect("launch");
            assert_eq!(l.function_constants.len(), CONSTANT_COUNT);
            for (i, c) in l.function_constants.iter().enumerate() {
                assert_eq!(c.index as usize, i);
            }
        }
        assert_eq!(
            constants_text(&function_constants(tile(64, 32, 32, 2, 2, true))),
            "0=u32:64,1=u32:32,2=u32:32,3=u32:2,4=u32:2,5=bool:true,6=u32:4,7=bool:false,8=bool:false,9=bool:false,10=bool:false,11=bool:false,12=bool:false,13=u32:1,14=u32:0,15=u32:0,16=bool:false,17=u32:0"
        );
        assert_eq!(
            constants_text(&function_constants(tile(8, 8, 8, 1, 1, false))),
            "0=u32:8,1=u32:8,2=u32:8,3=u32:1,4=u32:1,5=bool:false,6=u32:0,7=bool:false,8=bool:false,9=bool:false,10=bool:false,11=bool:false,12=bool:false,13=u32:1,14=u32:0,15=u32:0,16=bool:false,17=u32:0"
        );
    }

    #[test]
    fn a_non_g9_cell_has_no_launch() {
        let g6 = gate_cells()
            .into_iter()
            .find(|c| c.arm() == GemmGateArm::G6)
            .expect("g6");
        assert_eq!(g9_launch(g6).unwrap_err(), G9Error::NotG9Cell);
    }

    #[test]
    fn padding_rounds_up_to_eight_and_crops_back() {
        assert_eq!(pad8_dim(0).unwrap(), 0);
        assert_eq!(pad8_dim(37).unwrap(), 40);
        assert_eq!(pad8_dim(41).unwrap(), 48);
        assert_eq!(pad8_dim(53).unwrap(), 56);
        assert_eq!(pad8_dim(512).unwrap(), 512);
        assert_eq!(pad8_dim(usize::MAX).unwrap_err(), G9Error::SizeOverflow);
        let src: Vec<u32> = (1..=6).collect();
        let padded = pad_matrix(&src, 2, 3, 3, 4, 0).expect("pad");
        assert_eq!(padded, vec![1, 2, 3, 0, 4, 5, 6, 0, 0, 0, 0, 0]);
        assert_eq!(crop_matrix(&padded, 3, 4, 2, 3).expect("crop"), src);
        assert_eq!(
            pad_matrix(&src, 2, 3, 1, 4, 0).unwrap_err(),
            G9Error::LengthMismatch
        );
        assert_eq!(
            pad_matrix(&src, 3, 3, 3, 3, 0).unwrap_err(),
            G9Error::LengthMismatch
        );
        assert_eq!(
            crop_matrix(&padded, 3, 4, 4, 3).unwrap_err(),
            G9Error::LengthMismatch
        );
        assert_eq!(
            crop_matrix(&padded, 3, 4, 2, 5).unwrap_err(),
            G9Error::LengthMismatch
        );
    }

    #[test]
    fn byte_conversions_round_trip_and_reject_a_partial_word() {
        let f = [1.5f32, -0.0, f32::MIN_POSITIVE];
        let back = f32s_from_ne_bytes(&f32_ne_bytes(&f)).expect("f32");
        assert_eq!(
            back.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            f.iter().map(|v| v.to_bits()).collect::<Vec<_>>()
        );
        let h = [0x3c00u16, 0x8000, 0x7bff];
        assert_eq!(u16s_from_ne_bytes(&u16_ne_bytes(&h)).expect("u16"), h);
        assert_eq!(
            f32s_from_ne_bytes(&[0; 5]).unwrap_err(),
            G9Error::LengthMismatch
        );
        assert_eq!(
            u16s_from_ne_bytes(&[0; 3]).unwrap_err(),
            G9Error::LengthMismatch
        );
    }

    /// 非整列の行の入力を詰めて、詰めた大きさで参照を計算し、切り出した値が詰めない参照と一致する。
    #[test]
    fn padded_odd_row_gives_the_unpadded_reference_after_cropping() {
        use fandhe_silicon_core::parity::cpu_reference::reference_gemm_f32;
        let row = GemmGateRow::Odd37x41x53;
        let inputs = generate_f32(row).expect("inputs");
        let c = cell(row, GemmInputDtype::F32);
        let launch = g9_launch(c).expect("launch");
        let (eff_m, eff_n, eff_k) = launch.eff;
        let (a, b) = padded_operands(c, &launch, &GateInputs::F32(inputs.clone())).expect("pad");
        assert_eq!(a.len(), eff_m * eff_k * 4);
        assert_eq!(b.len(), eff_k * eff_n * 4);
        let pa = f32s_from_ne_bytes(&a).expect("a");
        let pb = f32s_from_ne_bytes(&b).expect("b");
        let padded = reference_gemm_f32(&pa, &pb, eff_m, eff_k, eff_n).expect("padded");
        assert_eq!(output_bytes(&launch).unwrap(), (eff_m * eff_n * 4) as u64);
        let cropped = crop_matrix(&padded, eff_m, eff_n, row.m(), row.n()).expect("crop");
        let expected = reference_for(row, GemmInputDtype::F32, &inputs).expect("reference");
        assert_eq!(cropped.len(), expected.values().len());
        assert!(
            cropped.iter().zip(expected.values()).all(|(x, y)| x == y),
            "padded run differs from the plain reference"
        );
    }

    #[test]
    fn operands_of_the_wrong_kind_or_length_are_rejected() {
        let row = GemmGateRow::Odd37x41x53;
        let inputs = generate_f32(row).expect("inputs");
        let f16_inputs = GateInputs::Binary16(inputs.to_binary16().expect("half"));
        let f32_inputs = GateInputs::F32(inputs);
        let f32_cell = cell(row, GemmInputDtype::F32);
        let f16_cell = cell(row, GemmInputDtype::F16Acc);
        let f32_launch = g9_launch(f32_cell).expect("f32");
        let f16_launch = g9_launch(f16_cell).expect("f16");
        assert_eq!(
            padded_operands(f32_cell, &f32_launch, &f16_inputs).unwrap_err(),
            G9Error::LengthMismatch
        );
        assert_eq!(
            padded_operands(f16_cell, &f16_launch, &f32_inputs).unwrap_err(),
            G9Error::LengthMismatch
        );
        let (a, b) = padded_operands(f16_cell, &f16_launch, &f16_inputs).expect("f16");
        assert_eq!(a.len(), 40 * 56 * 2);
        assert_eq!(b.len(), 56 * 48 * 2);
        assert_eq!(output_bytes(&f16_launch).unwrap(), 40 * 48 * 2);
        // 別の行の起動の形とは、詰めた大きさが合わない。
        let sq = g9_launch(cell(GemmGateRow::Sq512, GemmInputDtype::F32)).expect("sq");
        assert_eq!(
            check_padding(f32_cell, &sq).unwrap_err(),
            G9Error::LengthMismatch
        );
    }

    /// 参照をそのまま返す偽の腕で枠を通し、結果の行の欄の名前と順を固定する。
    #[test]
    fn result_line_carries_the_facts_for_the_later_comparison() {
        let row = GemmGateRow::Odd37x41x53;
        for dtype in [GemmInputDtype::F32, GemmInputDtype::F16Acc] {
            let c = cell(row, dtype);
            let launch = g9_launch(c).expect("launch");
            let result = run_cell(c, ValidationLayerSetting::from_lookup(|_| None), |inputs| {
                let _ = inputs;
                let f32_inputs = generate_f32(row).map_err(|_| G9Error::LengthMismatch)?;
                let r =
                    reference_for(row, dtype, &f32_inputs).map_err(|_| G9Error::LengthMismatch)?;
                match dtype {
                    GemmInputDtype::F32 => Ok::<_, G9Error>(GateOutput::F32(r.values().to_vec())),
                    GemmInputDtype::F16Acc => Ok(GateOutput::Binary16(
                        r.rounded_to_binary16()
                            .map_err(|_| G9Error::LengthMismatch)?,
                    )),
                }
            })
            .expect("run_cell");
            assert!(result.comparison().is_match());
            assert_eq!(result.bit_mismatches(), 0);
            let sha = sha256_bytes(b"msl");
            let line = g9_line(&result, &launch, &sha, 1);
            assert!(line.starts_with(&format!("g9 cell={} ", c.id())), "{line}");
            let facts = format!(
                " msl_sha256={} math_mode=Safe float_functions=Precise constants={} threadgroup_memory=",
                hex(&sha),
                constants_text(&launch.function_constants)
            );
            assert!(line.contains(&facts), "{line}");
            assert!(line.ends_with(&format!(
                "threadgroup_memory={} threads={} groups=6x5 dispatches=1",
                launch.threadgroup_memory.1, launch.threads[0]
            )));
            assert!(line.contains("sha256="));
        }
    }

    #[test]
    fn every_special_run_has_its_own_subject_and_a_facts_line() {
        let mut seen: Vec<String> = Vec::new();
        for c in g9_cells() {
            let s = format!("{:?}", g9_special_subject(c));
            assert_ne!(s, format!("{:?}", g9_subject(c)));
            assert!(!seen.contains(&s));
            seen.push(s);
        }
        assert_eq!(seen.len(), 10);
        let c = cell(GemmGateRow::Odd37x41x53, GemmInputDtype::F16Acc);
        let line = g9_special_facts_line(c, &g9_launch(c).expect("launch"), &[0xab; 32], 1, true);
        assert!(line.starts_with("g9-special cell=g9-odd37x41x53-f16acc msl_sha256=abab"));
        assert!(line.contains(" math_mode=Safe float_functions=Precise constants=0="));
        assert!(line.ends_with(" dispatches=1 validation=on"));
    }

    /// 詰めて切り出しても、特殊値の入力の参照は詰めない参照と規則どおり一致する。
    #[test]
    fn padded_special_inputs_match_the_unpadded_reference() {
        let row = GemmGateRow::Odd37x41x53;
        for dtype in [GemmInputDtype::F32, GemmInputDtype::F16Acc] {
            let c = cell(row, dtype);
            let launch = g9_launch(c).expect("launch");
            let (m, n, k) = launch.eff;
            let result = run_special(row, dtype, |inputs| {
                let (a, b) = padded_operands(c, &launch, inputs)?;
                Ok::<_, G9Error>(if launch.binary16 {
                    let (a, b) = (u16s_from_ne_bytes(&a)?, u16s_from_ne_bytes(&b)?);
                    let out = reference_gemm_f16acc(&a, &b, m, k, n).expect("reference");
                    let out = crop_matrix(&out, m, n, row.m(), row.n())?;
                    GateOutput::Binary16(round_slice_to_binary16(&out).expect("binary16"))
                } else {
                    let (a, b) = (f32s_from_ne_bytes(&a)?, f32s_from_ne_bytes(&b)?);
                    let out = reference_gemm_f32(&a, &b, m, k, n).expect("reference");
                    GateOutput::F32(crop_matrix(&out, m, n, row.m(), row.n())?)
                })
            })
            .expect("run");
            assert!(result.is_match(), "{result}");
        }
    }

    #[test]
    fn constants_text_lists_every_index_with_its_type() {
        let l = g9_launch(cell(GemmGateRow::Sq512, GemmInputDtype::F32)).expect("launch");
        let text = constants_text(&l.function_constants);
        assert_eq!(text.split(',').count(), CONSTANT_COUNT);
        assert!(text.starts_with(
            "0=u32:64,1=u32:32,2=u32:32,3=u32:2,4=u32:2,5=bool:true,6=u32:4,7=bool:false"
        ));
        assert!(text.ends_with("16=bool:false,17=u32:0"));
    }

    fn lookup_for(manifest: &Path, dir: &Path) -> impl Fn(&str) -> Option<OsString> {
        let (m, d) = (
            OsString::from(manifest.as_os_str()),
            OsString::from(dir.as_os_str()),
        );
        move |name| match name {
            MANIFEST_ENV => Some(m.clone()),
            DIR_ENV => Some(d.clone()),
            _ => None,
        }
    }

    #[test]
    fn the_source_is_verified_against_the_manifest_before_any_device() {
        let tmp = TempDir::new("ok");
        let manifest = tmp.0.join("manifest.txt");
        std::fs::write(
            &manifest,
            format!("{}\n", write_fixture(&tmp.0, "specialized")),
        )
        .expect("write");
        let lookup = lookup_for(&manifest, &tmp.0);
        let src = G9Source::from_lookup(&lookup).expect("source");
        assert_eq!(src.text, SRC);
        assert_eq!(src.sha256, sha256_bytes(SRC.as_bytes()));
        assert!(!format!("{src:?}").contains("synthetic"));

        // ソースが一覧の sha256 と合わなければ、device の前に拒む。
        std::fs::write(tmp.0.join("gemm.metal"), "// tampered\n").expect("write");
        let err = G9Source::from_lookup(&lookup).unwrap_err();
        assert_eq!(err, G9Error::SourceUnreadable);
        assert!(!err.to_string().contains("tampered"));
        std::fs::remove_file(tmp.0.join("gemm.metal")).expect("remove");
        assert_eq!(
            G9Source::from_lookup(&lookup).unwrap_err(),
            G9Error::SourceUnreadable
        );
    }

    #[test]
    fn manifest_problems_fail_closed() {
        let tmp = TempDir::new("err");
        let manifest = tmp.0.join("manifest.txt");
        // mode が msl の行は拒む。
        std::fs::write(&manifest, write_fixture(&tmp.0, "msl")).expect("write");
        assert_eq!(
            G9Source::from_lookup(&lookup_for(&manifest, &tmp.0)).unwrap_err(),
            G9Error::ModeMismatch
        );
        // 入口が 1 つ足りない。
        let rev = hex(&sha256_bytes(b"rev"))[..40].to_owned();
        let h = hex(&sha256_bytes(SRC.as_bytes()));
        std::fs::write(
            &manifest,
            format!("{rev} v/gemm.metal {h} specialized {ENTRY_F32}"),
        )
        .expect("write");
        assert_eq!(
            G9Source::from_lookup(&lookup_for(&manifest, &tmp.0)).unwrap_err(),
            G9Error::EntryNotListed
        );
        // 2 つの入口が別のファイルを指す。
        let h2 = hex(&sha256_bytes(b"other"));
        std::fs::write(
            &manifest,
            format!(
                "{rev} v/gemm.metal {h} specialized {ENTRY_F32}\n{rev} v/other.metal {h2} specialized {ENTRY_F16_ACC}"
            ),
        )
        .expect("write");
        assert_eq!(
            G9Source::from_lookup(&lookup_for(&manifest, &tmp.0)).unwrap_err(),
            G9Error::SourcesDiffer
        );
        // 環境変数が無い。
        assert_eq!(
            G9Source::from_lookup(&|_| None).unwrap_err(),
            G9Error::Manifest(FlowError::ManifestPathMissing)
        );
        let only_manifest = |n: &str| (n == MANIFEST_ENV).then(|| OsString::from(&manifest));
        assert_eq!(
            G9Source::from_lookup(&only_manifest).unwrap_err(),
            G9Error::Manifest(FlowError::DirMissing)
        );
    }

    #[test]
    fn an_entry_listed_twice_is_rejected() {
        let rev = hex(&sha256_bytes(b"rev"))[..40].to_owned();
        let h = hex(&sha256_bytes(SRC.as_bytes()));
        let line = format!("{rev} v/gemm.metal {h} specialized {ENTRY_F32}");
        let text = format!("{line}\n{line}");
        assert_eq!(
            crate::metal_flow_device_tests::parse_manifest_lines(&text),
            Err(FlowError::ManifestMalformed(2))
        );
        let row = ManifestLine {
            file_name: "gemm.metal".to_owned(),
            sha256: sha256_bytes(SRC.as_bytes()),
            mode: Mode::Specialized,
            entry: ENTRY_F32.to_owned(),
        };
        let lines = [row.clone(), row];
        assert_eq!(
            listed_row(&lines, ENTRY_F32).unwrap_err(),
            G9Error::EntryListedTwice
        );
    }

    #[test]
    fn errors_have_fixed_messages_without_values() {
        for (e, text) in [
            (G9Error::EntryNotListed, "entry is not in the manifest"),
            (G9Error::EntryListedTwice, "entry is listed more than once"),
            (G9Error::ModeMismatch, "manifest mode is not specialized"),
            (
                G9Error::SourceUnreadable,
                "source cannot be read or verified",
            ),
            (G9Error::NotG9Cell, "not a G9 cell"),
            (G9Error::SizeOverflow, "size overflow"),
            (G9Error::LengthMismatch, "length mismatch"),
        ] {
            assert_eq!(e.to_string(), text);
        }
    }
}
/// 実行時に受ける GEMM の入口を、function constant を渡さない MSL の入力で `create_pipeline` に渡すと、
/// このプロセスで `ArtifactRejected { kind: "msl" }` が返り、続けて定数を渡した入力ではパイプラインが作れることを確かめる。
/// 入力の組み立てと拒否の理由の形は、どの OS でも流れる純粋な部分である。
mod function_constant_precheck {
    use fandhe_silicon_core::execution::{MslMathMode, PipelineInput};

    use super::G9Launch;

    /// 定数を渡さない `Msl` の入力。
    pub(super) fn unspecialized_msl<'a>(source: &'a str, launch: &G9Launch) -> PipelineInput<'a> {
        PipelineInput::Msl {
            source,
            entry_point: launch.entry,
        }
    }

    /// 定数を渡さず、数学モード `Safe` を付けた入力。
    pub(super) fn unspecialized_msl_safe<'a>(
        source: &'a str,
        launch: &G9Launch,
    ) -> PipelineInput<'a> {
        PipelineInput::MslWithOptions {
            source,
            entry_point: launch.entry,
            math_mode: MslMathMode::Safe,
        }
    }

    /// 起動の形の function constant をそのまま渡す入力。
    fn specialized_msl<'a>(source: &'a str, launch: &'a G9Launch) -> PipelineInput<'a> {
        PipelineInput::MslSpecialized {
            source,
            entry_point: launch.entry,
            function_constants: &launch.function_constants,
        }
    }

    /// 必須の定数が渡っていないことを示す拒否の理由の形か。番号の並びは見ない。
    pub(super) fn is_missing_required_reason(reason: &str) -> bool {
        reason.starts_with("required function constant at index ")
            && reason.ends_with(" was not provided")
    }

    #[cfg(test)]
    mod pure_tests {
        use super::*;
        use crate::metal_g9_device_tests::{ENTRY_F16_ACC, ENTRY_F32, g9_cell, g9_launch};
        use fandhe_silicon_core::parity::gemm_inputs::{GemmGateRow, GemmInputDtype};

        fn launch_of(dtype: GemmInputDtype) -> G9Launch {
            let cell = g9_cell(GemmGateRow::Sq512, dtype).expect("g9 cell");
            g9_launch(cell).expect("launch")
        }

        // ART-82
        #[test]
        fn unspecialized_inputs_pass_the_g9_entry_names_through() {
            const SRC: &str = "// synthetic\n";
            for (dtype, entry) in [
                (GemmInputDtype::F32, ENTRY_F32),
                (GemmInputDtype::F16Acc, ENTRY_F16_ACC),
            ] {
                let launch = launch_of(dtype);
                let PipelineInput::Msl {
                    source,
                    entry_point,
                } = unspecialized_msl(SRC, &launch)
                else {
                    panic!("expected Msl");
                };
                assert_eq!(source, SRC);
                assert_eq!(entry_point, entry);

                let PipelineInput::MslWithOptions {
                    source,
                    entry_point,
                    math_mode,
                } = unspecialized_msl_safe(SRC, &launch)
                else {
                    panic!("expected MslWithOptions");
                };
                assert_eq!(source, SRC);
                assert_eq!(entry_point, entry);
                assert!(matches!(math_mode, MslMathMode::Safe));

                let PipelineInput::MslSpecialized {
                    source,
                    entry_point,
                    function_constants,
                } = specialized_msl(SRC, &launch)
                else {
                    panic!("expected MslSpecialized");
                };
                assert_eq!(source, SRC);
                assert_eq!(entry_point, entry);
                assert!(std::ptr::eq(
                    function_constants.as_ptr(),
                    launch.function_constants.as_ptr()
                ));
                assert_eq!(function_constants.len(), launch.function_constants.len());
            }
        }

        // ART-82
        #[test]
        fn missing_required_reason_shape_is_recognized() {
            assert!(is_missing_required_reason(
                "required function constant at index 0 was not provided"
            ));
            assert!(is_missing_required_reason(
                "required function constant at index 0, 3 was not provided"
            ));
            assert!(!is_missing_required_reason(
                "MSL compilation failed: synthetic"
            ));
            assert!(!is_missing_required_reason(""));
        }
    }

    /// device の要る試験。macOS で `native-blocking-wait` を有効にしたビルドだけに入る。
    #[cfg(all(target_os = "macos", feature = "native-blocking-wait"))]
    mod on_device {
        use std::sync::mpsc;
        use std::time::Duration;

        use fandhe_silicon_core::capability::BackendKind;
        use fandhe_silicon_core::device::{
            DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
        };
        use fandhe_silicon_core::error::ContractError;
        use fandhe_silicon_core::execution::BindingLayout;
        use fandhe_silicon_core::parity::gemm_inputs::{GemmGateRow, GemmInputDtype};

        use super::{
            is_missing_required_reason, specialized_msl, unspecialized_msl, unspecialized_msl_safe,
        };
        use crate::backend_metal::MetalDeviceProvider;
        use crate::metal_g9_device_tests::{G9Source, g9_cell, g9_launch};

        /// 各試験の本体の上限。
        const LIMIT: Duration = Duration::from_secs(600);

        /// `body` を別のスレッドで流し、`LIMIT` を過ぎたら失敗とする。`body` の panic はそのまま送り直す。
        fn within(body: impl FnOnce() + Send + 'static) {
            let (sender, receiver) = mpsc::channel();
            let handle = std::thread::spawn(move || {
                body();
                let _ = sender.send(());
            });
            match receiver.recv_timeout(LIMIT) {
                Ok(()) => {
                    let _ = handle.join();
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    if let Err(payload) = handle.join() {
                        std::panic::resume_unwind(payload);
                    }
                    panic!("the test body ended without reporting");
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    panic!("the test body did not end within {LIMIT:?}")
                }
            }
        }

        /// 契約のエラーを、値を含まない固定の語に写す。
        fn kind_of(e: &ContractError) -> &'static str {
            match e {
                ContractError::ArtifactRejected { kind, .. } => kind,
                ContractError::DeviceUnavailable(_) => "device-unavailable",
                ContractError::InvalidArgument(_) => "invalid-argument",
                ContractError::BackendFailure { .. } => "backend-failure",
                _ => "other",
            }
        }

        /// 拒否の種類が `msl` で、理由の形が必須の定数の欠けであること。理由の中身は出さない。
        fn is_missing_required_rejection(e: &ContractError) -> bool {
            matches!(
                e,
                ContractError::ArtifactRejected { kind, reason }
                    if *kind == "msl" && is_missing_required_reason(reason)
            )
        }

        fn reject_then_build(dtype: GemmInputDtype) {
            let cell = g9_cell(GemmGateRow::Sq512, dtype).expect("g9 cell");
            let launch = g9_launch(cell).expect("launch");
            let source = G9Source::from_lookup(&|n| std::env::var_os(n))
                .unwrap_or_else(|e| panic!("kernel setup failed: {e}"));
            within(move || {
                let device = MetalDeviceProvider::request(DeviceRequest {
                    backend: BackendKind::Metal,
                    profile: Profile::ComputeOnly,
                    ownership: DeviceOwnership::ProductIndependent,
                })
                .unwrap_or_else(|e| panic!("device request failed: kind={}", kind_of(&e)));
                let compute = device.compute().expect("compute");
                let layout = BindingLayout::new(launch.layout.clone());

                match compute.create_pipeline(unspecialized_msl(&source.text, &launch), &layout) {
                    Ok(_) => panic!("unspecialized input was not rejected"),
                    Err(e) => assert!(
                        is_missing_required_rejection(&e),
                        "unspecialized input was not rejected as a missing required constant: kind={}",
                        kind_of(&e)
                    ),
                }

                if let Err(e) =
                    compute.create_pipeline(specialized_msl(&source.text, &launch), &layout)
                {
                    panic!("specialized input failed: kind={}", kind_of(&e));
                }

                match compute
                    .create_pipeline(unspecialized_msl_safe(&source.text, &launch), &layout)
                {
                    Ok(_) => panic!("unspecialized input with options was not rejected"),
                    Err(e) => assert!(
                        is_missing_required_rejection(&e),
                        "unspecialized input with options was not rejected as a missing required constant: kind={}",
                        kind_of(&e)
                    ),
                }
            });
        }

        // ART-82
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn unspecialized_gemm_f32_is_rejected_in_process_then_specialized_builds() {
            reject_then_build(GemmInputDtype::F32);
        }

        // ART-82
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn unspecialized_gemm_f16_is_rejected_in_process_then_specialized_builds() {
            reject_then_build(GemmInputDtype::F16Acc);
        }
    }
}
