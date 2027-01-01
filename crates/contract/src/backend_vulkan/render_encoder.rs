//! Vulkan の描画の記録先の作成と、描画の記録（TASK-872・TASK-873 のポインタ。説明は `docs/vulkan-render-encoder.md`）。
//!
//! 作成は、描画先を照らし、描画先の識別子と消去の値を device の記録先の表に入れる。描画は、引数を照らし、記録先の項目に
//! 描画の内容を足す。どちらも command buffer を作らず、描画の下位の API を呼ばない（ロストの確認は fence の状態を取得することがある）。

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use ash::vk;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    __BackendSharedEncoderCloser, ConstantBinding, PipelineHandle,
};
use fandhe_silicon_core::graphics::{DepthConfig, RenderEncoder};
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage, UsageRole};
use fandhe_silicon_core::render_target::RenderTargetHandle;

use super::render_pipeline::{
    COLOR_FORMATS, RENDER_DESC_SET_CAPACITY, RENDER_PUSH_CONSTANT_CAPACITY, RenderFacts,
};
use super::{
    BACKEND, RecordedBuffer, VulkanDevice, check_transfer_operand, check_transfer_usage, compute,
    unsupported,
};

/// `create_render_encoder` の消去の色。
pub(super) const DEFAULT_CLEAR_COLOR: [f32; 4] = [0.02, 0.02, 0.03, 1.0];

/// 頂点の定数の連結を置く大きさ。
const CONSTANT_STORAGE: usize = RENDER_PUSH_CONSTANT_CAPACITY as usize;

/// 定数の長さの整列。
const CONSTANT_ALIGN: usize = 4;

/// 定数の `slot` の上限。
const MAX_CONSTANT_SLOT: u32 = 30;

/// 頂点バッファの番号。定数の `slot` には使えない。
const VERTEX_BUFFER_SLOT: u32 = 0;

/// 描画先の表から引く、照らしに使う値。`depth` は深度の描画先だけが持つ。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct TargetFacts {
    /// `vk::Format` の値。`Format` は `Debug` を持たないので整数で持つ。
    pub(super) format: i32,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) depth: Option<DepthConfig>,
}

/// 記録先を作る入力。`depth` が `None` なら色だけの記録先。
pub(super) struct EncoderRequest<'a> {
    /// 失敗の値に載せる操作の名前。
    pub(super) op: &'static str,
    pub(super) color: &'a RenderTargetHandle,
    pub(super) depth: Option<&'a RenderTargetHandle>,
    pub(super) clear_color: [f32; 4],
}

/// 記録先が指す描画先。描画先は寿命を延ばさないので、使う側は表をもう一度引く。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct RecordedTarget {
    pub(super) id: u64,
    pub(super) generation: u64,
}

impl RecordedTarget {
    pub(super) fn of(handle: &RenderTargetHandle) -> Self {
        Self {
            id: handle.__backend_id(),
            generation: handle.__backend_generation(),
        }
    }
}

/// 記録先 1 つの内容。`depth` の設定は、作成で照らした時点の写し。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct RenderRecord {
    pub(super) color: RecordedTarget,
    /// 色の描画先の `vk::Format` の値。
    color_format: i32,
    pub(super) clear_color: [f32; 4],
    pub(super) depth: Option<(RecordedTarget, DepthConfig)>,
}

/// 頂点の段の定数を連結したもの。先頭の `len` バイトだけが値。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct DrawConstants {
    bytes: [u8; CONSTANT_STORAGE],
    len: usize,
}

impl DrawConstants {
    /// 値の部分。`len` は配列以下なので、全体へは落ちない。
    pub(super) fn as_bytes(&self) -> &[u8] {
        self.bytes.get(..self.len).unwrap_or(&self.bytes)
    }
}

/// 記録した描画 1 回分。インデックスなし。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct DrawRecord {
    pub(super) pipeline: u64,
    pub(super) vertex_buffer: RecordedBuffer,
    pub(super) vertex_count: u32,
    pub(super) constants: DrawConstants,
}

/// 開いている記録先 1 つ。
struct OpenEncoder {
    record: RenderRecord,
    /// 呼んだ順の描画。
    draws: Vec<DrawRecord>,
    /// `draws` が使う（パイプライン, 頂点バッファ）の組。上限の数え上げが、描画の回数に比例しないように持つ。
    pairs: BTreeSet<(u64, u64)>,
}

/// 記録先の表の中身。識別子は 1 から払い出し、項目を外した後も再利用しない。
#[derive(Default)]
struct RenderTable {
    last_id: u64,
    map: BTreeMap<u64, OpenEncoder>,
}

impl RenderTable {
    /// 記録先を表に入れて識別子を返す。識別子が尽きたら `None` で、表を変えない。
    fn insert(&mut self, record: RenderRecord) -> Option<u64> {
        let id = self.last_id.checked_add(1)?;
        self.last_id = id;
        let entry = OpenEncoder {
            record,
            draws: Vec::new(),
            pairs: BTreeSet::new(),
        };
        self.map.insert(id, entry);
        Some(id)
    }

    /// 記録先 `encoder` に描画を足す。`encoder` が無ければ `InvalidArgument`。
    ///
    /// 開いている全部の記録先と、終わっていない投入（`held` がその頂点バッファの識別子）で、`draw` のパイプラインが使う
    /// 別々の頂点バッファが、この描画を足すと `RENDER_DESC_SET_CAPACITY` を超えるときは `CapacityExceeded`。
    /// 組は描画パイプラインの記述子セット 1 つに当たる。数は表から導くので、記録先が表から外れるとその分も消える。
    fn push_draw(
        &mut self,
        op: &'static str,
        encoder: u64,
        draw: DrawRecord,
        held: &BTreeSet<u64>,
    ) -> Result<(), ContractError> {
        let buffer = draw.vertex_buffer.buffer_id;
        let used: BTreeSet<u64> = self
            .map
            .values()
            .flat_map(|entry| {
                entry
                    .pairs
                    .range((draw.pipeline, 0)..=(draw.pipeline, u64::MAX))
            })
            .map(|&(_, buffer)| buffer)
            .chain(held.iter().copied())
            .collect();
        let full = u32::try_from(used.len()).map_or(true, |used| used >= RENDER_DESC_SET_CAPACITY);
        let Some(entry) = self.map.get_mut(&encoder) else {
            return Err(unknown(op, "RenderEncoder"));
        };
        if full && !used.contains(&buffer) {
            return Err(ContractError::CapacityExceeded {
                op,
                backend: BACKEND,
                capacity: RENDER_DESC_SET_CAPACITY,
            });
        }
        entry.draws.push(draw);
        entry.pairs.insert((draw.pipeline, buffer));
        Ok(())
    }
}

/// 表に無い値を表す値。`kind` はハンドルの型の名前。
pub(super) fn unknown(op: &str, kind: &str) -> ContractError {
    ContractError::InvalidArgument(format!("{op}: {kind} is not in this device's table"))
}

/// 定数を `slot` の昇順に並べて連結する。渡した順に 1 件ずつ、`slot` が上限を超える、頂点バッファの番号、前の件と同じ、
/// 長さ 0、長さが 4 の倍数でない、の順に照らし、次に長さの合計が push constant の大きさを超えないことを照らす。
pub(super) fn join_constants(
    op: &str,
    constants: &[(u32, &[u8])],
) -> Result<DrawConstants, ContractError> {
    let invalid = |cause: String| ContractError::InvalidArgument(format!("{op}: {cause}"));
    let mut seen = BTreeSet::new();
    for &(slot, bytes) in constants {
        let cause = if slot > MAX_CONSTANT_SLOT {
            format!("constant slot {slot} exceeds the maximum slot")
        } else if slot == VERTEX_BUFFER_SLOT {
            format!("constant slot {slot} overlaps the vertex buffer slot")
        } else if !seen.insert(slot) {
            format!("duplicate constant slot {slot}")
        } else if bytes.is_empty() {
            format!("constant slot {slot} is empty")
        } else if !bytes.len().is_multiple_of(CONSTANT_ALIGN) {
            format!("constant slot {slot} length is not a multiple of {CONSTANT_ALIGN}")
        } else {
            continue;
        };
        return Err(invalid(cause));
    }
    let total = constants
        .iter()
        .try_fold(0_usize, |total, (_, bytes)| total.checked_add(bytes.len()))
        .filter(|&total| total <= CONSTANT_STORAGE)
        .ok_or_else(|| {
            invalid(format!(
                "constants exceed the {CONSTANT_STORAGE} bytes of the push constant range"
            ))
        })?;
    let mut ordered = constants.to_vec();
    ordered.sort_by_key(|(slot, _)| *slot);
    let mut joined = DrawConstants {
        bytes: [0; CONSTANT_STORAGE],
        len: total,
    };
    let parts = ordered.iter().flat_map(|(_, bytes)| bytes.iter());
    for (dst, src) in joined.bytes.iter_mut().zip(parts) {
        *dst = *src;
    }
    Ok(joined)
}

/// 描画が使う slot（頂点バッファの 0、続けて渡した定数の slot）と、パイプラインの `BindingLayout` の slot を照らす。
///
/// 使う列の重複、配置に無い slot、使わない slot の順に当て、最初の原因を `InvalidArgument` で返す。
/// 重複は [`join_constants`] を通った定数では起きないが、この関数だけでも断る。
fn check_draw_layout(
    op: &str,
    layout_slots: &[u32],
    constant_slots: &[u32],
) -> Result<(), ContractError> {
    let invalid = |cause: String| ContractError::InvalidArgument(format!("{op}: {cause}"));
    let used: Vec<u32> = std::iter::once(VERTEX_BUFFER_SLOT)
        .chain(constant_slots.iter().copied())
        .collect();
    let mut seen = BTreeSet::new();
    for &slot in &used {
        if !seen.insert(slot) {
            return Err(invalid(format!("duplicate slot in draw: {slot}")));
        }
    }
    if let Some(slot) = used.iter().find(|slot| !layout_slots.contains(slot)) {
        return Err(invalid(format!("slot {slot} is not in the binding layout")));
    }
    if let Some(slot) = layout_slots.iter().find(|slot| !seen.contains(slot)) {
        return Err(invalid(format!(
            "slot {slot} of the binding layout is not used by the draw"
        )));
    }
    Ok(())
}

/// 定数の合計がシェーダーの使うバイト数以上で、頂点の数 × 1 頂点のバイト数が頂点バッファの長さ以下であることを照らす。
///
/// 固定のシェーダーは頂点の番号の範囲を自分で照らさないので、後ろの照らしが、頂点バッファを超える読みを止める。
fn check_draw_sizes(
    op: &str,
    facts: &RenderFacts,
    constants: &DrawConstants,
    vertex_count: u32,
    buffer_len: u64,
) -> Result<(), ContractError> {
    let invalid = |cause: String| ContractError::InvalidArgument(format!("{op}: {cause}"));
    let needed_constants = facts.constant_bytes;
    if u32::try_from(constants.len).is_ok_and(|len| len < needed_constants) {
        return Err(invalid(format!(
            "constants total {} bytes is less than the {needed_constants} bytes the shader uses",
            constants.len
        )));
    }
    let needed = u64::from(vertex_count).checked_mul(facts.vertex_stride);
    if needed.is_none_or(|needed| needed > buffer_len) {
        return Err(invalid(format!(
            "vertex count {vertex_count} exceeds the vertex buffer length {buffer_len}"
        )));
    }
    Ok(())
}

/// パイプラインの色の形式と深度の有無が、記録先の描画先と合うことを照らす。
fn check_draw_formats(
    op: &str,
    record: &RenderRecord,
    depth_format: vk::Format,
) -> Result<(), ContractError> {
    let invalid = |cause: &str| ContractError::InvalidArgument(format!("{op}: {cause}"));
    if record.color_format != COLOR_FORMATS[0].as_raw() {
        return Err(invalid(
            "the color render target format does not match the pipeline",
        ));
    }
    if record.depth.is_some() != (depth_format != vk::Format::UNDEFINED) {
        return Err(invalid(
            "the depth render target does not match the pipeline",
        ));
    }
    Ok(())
}

/// device が持つ、開いている記録先の表。`RenderEncoder` の破棄の hook を兼ねる。
///
/// 錠は項目の挿入・削除と、描画を足すときの数え上げの間だけ取り、持つ間はほかの錠を取らず、記録先を破棄しない。記録先をどの錠の中で破棄しても待ち合わない。
/// 項目は Vulkan の handle を持たないので、device の破棄の後に記録先を破棄してもよい。
#[derive(Default)]
pub(super) struct OpenRenderEncoders {
    table: Mutex<RenderTable>,
}

impl OpenRenderEncoders {
    /// 表の錠を取る。poison されていても中身を使う。
    fn lock(&self) -> MutexGuard<'_, RenderTable> {
        self.table.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// 記録先 `id` の内容を返し、描画の列を取り出す。無ければ `None`。
    ///
    /// 項目と、上限に数える組は、記録先が破棄されるまで残す（投入の番号を付け終えるまで、ほかの記録先の描画がセットの上限を
    /// 超えないようにする）。
    pub(super) fn recorded(&self, id: u64) -> Option<(RenderRecord, Vec<DrawRecord>)> {
        let mut table = self.lock();
        let entry = table.map.get_mut(&id)?;
        Some((entry.record, std::mem::take(&mut entry.draws)))
    }

    /// 内容を表に入れ、破棄で項目を外す記録先を返す。識別子が尽きたら `None` で、表を変えない。
    fn open(
        self: &Arc<Self>,
        generation: u64,
        device_id: u64,
        record: RenderRecord,
    ) -> Option<RenderEncoder> {
        let id = self.lock().insert(record)?;
        let closer: Arc<dyn __BackendSharedEncoderCloser> = self.clone();
        Some(RenderEncoder::__backend_new_shared(
            generation, id, device_id, closer,
        ))
    }
}

impl __BackendSharedEncoderCloser for OpenRenderEncoders {
    /// 破棄された記録先の項目を外す。無ければ何もしない。
    fn close(&self, id: u64) {
        self.lock().map.remove(&id);
    }
}

/// 入力を照らし、表に入れる内容を返す。`find` は（世代, 識別子）から描画先の値を引く。
///
/// 照らす順は、2 つの handle の device の識別子（`DeviceMismatch`。`find` を呼ばない）、色と深度の順の表の引き、色の側が
/// 深度の描画先でないこと、深度の側が深度の描画先であること、大きさの一致、深度の消去の値が 0 以上 1 以下であること
/// （どれも `InvalidArgument`）。同じ描画先を両方に渡す形は、どちらかの側の種類の照らしに必ず当たる。
fn plan_record(
    request: &EncoderRequest<'_>,
    device_id: u64,
    find: impl Fn(u64, u64) -> Option<TargetFacts>,
) -> Result<RenderRecord, ContractError> {
    let op = request.op;
    let invalid = |cause: &str| ContractError::InvalidArgument(format!("{op}: {cause}"));
    if std::iter::once(request.color)
        .chain(request.depth)
        .any(|handle| handle.__backend_device_id() != device_id)
    {
        return Err(ContractError::DeviceMismatch);
    }
    let lookup = |handle: &RenderTargetHandle, unknown: &str| {
        find(handle.__backend_generation(), handle.__backend_id()).ok_or_else(|| invalid(unknown))
    };
    let color = lookup(request.color, "unknown color render target")?;
    let depth = match request.depth {
        Some(handle) => Some((
            RecordedTarget::of(handle),
            lookup(handle, "unknown depth render target")?,
        )),
        None => None,
    };
    if color.depth.is_some() {
        return Err(invalid("the color render target is a depth target"));
    }
    let depth = match depth {
        Some((target, facts)) => {
            let config = facts
                .depth
                .ok_or_else(|| invalid("the depth render target is not a depth target"))?;
            if (facts.width, facts.height) != (color.width, color.height) {
                return Err(invalid("the color and depth render targets differ in size"));
            }
            if !(0.0..=1.0).contains(&config.clear_value) {
                return Err(invalid("the depth clear value is outside 0 to 1"));
            }
            Some((target, config))
        }
        None => None,
    };
    Ok(RenderRecord {
        color: RecordedTarget::of(request.color),
        color_format: color.format,
        clear_color: request.clear_color,
        depth,
    })
}

/// 頂点バッファの用途に `STORAGE` があることを照らす。
fn check_vertex_usage(op: &str, usage: BufferUsage) -> Result<(), ContractError> {
    check_transfer_usage(op, usage, UsageRole::StorageBinding)
}

impl VulkanDevice {
    /// 記録先を作る。拒んだときは表を変えず、当たった値を載せた識別子 0 の記録先を返す。
    pub(super) fn make_render_encoder(&self, request: &EncoderRequest<'_>) -> RenderEncoder {
        self.open_render_encoder(request).unwrap_or_else(|error| {
            RenderEncoder::__backend_new_rejected(self.current_generation(), 0, self.id, error)
        })
    }

    /// `draw`・`draw_ex` の本体。引数を照らし、記録先の項目に描画を足す。描画の下位の API は呼ばない（最初のロストの確認と、
    /// 上限に当たったときの投入済みの表の回収は、fence の状態を取得することがある）。
    ///
    /// 照らす順は、ロスト、生成の門、3 つの値の device の識別子、記録先が持つ拒否の値、記録先・パイプライン・頂点バッファの
    /// 表、頂点バッファの用途、定数の形、`BindingLayout` の `slots`、大きさ、描画先の形式、パイプラインが使う頂点バッファの数（終わっていない投入の分を含む）。
    /// 記録先の表の錠は、ほかの錠と同時に持たない。
    /// 失敗したときは表を変えず、記録先は使える。
    pub(super) fn record_draw(
        &self,
        op: &'static str,
        encoder: &mut RenderEncoder,
        pipeline: &PipelineHandle,
        vertex_buffer: &BufferHandle,
        vertex_count: u32,
        constants: &[ConstantBinding<'_>],
    ) -> Result<(), ContractError> {
        self.check_not_lost()?;
        if !compute::PIPELINE_CREATION_ENABLED {
            return Err(unsupported(op));
        }
        if [
            encoder.__backend_device_id(),
            pipeline.__backend_device_id(),
            vertex_buffer.__backend_device_id(),
        ]
        .iter()
        .any(|&id| id != self.id)
        {
            return Err(ContractError::DeviceMismatch);
        }
        if let Some(rejected) = encoder.__backend_rejected() {
            return Err(rejected.clone());
        }
        let record = self
            .renders
            .lock()
            .map
            .get(&encoder.__backend_id())
            .map(|entry| entry.record)
            .ok_or_else(|| unknown(op, "RenderEncoder"))?;
        let (depth_format, layout_slots, facts) = self
            .pipelines
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .draw_info(pipeline.__backend_id())
            .ok_or_else(|| unknown(op, "PipelineHandle"))?;
        let buffer = {
            let buffers = self.lock();
            let operand = self.transfer_operand(&buffers, vertex_buffer);
            if !operand.generation_current {
                return Err(ContractError::InvalidArgument(format!(
                    "{op}: BufferHandle generation does not match this device"
                )));
            }
            // device の識別子は上で照らしたので、ここで当たるのは表と大きさ。
            check_transfer_operand(operand).map_err(|_| unknown(op, "BufferHandle"))?
        };
        // 頂点は storage buffer として読む。
        check_vertex_usage(op, buffer.usage)?;
        let given: Vec<(u32, &[u8])> = constants.iter().map(|c| (c.slot, c.bytes)).collect();
        let constants = join_constants(op, &given)?;
        let constant_slots: Vec<u32> = given.iter().map(|&(slot, _)| slot).collect();
        check_draw_layout(op, &layout_slots, &constant_slots)?;
        check_draw_sizes(op, facts, &constants, vertex_count, buffer.allocation_len)?;
        check_draw_formats(op, &record, depth_format)?;
        let draw = DrawRecord {
            pipeline: pipeline.__backend_id(),
            vertex_buffer: RecordedBuffer {
                buffer_id: buffer.buffer_id,
                generation: buffer.generation,
            },
            vertex_count,
            constants,
        };
        let push = |held: &BTreeSet<u64>| {
            self.renders
                .lock()
                .push_draw(op, encoder.__backend_id(), draw, held)
        };
        let recorded = push(&self.unfinished_draw_buffers(draw.pipeline, false));
        if !matches!(recorded, Err(ContractError::CapacityExceeded { .. })) {
            return recorded;
        }
        // 終わった投入を回収して数え直す。回収で観測したロストは、錠を放した後で移す。
        let held = self.unfinished_draw_buffers(draw.pipeline, true);
        self.settle_observed_loss()?;
        push(&held)
    }

    /// パイプライン `pipeline` で、終わっていない投入が使う頂点バッファの識別子。`reclaim` が真なら、数える前に投入済みの表を
    /// 回収する。錠は投入済みの表、パイプラインの表の順に取り、放してから戻る。
    fn unfinished_draw_buffers(&self, pipeline: u64, reclaim: bool) -> BTreeSet<u64> {
        let mut state = self.lock_submit();
        if reclaim {
            self.reclaim_submitted(&mut state);
        }
        let pipelines = self
            .pipelines
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        pipelines
            .render
            .get(&pipeline)
            .map(|objects| {
                objects.unfinished_buffers(|sequence| state.submissions.is_unfinished(sequence))
            })
            .unwrap_or_default()
    }

    /// ロスト、描画先の順に照らし、記録先を表に入れて返す。描画先の表の錠は、記録先の表の錠を取る前に放す。
    fn open_render_encoder(
        &self,
        request: &EncoderRequest<'_>,
    ) -> Result<RenderEncoder, ContractError> {
        self.check_not_lost()?;
        let record = {
            let buffers = self.lock();
            plan_record(request, self.id, |generation, id| {
                buffers.targets.facts(generation, id)
            })?
        };
        self.renders
            .open(self.current_generation(), self.id, record)
            .ok_or_else(|| ContractError::BackendFailure {
                op: request.op,
                backend: BACKEND,
                detail: "render encoder ids are exhausted".into(),
            })
    }
}

#[cfg(test)]
mod tests {
    use fandhe_silicon_core::graphics::{CompareFunction, DepthFormat};

    use super::*;

    const OP: &str = "op";
    const FORMAT: i32 = vk::Format::R8G8B8A8_UNORM.as_raw();
    const DEVICE: u64 = 3;
    const GENERATION: u64 = 5;
    const CLEAR: [f32; 4] = [1.0, 0.5, 0.0, 0.25];

    fn config(clear_value: f32) -> DepthConfig {
        DepthConfig {
            format: DepthFormat::Depth32Float,
            clear_value,
            compare: CompareFunction::LessEqual,
            write_enabled: false,
        }
    }

    /// 1・2 は 8×4 の色、3 は 8×4 の深度、4 は幅、5 は高さだけが違う深度。6 以降は、消去の値だけが違う 8×4 の深度。
    const CLEAR_VALUES: [f32; 8] = [
        0.0,
        1.0,
        -f32::MIN_POSITIVE,
        1.000_000_1,
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        -0.0,
    ];

    fn find(generation: u64, id: u64) -> Option<TargetFacts> {
        let (width, height, depth) = match id {
            1 | 2 => (8, 4, None),
            3 => (8, 4, Some(config(0.5))),
            4 => (9, 4, Some(config(0.5))),
            5 => (8, 5, Some(config(0.5))),
            _ => {
                let index = usize::try_from(id.checked_sub(6)?).ok()?;
                (8, 4, Some(config(*CLEAR_VALUES.get(index)?)))
            }
        };
        (generation == GENERATION).then_some(TargetFacts {
            format: FORMAT,
            width,
            height,
            depth,
        })
    }

    fn handle(id: u64) -> RenderTargetHandle {
        RenderTargetHandle::__backend_new(GENERATION, id, DEVICE)
    }

    fn plan(
        color: &RenderTargetHandle,
        depth: Option<&RenderTargetHandle>,
    ) -> Result<RenderRecord, ContractError> {
        let request = EncoderRequest {
            op: OP,
            color,
            depth,
            clear_color: CLEAR,
        };
        plan_record(&request, DEVICE, find)
    }

    fn rejected(cause: &str) -> ContractError {
        ContractError::InvalidArgument(format!("{OP}: {cause}"))
    }

    fn recorded(id: u64) -> RecordedTarget {
        RecordedTarget {
            id,
            generation: GENERATION,
        }
    }

    #[test]
    fn a_plan_holds_the_targets_the_clear_color_and_the_depth_config() {
        assert_eq!(
            plan(&handle(2), None),
            Ok(RenderRecord {
                color: recorded(2),
                color_format: FORMAT,
                clear_color: CLEAR,
                depth: None,
            })
        );
        assert_eq!(
            plan(&handle(1), Some(&handle(3))),
            Ok(RenderRecord {
                color: recorded(1),
                color_format: FORMAT,
                clear_color: CLEAR,
                depth: Some((recorded(3), config(0.5))),
            })
        );
        // 消去の色は照らさないので、0 以上 1 以下の外の有限値もそのまま入る。
        let color = handle(1);
        let request = EncoderRequest {
            op: OP,
            color: &color,
            depth: None,
            clear_color: [-1.0, 2.0, 0.5, 100.0],
        };
        assert_eq!(
            plan_record(&request, DEVICE, find).map(|record| record.clear_color),
            Ok(request.clear_color)
        );
    }

    #[test]
    fn a_target_of_another_device_is_rejected_before_any_lookup() {
        let foreign = |id| RenderTargetHandle::__backend_new(GENERATION, id, DEVICE + 1);
        for (color, depth) in [
            (foreign(1), None),
            (foreign(1), Some(handle(3))),
            (handle(99), Some(foreign(3))),
        ] {
            let request = EncoderRequest {
                op: OP,
                color: &color,
                depth: depth.as_ref(),
                clear_color: CLEAR,
            };
            let result = plan_record(&request, DEVICE, |_, _| panic!("must not look up"));
            assert_eq!(result, Err(ContractError::DeviceMismatch));
        }
    }

    #[test]
    fn an_unknown_target_names_its_side_color_first() {
        let stale = |id| RenderTargetHandle::__backend_new(GENERATION - 1, id, DEVICE);
        let color = Err(rejected("unknown color render target"));
        let depth = Err(rejected("unknown depth render target"));
        assert_eq!(plan(&handle(99), None), color);
        assert_eq!(plan(&stale(1), None), color);
        assert_eq!(plan(&handle(99), Some(&handle(98))), color);
        assert_eq!(plan(&handle(1), Some(&handle(98))), depth);
        assert_eq!(plan(&handle(1), Some(&stale(3))), depth);
        // 色の側の種類の誤りより、深度の側の表の引きが先に当たる。
        assert_eq!(plan(&handle(3), Some(&handle(98))), depth);
    }

    #[test]
    fn a_target_of_the_wrong_kind_is_rejected_on_either_side() {
        let color = Err(rejected("the color render target is a depth target"));
        let depth = Err(rejected("the depth render target is not a depth target"));
        assert_eq!(plan(&handle(3), None), color);
        assert_eq!(plan(&handle(3), Some(&handle(1))), color);
        assert_eq!(plan(&handle(3), Some(&handle(3))), color);
        assert_eq!(plan(&handle(1), Some(&handle(1))), depth);
        assert_eq!(plan(&handle(1), Some(&handle(2))), depth);
    }

    #[test]
    fn targets_that_differ_in_width_or_height_are_rejected() {
        for id in [4, 5] {
            assert_eq!(
                plan(&handle(1), Some(&handle(id))),
                Err(rejected(
                    "the color and depth render targets differ in size"
                ))
            );
        }
    }

    #[test]
    fn a_depth_clear_value_outside_zero_to_one_is_rejected() {
        for (id, value) in (6..).zip(CLEAR_VALUES) {
            let result = plan(&handle(1), Some(&handle(id)));
            if [0.0, 1.0].contains(&value) {
                assert!(result.is_ok(), "{value}: {result:?}");
            } else {
                assert_eq!(
                    result,
                    Err(rejected("the depth clear value is outside 0 to 1")),
                    "{value}"
                );
            }
        }
    }

    #[test]
    fn the_table_issues_ids_from_one_and_never_wraps() {
        let record = plan(&handle(1), None).unwrap();
        let mut table = RenderTable::default();
        assert_eq!(table.insert(record), Some(1));
        assert_eq!(table.insert(record), Some(2));
        table.last_id = u64::MAX;
        assert_eq!(table.insert(record), None);
        assert_eq!(table.last_id, u64::MAX);
        assert_eq!(table.map.keys().copied().collect::<Vec<_>>(), [1, 2]);
    }

    fn draw(pipeline: u64, buffer: u64) -> DrawRecord {
        DrawRecord {
            pipeline,
            vertex_buffer: RecordedBuffer {
                buffer_id: buffer,
                generation: GENERATION,
            },
            vertex_count: 3,
            constants: join_constants(OP, &[]).expect("no constants"),
        }
    }

    #[test]
    fn constants_are_joined_in_slot_order() {
        let joined = join_constants(OP, &[(2, &[9, 10, 11, 12]), (1, &[1, 2, 3, 4, 5, 6, 7, 8])])
            .expect("join");
        assert_eq!(joined.len, 12);
        assert_eq!(joined.bytes[..12], [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
        assert_eq!(joined.bytes[12..], [0; CONSTANT_STORAGE - 12]);
        assert_eq!(join_constants(OP, &[]).map(|joined| joined.len), Ok(0));
        assert_eq!(
            join_constants(OP, &[(30, &[7; 64])]).map(|joined| (joined.len, joined.bytes)),
            Ok((64, [7; 64]))
        );
    }

    #[test]
    fn malformed_constants_are_rejected_in_argument_order() {
        let four: &[u8] = &[0; 4];
        type Constants<'a> = &'a [(u32, &'a [u8])];
        let cases: [(Constants<'_>, &str); 8] = [
            (&[(31, four)], "constant slot 31 exceeds the maximum slot"),
            (
                &[(0, four)],
                "constant slot 0 overlaps the vertex buffer slot",
            ),
            (&[(1, four), (1, four)], "duplicate constant slot 1"),
            (&[(1, &[])], "constant slot 1 is empty"),
            (
                &[(1, &[0; 6])],
                "constant slot 1 length is not a multiple of 4",
            ),
            (&[(1, &[]), (0, four)], "constant slot 1 is empty"),
            (
                &[(1, &[0; 68])],
                "constants exceed the 64 bytes of the push constant range",
            ),
            (
                &[(1, &[0; 32]), (2, &[0; 36])],
                "constants exceed the 64 bytes of the push constant range",
            ),
        ];
        for (constants, cause) in cases {
            assert_eq!(join_constants(OP, constants), Err(rejected(cause)));
        }
    }

    #[test]
    fn vertex_count_and_constant_bytes_are_bounded_by_the_shader() {
        let facts = |constant_bytes| super::super::render_pipeline::test_facts(constant_bytes, 16);
        let joined = |len: usize| join_constants(OP, &[(1, &vec![0; len])]).expect("join");
        let none = join_constants(OP, &[]).expect("join");
        assert_eq!(check_draw_sizes(OP, &facts(0), &none, 3, 48), Ok(()));
        assert_eq!(check_draw_sizes(OP, &facts(0), &none, 0, 0), Ok(()));
        assert_eq!(check_draw_sizes(OP, &facts(64), &joined(64), 3, 48), Ok(()));
        assert_eq!(
            check_draw_sizes(OP, &facts(64), &joined(60), 3, 48),
            Err(rejected(
                "constants total 60 bytes is less than the 64 bytes the shader uses"
            ))
        );
        assert_eq!(
            check_draw_sizes(OP, &facts(0), &none, 3, 47),
            Err(rejected(
                "vertex count 3 exceeds the vertex buffer length 47"
            ))
        );
        // `u32` の上端でも、頂点の数とバイト数の積は回り込まない。
        assert!(check_draw_sizes(OP, &facts(0), &none, u32::MAX, u64::from(u32::MAX)).is_err());
    }

    #[test]
    fn layout_accepts_matching_slots() {
        assert_eq!(check_draw_layout(OP, &[0], &[]), Ok(()));
        assert_eq!(check_draw_layout(OP, &[0, 1], &[1]), Ok(()));
        assert_eq!(check_draw_layout(OP, &[2, 0, 1], &[2, 1]), Ok(()));
    }

    #[test]
    fn layout_rejects_a_used_slot_missing_from_the_layout() {
        assert_eq!(
            check_draw_layout(OP, &[0], &[5, 1]),
            Err(rejected("slot 5 is not in the binding layout"))
        );
        assert_eq!(
            check_draw_layout(OP, &[1], &[1]),
            Err(rejected("slot 0 is not in the binding layout"))
        );
    }

    #[test]
    fn layout_rejects_a_layout_slot_the_draw_does_not_use() {
        assert_eq!(
            check_draw_layout(OP, &[0, 3, 2], &[]),
            Err(rejected(
                "slot 3 of the binding layout is not used by the draw"
            ))
        );
    }

    #[test]
    fn layout_rejects_a_duplicate_used_slot() {
        assert_eq!(
            check_draw_layout(OP, &[0, 1], &[1, 1]),
            Err(rejected("duplicate slot in draw: 1"))
        );
        assert_eq!(
            check_draw_layout(OP, &[0], &[0]),
            Err(rejected("duplicate slot in draw: 0"))
        );
    }

    #[test]
    fn layout_reports_the_first_cause() {
        assert_eq!(
            check_draw_layout(OP, &[2], &[1, 1]),
            Err(rejected("duplicate slot in draw: 1"))
        );
        assert_eq!(
            check_draw_layout(OP, &[0, 2], &[1]),
            Err(rejected("slot 1 is not in the binding layout"))
        );
    }

    #[test]
    fn layout_messages_start_with_the_operation_name() {
        for op in ["draw", "draw_ex"] {
            assert_eq!(
                check_draw_layout(op, &[0, 1], &[]),
                Err(ContractError::InvalidArgument(format!(
                    "{op}: slot 1 of the binding layout is not used by the draw"
                )))
            );
        }
    }

    #[test]
    fn the_target_formats_must_match_the_pipeline() {
        let color = plan(&handle(1), None).unwrap();
        let paired = plan(&handle(1), Some(&handle(3))).unwrap();
        let none = vk::Format::UNDEFINED;
        let depth = vk::Format::D32_SFLOAT;
        assert_eq!(check_draw_formats(OP, &color, none), Ok(()));
        assert_eq!(check_draw_formats(OP, &paired, depth), Ok(()));
        let wrong_depth = Err(rejected(
            "the depth render target does not match the pipeline",
        ));
        assert_eq!(check_draw_formats(OP, &color, depth), wrong_depth);
        assert_eq!(check_draw_formats(OP, &paired, none), wrong_depth);
        for format in [vk::Format::B8G8R8A8_UNORM, vk::Format::R32G32B32A32_SFLOAT] {
            let color_format = format.as_raw();
            let record = RenderRecord {
                color_format,
                ..color
            };
            assert_eq!(
                check_draw_formats(OP, &record, none),
                Err(rejected(
                    "the color render target format does not match the pipeline"
                ))
            );
        }
    }

    #[test]
    fn the_vertex_buffer_needs_the_storage_usage() {
        assert_eq!(check_vertex_usage(OP, BufferUsage::STORAGE), Ok(()));
        assert!(check_vertex_usage(OP, BufferUsage::VERTEX).is_err());
    }

    /// 上限は、開いている全部の記録先で、パイプラインごとの別々の頂点バッファを数える。
    #[test]
    fn a_pipeline_holds_at_most_the_capacity_of_vertex_buffers() {
        let record = plan(&handle(1), None).unwrap();
        let mut table = RenderTable::default();
        let first = table.insert(record).unwrap();
        let second = table.insert(record).unwrap();
        let capacity = u64::from(RENDER_DESC_SET_CAPACITY);
        let none = BTreeSet::new();
        for buffer in 0..capacity {
            let encoder = if buffer % 2 == 0 { first } else { second };
            assert_eq!(table.push_draw(OP, encoder, draw(1, buffer), &none), Ok(()));
        }
        let full = Err(ContractError::CapacityExceeded {
            op: OP,
            backend: BACKEND,
            capacity: RENDER_DESC_SET_CAPACITY,
        });
        assert_eq!(table.push_draw(OP, first, draw(1, capacity), &none), full);
        assert_eq!(table.map[&first].draws.len(), 16);
        // 使っている組は、どの記録先からも足せる。ほかのパイプラインは別に数える。
        assert_eq!(table.push_draw(OP, first, draw(1, 1), &none), Ok(()));
        assert_eq!(table.push_draw(OP, first, draw(2, capacity), &none), Ok(()));
        assert_eq!(table.map[&first].draws.len(), 18);
        // 記録先が表から外れると、その分の数も消える。
        table.map.remove(&second);
        assert_eq!(table.push_draw(OP, first, draw(1, capacity), &none), Ok(()));
        assert_eq!(
            table.push_draw(OP, second, draw(1, 0), &none),
            Err(rejected("RenderEncoder is not in this device's table"))
        );
    }

    /// 終わっていない投入の頂点バッファも数える。記録先にも投入にもある識別子は 1 つと数え、足せる。
    #[test]
    fn the_capacity_counts_the_buffers_of_unfinished_submissions() {
        let mut table = RenderTable::default();
        let id = table.insert(plan(&handle(1), None).unwrap()).unwrap();
        let capacity = u64::from(RENDER_DESC_SET_CAPACITY);
        let held: BTreeSet<u64> = (1..capacity).collect();
        for buffer in [capacity, 1, capacity] {
            assert_eq!(table.push_draw(OP, id, draw(1, buffer), &held), Ok(()));
        }
        assert_eq!(
            table.push_draw(OP, id, draw(1, capacity + 1), &held),
            Err(ContractError::CapacityExceeded {
                op: OP,
                backend: BACKEND,
                capacity: RENDER_DESC_SET_CAPACITY,
            })
        );
        let less = (3..capacity).collect();
        assert_eq!(
            table.push_draw(OP, id, draw(1, capacity + 1), &less),
            Ok(())
        );
    }

    /// 記録先を捨てると、その記録先の項目だけが表から外れ、識別子は使い回さない。hook を外した記録先は項目を残す。
    #[test]
    fn a_dropped_encoder_leaves_the_table() {
        let record = plan(&handle(1), None).unwrap();
        let open = Arc::new(OpenRenderEncoders::default());
        let ids = |open: &OpenRenderEncoders| open.lock().map.keys().copied().collect::<Vec<_>>();
        let make = || open.open(GENERATION, DEVICE, record).expect("open");
        let first = make();
        let second = make();
        assert_eq!(first.__backend_generation(), GENERATION);
        assert_eq!(first.__backend_device_id(), DEVICE);
        assert_eq!(first.__backend_rejected(), None);
        assert_eq!(ids(&open), [1, 2]);
        drop(first);
        assert_eq!(ids(&open), [2]);
        let mut third = make();
        assert_eq!(third.__backend_id(), 3);
        third.__backend_disarm_closer();
        drop(third);
        assert_eq!(ids(&open), [2, 3]);
        // device が持つ側を先に手放しても、記録先の破棄は表を引ける。
        let weak = Arc::downgrade(&open);
        drop(open);
        assert_eq!(ids(&weak.upgrade().expect("kept by the encoder")), [2, 3]);
        drop(second);
        assert!(weak.upgrade().is_none());
    }
}

/// 公開の口から記録先を作って描画を覚える、device の要る試験。
#[cfg(test)]
mod device_tests {
    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{DeviceOwnership, DeviceRequest, Profile};
    use fandhe_silicon_core::execution::CommandQueue;
    use fandhe_silicon_core::graphics::{CompareFunction, DepthFormat, GraphicsOps, PixelFormat};
    use fandhe_silicon_core::memory::MemoryOps;

    use super::super::compute::pipeline_device_tests::create as create_compute;
    use super::super::render_pipeline::render_pipeline_device_tests::{
        admitted_render, admitted_render_with_slots,
    };
    use super::super::{GroupState, open_device};
    use super::*;
    use std::time::{Duration, Instant};

    const CLEAR: [f32; 4] = [1.0, 0.0, 0.5, 0.25];

    fn open() -> VulkanDevice {
        open_device(&DeviceRequest {
            backend: BackendKind::Vulkan,
            profile: Profile::Graphics,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("open_device")
    }

    fn color(device: &VulkanDevice) -> RenderTargetHandle {
        device
            .create_offscreen_target(64, 32, PixelFormat::Rgba8Unorm)
            .expect("create_offscreen_target")
    }

    fn config(clear_value: f32) -> DepthConfig {
        DepthConfig {
            format: DepthFormat::Depth32Float,
            clear_value,
            compare: CompareFunction::Less,
            write_enabled: true,
        }
    }

    fn pair(
        device: &VulkanDevice,
        height: u32,
        clear_value: f32,
    ) -> (RenderTargetHandle, RenderTargetHandle) {
        device
            .create_offscreen_target_with_depth(
                64,
                height,
                PixelFormat::Rgba8Unorm,
                config(clear_value),
            )
            .expect("create_offscreen_target_with_depth")
    }

    /// 表にある、記録先の内容。
    fn record(device: &VulkanDevice, encoder: &RenderEncoder) -> Option<RenderRecord> {
        device
            .renders
            .lock()
            .map
            .get(&encoder.__backend_id())
            .map(|entry| entry.record)
    }

    /// 拒んだ記録先の形（識別子 0・自分の device）を照らし、持つ値を返す。
    fn rejection(device: &VulkanDevice, encoder: &RenderEncoder) -> ContractError {
        assert_eq!(encoder.__backend_id(), 0);
        assert_eq!(encoder.__backend_device_id(), device.id);
        encoder.__backend_rejected().expect("rejected").clone()
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    fn both_entry_points_record_their_targets_and_clear_values() {
        let device = open();
        let single = color(&device);
        let (paired, depth) = pair(&device, 32, 0.25);
        let first = device.create_render_encoder(&single);
        let second = device.create_render_encoder_with_depth(&paired, &depth, CLEAR);
        for (encoder, id) in [(&first, 1), (&second, 2)] {
            assert_eq!(encoder.__backend_rejected(), None);
            assert_eq!(encoder.__backend_id(), id);
            assert_eq!(encoder.__backend_device_id(), device.id);
            assert_eq!(encoder.__backend_generation(), device.current_generation());
        }
        assert_eq!(
            record(&device, &first),
            Some(RenderRecord {
                color: RecordedTarget::of(&single),
                color_format: vk::Format::R8G8B8A8_UNORM.as_raw(),
                clear_color: [0.02, 0.02, 0.03, 1.0],
                depth: None,
            })
        );
        assert_eq!(
            record(&device, &second),
            Some(RenderRecord {
                color: RecordedTarget::of(&paired),
                color_format: vk::Format::R8G8B8A8_UNORM.as_raw(),
                clear_color: CLEAR,
                depth: Some((RecordedTarget::of(&depth), config(0.25))),
            })
        );
        drop(first);
        assert_eq!(device.renders.lock().map.len(), 1);
        drop(second);
        assert!(device.renders.lock().map.is_empty());
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    fn rejected_encoders_hold_the_value_and_take_no_id() {
        let device = open();
        let other = open();
        let single = color(&device);
        let (paired, depth) = pair(&device, 32, 1.0);
        let (_, taller) = pair(&device, 33, 1.0);
        let (_, out_of_range) = pair(&device, 32, 1.5);
        let released = color(&device);
        let released_copy = RenderTargetHandle::__backend_new(
            released.__backend_generation(),
            released.__backend_id(),
            released.__backend_device_id(),
        );
        device.destroy_offscreen_target(released);

        let foreign = color(&other);
        for encoder in [
            device.create_render_encoder(&foreign),
            device.create_render_encoder_with_depth(&foreign, &depth, CLEAR),
        ] {
            assert_eq!(rejection(&device, &encoder), ContractError::DeviceMismatch);
        }
        let one = "create_render_encoder";
        let two = "create_render_encoder_with_depth";
        for (encoder, op, cause) in [
            (
                device.create_render_encoder(&released_copy),
                one,
                "unknown color render target",
            ),
            (
                device.create_render_encoder(&depth),
                one,
                "the color render target is a depth target",
            ),
            (
                device.create_render_encoder_with_depth(&paired, &single, CLEAR),
                two,
                "the depth render target is not a depth target",
            ),
            (
                device.create_render_encoder_with_depth(&paired, &taller, CLEAR),
                two,
                "the color and depth render targets differ in size",
            ),
            (
                device.create_render_encoder_with_depth(&paired, &out_of_range, CLEAR),
                two,
                "the depth clear value is outside 0 to 1",
            ),
        ] {
            assert_eq!(
                rejection(&device, &encoder),
                ContractError::InvalidArgument(format!("{op}: {cause}"))
            );
        }
        assert!(device.renders.lock().map.is_empty());
        // 拒んだ後も続けて作れて、識別子は飛ばない。
        let kept = device.create_render_encoder(&single);
        assert_eq!(kept.__backend_id(), 1);

        device.renders.lock().last_id = u64::MAX;
        assert_eq!(
            rejection(&device, &device.create_render_encoder(&single)),
            ContractError::BackendFailure {
                op: one,
                backend: BACKEND,
                detail: "render encoder ids are exhausted".into(),
            }
        );
        assert_eq!(device.renders.lock().map.len(), 1);
    }

    /// 記録先は描画先の寿命を延ばさない。記録先を残したまま描画先と device を破棄でき、破棄した描画先の記録先は投入できない。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn an_open_encoder_does_not_keep_its_target() {
        let device = open();
        let target = color(&device);
        let recorded = RecordedTarget::of(&target);
        let encoder = device.create_render_encoder(&target);
        device.destroy_offscreen_target(target);
        let find = |t: RecordedTarget| device.lock().targets.facts(t.generation, t.id);
        assert_eq!(find(recorded), None);
        assert_eq!(record(&device, &encoder).map(|r| r.color), Some(recorded));
        assert_eq!(
            device.submit_render(encoder, &[]).err(),
            Some(ContractError::InvalidArgument(
                "submit_render: a recorded render target was destroyed before submit".into()
            ))
        );
        assert!(device.renders.lock().map.is_empty());
        let left = device.create_render_encoder(&color(&device));
        assert_eq!(left.__backend_rejected(), None);
        drop(device);
        drop(left);
    }

    /// 3 頂点分の頂点バッファ。
    fn vertices(device: &VulkanDevice, usage: BufferUsage) -> BufferHandle {
        device.allocate(48, usage).expect("allocate")
    }

    /// 表にある、記録先の描画。
    fn draws(device: &VulkanDevice, encoder: &RenderEncoder) -> Vec<DrawRecord> {
        device.renders.lock().map[&encoder.__backend_id()]
            .draws
            .clone()
    }

    fn recorded_draw(
        pipeline: &PipelineHandle,
        buffer: &BufferHandle,
        vertex_count: u32,
        constants: &[(u32, &[u8])],
    ) -> DrawRecord {
        DrawRecord {
            pipeline: pipeline.__backend_id(),
            vertex_buffer: RecordedBuffer {
                buffer_id: buffer.__backend_id(),
                generation: buffer.__backend_generation(),
            },
            vertex_count,
            constants: join_constants("test", constants).expect("join"),
        }
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    fn draw_and_draw_ex_record_in_call_order() {
        let device = open();
        let plain = admitted_render(&device, true, None);
        let transform = admitted_render(&device, false, None);
        let buffer = vertices(&device, BufferUsage::STORAGE);
        let mut encoder = device.create_render_encoder(&color(&device));
        let matrix = [7_u8; 64];
        let constants = [ConstantBinding::new(1, &matrix)];
        assert_eq!(device.draw(&mut encoder, &plain, &buffer, 3), Ok(()));
        assert_eq!(
            device.draw_ex(&mut encoder, &transform, &buffer, 2, &constants),
            Ok(())
        );
        assert_eq!(
            draws(&device, &encoder),
            [
                recorded_draw(&plain, &buffer, 3, &[]),
                recorded_draw(&transform, &buffer, 2, &[(1, &matrix)]),
            ]
        );
    }

    /// 前の照らしに当たる値は、後の照らしに当たる値と一緒に渡しても、前の失敗を返す。拒んだ描画は覚えない。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn rejected_draws_record_nothing_and_leave_the_encoder_usable() {
        let device = open();
        let other = open();
        let plain = admitted_render(&device, true, None);
        let transform = admitted_render(&device, false, None);
        let with_depth = admitted_render(&device, true, Some(DepthFormat::Depth32Float));
        let compute = create_compute(&device, &[0]).expect("create_pipeline");
        let buffer = vertices(&device, BufferUsage::STORAGE);
        let vertex_only = vertices(&device, BufferUsage::VERTEX);
        // 表に無い識別子のハンドル。
        let unknown_buffer = BufferHandle::__backend_new(
            buffer.__backend_generation(),
            u64::MAX,
            device.id,
            48,
            BufferUsage::STORAGE,
        );
        let mut encoder = device.create_render_encoder(&color(&device));
        let invalid = |cause: &str| Err(ContractError::InvalidArgument(format!("draw: {cause}")));

        let foreign_pipeline = admitted_render(&other, true, None);
        let foreign_buffer = vertices(&other, BufferUsage::STORAGE);
        let foreign_target = color(&other);
        let mut foreign_encoder = other.create_render_encoder(&foreign_target);
        // この device が拒否の値を持たせた記録先。値は、device の識別子の照らしが返す値と違うものにする。
        let (_, depth_target) = pair(&device, 32, 1.0);
        let mut rejected = device.create_render_encoder(&depth_target);
        let mismatch = Err(ContractError::DeviceMismatch);
        assert_eq!(
            device.draw(&mut foreign_encoder, &plain, &buffer, 3),
            mismatch
        );
        assert_eq!(
            device.draw(&mut encoder, &foreign_pipeline, &buffer, 3),
            mismatch
        );
        assert_eq!(
            device.draw(&mut encoder, &plain, &foreign_buffer, 3),
            mismatch
        );
        assert_eq!(
            device.draw(&mut rejected, &foreign_pipeline, &buffer, 3),
            mismatch
        );
        // 記録先が持つ拒否の値は、表の引きより先に、そのまま返る。
        assert_eq!(
            device.draw(&mut rejected, &compute, &unknown_buffer, 3),
            Err(ContractError::InvalidArgument(
                "create_render_encoder: the color render target is a depth target".into()
            ))
        );

        assert_eq!(
            device.draw(&mut encoder, &compute, &unknown_buffer, 3),
            invalid("PipelineHandle is not in this device's table")
        );
        assert_eq!(
            device.draw(&mut encoder, &plain, &unknown_buffer, 3),
            invalid("BufferHandle is not in this device's table")
        );
        let stale_buffer = BufferHandle::__backend_new(
            buffer.__backend_generation() + 1,
            buffer.__backend_id(),
            device.id,
            48,
            BufferUsage::STORAGE,
        );
        assert_eq!(
            device.draw(&mut encoder, &plain, &stale_buffer, 3),
            invalid("BufferHandle generation does not match this device")
        );
        assert_eq!(
            device.draw(&mut encoder, &transform, &vertex_only, 3),
            check_vertex_usage("draw", BufferUsage::VERTEX)
        );
        assert_eq!(
            device.draw(&mut encoder, &transform, &buffer, 4),
            invalid("slot 1 of the binding layout is not used by the draw")
        );
        let short = [ConstantBinding::new(1, &[0; 60])];
        assert_eq!(
            device.draw_ex(&mut encoder, &transform, &buffer, 4, &short),
            Err(ContractError::InvalidArgument(
                "draw_ex: constants total 60 bytes is less than the 64 bytes the shader uses"
                    .into()
            ))
        );
        assert_eq!(
            device.draw(&mut encoder, &with_depth, &buffer, 4),
            invalid("vertex count 4 exceeds the vertex buffer length 48")
        );
        assert_eq!(
            device.draw(&mut encoder, &with_depth, &buffer, 3),
            invalid("the depth render target does not match the pipeline")
        );
        let overlapping = [ConstantBinding::new(0, &[0; 4])];
        assert_eq!(
            device.draw_ex(&mut encoder, &plain, &buffer, 3, &overlapping),
            Err(ContractError::InvalidArgument(
                "draw_ex: constant slot 0 overlaps the vertex buffer slot".into()
            ))
        );
        assert_eq!(draws(&device, &encoder), []);
        assert_eq!(device.draw(&mut encoder, &plain, &buffer, 3), Ok(()));
        assert_eq!(draws(&device, &encoder).len(), 1);

        // 表に無い記録先は、パイプラインとバッファの引きより先に拒む。
        device.renders.lock().map.remove(&encoder.__backend_id());
        assert_eq!(
            device.draw(&mut encoder, &compute, &unknown_buffer, 3),
            invalid("RenderEncoder is not in this device's table")
        );
    }

    /// `slots` との違いで断る描画は何も覚えず、同じ記録先へ続けて描ける。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn draws_that_do_not_match_the_layout_record_nothing() {
        let device = open();
        let buffer = vertices(&device, BufferUsage::STORAGE);
        let matrix = [7_u8; 64];
        let first = [ConstantBinding::new(1, &matrix)];
        let second = [ConstantBinding::new(2, &matrix)];
        let invalid = |cause: &str| Err(ContractError::InvalidArgument(cause.into()));
        for depth in [None, Some(DepthFormat::Depth32Float)] {
            let plain = admitted_render(&device, true, depth);
            let transform = admitted_render(&device, false, depth);
            let mut encoder = match depth {
                None => device.create_render_encoder(&color(&device)),
                Some(_) => {
                    let (target, depth_target) = pair(&device, 32, 1.0);
                    device.create_render_encoder_with_depth(&target, &depth_target, CLEAR)
                }
            };
            let nothing_recorded = |encoder: &RenderEncoder| {
                assert_eq!(draws(&device, encoder), []);
                assert!(
                    device.renders.lock().map[&encoder.__backend_id()]
                        .pairs
                        .is_empty()
                );
            };

            assert_eq!(
                device.draw_ex(&mut encoder, &plain, &buffer, 3, &first),
                invalid("draw_ex: slot 1 is not in the binding layout")
            );
            nothing_recorded(&encoder);
            assert_eq!(
                device.draw_ex(&mut encoder, &transform, &buffer, 3, &second),
                invalid("draw_ex: slot 2 is not in the binding layout")
            );
            nothing_recorded(&encoder);
            assert_eq!(
                device.draw(&mut encoder, &transform, &buffer, 3),
                invalid("draw: slot 1 of the binding layout is not used by the draw")
            );
            nothing_recorded(&encoder);
            assert_eq!(
                device.draw_ex(&mut encoder, &transform, &buffer, 3, &[]),
                invalid("draw_ex: slot 1 of the binding layout is not used by the draw")
            );
            nothing_recorded(&encoder);

            assert_eq!(device.draw(&mut encoder, &plain, &buffer, 3), Ok(()));
            assert_eq!(
                device.draw_ex(&mut encoder, &transform, &buffer, 3, &first),
                Ok(())
            );
            assert_eq!(
                draws(&device, &encoder),
                [
                    recorded_draw(&plain, &buffer, 3, &[]),
                    recorded_draw(&transform, &buffer, 3, &[(1, &matrix)]),
                ]
            );
        }
    }

    /// `slots` の照らしは、用途と定数の照らしの後、大きさと描画先の形式の照らしの前に当たる。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn the_layout_check_comes_after_the_constants_and_before_the_sizes() {
        let device = open();
        let plain = admitted_render(&device, true, None);
        let transform = admitted_render(&device, false, None);
        let buffer = vertices(&device, BufferUsage::STORAGE);
        let vertex_only = vertices(&device, BufferUsage::VERTEX);
        let mut encoder = device.create_render_encoder(&color(&device));
        let (paired, depth) = pair(&device, 32, 1.0);
        let mut with_depth = device.create_render_encoder_with_depth(&paired, &depth, CLEAR);
        let bytes = [0_u8; 68];
        let one = [ConstantBinding::new(1, &bytes[..4])];
        let uneven = [ConstantBinding::new(1, &bytes[..3])];
        let long = [ConstantBinding::new(1, &bytes)];
        let two = [ConstantBinding::new(2, &bytes[..4])];
        let invalid =
            |cause: &str| Err(ContractError::InvalidArgument(format!("draw_ex: {cause}")));
        let outside = invalid("slot 1 is not in the binding layout");

        assert_eq!(
            device.draw_ex(&mut encoder, &plain, &vertex_only, 3, &one),
            check_vertex_usage("draw_ex", BufferUsage::VERTEX)
        );
        assert_eq!(
            device.draw_ex(&mut encoder, &plain, &buffer, 3, &uneven),
            invalid("constant slot 1 length is not a multiple of 4")
        );
        assert_eq!(
            device.draw_ex(&mut encoder, &plain, &buffer, 3, &long),
            invalid("constants exceed the 64 bytes of the push constant range")
        );
        // 定数の不足にも当たる。
        assert_eq!(
            device.draw_ex(&mut encoder, &transform, &buffer, 3, &two),
            invalid("slot 2 is not in the binding layout")
        );
        // 頂点の数の超過にも当たる。
        assert_eq!(
            device.draw_ex(&mut encoder, &plain, &buffer, 4, &one),
            outside
        );
        // 深度の有無の違いにも当たる。
        assert_eq!(
            device.draw_ex(&mut with_depth, &plain, &buffer, 3, &one),
            outside
        );
        for encoder in [&encoder, &with_depth] {
            assert_eq!(draws(&device, encoder), []);
        }
    }

    /// 定数の合計は 64 バイトちょうどまで記録し、超えた描画は覚えない。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn constants_fill_the_push_constant_range_but_do_not_exceed_it() {
        let device = open();
        let transform = admitted_render_with_slots(&device, false, &[0, 1, 2], None);
        let buffer = vertices(&device, BufferUsage::STORAGE);
        let mut encoder = device.create_render_encoder(&color(&device));
        let (low, high) = ([1_u8; 32], [2_u8; 36]);
        let full = [
            ConstantBinding::new(1, &low),
            ConstantBinding::new(2, &high[..32]),
        ];
        let over = [
            ConstantBinding::new(1, &low),
            ConstantBinding::new(2, &high),
        ];
        let recorded = recorded_draw(&transform, &buffer, 3, &[(1, &low), (2, &high[..32])]);

        assert_eq!(
            device.draw_ex(&mut encoder, &transform, &buffer, 3, &full),
            Ok(())
        );
        assert_eq!(draws(&device, &encoder), [recorded]);
        assert_eq!(
            device.draw_ex(&mut encoder, &transform, &buffer, 3, &over),
            Err(ContractError::InvalidArgument(
                "draw_ex: constants exceed the 64 bytes of the push constant range".into()
            ))
        );
        assert_eq!(draws(&device, &encoder), [recorded]);
        assert_eq!(
            device.draw_ex(&mut encoder, &transform, &buffer, 3, &full),
            Ok(())
        );
        assert_eq!(draws(&device, &encoder), [recorded, recorded]);
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    fn draw_stops_at_the_vertex_buffer_capacity_of_a_pipeline() {
        let device = open();
        let plain = admitted_render(&device, true, None);
        let mut encoder = device.create_render_encoder(&color(&device));
        let buffers: Vec<_> = (0..=RENDER_DESC_SET_CAPACITY)
            .map(|_| vertices(&device, BufferUsage::STORAGE))
            .collect();
        let (over, within) = buffers.split_last().expect("buffers");
        for buffer in within {
            assert_eq!(device.draw(&mut encoder, &plain, buffer, 3), Ok(()));
        }
        assert_eq!(
            device.draw(&mut encoder, &plain, over, 3),
            Err(ContractError::CapacityExceeded {
                op: "draw",
                backend: BACKEND,
                capacity: RENDER_DESC_SET_CAPACITY,
            })
        );
        assert_eq!(device.draw(&mut encoder, &plain, &within[0], 3), Ok(()));
        assert_eq!(draws(&device, &encoder).len(), within.len() + 1);
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_recorded_draw_survives_freeing_its_vertex_buffer() {
        let device = open();
        let plain = admitted_render(&device, true, None);
        let buffer = vertices(&device, BufferUsage::STORAGE);
        let mut encoder = device.create_render_encoder(&color(&device));
        assert_eq!(device.draw(&mut encoder, &plain, &buffer, 3), Ok(()));
        let kept = [recorded_draw(&plain, &buffer, 3, &[])];
        device.free(buffer);
        assert_eq!(draws(&device, &encoder), kept);
    }

    /// 定数の形と描画先の照らしの順。解放済みのバッファと色の形式の違いも拒み、何も覚えない。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn draw_checks_the_constants_and_the_color_format_in_order() {
        let device = open();
        let plain = admitted_render(&device, true, None);
        let transform = admitted_render(&device, false, None);
        let buffer = vertices(&device, BufferUsage::STORAGE);
        let vertex_only = vertices(&device, BufferUsage::VERTEX);
        let released = vertices(&device, BufferUsage::STORAGE);
        let released_copy = BufferHandle::__backend_new(
            released.__backend_generation(),
            released.__backend_id(),
            released.__backend_device_id(),
            released.size(),
            BufferUsage::STORAGE,
        );
        device.free(released);
        let bgra = device
            .create_offscreen_target_with_depth(64, 32, PixelFormat::Bgra8Unorm, config(1.0))
            .expect("create_offscreen_target_with_depth");
        let mut bgra_with_depth = device.create_render_encoder_with_depth(&bgra.0, &bgra.1, CLEAR);
        let plain_bgra = device
            .create_offscreen_target(64, 32, PixelFormat::Bgra8Unorm)
            .expect("create_offscreen_target");
        let mut bgra_only = device.create_render_encoder(&plain_bgra);
        let (paired, depth) = pair(&device, 32, 1.0);
        let mut with_depth = device.create_render_encoder_with_depth(&paired, &depth, CLEAR);
        let mut encoder = device.create_render_encoder(&color(&device));

        let slot_zero: &[u8] = &[0; 4];
        let long: &[u8] = &[0; 68];
        let zero = [ConstantBinding::new(0, slot_zero)];
        let invalid =
            |cause: &str| Err(ContractError::InvalidArgument(format!("draw_ex: {cause}")));

        assert_eq!(
            device.draw_ex(&mut encoder, &plain, &released_copy, 3, &zero),
            invalid("BufferHandle is not in this device's table")
        );
        let usage = device.draw_ex(&mut encoder, &plain, &vertex_only, 3, &zero);
        assert_eq!(usage, check_vertex_usage("draw_ex", BufferUsage::VERTEX));
        assert_eq!(
            device.draw_ex(
                &mut encoder,
                &plain,
                &buffer,
                3,
                &[
                    ConstantBinding::new(1, long),
                    ConstantBinding::new(0, slot_zero)
                ]
            ),
            invalid("constant slot 0 overlaps the vertex buffer slot")
        );
        assert_eq!(
            device.draw_ex(
                &mut encoder,
                &transform,
                &buffer,
                4,
                &[ConstantBinding::new(1, long)]
            ),
            invalid("constants exceed the 64 bytes of the push constant range")
        );
        assert_eq!(
            device.draw_ex(&mut bgra_only, &plain, &buffer, 4, &[]),
            invalid("vertex count 4 exceeds the vertex buffer length 48")
        );
        assert_eq!(
            device.draw_ex(&mut bgra_with_depth, &plain, &buffer, 3, &[]),
            invalid("the color render target format does not match the pipeline")
        );
        // 深度を持たないパイプラインは、深度つきの記録先に描けない。
        assert_eq!(
            device.draw_ex(&mut with_depth, &plain, &buffer, 3, &[]),
            invalid("the depth render target does not match the pipeline")
        );
        for encoder in [&encoder, &bgra_only, &bgra_with_depth, &with_depth] {
            assert_eq!(draws(&device, encoder), []);
            assert!(
                device.renders.lock().map[&encoder.__backend_id()]
                    .pairs
                    .is_empty()
            );
        }
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_pipeline_capacity_is_shared_by_open_encoders() {
        let device = open();
        let plain = admitted_render(&device, true, None);
        let target = color(&device);
        let mut first = device.create_render_encoder(&target);
        let mut second = device.create_render_encoder(&target);
        let buffers: Vec<_> = (0..=RENDER_DESC_SET_CAPACITY)
            .map(|_| vertices(&device, BufferUsage::STORAGE))
            .collect();
        let (last, held) = buffers.split_last().expect("buffers");
        for (index, buffer) in held.iter().enumerate() {
            let encoder = if index % 2 == 0 {
                &mut first
            } else {
                &mut second
            };
            assert_eq!(device.draw(encoder, &plain, buffer, 3), Ok(()), "{index}");
        }
        assert_eq!(
            device.draw(&mut first, &plain, last, 3),
            Err(ContractError::CapacityExceeded {
                op: "draw",
                backend: BACKEND,
                capacity: RENDER_DESC_SET_CAPACITY,
            })
        );
        // 別の記録先が使っている組は、上限に達した後でも足せる。
        assert_eq!(device.draw(&mut first, &plain, &held[1], 3), Ok(()));
        // 上限に達した後でも、深度の違いが先に当たる。
        let (paired, depth) = pair(&device, 32, 1.0);
        let mut with_depth = device.create_render_encoder_with_depth(&paired, &depth, CLEAR);
        assert_eq!(
            device.draw(&mut with_depth, &plain, last, 3),
            Err(ContractError::InvalidArgument(
                "draw: the depth render target does not match the pipeline".into()
            ))
        );
        drop(second);
        assert_eq!(device.draw(&mut first, &plain, last, 3), Ok(()));
    }

    /// 上限に当たったときの回収が `vkGetFenceStatus` の `VK_ERROR_DEVICE_LOST` を観測したら、`draw` は `DeviceLost` を返す。
    ///
    /// 最初のロストの照らしも fence の状態を取得するので、結果の差し込みは照らしを過ぎてから入れる。別のスレッドが記録先の表の錠を
    /// 持つ間に `draw` を呼び、照らしの後のその錠で待たせてから差し込んで放す。照らしが差し込みを見た場合は投入が表に残るので、
    /// 最後の照らしで失敗する。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_loss_seen_by_the_capacity_reclaim_returns_device_lost() {
        let device = open();
        let plain = admitted_render(&device, true, None);
        let mut encoder = device.create_render_encoder(&color(&device));
        let buffers: Vec<_> = (0..=RENDER_DESC_SET_CAPACITY)
            .map(|_| vertices(&device, BufferUsage::STORAGE))
            .collect();
        let (over, within) = buffers.split_last().expect("buffers");
        for buffer in within {
            assert_eq!(device.draw(&mut encoder, &plain, buffer, 3), Ok(()));
        }
        // 終わりを確かめていない投入を 1 件作り、fence が signaled になるまで回収せずに待つ。
        let token = device.submit(device.create_encoder(), &[]).expect("submit");
        let start = Instant::now();
        loop {
            let state = device.lock_submit();
            let submitted = &state.submissions.pending[&token.sequence];
            if device.classify(submitted) == GroupState::Completed {
                break;
            }
            drop(state);
            assert!(start.elapsed() < Duration::from_secs(30), "not completed");
            std::thread::sleep(Duration::from_millis(1));
        }

        // `VulkanDevice` はスレッドをまたげないので、別のスレッドには記録先の表と差し込みの表だけを渡す。
        let (renders, injected) = (&*device.renders, &device.injected_results);
        let result = std::thread::scope(|scope| {
            let (held, holding) = std::sync::mpsc::channel();
            scope.spawn(move || {
                let guard = renders.lock();
                held.send(()).expect("send");
                std::thread::sleep(Duration::from_millis(200));
                injected
                    .lock()
                    .unwrap()
                    .insert("get_fence_status", vk::Result::ERROR_DEVICE_LOST);
                drop(guard);
            });
            holding.recv().expect("recv");
            device.draw(&mut encoder, &plain, over, 3)
        });
        assert_eq!(
            result,
            Err(ContractError::DeviceLost {
                generation: device.current_generation(),
            })
        );
        assert_eq!(draws(&device, &encoder).len(), within.len());
        // 投入を表から外すのは回収だけ。
        assert!(
            !device
                .lock_submit()
                .submissions
                .pending
                .contains_key(&token.sequence)
        );
    }

    #[cfg(feature = "fault-injection")]
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn after_a_simulated_loss_draw_and_draw_ex_return_device_lost() {
        use fandhe_silicon_core::device::Device;
        use fandhe_silicon_core::error::DeviceLostReason;
        use fandhe_silicon_core::fault::{HookFault, inject};

        let device = open();
        let other = open();
        let plain = admitted_render(&device, true, None);
        let buffer = vertices(&device, BufferUsage::STORAGE);
        let foreign = vertices(&other, BufferUsage::STORAGE);
        let mut encoder = device.create_render_encoder(&color(&device));
        assert_eq!(
            inject(
                device.fault_hooks(),
                HookFault::DeviceLost(DeviceLostReason::Unknown)
            ),
            Ok(())
        );
        let lost = Err(ContractError::DeviceLost {
            generation: device.generation(),
        });
        // ロストは device の識別子の照らしより先に返る。
        assert_eq!(device.draw(&mut encoder, &plain, &foreign, 3), lost);
        assert_eq!(device.draw_ex(&mut encoder, &plain, &buffer, 3, &[]), lost);
        assert_eq!(draws(&device, &encoder), []);
    }

    #[cfg(feature = "fault-injection")]
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn after_a_simulated_loss_both_entry_points_hold_device_lost() {
        use fandhe_silicon_core::device::Device;
        use fandhe_silicon_core::error::DeviceLostReason;
        use fandhe_silicon_core::fault::{HookFault, inject};

        let device = open();
        let (paired, depth) = pair(&device, 32, 1.0);
        assert_eq!(
            inject(
                device.fault_hooks(),
                HookFault::DeviceLost(DeviceLostReason::Unknown)
            ),
            Ok(())
        );
        let lost = ContractError::DeviceLost {
            generation: device.generation(),
        };
        for encoder in [
            device.create_render_encoder(&paired),
            device.create_render_encoder_with_depth(&paired, &depth, CLEAR),
        ] {
            assert_eq!(rejection(&device, &encoder), lost);
            assert_eq!(encoder.__backend_generation(), device.generation());
        }
        assert!(device.renders.lock().map.is_empty());
    }
}
