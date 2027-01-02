//! 描画の比較の入力・正解の画像・比べ・記録の 1 行（TASK-855）。
//!
//! 腕（描画の実装）の違いによらず同じ物を描くための共通の部品。device には触れず、
//! 環境変数も読まない。バイト順は実行機のもの。
//! 所在と振る舞いは `docs/draw-gate.md`。
//!
//! [`reference_image`] は行優先の添字 i の画素に [`DrawGateRow::color`] の値を置くので、
//! 画素の値から描画の番号と状態を読み戻せる。データの並びは
//! [`DrawGateRow::data_position`] が決める。

use std::ffi::OsString;
use std::fmt;
use std::ops::Range;
use std::str::FromStr;

use super::cpu_reference::ReferenceError;
use super::draw_inputs::DRAW_CLEAR_COLOR;
use super::gemm_gate::{DEBUG_LAYER_ENV, SHADER_VALIDATION_ENV};
use super::gemm_perf::{hex, parse_digest};
use super::pixel::{
    CHANNELS_PER_PIXEL, PixelCompareError, PixelComparison, PixelInputError, PixelView, T3,
    compare_pixels, compare_pixels_exact,
};
use crate::hash::sha256_bytes;

/// 描画先の幅（画素）。
pub const DRAW_GATE_WIDTH: u32 = 512;
/// 描画先の高さ（画素）。
pub const DRAW_GATE_HEIGHT: u32 = 512;
/// フレームの数（番号は 0 から）。
pub const DRAW_GATE_FRAME_COUNT: u32 = 4;
/// 1 頂点のバイト数。並びは位置（`f32` 2 個）・印（`u32`）・余白（`u32`）。
pub const DRAW_GATE_VERTEX_STRIDE: usize = 16;
/// 1 つの頂点バッファのバイト数（3 頂点）。
pub const DRAW_GATE_VERTEX_BYTES: usize = 3 * DRAW_GATE_VERTEX_STRIDE;
/// 描画 1 件分のデータのバイト数（`u32` の `[i, dyn]`）。
pub const DRAW_GATE_DATA_STRIDE: usize = 8;
/// 色の消去の値（RGBA、`f32`）。
pub const DRAW_GATE_CLEAR_COLOR: [f32; 4] = DRAW_CLEAR_COLOR;
/// 消去の値の `Rgba8Unorm` での 4 バイト。
pub const DRAW_GATE_CLEAR_BYTES: [u8; 4] = [5, 5, 8, 255];
/// 記録の行の先頭の印。
pub const DRAW_GATE_RECORD_PREFIX: &str = "draw-gate: ";
/// 検証の指定を決める環境変数の名前。[`DrawGateValidation::from_values`] に渡す値の並びと同じ。
pub const DRAW_GATE_VALIDATION_ENVS: [&str; 4] = [
    DEBUG_LAYER_ENV,
    SHADER_VALIDATION_ENV,
    "MTL_SHADER_VALIDATION_REPORT_TO_STDERR",
    "MTL_SHADER_VALIDATION_ABORT_ON_FAULT",
];

/// 頂点の位置（画素の中心からのずれ。単位は画素）。
const VERTEX_OFFSETS: [[f32; 2]; 3] = [[-0.4, -0.4], [0.4, -0.4], [0.0, 0.4]];
const PIXEL_COUNT: usize = DRAW_GATE_WIDTH as usize * DRAW_GATE_HEIGHT as usize;
const IMAGE_BYTES: usize = PIXEL_COUNT * CHANNELS_PER_PIXEL;
// 比べは画像を塗る画素と残りに分けるので、どの行も残りが空にならない。
const _: () = assert!((DRAW_COUNTS[DRAW_COUNTS.len() - 1] as usize) < PIXEL_COUNT);

/// 描画の間で組（パイプラインと頂点バッファ）を切り替える方法。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrawGateStateChange {
    /// `s0`。切り替えない。
    S0,
    /// `s10`。10 描画ごとに切り替える。
    S10,
    /// `s1`。描画ごとに切り替える。
    S1,
}

/// フレームごとに描画ごとのデータを書き換える描画の選び方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrawGateDynamic {
    /// `d0`。無し。
    D0,
    /// `d10`。番号が 10 の倍数の描画。
    D10,
    /// `d100`。全部。
    D100,
}

/// 比較の 1 行（描画の数・組の切り替え・動的な更新）。[`Self::ALL`] の値だけがある。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DrawGateRow {
    draws: u32,
    state_change: DrawGateStateChange,
    dynamic: DrawGateDynamic,
}

const DRAW_COUNTS: [u32; 3] = [1_000, 10_000, 100_000];
const STATE_CHANGES: [DrawGateStateChange; 3] = [
    DrawGateStateChange::S0,
    DrawGateStateChange::S10,
    DrawGateStateChange::S1,
];
const DYNAMICS: [DrawGateDynamic; 3] = [
    DrawGateDynamic::D0,
    DrawGateDynamic::D10,
    DrawGateDynamic::D100,
];
const ROW_COUNT: usize = DRAW_COUNTS.len() * STATE_CHANGES.len() * DYNAMICS.len();

/// 描画の数・組の切り替え・動的な更新の順に入れ子で並べる。
const fn all_rows() -> [DrawGateRow; ROW_COUNT] {
    let mut rows = [DrawGateRow {
        draws: DRAW_COUNTS[0],
        state_change: STATE_CHANGES[0],
        dynamic: DYNAMICS[0],
    }; ROW_COUNT];
    let mut i = 0;
    while i < ROW_COUNT {
        rows[i] = DrawGateRow {
            draws: DRAW_COUNTS[i / (STATE_CHANGES.len() * DYNAMICS.len())],
            state_change: STATE_CHANGES[i / DYNAMICS.len() % STATE_CHANGES.len()],
            dynamic: DYNAMICS[i % DYNAMICS.len()],
        };
        i += 1;
    }
    rows
}

/// 符号の値（描画の番号・組・動的な値）から色の 4 バイトを作る。`combo` は下位 2 ビットを使う。
///
/// 番号の下位 17 ビットまでを区別する。
pub fn draw_gate_color(index: u32, combo: u8, dynamic_value: u8) -> [u8; 4] {
    let [low, middle, high, _] = index.to_le_bytes();
    [
        low,
        middle,
        (high & 1) | ((combo & 3) << 1) | ((dynamic_value & 31) << 3),
        128 | ((dynamic_value >> 5) << 2),
    ]
}

/// 印 `mark` の頂点バッファのバイト列（3 頂点）。位置は画素の中心からのずれ（単位は画素）。
pub fn draw_gate_vertex_bytes(mark: u32) -> [u8; DRAW_GATE_VERTEX_BYTES] {
    let mut out = [0; DRAW_GATE_VERTEX_BYTES];
    let vertices = out.as_chunks_mut::<DRAW_GATE_VERTEX_STRIDE>().0;
    for (vertex, [x, y]) in vertices.iter_mut().zip(VERTEX_OFFSETS) {
        let words = [x.to_ne_bytes(), y.to_ne_bytes(), mark.to_ne_bytes(), [0; 4]];
        for (dst, word) in vertex.as_chunks_mut::<4>().0.iter_mut().zip(words) {
            *dst = word;
        }
    }
    out
}

impl DrawGateRow {
    /// 全部の行。並びは固定。
    pub const ALL: [Self; ROW_COUNT] = all_rows();

    /// 描画の数。
    pub const fn draws(self) -> u32 {
        self.draws
    }

    /// 組の切り替えの方法。
    pub const fn state_change(self) -> DrawGateStateChange {
        self.state_change
    }

    /// 動的な更新の選び方。
    pub const fn dynamic_update(self) -> DrawGateDynamic {
        self.dynamic
    }

    /// 行の名前（`n1000_s0_d0` の形）。
    pub fn name(self) -> String {
        let state = match self.state_change {
            DrawGateStateChange::S0 => "s0",
            DrawGateStateChange::S10 => "s10",
            DrawGateStateChange::S1 => "s1",
        };
        let dynamic = match self.dynamic {
            DrawGateDynamic::D0 => "d0",
            DrawGateDynamic::D10 => "d10",
            DrawGateDynamic::D100 => "d100",
        };
        format!("n{}_{state}_{dynamic}", self.draws)
    }

    /// 名前が一致する行。無ければ `None`。
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|row| row.name() == name)
    }

    /// 描画 `index` の組（0〜3）。下位ビットがパイプライン、上位ビットが頂点バッファ。
    pub const fn combo(self, index: u32) -> u8 {
        match self.state_change {
            DrawGateStateChange::S0 => 0,
            DrawGateStateChange::S10 => (index / 10 % 4) as u8,
            DrawGateStateChange::S1 => (index % 4) as u8,
        }
    }

    /// 描画 `index` のパイプラインの番号（0 か 1）。
    pub const fn pipeline_index(self, index: u32) -> u8 {
        self.combo(index) & 1
    }

    /// 描画 `index` の頂点バッファの番号（0 か 1。頂点の印と同じ）。
    pub const fn vertex_buffer_index(self, index: u32) -> u8 {
        self.combo(index) >> 1
    }

    /// 描画 `index` のデータをフレームごとに書き換えるか。
    pub const fn is_dynamic(self, index: u32) -> bool {
        match self.dynamic {
            DrawGateDynamic::D0 => false,
            DrawGateDynamic::D10 => index.is_multiple_of(10),
            DrawGateDynamic::D100 => true,
        }
    }

    /// 動的な描画の件数。
    pub const fn dynamic_count(self) -> u32 {
        match self.dynamic {
            DrawGateDynamic::D0 => 0,
            DrawGateDynamic::D10 => self.draws.div_ceil(10),
            DrawGateDynamic::D100 => self.draws,
        }
    }

    /// フレーム `frame` での描画 `index` の dyn。動的ならフレーム番号の下位 8 ビット、静的なら 0。
    pub const fn dynamic_value(self, index: u32, frame: u32) -> u8 {
        if self.is_dynamic(index) {
            frame.to_le_bytes()[0]
        } else {
            0
        }
    }

    /// フレーム `frame` で描画 `index` が塗る色の 4 バイト。
    pub fn color(self, index: u32, frame: u32) -> [u8; 4] {
        draw_gate_color(index, self.combo(index), self.dynamic_value(index, frame))
    }

    /// 描画 `index` のデータの位置。`index` が描画の数以上なら `None`。
    pub const fn data_position(self, index: u32) -> Option<u32> {
        if index >= self.draws {
            return None;
        }
        Some(match self.dynamic {
            DrawGateDynamic::D0 | DrawGateDynamic::D100 => index,
            DrawGateDynamic::D10 if self.is_dynamic(index) => index / 10,
            // 手前の静的な描画の数を、動的な件数の後ろに足す。
            DrawGateDynamic::D10 => self.dynamic_count() + index - index / 10 - 1,
        })
    }

    /// 組が同じ描画が続く範囲の列。順に並び、隙間と重なりはない。
    ///
    /// エラー: 出力の確保に失敗したら [`ReferenceError::AllocationFailed`]。
    pub fn state_runs(self) -> Result<Vec<Range<u32>>, ReferenceError> {
        let length = match self.state_change {
            DrawGateStateChange::S0 => self.draws,
            DrawGateStateChange::S10 => 10,
            DrawGateStateChange::S1 => 1,
        };
        let count = to_len(self.draws.div_ceil(length))?;
        let mut runs = Vec::new();
        runs.try_reserve_exact(count)?;
        let mut start = 0;
        while start < self.draws {
            let end = start.saturating_add(length).min(self.draws);
            runs.push(start..end);
            start = end;
        }
        Ok(runs)
    }

    /// 最初のデータの全体。位置 [`Self::data_position`]`(i)` に `[i, 0]` が入る。
    ///
    /// エラー: 大きさが `usize` に収まらない、または確保に失敗。
    pub fn initial_data_bytes(self) -> Result<Vec<u8>, ReferenceError> {
        let mut out = data_buffer(self.draws)?;
        for dynamic in [true, false] {
            for index in (0..self.draws).filter(|&i| self.is_dynamic(i) == dynamic) {
                push_data(&mut out, index, 0);
            }
        }
        Ok(out)
    }

    /// フレーム `frame` の頭に、データの先頭へ書くバイト列（動的な件数ぶん。`d0` は空）。
    ///
    /// エラー: 大きさが `usize` に収まらない、または確保に失敗。
    pub fn frame_data_bytes(self, frame: u32) -> Result<Vec<u8>, ReferenceError> {
        let mut out = data_buffer(self.dynamic_count())?;
        for index in (0..self.draws).filter(|&i| self.is_dynamic(i)) {
            push_data(&mut out, index, self.dynamic_value(index, frame));
        }
        Ok(out)
    }
}

fn to_len(value: u32) -> Result<usize, ReferenceError> {
    usize::try_from(value).map_err(|_| ReferenceError::SizeOverflow)
}

/// `entries` 件分の容量を持つ空の列。
fn data_buffer(entries: u32) -> Result<Vec<u8>, ReferenceError> {
    let bytes = to_len(entries)?
        .checked_mul(DRAW_GATE_DATA_STRIDE)
        .ok_or(ReferenceError::SizeOverflow)?;
    let mut out = Vec::new();
    out.try_reserve_exact(bytes)?;
    Ok(out)
}

fn push_data(out: &mut Vec<u8>, index: u32, dynamic_value: u8) {
    out.extend_from_slice(&index.to_ne_bytes());
    out.extend_from_slice(&u32::from(dynamic_value).to_ne_bytes());
}

/// 正解の画像（行優先の `Rgba8Unorm`）。描画 i は行優先の添字 i の画素、残りは消去の色。
///
/// エラー: 確保に失敗。
pub fn reference_image(row: DrawGateRow, frame: u32) -> Result<Vec<u8>, ReferenceError> {
    let mut out = Vec::new();
    out.try_reserve_exact(IMAGE_BYTES)?;
    out.resize(IMAGE_BYTES, 0);
    let pixels = out.as_chunks_mut::<CHANNELS_PER_PIXEL>().0;
    pixels.fill(DRAW_GATE_CLEAR_BYTES);
    for (pixel, index) in pixels.iter_mut().zip(0..row.draws()) {
        *pixel = row.color(index, frame);
    }
    Ok(out)
}

/// 1 フレームの画像と正解の比べの結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DrawGateComparison {
    drawn: usize,
    drawn_matched: usize,
    stray_pixels: usize,
    t3: PixelComparison,
}

impl DrawGateComparison {
    /// 塗る画素のうち、正解と完全に一致した数。
    pub const fn drawn_matched(&self) -> usize {
        self.drawn_matched
    }

    /// 塗らない画素のうち、消去の色と違う数。
    pub const fn stray_pixels(&self) -> usize {
        self.stray_pixels
    }

    /// 画像の全体を [`T3`] で比べた結果（記録用。合否には使わない）。
    pub const fn t3(&self) -> &PixelComparison {
        &self.t3
    }

    /// 合否。塗る画素が全部一致し、残りの画素が全部消去の色のときだけ真。
    pub const fn is_match(&self) -> bool {
        // `T3` は 1 要素の差 1 を通すので、完全一致の 2 つの数だけで決める。
        self.drawn_matched == self.drawn && self.stray_pixels == 0
    }
}

/// 比べを始められなかった理由。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum DrawGateCompareError {
    /// フレーム番号が [`DRAW_GATE_FRAME_COUNT`] 以上。
    FrameOutOfRange,
    /// 正解の画像を作れなかった。
    Reference(ReferenceError),
    /// 画像の長さが描画先の大きさと合わない。
    Input(PixelInputError),
    /// 画素の比べができなかった。
    Compare(PixelCompareError),
}

impl fmt::Display for DrawGateCompareError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FrameOutOfRange => write!(f, "the frame number is too large"),
            Self::Reference(e) => write!(f, "reference failed: {e}"),
            Self::Input(e) => write!(f, "invalid image: {e}"),
            Self::Compare(e) => write!(f, "comparison failed: {e}"),
        }
    }
}

impl std::error::Error for DrawGateCompareError {}

impl From<ReferenceError> for DrawGateCompareError {
    fn from(error: ReferenceError) -> Self {
        Self::Reference(error)
    }
}

impl From<PixelInputError> for DrawGateCompareError {
    fn from(error: PixelInputError) -> Self {
        Self::Input(error)
    }
}

impl From<PixelCompareError> for DrawGateCompareError {
    fn from(error: PixelCompareError) -> Self {
        Self::Compare(error)
    }
}

/// `actual`（行優先の `Rgba8Unorm`）を、行とフレームの正解と比べる。正解は中で作る。
pub fn compare_draw_frame(
    row: DrawGateRow,
    frame: u32,
    actual: &[u8],
) -> Result<DrawGateComparison, DrawGateCompareError> {
    if frame >= DRAW_GATE_FRAME_COUNT {
        return Err(DrawGateCompareError::FrameOutOfRange);
    }
    let (width, height) = (DRAW_GATE_WIDTH as usize, DRAW_GATE_HEIGHT as usize);
    // 長さの検査を、切り出すより先に行う。
    let actual_view = PixelView::new(actual, width, height)?;
    let reference = reference_image(row, frame)?;
    // 塗る画素は行優先の先頭に続くので、そこで 2 つに分けて高さ 1 の画像として比べる。
    let drawn = to_len(row.draws())?;
    let split = drawn * CHANNELS_PER_PIXEL;
    let rest = PIXEL_COUNT - drawn;
    let head = compare_pixels_exact(
        PixelView::new(&reference[..split], drawn, 1)?,
        PixelView::new(&actual[..split], drawn, 1)?,
    )?;
    let tail = compare_pixels_exact(
        PixelView::new(&reference[split..], rest, 1)?,
        PixelView::new(&actual[split..], rest, 1)?,
    )?;
    let t3 = compare_pixels(PixelView::new(&reference, width, height)?, actual_view, T3)?;
    Ok(DrawGateComparison {
        drawn,
        drawn_matched: head.compared() - head.mismatched(),
        stray_pixels: tail.mismatched(),
        t3,
    })
}

/// 検証の指定。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrawGateValidation {
    /// 検証あり（記録の綴りは `v`）。
    Enabled,
    /// 検証なし（記録の綴りは `n`）。
    Disabled,
}

/// 検証の指定を決められなかった理由。値は持たない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum DrawGateValidationError {
    /// 未設定・`"0"`・`"1"` のどれでもない値がある。
    UnknownValue,
    /// 有効の値と、無効の値か未設定が混ざっている。
    Mixed,
}

impl fmt::Display for DrawGateValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::UnknownValue => "a validation variable has an unknown value",
            Self::Mixed => "the validation variables are only partly enabled",
        })
    }
}

impl std::error::Error for DrawGateValidationError {}

impl DrawGateValidation {
    /// [`DRAW_GATE_VALIDATION_ENVS`] の並びの値から決める。
    ///
    /// 全部が `"1"` なら有効、全部が未設定か `"0"` なら無効。それ以外はエラー。
    /// プロセスの値は `&DRAW_GATE_VALIDATION_ENVS.map(std::env::var_os)` で渡す。
    pub fn from_values(values: &[Option<OsString>; 4]) -> Result<Self, DrawGateValidationError> {
        let mut enabled = 0;
        for value in values {
            match value.as_ref().map(|v| v.to_str()) {
                Some(Some("1")) => enabled += 1,
                None | Some(Some("0")) => {}
                Some(_) => return Err(DrawGateValidationError::UnknownValue),
            }
        }
        match enabled {
            0 => Ok(Self::Disabled),
            n if n == values.len() => Ok(Self::Enabled),
            _ => Err(DrawGateValidationError::Mixed),
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Enabled => "v",
            Self::Disabled => "n",
        }
    }
}

/// 腕の名前（記録の行に書く綴り）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrawGateArm {
    /// `B`
    B,
    /// `W1`
    W1,
    /// `W2`
    W2,
    /// `W3`
    W3,
    /// `D-plain`
    DPlain,
    /// `D-ind`
    DInd,
    /// `D-icb`
    DIcb,
}

impl DrawGateArm {
    /// 全部の腕。並びは固定。
    pub const ALL: [Self; 7] = [
        Self::B,
        Self::W1,
        Self::W2,
        Self::W3,
        Self::DPlain,
        Self::DInd,
        Self::DIcb,
    ];

    /// 記録の行に書く綴り。
    pub const fn name(self) -> &'static str {
        match self {
            Self::B => "B",
            Self::W1 => "W1",
            Self::W2 => "W2",
            Self::W3 => "W3",
            Self::DPlain => "D-plain",
            Self::DInd => "D-ind",
            Self::DIcb => "D-icb",
        }
    }

    /// 綴りが一致する腕。無ければ `None`。
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|arm| arm.name() == name)
    }
}

/// 記録の行を読めなかった理由。入力の文字列は持たない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum DrawGateRecordError {
    /// 印・欄の並び・値の綴りのどれかが書式と違う。
    Format,
    /// 値が、行と描画先の大きさから決まる上限を超えている。
    Range,
}

impl fmt::Display for DrawGateRecordError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Format => "the record line has the wrong format",
            Self::Range => "a record value is out of range",
        })
    }
}

impl std::error::Error for DrawGateRecordError {}

/// 1 フレーム分の記録の 1 行。書き出しは [`fmt::Display`]（改行なし）、読み取りは [`FromStr`]。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DrawGateRecord {
    arm: DrawGateArm,
    row: DrawGateRow,
    frame: u32,
    validation: DrawGateValidation,
    sha256: [u8; 32],
    drawn_matched: usize,
    stray_pixels: usize,
    near: usize,
    max_channel_diff: u8,
}

impl DrawGateRecord {
    /// 描いた画像 `actual` を正解と比べ、SHA-256 と件数の組を作る。比べの結果も返す。
    pub fn new(
        arm: DrawGateArm,
        row: DrawGateRow,
        frame: u32,
        validation: DrawGateValidation,
        actual: &[u8],
    ) -> Result<(Self, DrawGateComparison), DrawGateCompareError> {
        let comparison = compare_draw_frame(row, frame, actual)?;
        let record = Self {
            arm,
            row,
            frame,
            validation,
            sha256: sha256_bytes(actual),
            drawn_matched: comparison.drawn_matched(),
            stray_pixels: comparison.stray_pixels(),
            near: comparison.t3().near(),
            max_channel_diff: comparison.t3().max_channel_diff(),
        };
        Ok((record, comparison))
    }

    /// 腕。
    pub const fn arm(&self) -> DrawGateArm {
        self.arm
    }

    /// 行。
    pub const fn row(&self) -> DrawGateRow {
        self.row
    }

    /// フレーム番号。
    pub const fn frame(&self) -> u32 {
        self.frame
    }

    /// 検証の指定。
    pub const fn validation(&self) -> DrawGateValidation {
        self.validation
    }

    /// 描いた画像の SHA-256。
    pub const fn sha256(&self) -> [u8; 32] {
        self.sha256
    }

    /// 塗る画素のうち、正解と完全に一致した数。
    pub const fn drawn_matched(&self) -> usize {
        self.drawn_matched
    }

    /// 塗らない画素のうち、消去の色と違う数。
    pub const fn stray_pixels(&self) -> usize {
        self.stray_pixels
    }

    /// [`T3`] の比べで「内」と数えた画素の数。
    pub const fn near(&self) -> usize {
        self.near
    }

    /// チャネル差の最大。
    pub const fn max_channel_diff(&self) -> u8 {
        self.max_channel_diff
    }
}

impl fmt::Display for DrawGateRecord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{DRAW_GATE_RECORD_PREFIX}arm={} row={} frame={} validation={} sha256={} \
            drawn_matched={} stray={} near={} max_diff={}",
            self.arm.name(),
            self.row.name(),
            self.frame,
            self.validation.name(),
            hex(&self.sha256),
            self.drawn_matched,
            self.stray_pixels,
            self.near,
            self.max_channel_diff,
        )
    }
}

impl FromStr for DrawGateRecord {
    type Err = DrawGateRecordError;

    /// 印から始まる 1 行だけを受ける。[`fmt::Display`] の出力とバイト一致しない綴りは断る。
    fn from_str(line: &str) -> Result<Self, Self::Err> {
        use DrawGateRecordError::{Format, Range};

        let mut parts = line
            .strip_prefix(DRAW_GATE_RECORD_PREFIX)
            .ok_or(Format)?
            .split(' ');
        let mut field = |key: &str| {
            parts
                .next()
                .and_then(|part| part.strip_prefix(key))
                .and_then(|part| part.strip_prefix('='))
                .ok_or(Format)
        };
        let record = Self {
            arm: DrawGateArm::from_name(field("arm")?).ok_or(Format)?,
            row: DrawGateRow::from_name(field("row")?).ok_or(Format)?,
            frame: field("frame")?.parse().map_err(|_| Format)?,
            validation: match field("validation")? {
                "v" => DrawGateValidation::Enabled,
                "n" => DrawGateValidation::Disabled,
                _ => return Err(Format),
            },
            sha256: parse_digest(field("sha256")?).ok_or(Format)?,
            drawn_matched: field("drawn_matched")?.parse().map_err(|_| Format)?,
            stray_pixels: field("stray")?.parse().map_err(|_| Format)?,
            near: field("near")?.parse().map_err(|_| Format)?,
            max_channel_diff: field("max_diff")?.parse().map_err(|_| Format)?,
        };
        // 余りの欄、先頭の 0、`+` などは、書き直した行との違いで断る。
        if record.to_string() != line {
            return Err(Format);
        }
        let drawn = to_len(record.row.draws()).map_err(|_| Range)?;
        if record.frame >= DRAW_GATE_FRAME_COUNT
            || record.drawn_matched > drawn
            || record.stray_pixels > PIXEL_COUNT - drawn
            || record.near > PIXEL_COUNT
        {
            return Err(Range);
        }
        Ok(record)
    }
}
