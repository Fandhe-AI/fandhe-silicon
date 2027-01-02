//! 描画の比較の、Metal を直に呼ぶ腕のうち device に触れない部分（TASK-855 のポインタ）。
//!
//! 固定の MSL・腕の名前・行から作る描画の並び・間接描画の引数・間接コマンドバッファに記録する命令・
//! GPU が読む範囲の照らしを持つ。
//! macOS 向けの橋の module が `run_draw_gate_row` の中でここを使い、投入の前に範囲を照らす。
//! 試験 `tests/draw_gate.rs` はどの OS でも流れる。描き方と流し方は `docs/draw-gate.md`。

use std::ops::Range;

use fandhe_silicon_core::parity::draw_gate_inputs::{
    DRAW_GATE_DATA_STRIDE, DRAW_GATE_VERTEX_STRIDE, DrawGateArm, DrawGateRow,
};

use crate::ArmError;

/// 描画の MSL。頂点の入口は、定数で受ける形と instance の番号で引く形が、パイプラインの番号ごとにある。
///
/// 描画 i は行優先の添字 i の画素の中心を覆う。色は `draw_gate_color` と同じ規則で作る。
/// buffer 0 は頂点（16 バイトの要素）、buffer 1 は描画ごとの `[i, dyn]`。512 は描画先の幅と高さ。
pub const DRAW_GATE_MSL: &str = "#include <metal_stdlib>
using namespace metal;
struct Vertex { float2 offset; uint mark; uint pad; };
struct VertexOutput { float4 position [[position]]; float4 color [[flat]]; };
static VertexOutput draw_gate_vertex(uint pipeline, Vertex input, uint2 data) {
    uint i = data.x;
    uint dyn = data.y;
    float2 pixel = float2(float(i % 512u) + 0.5, float(i / 512u) + 0.5) + input.offset;
    uint combo = pipeline | (input.mark << 1);
    uint4 bytes = uint4(i & 255u, (i >> 8) & 255u,
        ((i >> 16) & 1u) | (combo << 1) | ((dyn & 31u) << 3),
        128u | ((dyn >> 5) << 2));
    VertexOutput out;
    out.position = float4(pixel.x / 512.0 * 2.0 - 1.0, 1.0 - pixel.y / 512.0 * 2.0, 0.0, 1.0);
    out.color = float4(bytes) / 255.0;
    return out;
}
vertex VertexOutput vs_constant_pipeline0(uint id [[vertex_id]],
    const device Vertex* vertices [[buffer(0)]],
    constant uint2& data [[buffer(1)]]) {
    return draw_gate_vertex(0u, vertices[id], data);
}
vertex VertexOutput vs_constant_pipeline1(uint id [[vertex_id]],
    const device Vertex* vertices [[buffer(0)]],
    constant uint2& data [[buffer(1)]]) {
    return draw_gate_vertex(1u, vertices[id], data);
}
vertex VertexOutput vs_instance_pipeline0(uint id [[vertex_id]],
    uint instance [[instance_id]],
    const device Vertex* vertices [[buffer(0)]],
    const device uint2* data [[buffer(1)]]) {
    return draw_gate_vertex(0u, vertices[id], data[instance]);
}
vertex VertexOutput vs_instance_pipeline1(uint id [[vertex_id]],
    uint instance [[instance_id]],
    const device Vertex* vertices [[buffer(0)]],
    const device uint2* data [[buffer(1)]]) {
    return draw_gate_vertex(1u, vertices[id], data[instance]);
}
fragment float4 fs_main(VertexOutput in [[stage_in]]) {
    return in.color;
}
";

/// [`DRAW_GATE_MSL`] のフラグメントの入口の名前。
pub const DRAW_GATE_FRAGMENT_ENTRY: &str = "fs_main";
/// 描画 1 件の頂点の数。開始の頂点は 0。
pub const DRAW_GATE_VERTEX_COUNT: u32 = 3;
/// 間接コマンドバッファの命令 1 件が束縛できる、頂点の段の buffer の数（番号は 0 と 1）。
pub const DRAW_GATE_COMMAND_VERTEX_BINDINGS: usize = 2;
/// 間接コマンドバッファの実行の命令 1 つで指定できる、命令の数の上限。
///
/// Metal の `executeCommandsInBuffer:withRange:` の条件（0x4000 以下）。
pub const DRAW_GATE_MAX_EXECUTION_RANGE: usize = 0x4000;
/// 間接描画の引数 1 件のバイト数（`u32` 4 個）。
pub const DRAW_GATE_INDIRECT_STRIDE: usize = 16;

/// Metal を直に呼ぶ腕。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetalDrawArm {
    /// 描画ごとに定数を渡して描く。
    Plain,
    /// 描画ごとに間接描画を呼ぶ。
    Indirect,
    /// 全部の描画を間接コマンドバッファに 1 回記録し、フレームごとに実行する。
    CommandBuffer,
}

impl MetalDrawArm {
    /// この型が持つ全部の腕。並びは固定。
    pub const ALL: [Self; 3] = [Self::Plain, Self::Indirect, Self::CommandBuffer];

    /// 記録の行に書く腕。
    pub const fn arm(self) -> DrawGateArm {
        match self {
            Self::Plain => DrawGateArm::DPlain,
            Self::Indirect => DrawGateArm::DInd,
            Self::CommandBuffer => DrawGateArm::DIcb,
        }
    }

    /// 記録の行の綴りが一致する腕。この型に無ければ `None`。
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|arm| arm.arm().name() == name)
    }

    /// [`DRAW_GATE_MSL`] の、パイプラインの番号ごとの頂点の入口の名前。
    pub const fn vertex_entries(self) -> [&'static str; 2] {
        match self {
            Self::Plain => ["vs_constant_pipeline0", "vs_constant_pipeline1"],
            Self::Indirect | Self::CommandBuffer => {
                ["vs_instance_pipeline0", "vs_instance_pipeline1"]
            }
        }
    }

    /// パイプラインを、間接コマンドバッファの命令から使える形で作るか。
    pub const fn supports_indirect_commands(self) -> bool {
        matches!(self, Self::CommandBuffer)
    }
}

/// 描画 1 件の組と、データの位置。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlannedDraw {
    /// パイプラインの番号（0 か 1）。
    pub pipeline: u8,
    /// 頂点バッファの番号（0 か 1）。
    pub vertex_buffer: u8,
    /// 描画ごとのデータの位置（8 バイト単位）。間接描画の開始の instance にもなる。
    pub data_position: u32,
}

/// 行の描画を、描画の順に並べる。エラー: 大きさがあふれる、または確保に失敗。
pub fn planned_draws(row: DrawGateRow) -> Result<Vec<PlannedDraw>, ArmError> {
    let count = usize::try_from(row.draws()).map_err(|_| ArmError::Overflow)?;
    let mut draws = Vec::new();
    draws
        .try_reserve_exact(count)
        .map_err(|_| ArmError::AllocationFailed)?;
    for index in 0..row.draws() {
        draws.push(PlannedDraw {
            pipeline: row.pipeline_index(index),
            vertex_buffer: row.vertex_buffer_index(index),
            data_position: row.data_position(index).ok_or(ArmError::LengthMismatch)?,
        });
    }
    Ok(draws)
}

/// 間接描画の引数。描画の順に、頂点の数・instance の数・開始の頂点・開始の instance。
///
/// エラー: 大きさがあふれる、または確保に失敗。
pub fn indirect_argument_bytes(draws: &[PlannedDraw]) -> Result<Vec<u8>, ArmError> {
    let len = draws
        .len()
        .checked_mul(DRAW_GATE_INDIRECT_STRIDE)
        .ok_or(ArmError::Overflow)?;
    let mut out = Vec::new();
    out.try_reserve_exact(len)
        .map_err(|_| ArmError::AllocationFailed)?;
    for draw in draws {
        for word in [DRAW_GATE_VERTEX_COUNT, 1, 0, draw.data_position] {
            out.extend_from_slice(&word.to_ne_bytes());
        }
    }
    Ok(out)
}

/// 間接コマンドバッファの命令 1 件に記録する値。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlannedCommand {
    /// パイプラインの番号（0 か 1）。
    pub pipeline: u8,
    /// 頂点バッファの番号（0 か 1）。
    pub vertex_buffer: u8,
    /// 開始の頂点。
    pub vertex_start: u32,
    /// 頂点の数。
    pub vertex_count: u32,
    /// instance の数。
    pub instance_count: u32,
    /// 開始の instance（描画ごとのデータの位置）。
    pub first_instance: u32,
}

/// 描画の順に、命令に記録する値を作る。命令の番号は描画の番号と同じ。エラー: 確保に失敗。
pub fn planned_commands(draws: &[PlannedDraw]) -> Result<Vec<PlannedCommand>, ArmError> {
    let mut out = Vec::new();
    out.try_reserve_exact(draws.len())
        .map_err(|_| ArmError::AllocationFailed)?;
    out.extend(draws.iter().map(|draw| PlannedCommand {
        pipeline: draw.pipeline,
        vertex_buffer: draw.vertex_buffer,
        vertex_start: 0,
        vertex_count: DRAW_GATE_VERTEX_COUNT,
        instance_count: 1,
        first_instance: draw.data_position,
    }));
    Ok(out)
}

/// 間接コマンドバッファの命令の件数と、各命令で GPU が読む範囲を照らす。
///
/// 命令は `draws` 件ちょうど（0 件は不可）で、どの命令もパイプラインと頂点バッファの番号が 0 か 1、
/// instance の数が 1、頂点の範囲が頂点バッファ（`vertex_len`）の中、開始の instance が `draws` 未満で
/// データのバッファ（`data_len`）の中でなければならない。
pub fn check_command_range(
    commands: &[PlannedCommand],
    draws: u32,
    vertex_len: usize,
    data_len: usize,
) -> Result<(), ArmError> {
    let expected = usize::try_from(draws).map_err(|_| ArmError::Overflow)?;
    if expected == 0 || commands.len() != expected {
        return Err(ArmError::LengthMismatch);
    }
    for command in commands {
        if command.pipeline > 1
            || command.vertex_buffer > 1
            || command.instance_count != 1
            || command.first_instance >= draws
        {
            return Err(ArmError::LengthMismatch);
        }
        check_vertex_range(command.vertex_start, command.vertex_count, vertex_len)?;
        // `first_instance < draws` なので、1 を足してもあふれない。
        check_elements(command.first_instance + 1, DRAW_GATE_DATA_STRIDE, data_len)?;
    }
    Ok(())
}

/// 命令 0 から `count` 件を、[`DRAW_GATE_MAX_EXECUTION_RANGE`] 以下の範囲に順に分ける。
///
/// どの範囲も空でなく、隙間と重なりはない。`count` が 0 なら範囲は無い。
pub fn execution_ranges(count: usize) -> impl Iterator<Item = Range<usize>> {
    (0..count)
        .step_by(DRAW_GATE_MAX_EXECUTION_RANGE)
        .map(move |start| {
            start
                ..start
                    .saturating_add(DRAW_GATE_MAX_EXECUTION_RANGE)
                    .min(count)
        })
}

/// 描画の順に、各描画の定数（`data` の中の、データの位置の 8 バイト）を写して返す。
///
/// エラー: 位置が `data` の外、大きさがあふれる、または確保に失敗。
pub fn constant_entries(
    data: &[u8],
    draws: &[PlannedDraw],
) -> Result<Vec<[u8; DRAW_GATE_DATA_STRIDE]>, ArmError> {
    let (entries, _) = data.as_chunks::<DRAW_GATE_DATA_STRIDE>();
    let mut out = Vec::new();
    out.try_reserve_exact(draws.len())
        .map_err(|_| ArmError::AllocationFailed)?;
    for draw in draws {
        let position = usize::try_from(draw.data_position).map_err(|_| ArmError::Overflow)?;
        out.push(*entries.get(position).ok_or(ArmError::LengthMismatch)?);
    }
    Ok(out)
}

/// `count` 個の要素（1 個 `stride` バイト）が、長さ `buffer_len` のバッファに収まるかを照らす。
fn check_elements(count: u32, stride: usize, buffer_len: usize) -> Result<(), ArmError> {
    let bytes = usize::try_from(count)
        .ok()
        .and_then(|count| count.checked_mul(stride))
        .ok_or(ArmError::Overflow)?;
    if bytes > buffer_len {
        return Err(ArmError::LengthMismatch);
    }
    Ok(())
}

/// 頂点の段が読む範囲（`start` から `count` 個の頂点）が、頂点バッファに収まるかを照らす。
pub fn check_vertex_range(start: u32, count: u32, buffer_len: usize) -> Result<(), ArmError> {
    let end = start.checked_add(count).ok_or(ArmError::Overflow)?;
    check_elements(end, DRAW_GATE_VERTEX_STRIDE, buffer_len)
}

/// 間接描画で GPU が読む範囲を照らす。
///
/// 引数の列 `arguments` は `draws` 件ちょうどで引数のバッファ（`arguments_len`）に収まり、どの引数も
/// instance の数が 1、頂点の範囲が頂点バッファ（`vertex_len`）の中、開始の instance が `draws` 未満で
/// データのバッファ（`data_len`）の中でなければならない。
pub fn check_indirect_range(
    arguments: &[u8],
    arguments_len: usize,
    draws: u32,
    vertex_len: usize,
    data_len: usize,
) -> Result<(), ArmError> {
    let expected = usize::try_from(draws)
        .ok()
        .and_then(|draws| draws.checked_mul(DRAW_GATE_INDIRECT_STRIDE))
        .ok_or(ArmError::Overflow)?;
    if arguments.len() != expected || expected > arguments_len {
        return Err(ArmError::LengthMismatch);
    }
    let (words, _) = arguments.as_chunks::<4>();
    let (arguments, _) = words.as_chunks::<4>();
    for argument in arguments {
        let [vertex_count, instance_count, vertex_start, first_instance] =
            argument.map(u32::from_ne_bytes);
        if instance_count != 1 || first_instance >= draws {
            return Err(ArmError::LengthMismatch);
        }
        check_vertex_range(vertex_start, vertex_count, vertex_len)?;
        // `first_instance < draws` なので、1 を足してもあふれない。
        check_elements(first_instance + 1, DRAW_GATE_DATA_STRIDE, data_len)?;
    }
    Ok(())
}

/// 画像の写しが書く範囲を照らす。1 画素は 4 バイト。
///
/// 行の幅 `bytes_per_row` は 1 行の画素を含み、行の幅 × `height` がバッファ（`buffer_len`）に収まること。
pub fn check_readback_range(
    width: usize,
    height: usize,
    bytes_per_row: usize,
    buffer_len: usize,
) -> Result<(), ArmError> {
    let row_bytes = width.checked_mul(4).ok_or(ArmError::Overflow)?;
    let total = bytes_per_row
        .checked_mul(height)
        .ok_or(ArmError::Overflow)?;
    if bytes_per_row < row_bytes || total > buffer_len {
        return Err(ArmError::LengthMismatch);
    }
    Ok(())
}
