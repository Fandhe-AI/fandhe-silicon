//! Vulkan の背後実装の描画の口（`GraphicsOps`）。feature `graphics` で有効になる。
//!
//! `Profile::Graphics` で作った device の `graphics()` が返す口で、描画先の作成と破棄と、描画パイプラインの作成（本体は
//! `render_pipeline`）と、記録先の作成と `draw`・`draw_ex` の記録（本体は `render_encoder`）と、記録の投入（本体は `render_submit`）と、描画先からバッファへの写しの記録（本体は `target_copy`）を行う。
//! ほかの描画の操作は、引数を見ずに `Unsupported` を返す。
//!
//! 描画先は 2 次元・1 mip・1 層・1 サンプルの image と、それだけに結び付けた `DEVICE_LOCAL` のメモリと、全体を指す view の組。
//! 表はバッファの表と同じ錠（`Buffers` の `targets`）の中に置き、`maxMemoryAllocationCount` の照らしはバッファの確保と同じ判定を使う。
//! 下位の呼び出しは `TargetCalls` の裏に置き、作成の順と途中の失敗の後始末は device に触らない試験で確かめる。
//!
//! spec との対応: TASK-393（ポインタ表記。説明は `docs/vulkan-offscreen-target.md`）。

use std::collections::BTreeMap;

use ash::vk;
use fandhe_silicon_core::error::{CompletionState, ContractError};
use fandhe_silicon_core::execution::{
    BindingLayout, CommandEncoder, ConstantBinding, ImportedSemaphoreHandle, PipelineHandle,
    PipelineInput, SubmitToken,
};
use fandhe_silicon_core::graphics::{
    DepthConfig, DepthFormat, DrawRange, GraphicsOps, IndexFormat, IndexedDrawRange, PixelFormat,
    RenderEncoder, RenderPipelineDescriptor, ScissorRect, Viewport, depth_format_bytes,
    offscreen_target_bytes, pixel_format_bytes, validate_offscreen_target_size,
};
use fandhe_silicon_core::memory::BufferHandle;
use fandhe_silicon_core::render_target::RenderTargetHandle;

use super::render_encoder::{DEFAULT_CLEAR_COLOR, EncoderRequest, TargetFacts};
use super::render_submit::TargetView;
use super::target_copy::TargetContents;
use super::{
    BACKEND, Buffers, InFlightUses, MemoryTable, PendingReleases, ReleaseStep, VulkanDevice,
    plan_release, remove_issued, unsupported,
};
use checked::CheckedTargets;

/// 描画先の作成が読む、`open_device` が 1 回だけ捕捉した値。
pub(super) struct TargetContext {
    /// device が `Profile::Graphics` で作られたか。偽なら `graphics()` は `None`。
    pub(super) enabled: bool,
    /// 実効の版が 1.3 以上か。偽なら確保の上限を読めていないので、描画先を作らない。
    pub(super) version_supported: bool,
    /// device を作った物理 device。形式ごとの上限の問合せに使う。
    pub(super) physical: vk::PhysicalDevice,
    /// `maxFramebufferWidth`・`maxFramebufferHeight`。
    pub(super) max_framebuffer: (u32, u32),
    /// 試験のビルドだけにある、下位の呼び出しの控え。
    #[cfg(test)]
    pub(super) probe: probe::TargetProbe,
}

/// 1 つの描画先の native の資源。解放は `destroy_raw_target` だけが行う。
struct RawTarget {
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
}

/// 描画先の表の 1 件。
struct TargetEntry {
    raw: RawTarget,
    /// 払い出したときの device の世代。
    generation: u64,
    /// 記録先の作成が読む、大きさと深度の設定。
    facts: TargetFacts,
    /// 使った投入の通し番号の組。
    uses: InFlightUses,
    /// 中身があるか。深度の描画先は `None`。
    contents: Option<TargetContents>,
}

/// device が持つ描画先の表。識別子は 1 から払い出し、再利用しない。
#[derive(Default)]
pub(super) struct TargetTable {
    last_id: u64,
    map: BTreeMap<u64, TargetEntry>,
    /// 表から外したが、使った投入が終わっていない描画先。
    pending: PendingReleases<RawTarget>,
}

impl TargetTable {
    /// 解放していない描画先の数。表の分と、解放を遅らせている分の合計。1 件に 1 つの `VkDeviceMemory` を持つ。
    pub(super) fn allocations(&self) -> usize {
        self.map.len().saturating_add(self.pending.len())
    }

    /// 解放を遅らせている描画先の数。
    pub(super) fn pending_len(&self) -> usize {
        self.pending.len()
    }

    /// 払い出しの世代と識別子の組の描画先の、大きさと深度の設定。組が表に無ければ `None`。
    pub(super) fn facts(&self, generation: u64, id: u64) -> Option<TargetFacts> {
        self.map
            .get(&id)
            .filter(|entry| entry.generation == generation)
            .map(|entry| entry.facts)
    }

    /// 払い出しの世代と識別子の組の描画先の、image・view・大きさ。組が表に無ければ `None`。
    pub(super) fn view(&self, generation: u64, id: u64) -> Option<TargetView> {
        let entry = self.map.get(&id).filter(|e| e.generation == generation)?;
        Some(TargetView {
            image: entry.raw.image,
            view: entry.raw.view,
            width: entry.facts.width,
            height: entry.facts.height,
        })
    }

    /// 覚えている番号のうち最も新しいもの。
    #[cfg(test)]
    pub(super) fn last_submission(&self, id: u64) -> Option<u64> {
        self.map.get(&id)?.uses.newest()
    }

    /// 描画先の全体を最後に書いた投入の通し番号。
    #[cfg(test)]
    pub(super) fn written_by(&self, id: u64) -> Option<u64> {
        self.map.get(&id)?.contents.as_ref()?.written_by()
    }

    /// 番号を払い出した後に、描画先へ使った投入の通し番号を足す。
    pub(super) fn mark_submitted(
        &mut self,
        id: u64,
        sequence: u64,
        unfinished: impl Fn(u64) -> bool,
    ) {
        if let Some(entry) = self.map.get_mut(&id) {
            entry.uses.add(sequence, unfinished);
        }
    }

    /// 投入が描画先を読む前に、0 で埋めるか。表は変えない。色の描画先でなければ偽。
    pub(super) fn needs_fill(
        &mut self,
        id: u64,
        state_of: impl FnOnce(u64) -> CompletionState,
    ) -> Result<bool, ContractError> {
        match self.map.get_mut(&id).and_then(|e| e.contents.as_mut()) {
            Some(contents) => contents.needs_fill(state_of),
            None => Ok(false),
        }
    }

    /// 描画先の全体を書く投入の番号を払い出した後に、その通し番号を付ける。
    pub(super) fn mark_written(&mut self, id: u64, sequence: u64) {
        if let Some(contents) = self.map.get_mut(&id).and_then(|e| e.contents.as_mut()) {
            contents.written(sequence);
        }
    }

    /// 続いた `count` 個の識別子を払い出し、最初の値を返す。尽きたら `None` で、表を変えない。
    fn issue(&mut self, count: usize) -> Option<u64> {
        let first = self.last_id.checked_add(1)?;
        self.last_id = self.last_id.checked_add(u64::try_from(count).ok()?)?;
        Some(first)
    }
}

/// 描画先の作成の入力。
#[derive(Clone, Copy)]
struct TargetRequest {
    /// 失敗の値に載せる操作の名前。
    op: &'static str,
    width: u32,
    height: u32,
    color: PixelFormat,
    depth: Option<DepthConfig>,
}

/// 作る描画先 1 つの内容。`plan_targets` が作る。
#[derive(Clone, Copy)]
struct TargetSpec {
    /// 失敗の値に載せる操作の名前。
    op: &'static str,
    width: u32,
    height: u32,
    format: vk::Format,
    usage: vk::ImageUsageFlags,
    aspect: vk::ImageAspectFlags,
    /// 深度の描画先だけが持つ、渡された設定。作成では `format` だけを使い、ほかの欄は照らさない。
    depth: Option<DepthConfig>,
    /// 1 画素のバイト数 × 幅 × 高さ。`AllocationFailed` に載せる。
    bytes: u64,
}

impl TargetSpec {
    /// 確保できなかったことを表す値。
    fn exhausted(&self) -> ContractError {
        ContractError::AllocationFailed {
            requested_bytes: self.bytes,
        }
    }

    /// 下位の呼び出しの失敗を写す。メモリ不足は `AllocationFailed`、ほかは `BackendFailure`。
    fn failure(&self, call: &str, result: vk::Result) -> ContractError {
        match result {
            vk::Result::ERROR_OUT_OF_HOST_MEMORY | vk::Result::ERROR_OUT_OF_DEVICE_MEMORY => {
                self.exhausted()
            }
            other => ContractError::BackendFailure {
                op: self.op,
                backend: BACKEND,
                detail: format!("{call}: {other:?}"),
            },
        }
    }
}

/// 色の形式を Vulkan の形式に写す。写せない値は `None`。
pub(super) fn color_format(format: PixelFormat) -> Option<vk::Format> {
    match format {
        PixelFormat::Rgba8Unorm => Some(vk::Format::R8G8B8A8_UNORM),
        PixelFormat::Bgra8Unorm => Some(vk::Format::B8G8R8A8_UNORM),
        PixelFormat::Rgba32Float => Some(vk::Format::R32G32B32A32_SFLOAT),
        _ => None,
    }
}

/// 深度の形式を Vulkan の形式に写す。写せない値は `None`。
fn depth_format(format: DepthFormat) -> Option<vk::Format> {
    match format {
        DepthFormat::Depth32Float => Some(vk::Format::D32_SFLOAT),
        _ => None,
    }
}

/// 入力を照らし、作る描画先の内容を色・深度の順に返す純粋関数。下位の API を呼ばない。
///
/// 照らす順は、幅・高さの 0 と上限 `max_texture_size` の超過、色と深度のバイト数のあふれ（どちらも `InvalidArgument`）、
/// 写せない形式（`Unsupported`）。
fn plan_targets(
    request: &TargetRequest,
    max_texture_size: u32,
) -> Result<Vec<TargetSpec>, ContractError> {
    let TargetRequest {
        op,
        width,
        height,
        color,
        depth,
    } = *request;
    validate_offscreen_target_size(width, height, max_texture_size)?;
    let color_bytes = offscreen_target_bytes(width, height, pixel_format_bytes(color))?;
    let depth = match depth {
        Some(config) => Some((
            config,
            offscreen_target_bytes(width, height, depth_format_bytes(config.format))?,
        )),
        None => None,
    };
    let mut specs = vec![TargetSpec {
        op,
        width,
        height,
        format: color_format(color).ok_or_else(|| unsupported(op))?,
        usage: vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC,
        aspect: vk::ImageAspectFlags::COLOR,
        depth: None,
        bytes: color_bytes,
    }];
    if let Some((config, bytes)) = depth {
        specs.push(TargetSpec {
            op,
            width,
            height,
            format: depth_format(config.format).ok_or_else(|| unsupported(op))?,
            usage: vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT,
            aspect: vk::ImageAspectFlags::DEPTH,
            depth: Some(config),
            bytes,
        });
    }
    Ok(specs)
}

/// 形式と用途の組の問合せの結果と framebuffer の上限に、作る image を照らす純粋関数。
///
/// 問合せが `VK_ERROR_FORMAT_NOT_SUPPORTED`、または 1 mip・1 層・1 サンプルの 2 次元の image を作れない答えなら
/// `Unsupported`、幅・高さが `maxExtent` か `max_framebuffer` を超えれば `InvalidArgument`。`CheckedTargets::new` が、
/// 作る image の全部について呼ぶ。
fn check_target_limits(
    spec: &TargetSpec,
    max_framebuffer: (u32, u32),
    properties: Result<vk::ImageFormatProperties, vk::Result>,
) -> Result<(), ContractError> {
    let p = match properties {
        Ok(p) => p,
        Err(vk::Result::ERROR_FORMAT_NOT_SUPPORTED) => return Err(unsupported(spec.op)),
        Err(e) => return Err(spec.failure("get_physical_device_image_format_properties", e)),
    };
    if p.max_mip_levels == 0
        || p.max_array_layers == 0
        || p.max_extent.depth == 0
        || !p.sample_counts.contains(vk::SampleCountFlags::TYPE_1)
    {
        return Err(unsupported(spec.op));
    }
    let max_width = p.max_extent.width.min(max_framebuffer.0);
    let max_height = p.max_extent.height.min(max_framebuffer.1);
    if spec.width > max_width || spec.height > max_height {
        return Err(ContractError::InvalidArgument(format!(
            "offscreen target size {}x{} exceeds the limit {max_width}x{max_height} of the format",
            spec.width, spec.height
        )));
    }
    Ok(())
}

/// 照らし終えた内容の型の置き場。欄をこの module に閉じ、`CheckedTargets` の値を `new` だけが作れるようにする。
mod checked {
    use fandhe_silicon_core::error::ContractError;

    use super::{TargetCalls, TargetSpec, check_target_limits};

    /// 全部が `check_target_limits` を通った、作る描画先の内容。`create_raw_targets` はこの値だけを受けるので、照らす前に
    /// image を作る経路は無い。
    pub(super) struct CheckedTargets(Vec<TargetSpec>);

    impl CheckedTargets {
        /// 内容ごとに形式と用途の組を問い合わせて照らし、全部が通ったときだけ値を返す。
        pub(super) fn new(
            calls: &impl TargetCalls,
            max_framebuffer: (u32, u32),
            specs: Vec<TargetSpec>,
        ) -> Result<Self, ContractError> {
            for spec in &specs {
                check_target_limits(spec, max_framebuffer, calls.format_properties(spec))?;
            }
            Ok(Self(specs))
        }

        /// 照らし終えた内容。作る順に並ぶ。
        pub(super) fn specs(&self) -> &[TargetSpec] {
            &self.0
        }
    }
}

/// 描画先の作成と解放が使う下位の呼び出し。実物は `VulkanTargetCalls`、試験は記録するだけの値。
///
/// 作成の 5 つは `create_raw_target` だけが、解放の 3 つは `release_target_parts` だけが呼ぶ。
trait TargetCalls {
    /// 形式と用途の組で作れる 2 次元・`OPTIMAL` の image の上限を読む。
    fn format_properties(&self, spec: &TargetSpec)
    -> Result<vk::ImageFormatProperties, vk::Result>;
    /// `check_target_limits` を通った内容の image を作る。
    fn create_image(&self, spec: &TargetSpec) -> Result<vk::Image, vk::Result>;
    /// 作った image の要るメモリを読む。
    fn memory_requirements(&self, image: vk::Image) -> vk::MemoryRequirements;
    /// image だけに使うメモリを確保する。
    fn allocate_memory(
        &self,
        image: vk::Image,
        size: u64,
        memory_type_index: u32,
    ) -> Result<vk::DeviceMemory, vk::Result>;
    /// image にメモリの先頭から結び付ける。
    fn bind_memory(&self, image: vk::Image, memory: vk::DeviceMemory) -> Result<(), vk::Result>;
    /// メモリを結び付けた image の全体を指す view を作る。
    fn create_view(&self, image: vk::Image, spec: &TargetSpec)
    -> Result<vk::ImageView, vk::Result>;
    /// view を壊す。
    fn destroy_view(&self, view: vk::ImageView);
    /// image を壊す。
    fn destroy_image(&self, image: vk::Image);
    /// メモリを解放する。
    fn free_memory(&self, memory: vk::DeviceMemory);
}

/// 作り終えた分を、view・image・メモリの順に 1 回ずつ解放する。
fn release_target_parts(
    calls: &impl TargetCalls,
    image: vk::Image,
    memory: Option<vk::DeviceMemory>,
    view: Option<vk::ImageView>,
) {
    if let Some(view) = view {
        calls.destroy_view(view);
    }
    calls.destroy_image(image);
    if let Some(memory) = memory {
        calls.free_memory(memory);
    }
}

/// 描画先 1 つの native の資源を、持ち主の値を消費して解放する。
fn destroy_raw_target(calls: &impl TargetCalls, raw: RawTarget) {
    release_target_parts(calls, raw.image, Some(raw.memory), Some(raw.view));
}

/// 描画先を 1 つ作る。順は、image・要るメモリ・メモリ型の選び・確保・結び付け・view。
///
/// 途中で失敗したら、作り終えた分を解放してから返す。合うメモリ型が無いとき（大きさが上限を超えるときを含む）は、
/// `vkAllocateMemory` を呼ばずに `AllocationFailed`。
fn create_raw_target(
    calls: &impl TargetCalls,
    memory: MemoryTable<'_>,
    spec: &TargetSpec,
) -> Result<RawTarget, ContractError> {
    let image = calls
        .create_image(spec)
        .map_err(|e| spec.failure("create_image", e))?;
    let requirements = calls.memory_requirements(image);
    let Ok(index) = memory.select(
        vk::MemoryPropertyFlags::DEVICE_LOCAL,
        requirements.size,
        requirements.memory_type_bits,
    ) else {
        release_target_parts(calls, image, None, None);
        return Err(spec.exhausted());
    };
    let allocated = match calls.allocate_memory(image, requirements.size, index) {
        Ok(allocated) => allocated,
        Err(e) => {
            release_target_parts(calls, image, None, None);
            return Err(spec.failure("allocate_memory", e));
        }
    };
    let viewed = calls
        .bind_memory(image, allocated)
        .map_err(|e| spec.failure("bind_image_memory", e))
        .and_then(|()| {
            calls
                .create_view(image, spec)
                .map_err(|e| spec.failure("create_image_view", e))
        });
    match viewed {
        Ok(view) => Ok(RawTarget {
            image,
            memory: allocated,
            view,
        }),
        Err(e) => {
            release_target_parts(calls, image, Some(allocated), None);
            Err(e)
        }
    }
}

/// 照らし終えた内容の描画先を順に全部作る。1 つでも失敗したら、作り終えた描画先を新しい順に解放し、失敗した描画先の値を返す。
///
/// `admit` は、この呼び出しで作り終えた数を受け、もう 1 回メモリを確保してよいかを答える。偽なら下位の作成を呼ばずに
/// その描画先の `AllocationFailed` になる。
fn create_raw_targets(
    calls: &impl TargetCalls,
    memory: MemoryTable<'_>,
    targets: &CheckedTargets,
    mut admit: impl FnMut(usize) -> bool,
) -> Result<Vec<RawTarget>, ContractError> {
    let mut created = Vec::with_capacity(targets.specs().len());
    for spec in targets.specs() {
        let made = if admit(created.len()) {
            create_raw_target(calls, memory, spec)
        } else {
            Err(spec.exhausted())
        };
        match made {
            Ok(raw) => created.push(raw),
            Err(e) => {
                while let Some(raw) = created.pop() {
                    destroy_raw_target(calls, raw);
                }
                return Err(e);
            }
        }
    }
    Ok(created)
}

/// 作成の前の照らしを全部行う。何も作らず、表も錠も触らない。
///
/// 順は、`ensure_not_lost`、`plan_targets`、実効の版（1.3 未満は `Unsupported` で、問合せを呼ばない）、
/// 下位の呼び出しの有無（`calls` が `None` なら `DeviceUnavailable`）、作る image の全部の上限。
fn check_target_request<'a, C: TargetCalls>(
    calls: Option<&'a C>,
    context: &TargetContext,
    max_texture_size: u32,
    request: &TargetRequest,
    ensure_not_lost: impl FnOnce() -> Result<(), ContractError>,
) -> Result<(&'a C, CheckedTargets), ContractError> {
    ensure_not_lost()?;
    let specs = plan_targets(request, max_texture_size)?;
    if !context.version_supported {
        return Err(unsupported(request.op));
    }
    let calls = calls.ok_or_else(|| {
        ContractError::DeviceUnavailable(format!("{}: device is not open", request.op))
    })?;
    let checked = CheckedTargets::new(calls, context.max_framebuffer, specs)?;
    Ok((calls, checked))
}

/// 識別子を払い出してから描画先を全部作り、全部を作れたときだけ表に入れて、作った順に識別子を返す。
///
/// 識別子が尽きたときは、下位の作成を呼ばずに `AllocationFailed`。`admit` はバッファの表と、この呼び出しで作り終えた数を受け、
/// もう 1 回メモリを確保してよいかを答える。バッファの表の錠の中で呼ぶ。
fn create_and_register(
    calls: &impl TargetCalls,
    memory: MemoryTable<'_>,
    targets: &CheckedTargets,
    buffers: &mut Buffers,
    generation: u64,
    mut admit: impl FnMut(&mut Buffers, usize) -> bool,
) -> Result<Vec<u64>, ContractError> {
    let specs = targets.specs();
    let first_id =
        buffers
            .targets
            .issue(specs.len())
            .ok_or_else(|| ContractError::AllocationFailed {
                requested_bytes: specs.first().map_or(0, |spec| spec.bytes),
            })?;
    let contents = specs
        .iter()
        .map(|spec| TargetContents::new(spec.format.as_raw(), spec.width, spec.height))
        .collect::<Result<Vec<_>, _>>()?;
    let created = create_raw_targets(calls, memory, targets, |made| admit(buffers, made))?;
    Ok((first_id..)
        .zip(created.into_iter().zip(specs).zip(contents))
        .map(|(id, ((raw, spec), contents))| {
            let facts = TargetFacts {
                format: spec.format.as_raw(),
                width: spec.width,
                height: spec.height,
                depth: spec.depth,
            };
            buffers.targets.map.insert(
                id,
                TargetEntry {
                    raw,
                    generation,
                    facts,
                    uses: InFlightUses::default(),
                    contents,
                },
            );
            id
        })
        .collect())
}

/// `device_id` の device の表から、handle の描画先を外して返す。解放は呼び出し側が行う。
///
/// 別の device の handle と、払い出しの世代と識別子の組が表に無い handle は、表を変えずに `None`。device の今の世代は見ない。
fn take_target(
    table: &mut TargetTable,
    device_id: u64,
    target: &RenderTargetHandle,
) -> Option<TargetEntry> {
    if target.__backend_device_id() != device_id {
        return None;
    }
    remove_issued(
        &mut table.map,
        target.__backend_id(),
        target.__backend_generation(),
        |entry| entry.generation,
    )
}

/// 解放を遅らせている描画先のうち、`unfinished` が偽の投入のものを、積んだ順に解放する。
fn release_finished_with(
    calls: &impl TargetCalls,
    table: &mut TargetTable,
    unfinished: impl Fn(u64) -> bool,
) {
    for raw in table.pending.take_finished(unfinished) {
        destroy_raw_target(calls, raw);
    }
}

/// 描画先の image の種類。上限の問合せと `image_create_info` の両方が使う。
const IMAGE_TYPE: vk::ImageType = vk::ImageType::TYPE_2D;
/// 描画先の image の並べ方。上限の問合せと `image_create_info` の両方が使う。
const IMAGE_TILING: vk::ImageTiling = vk::ImageTiling::OPTIMAL;
/// 描画先の image の作成の旗（無し）。上限の問合せと `image_create_info` の両方が使う。
const IMAGE_FLAGS: vk::ImageCreateFlags = vk::ImageCreateFlags::empty();

/// 描画先の image を作る値。2 次元・1 mip・1 層・1 サンプル・`OPTIMAL`・`EXCLUSIVE` で、初めの配置は `UNDEFINED`。`pNext` は無い。
///
/// 種類・並べ方・旗は上の定数、形式・用途は `spec` から取り、`VulkanTargetCalls::format_properties` の問合せと同じ。
fn image_create_info(spec: &TargetSpec) -> vk::ImageCreateInfo<'static> {
    vk::ImageCreateInfo::default()
        .flags(IMAGE_FLAGS)
        .image_type(IMAGE_TYPE)
        .format(spec.format)
        .extent(vk::Extent3D {
            width: spec.width,
            height: spec.height,
            depth: 1,
        })
        .mip_levels(1)
        .array_layers(1)
        .samples(vk::SampleCountFlags::TYPE_1)
        .tiling(IMAGE_TILING)
        .usage(spec.usage)
        .sharing_mode(vk::SharingMode::EXCLUSIVE)
        .initial_layout(vk::ImageLayout::UNDEFINED)
}

/// `image_create_info` で作った image の全体を指す view を作る値。`pNext` は無い。
fn view_create_info(image: vk::Image, spec: &TargetSpec) -> vk::ImageViewCreateInfo<'static> {
    vk::ImageViewCreateInfo::default()
        .image(image)
        .view_type(vk::ImageViewType::TYPE_2D)
        .format(spec.format)
        .subresource_range(vk::ImageSubresourceRange {
            aspect_mask: spec.aspect,
            base_mip_level: 0,
            level_count: 1,
            base_array_layer: 0,
            layer_count: 1,
        })
}

/// `TargetCalls` の実物。`VulkanDevice` が持つ instance・物理 device・device を借りる。
struct VulkanTargetCalls<'a> {
    instance: &'a ash::Instance,
    physical: vk::PhysicalDevice,
    device: &'a ash::Device,
}

impl TargetCalls for VulkanTargetCalls<'_> {
    fn format_properties(
        &self,
        spec: &TargetSpec,
    ) -> Result<vk::ImageFormatProperties, vk::Result> {
        // SAFETY: `instance` は生きている instance、`physical` はその instance が列挙した物理 device。形式・用途は 1.0 core の
        // 値で用途は空でなく、作成の旗は無い。出力は ash が用意する局所の値で、失敗のときは読まれない。
        unsafe {
            self.instance.get_physical_device_image_format_properties(
                self.physical,
                spec.format,
                IMAGE_TYPE,
                IMAGE_TILING,
                spec.usage,
                IMAGE_FLAGS,
            )
        }
    }

    fn create_image(&self, spec: &TargetSpec) -> Result<vk::Image, vk::Result> {
        let info = image_create_info(spec);
        // SAFETY: `device` は生きている device。`info` は呼び出しの間だけ生きる局所の値で、`pNext` は無い。`info` の種類・並べ方・
        // 旗は `IMAGE_TYPE`・`IMAGE_TILING`・`IMAGE_FLAGS`、形式・用途は `spec` のもので、`format_properties` が同じ定数と同じ `spec`
        // から問い合わせた組と同じ（`image_create_info`）。幅・高さは 1 以上で（`plan_targets`）、その問合せの `maxExtent` と、
        // framebuffer の幅・高さの上限の両方以下。1 mip・1 層・1 サンプル・奥行き 1 も同じ問合せの答えの中にある
        // （`check_target_limits`。`create_raw_targets` は、それを全部通した `CheckedTargets` だけを受ける）。共有は `EXCLUSIVE`、初めの配置は `UNDEFINED`。
        unsafe { self.device.create_image(&info, None) }
    }

    fn memory_requirements(&self, image: vk::Image) -> vk::MemoryRequirements {
        // SAFETY: `image` は直前にこの device から作った、破棄していない image。分かれた面を持たない形式で、旗も無い。
        unsafe { self.device.get_image_memory_requirements(image) }
    }

    fn allocate_memory(
        &self,
        image: vk::Image,
        size: u64,
        memory_type_index: u32,
    ) -> Result<vk::DeviceMemory, vk::Result> {
        let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(image);
        let info = vk::MemoryAllocateInfo::default()
            .allocation_size(size)
            .memory_type_index(memory_type_index)
            .push_next(&mut dedicated);
        // SAFETY: `device` は生きている device。`info` と `dedicated` は呼び出しの間だけ生きる局所の値で、`pNext` は
        // `VkMemoryDedicatedAllocateInfo`（1.1 core。実効の版は 1.3 以上）の 1 つだけ。その `image` はこの device から作った、
        // メモリを結び付けていない image で、`size` はその要るメモリの大きさそのもの。メモリ型の添字は `MemoryTable::select` が
        // 選んだもので、1 回の確保の上限とその型のヒープの大きさの両方が `size` 以上あり、有効にしていない機能
        // （`protectedMemory`・`deviceCoherentMemory`）の型ではない。生きている確保の数（`maxMemoryAllocationCount`）は、
        // `create_raw_targets` が描画先ごとに呼び出し側の `admit` に照らしてから呼ぶ。
        unsafe { self.device.allocate_memory(&info, None) }
    }

    fn bind_memory(&self, image: vk::Image, memory: vk::DeviceMemory) -> Result<(), vk::Result> {
        // SAFETY: `image` はメモリを結び付けていない image、`memory` はその image を指定した専用の確保で、要る大きさと、
        // 要るメモリ型のビットに含まれる型を持つ。offset 0 は整列の要求を満たす。どちらもほかの呼び出しに見えていない。
        unsafe { self.device.bind_image_memory(image, memory, 0) }
    }

    fn create_view(
        &self,
        image: vk::Image,
        spec: &TargetSpec,
    ) -> Result<vk::ImageView, vk::Result> {
        let info = view_create_info(image, spec);
        // SAFETY: `image` は直前にこの device から作ってメモリを結び付けた、1 mip・1 層の 2 次元の image。`info` は呼び出しの
        // 間だけ生きる局所の値で、`pNext` は無い。形式は image と同じ、範囲は唯一の mip と層、面は形式の持つもの
        // （色は `COLOR`、深度は `DEPTH`）。用途は image から継ぎ、色か深度の描画先を含む。
        unsafe { self.device.create_image_view(&info, None) }
    }

    fn destroy_view(&self, view: vk::ImageView) {
        // SAFETY: `view` はこの device から作ったもので、`release_target_parts` の呼び出し側が持ち主の値を消費して 1 回だけ渡す。
        // 渡されるのは、使う投入が投入済みの表にも待避の表にも残らないか（失敗として外れた投入を含む）、どの投入も使っていない描画先
        // （`destroy_offscreen_target` と `release_finished_targets` が照らす）、作成の途中で失敗した描画先、queue の仕事を待ち終えた後の
        // 描画先だけなので、GPU の処理は view を使っていない。image より先に壊す。
        unsafe { self.device.destroy_image_view(view, None) }
    }

    fn destroy_image(&self, image: vk::Image) {
        // SAFETY: `image` はこの device から作ったもので、持ち主の値を消費して 1 回だけ渡される。指す view は先に壊していて、
        // GPU の処理は image を使っていない（`destroy_view` と同じ根拠）。結び付けたメモリより先に壊す。
        unsafe { self.device.destroy_image(image, None) }
    }

    fn free_memory(&self, memory: vk::DeviceMemory) {
        // SAFETY: `memory` はこの device から確保したもので、持ち主の値を消費して 1 回だけ渡される。結び付けた image は
        // 先に壊していて（GPU の処理が使っていないことは `destroy_view` と同じ根拠）、マップはしていない。
        unsafe { self.device.free_memory(memory, None) }
    }
}

/// 開いている device の下位の呼び出しの口を作る。試験のビルドでは、実物の呼び出しを `context` の控えに写す包みに入れる。
fn device_calls<'a>(
    instance: &'a ash::Instance,
    context: &'a TargetContext,
    device: &'a ash::Device,
) -> impl TargetCalls + 'a {
    let calls = VulkanTargetCalls {
        instance,
        physical: context.physical,
        device,
    };
    #[cfg(test)]
    let calls = probe::Probed {
        calls,
        probe: &context.probe,
    };
    calls
}

/// device の破棄で、表に残る描画先と解放を遅らせている描画先を全部解放する。queue の仕事を待ち終えた後、`Native` が
/// device を破棄する前に呼ぶ。
pub(super) fn destroy_all(
    instance: &ash::Instance,
    context: &TargetContext,
    device: &ash::Device,
    targets: &mut TargetTable,
) {
    let calls = device_calls(instance, context, device);
    for entry in std::mem::take(&mut targets.map).into_values() {
        destroy_raw_target(&calls, entry.raw);
    }
    for raw in targets.pending.drain() {
        destroy_raw_target(&calls, raw);
    }
}

impl VulkanDevice {
    /// 開いている device の下位の呼び出しの口を返す。
    fn target_calls(&self) -> Option<impl TargetCalls + '_> {
        self.native
            .device
            .as_ref()
            .map(|device| device_calls(&self.native.instance, &self.graphics, device))
    }

    /// 解放を遅らせている描画先のうち、使った投入が全部終わったものを解放する。バッファの表の錠の中で呼ぶ。
    pub(super) fn release_finished_targets(
        &self,
        table: &mut TargetTable,
        unfinished: impl Fn(u64) -> bool,
    ) {
        if let Some(calls) = self.target_calls() {
            release_finished_with(&calls, table, unfinished);
        }
    }

    /// 色の描画先と、`depth` があれば同じ大きさの深度の描画先を作り、表に入れて、色・深度の順に handle を返す。
    ///
    /// 錠の外で `check_target_request` を通してから、バッファの表の錠の中で `create_and_register` を呼ぶ。下位の作成の失敗は、
    /// `allocate` と同じくロストの印を立てない。
    fn create_targets(
        &self,
        request: &TargetRequest,
    ) -> Result<Vec<RenderTargetHandle>, ContractError> {
        let calls = self.target_calls();
        let (calls, checked) = check_target_request(
            calls.as_ref(),
            &self.graphics,
            self.limits.max_texture_size,
            request,
            || {
                self.check_not_lost()?;
                self.release_finished();
                Ok(())
            },
        )?;
        let mut buffers = self.lock();
        let generation = self.current_generation();
        let ids = create_and_register(
            calls,
            self.memory_table(),
            &checked,
            &mut buffers,
            generation,
            |buffers, made| self.admit_native_allocation(buffers, made),
        )?;
        Ok(ids
            .into_iter()
            .map(|id| RenderTargetHandle::__backend_new(generation, id, self.id))
            .collect())
    }
}

/// 描画先の作成と破棄を行う。描画パイプラインの作成の 2 つは `make_render_pipeline` が入力と生成の門を照らしてから作る。
/// 記録先の作成の 2 つは `make_render_encoder` が描画先を照らして表に入れる。`draw`・`draw_ex` は `record_draw` が照らして記録先の
/// 表に覚える。ほかの操作は引数を見ずに `Unsupported` を返す。
impl GraphicsOps for VulkanDevice {
    fn create_render_pipeline(
        &self,
        vs: PipelineInput<'_>,
        fs: PipelineInput<'_>,
        layout: &BindingLayout,
    ) -> Result<PipelineHandle, ContractError> {
        self.make_render_pipeline("create_render_pipeline", &vs, &fs, layout, None)
    }

    fn create_render_pipeline_with_depth(
        &self,
        vs: PipelineInput<'_>,
        fs: PipelineInput<'_>,
        layout: &BindingLayout,
        depth_format: DepthFormat,
    ) -> Result<PipelineHandle, ContractError> {
        self.make_render_pipeline(
            "create_render_pipeline_with_depth",
            &vs,
            &fs,
            layout,
            Some(depth_format),
        )
    }

    fn create_render_pipeline_with_descriptor(
        &self,
        _desc: &RenderPipelineDescriptor<'_>,
    ) -> Result<PipelineHandle, ContractError> {
        Err(unsupported("create_render_pipeline_with_descriptor"))
    }

    fn render_pipeline_binding_layout(
        &self,
        _pipeline: &PipelineHandle,
    ) -> Result<BindingLayout, ContractError> {
        Err(unsupported("render_pipeline_binding_layout"))
    }

    /// 色の描画先（用途は `COLOR_ATTACHMENT | TRANSFER_SRC`）を 1 つ作る。
    ///
    /// ロストの後は `DeviceLost`。幅・高さが 0、`limits().max_texture_size`・形式ごとの上限・framebuffer の上限の超過は
    /// `InvalidArgument`。device が描画先に使えない形式は `Unsupported`。メモリ不足、合うメモリ型が無いとき、確保の数か
    /// 識別子が尽きたときは `AllocationFailed`（1 画素のバイト数 × 幅 × 高さ）。ほかの下位の失敗は `BackendFailure`。
    fn create_offscreen_target(
        &self,
        width: u32,
        height: u32,
        format: PixelFormat,
    ) -> Result<RenderTargetHandle, ContractError> {
        let op = "create_offscreen_target";
        self.create_targets(&TargetRequest {
            op,
            width,
            height,
            color: format,
            depth: None,
        })?
        .pop()
        .ok_or_else(|| missing_target(op))
    }

    /// 色の描画先と、同じ幅・高さの深度の描画先（用途は `DEPTH_STENCIL_ATTACHMENT`）の組を作る。
    ///
    /// 失敗の値は `create_offscreen_target` と同じ。どちらの image よりも前に両方の入力と上限を照らす。深度の作成に失敗したら、
    /// 色の資源を解放してから、深度のバイト数を載せた値を返す。`depth` は `format` だけを使い、全体を描画先の表に残す。
    fn create_offscreen_target_with_depth(
        &self,
        width: u32,
        height: u32,
        color_format: PixelFormat,
        depth: DepthConfig,
    ) -> Result<(RenderTargetHandle, RenderTargetHandle), ContractError> {
        let op = "create_offscreen_target_with_depth";
        let mut handles = self
            .create_targets(&TargetRequest {
                op,
                width,
                height,
                color: color_format,
                depth: Some(depth),
            })?
            .into_iter();
        match (handles.next(), handles.next()) {
            (Some(color), Some(depth)) => Ok((color, depth)),
            _ => Err(missing_target(op)),
        }
    }

    /// 描画先を表から外し、view・image・メモリの順に解放する。
    ///
    /// 使った投入が 1 つでも終わっていなければ待たずに戻り、解放は全部が終わった後の回収の点（`release_finished` など）で行う。
    /// 別の device の handle と、払い出しの世代と識別子の組が表に無い handle は何もしない。ロストの後も、ロストの前に
    /// 作った描画先を解放する。
    fn destroy_offscreen_target(&self, target: RenderTargetHandle) {
        let mut buffers = self.lock();
        let Some(entry) = take_target(&mut buffers.targets, self.id, &target) else {
            return;
        };
        match plan_release(&entry.uses, |sequence| self.submission_unfinished(sequence)) {
            ReleaseStep::After => buffers.targets.pending.push(entry.uses, entry.raw),
            ReleaseStep::Now => {
                if let Some(calls) = self.target_calls() {
                    destroy_raw_target(&calls, entry.raw);
                }
            }
        }
    }

    /// 色の描画先の記録先を作る。消去の色は `DEFAULT_CLEAR_COLOR`。描画の下位の API は呼ばない（ロストの確認は fence の状態を
    /// 取得することがある）。
    ///
    /// 失敗は返す記録先が値として持つ。ロストの後は `DeviceLost`、別の device の描画先は `DeviceMismatch`、表に無い描画先と
    /// 深度の描画先は `InvalidArgument`、識別子が尽きたときは `BackendFailure`。
    fn create_render_encoder(&self, target: &RenderTargetHandle) -> RenderEncoder {
        self.make_render_encoder(&EncoderRequest {
            op: "create_render_encoder",
            color: target,
            depth: None,
            clear_color: DEFAULT_CLEAR_COLOR,
        })
    }

    /// 色と深度の描画先の記録先を作る。消去の値は、色が `clear_color`（照らさない）、深度が描画先を作ったときの `DepthConfig`。
    ///
    /// 失敗の届け方は `create_render_encoder` と同じ。深度の側が深度の描画先でない、2 つの大きさが違う、深度の消去の値が
    /// 0 以上 1 以下でないときも `InvalidArgument`。
    fn create_render_encoder_with_depth(
        &self,
        target: &RenderTargetHandle,
        depth_target: &RenderTargetHandle,
        clear_color: [f32; 4],
    ) -> RenderEncoder {
        self.make_render_encoder(&EncoderRequest {
            op: "create_render_encoder_with_depth",
            color: target,
            depth: Some(depth_target),
            clear_color,
        })
    }

    /// 定数なしの `draw_ex` と同じ記録。頂点の段が定数を読むパイプラインと、`BindingLayout` の `slots` に 0 のほかの番号がある
    /// パイプラインは `InvalidArgument`。
    fn draw(
        &self,
        encoder: &mut RenderEncoder,
        pipeline: &PipelineHandle,
        vertex_buffer: &BufferHandle,
        vertex_count: u32,
    ) -> Result<(), ContractError> {
        self.record_draw("draw", encoder, pipeline, vertex_buffer, vertex_count, &[])
    }

    /// インデックスなしの描画を 1 回分、記録先に覚える。描画の下位の API は呼ばない（ロストの確認は fence の状態を取得する
    /// ことがある）。
    ///
    /// 定数は `slot` の昇順に並べて連結する。ロストの後は `DeviceLost`、記録を持たないビルドは `Unsupported`、別の device の
    /// 値は `DeviceMismatch`、記録先が持つ拒否の値があればその値、表に無い値・用途に `STORAGE` の無いバッファ・定数の形・
    /// 定数の不足と超過・使う slot（頂点バッファの 0 と渡した定数）と `BindingLayout` の `slots` の違い・頂点の数が
    /// バッファに収まらないこと・描画先とパイプラインの形式の違いは `InvalidArgument`、
    /// 1 つのパイプラインが使う別々の頂点バッファ（開いている全部の記録先と、終わっていない投入の分）が上限を超えると、
    /// 終わった投入を回収して数え直し、それでも超えれば `CapacityExceeded`。失敗したときは何も覚えない。
    fn draw_ex(
        &self,
        encoder: &mut RenderEncoder,
        pipeline: &PipelineHandle,
        vertex_buffer: &BufferHandle,
        vertex_count: u32,
        vertex_constants: &[ConstantBinding<'_>],
    ) -> Result<(), ContractError> {
        self.record_draw(
            "draw_ex",
            encoder,
            pipeline,
            vertex_buffer,
            vertex_count,
            vertex_constants,
        )
    }

    fn set_pipeline(
        &self,
        _encoder: &mut RenderEncoder,
        _pipeline: &PipelineHandle,
    ) -> Result<(), ContractError> {
        Err(unsupported("set_pipeline"))
    }

    fn set_vertex_buffer(
        &self,
        _encoder: &mut RenderEncoder,
        _slot: u32,
        _buffer: &BufferHandle,
        _offset: u64,
        _size: Option<u64>,
    ) -> Result<(), ContractError> {
        Err(unsupported("set_vertex_buffer"))
    }

    fn set_index_buffer(
        &self,
        _encoder: &mut RenderEncoder,
        _buffer: &BufferHandle,
        _format: IndexFormat,
        _offset: u64,
        _size: Option<u64>,
    ) -> Result<(), ContractError> {
        Err(unsupported("set_index_buffer"))
    }

    fn set_immediates(
        &self,
        _encoder: &mut RenderEncoder,
        _offset: u32,
        _data: &[u8],
    ) -> Result<(), ContractError> {
        Err(unsupported("set_immediates"))
    }

    fn set_bind_group(
        &self,
        _encoder: &mut RenderEncoder,
        _index: u32,
        _group: &fandhe_silicon_core::binding::BindGroup<'_>,
        _dynamic_offsets: &[u32],
    ) -> Result<(), ContractError> {
        Err(unsupported("set_bind_group"))
    }

    fn set_viewport(
        &self,
        _encoder: &mut RenderEncoder,
        _viewport: Viewport,
    ) -> Result<(), ContractError> {
        Err(unsupported("set_viewport"))
    }

    fn set_scissor_rect(
        &self,
        _encoder: &mut RenderEncoder,
        _rect: ScissorRect,
    ) -> Result<(), ContractError> {
        Err(unsupported("set_scissor_rect"))
    }

    fn set_blend_constant(
        &self,
        _encoder: &mut RenderEncoder,
        _color: [f32; 4],
    ) -> Result<(), ContractError> {
        Err(unsupported("set_blend_constant"))
    }

    fn set_stencil_reference(
        &self,
        _encoder: &mut RenderEncoder,
        _reference: u32,
    ) -> Result<(), ContractError> {
        Err(unsupported("set_stencil_reference"))
    }

    fn draw_range(
        &self,
        _encoder: &mut RenderEncoder,
        _range: DrawRange,
    ) -> Result<(), ContractError> {
        Err(unsupported("draw_range"))
    }

    fn draw_indexed(
        &self,
        _encoder: &mut RenderEncoder,
        _range: IndexedDrawRange,
    ) -> Result<(), ContractError> {
        Err(unsupported("draw_indexed"))
    }

    fn draw_mesh_tasks(
        &self,
        _encoder: &mut RenderEncoder,
        _group_count: [u32; 3],
    ) -> Result<(), ContractError> {
        Err(unsupported("draw_mesh_tasks"))
    }

    fn draw_mesh_tasks_indirect(
        &self,
        _encoder: &mut RenderEncoder,
        _indirect: &BufferHandle,
        _indirect_offset: u64,
    ) -> Result<(), ContractError> {
        Err(unsupported("draw_mesh_tasks_indirect"))
    }

    fn multi_draw_mesh_tasks_indirect(
        &self,
        _encoder: &mut RenderEncoder,
        _indirect: &BufferHandle,
        _indirect_offset: u64,
        _count: u32,
    ) -> Result<(), ContractError> {
        Err(unsupported("multi_draw_mesh_tasks_indirect"))
    }

    fn multi_draw_mesh_tasks_indirect_count(
        &self,
        _encoder: &mut RenderEncoder,
        _indirect: &BufferHandle,
        _indirect_offset: u64,
        _count_buffer: &BufferHandle,
        _count_offset: u64,
        _max_count: u32,
    ) -> Result<(), ContractError> {
        Err(unsupported("multi_draw_mesh_tasks_indirect_count"))
    }

    fn insert_debug_marker(
        &self,
        _encoder: &mut RenderEncoder,
        _label: &str,
    ) -> Result<(), ContractError> {
        Err(unsupported("insert_debug_marker"))
    }

    fn push_debug_group(
        &self,
        _encoder: &mut RenderEncoder,
        _label: &str,
    ) -> Result<(), ContractError> {
        Err(unsupported("push_debug_group"))
    }

    fn pop_debug_group(&self, _encoder: &mut RenderEncoder) -> Result<(), ContractError> {
        Err(unsupported("pop_debug_group"))
    }

    fn write_timestamp(
        &self,
        _encoder: &mut RenderEncoder,
        _query_set: &fandhe_silicon_core::query_set::QuerySetHandle,
        _index: u32,
    ) -> Result<(), ContractError> {
        Err(unsupported("write_timestamp"))
    }

    fn begin_pipeline_statistics_query(
        &self,
        _encoder: &mut RenderEncoder,
        _query_set: &fandhe_silicon_core::query_set::QuerySetHandle,
        _index: u32,
    ) -> Result<(), ContractError> {
        Err(unsupported("begin_pipeline_statistics_query"))
    }

    /// 記録した描画を投入し、完了を待たずに印を返す。描画が無ければ、描画先を消去するだけの投入になる。
    ///
    /// ロストの後は `DeviceLost`、契約の crate の単体試験のほかのビルドは `Unsupported`、別の device の記録先は
    /// `DeviceMismatch`、拒否の値を持つ記録先はその値。表に無い記録先、空でない `wait`、投入の前に解放した頂点バッファ・
    /// 破棄した描画先、終わったと確かめていない問合せの解決先を頂点バッファに使う記録は `InvalidArgument`。記述子セットが
    /// 取れなければ `CapacityExceeded`。記述子セットの確保と、下位の確保・記録・投入の失敗は、`VK_ERROR_DEVICE_LOST` が
    /// `DeviceLost`、ほかは `BackendFailure`。失敗したときは何も投入しない。値で受けた記録先は、成否によらずここで破棄する。
    fn submit_render(
        &self,
        encoder: RenderEncoder,
        wait: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        self.submit_render_encoder(&encoder, wait)
    }

    /// 記録先に、色の描画先からバッファへの写しを積む。画素は `dst_offset` から、行の間を空けずに並ぶ。
    ///
    /// ロストの後は `DeviceLost`。契約の crate の単体試験のほかのビルドは、別の device の描画先なら `DeviceMismatch`、ほかは
    /// `Unsupported`。単体試験のビルドの照らしの順は `target_copy::check_target_copy_record` のとおりで、拒否は記録先を変えない。
    fn copy_target_to_buffer(
        &self,
        encoder: &mut CommandEncoder,
        target: &RenderTargetHandle,
        dst: &BufferHandle,
        dst_offset: u64,
    ) -> Result<(), ContractError> {
        self.record_target_copy(encoder, target, dst, dst_offset)
    }
}

/// 作った描画先の数が合わないことを表す値。`create_targets` は内容の数だけ handle を返すので、起きない。
fn missing_target(op: &'static str) -> ContractError {
    ContractError::BackendFailure {
        op,
        backend: BACKEND,
        detail: "the created targets are incomplete".into(),
    }
}

/// 描画先の下位の呼び出しを控え、指定した 1 つを失敗させる包み。試験のビルドだけにある。
///
/// `device_calls` が device ごとの控えを渡すので、device の要る試験は、公開の口と device の破棄が Vulkan を呼んだ順と、
/// Vulkan に渡した内容を読める。
#[cfg(test)]
mod probe {
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

    use ash::vk;

    use super::{TargetCalls, TargetSpec};

    /// 作った image 1 つについて、Vulkan に渡した値と返った値。
    #[derive(Clone)]
    pub(super) struct Made {
        pub(super) spec: TargetSpec,
        pub(super) image: vk::Image,
        pub(super) requirements: vk::MemoryRequirements,
        /// 確保に渡した大きさとメモリ型の添字。
        pub(super) allocation: Option<(u64, u32)>,
        pub(super) memory: Option<vk::DeviceMemory>,
        pub(super) view: Option<vk::ImageView>,
    }

    #[derive(Default)]
    struct Log {
        calls: Vec<String>,
        made: Vec<Made>,
        /// 失敗させる呼び出しの記録と、返す結果コード。
        fail: Option<(String, vk::Result)>,
    }

    /// 控えの持ち主。複製は同じ控えを指すので、device を破棄した後も読める。
    #[derive(Clone, Default)]
    pub(in crate::backend_vulkan) struct TargetProbe(Arc<Mutex<Log>>);

    impl TargetProbe {
        fn log(&self) -> MutexGuard<'_, Log> {
            self.0.lock().unwrap_or_else(PoisonError::into_inner)
        }

        /// 控えを空にし、次から失敗させる呼び出しを決める。image の番号も 1 に戻る。
        pub(super) fn restart(&self, fail: Option<(String, vk::Result)>) {
            *self.log() = Log {
                fail,
                ..Log::default()
            };
        }

        /// 前に読んでからの呼び出しを、呼んだ順に取り出す。作った image の控えは残す。
        pub(super) fn take_calls(&self) -> Vec<String> {
            std::mem::take(&mut self.log().calls)
        }

        /// 作った image の控えを、作った順に返す。
        pub(super) fn made(&self) -> Vec<Made> {
            self.log().made.clone()
        }

        /// 呼び出しを控え、失敗させる呼び出しなら結果コードを返す。
        fn note(&self, call: String) -> Result<(), vk::Result> {
            let mut log = self.log();
            let failed = match &log.fail {
                Some((name, code)) if *name == call => Err(*code),
                _ => Ok(()),
            };
            log.calls.push(call);
            failed
        }

        /// `image` の番号（作った順に 1 から）。控えに無ければ 0。
        fn number(&self, found: impl Fn(&Made) -> bool) -> usize {
            self.log().made.iter().rposition(found).map_or(0, |i| i + 1)
        }

        fn update(&self, image: vk::Image, change: impl FnOnce(&mut Made)) {
            if let Some(made) = self.log().made.iter_mut().rfind(|m| m.image == image) {
                change(made);
            }
        }
    }

    /// `calls` を呼ぶ前に控える包み。失敗させる呼び出しは `calls` を呼ばない。
    pub(super) struct Probed<'a, C> {
        pub(super) calls: C,
        pub(super) probe: &'a TargetProbe,
    }

    impl<C: TargetCalls> TargetCalls for Probed<'_, C> {
        fn format_properties(
            &self,
            spec: &TargetSpec,
        ) -> Result<vk::ImageFormatProperties, vk::Result> {
            let depth = spec.aspect == vk::ImageAspectFlags::DEPTH;
            self.probe
                .note(if depth { "query depth" } else { "query color" }.to_owned())?;
            self.calls.format_properties(spec)
        }
        fn create_image(&self, spec: &TargetSpec) -> Result<vk::Image, vk::Result> {
            let number = self.probe.log().made.len() + 1;
            self.probe.note(format!("image {number}"))?;
            let image = self.calls.create_image(spec)?;
            self.probe.log().made.push(Made {
                spec: *spec,
                image,
                requirements: vk::MemoryRequirements::default(),
                allocation: None,
                memory: None,
                view: None,
            });
            Ok(image)
        }
        fn memory_requirements(&self, image: vk::Image) -> vk::MemoryRequirements {
            let requirements = self.calls.memory_requirements(image);
            self.probe.update(image, |m| m.requirements = requirements);
            requirements
        }
        fn allocate_memory(
            &self,
            image: vk::Image,
            size: u64,
            memory_type_index: u32,
        ) -> Result<vk::DeviceMemory, vk::Result> {
            let number = self.probe.number(|m| m.image == image);
            self.probe.note(format!("allocate {number}"))?;
            let memory = self.calls.allocate_memory(image, size, memory_type_index)?;
            self.probe.update(image, |m| {
                m.allocation = Some((size, memory_type_index));
                m.memory = Some(memory);
            });
            Ok(memory)
        }
        fn bind_memory(
            &self,
            image: vk::Image,
            memory: vk::DeviceMemory,
        ) -> Result<(), vk::Result> {
            let number = self.probe.number(|m| m.image == image);
            self.probe.note(format!("bind {number}"))?;
            self.calls.bind_memory(image, memory)
        }
        fn create_view(
            &self,
            image: vk::Image,
            spec: &TargetSpec,
        ) -> Result<vk::ImageView, vk::Result> {
            let number = self.probe.number(|m| m.image == image);
            self.probe.note(format!("view {number}"))?;
            let view = self.calls.create_view(image, spec)?;
            self.probe.update(image, |m| m.view = Some(view));
            Ok(view)
        }
        fn destroy_view(&self, view: vk::ImageView) {
            let number = self.probe.number(|m| m.view == Some(view));
            let _ = self.probe.note(format!("-view {number}"));
            self.calls.destroy_view(view);
        }
        fn destroy_image(&self, image: vk::Image) {
            let number = self.probe.number(|m| m.image == image);
            let _ = self.probe.note(format!("-image {number}"));
            self.calls.destroy_image(image);
        }
        fn free_memory(&self, memory: vk::DeviceMemory) {
            let number = self.probe.number(|m| m.memory == Some(memory));
            let _ = self.probe.note(format!("-memory {number}"));
            self.calls.free_memory(memory);
        }
    }
}

/// 描画先の入力の照らし・メモリ型の選び・作成の順と後始末・表の単体試験。device に触らない。
#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use ash::vk::Handle;
    use fandhe_silicon_core::graphics::CompareFunction;

    use super::*;

    const MAX: u32 = 16384;
    const OP: &str = "op";
    const ALL_TYPES: u32 = u32::MAX;

    fn specs(depth: bool) -> Vec<TargetSpec> {
        plan(1280, 720, depth.then_some(DepthFormat::Depth32Float)).unwrap()
    }

    fn config(format: DepthFormat) -> DepthConfig {
        DepthConfig {
            format,
            clear_value: 0.25,
            compare: CompareFunction::Less,
            write_enabled: true,
        }
    }

    fn plan(
        width: u32,
        height: u32,
        depth: Option<DepthFormat>,
    ) -> Result<Vec<TargetSpec>, ContractError> {
        plan_targets(&request(width, height, PixelFormat::Rgba8Unorm, depth), MAX)
    }

    fn request(
        width: u32,
        height: u32,
        color: PixelFormat,
        depth: Option<DepthFormat>,
    ) -> TargetRequest {
        TargetRequest {
            op: OP,
            width,
            height,
            color,
            depth: depth.map(config),
        }
    }

    /// `maxExtent` が `width` × `height` で、1 mip・1 層・1 サンプルを作れる答え。
    fn properties(width: u32, height: u32) -> vk::ImageFormatProperties {
        vk::ImageFormatProperties {
            max_extent: vk::Extent3D {
                width,
                height,
                depth: 1,
            },
            max_mip_levels: 1,
            max_array_layers: 1,
            sample_counts: vk::SampleCountFlags::TYPE_1,
            max_resource_size: 1 << 31,
        }
    }

    /// 呼び出しを順に記録する `TargetCalls`。作る資源には 1 からの番号を振る。
    #[derive(Default)]
    struct Recorder {
        log: RefCell<Vec<String>>,
        /// 失敗させる呼び出しの記録と、返す結果コード。
        fail: Option<(String, vk::Result)>,
        /// 深度の問合せが答える `maxExtent`。無ければ `MAX`。
        depth_extent: Option<(u32, u32)>,
        type_bits: u32,
    }

    impl Recorder {
        fn failing(call: &str, code: vk::Result) -> Self {
            Self {
                fail: Some((call.to_owned(), code)),
                type_bits: ALL_TYPES,
                ..Self::default()
            }
        }

        /// 呼び出しを記録し、失敗させる呼び出しなら結果コードを返す。
        fn note(&self, call: String) -> Result<(), vk::Result> {
            let failed = match &self.fail {
                Some((name, code)) if *name == call => Err(*code),
                _ => Ok(()),
            };
            self.log.borrow_mut().push(call);
            failed
        }

        /// これまでの `kind` の作成の呼び出しの数 + 1。資源の番号に使う。
        fn next(&self, kind: &str) -> u64 {
            let log = self.log.borrow();
            let made = log.iter().filter(|c| c.starts_with(kind)).count();
            u64::try_from(made).unwrap() + 1
        }

        fn log(&self) -> Vec<String> {
            self.log.borrow().clone()
        }
    }

    impl TargetCalls for Recorder {
        fn format_properties(
            &self,
            spec: &TargetSpec,
        ) -> Result<vk::ImageFormatProperties, vk::Result> {
            let depth = spec.aspect == vk::ImageAspectFlags::DEPTH;
            self.note(if depth { "query depth" } else { "query color" }.to_owned())?;
            Ok(match self.depth_extent {
                Some((width, height)) if depth => properties(width, height),
                _ => properties(MAX, MAX),
            })
        }
        fn create_image(&self, _spec: &TargetSpec) -> Result<vk::Image, vk::Result> {
            let n = self.next("image");
            self.note(format!("image {n}"))?;
            Ok(vk::Image::from_raw(n))
        }
        fn memory_requirements(&self, _image: vk::Image) -> vk::MemoryRequirements {
            vk::MemoryRequirements {
                size: 64,
                alignment: 1,
                memory_type_bits: self.type_bits,
            }
        }
        fn allocate_memory(
            &self,
            image: vk::Image,
            size: u64,
            memory_type_index: u32,
        ) -> Result<vk::DeviceMemory, vk::Result> {
            assert_eq!((size, memory_type_index), (64, 1));
            self.note(format!("allocate {}", image.as_raw()))?;
            Ok(vk::DeviceMemory::from_raw(image.as_raw()))
        }
        fn bind_memory(
            &self,
            image: vk::Image,
            memory: vk::DeviceMemory,
        ) -> Result<(), vk::Result> {
            assert_eq!(image.as_raw(), memory.as_raw());
            self.note(format!("bind {}", image.as_raw()))
        }
        fn create_view(
            &self,
            image: vk::Image,
            _spec: &TargetSpec,
        ) -> Result<vk::ImageView, vk::Result> {
            self.note(format!("view {}", image.as_raw()))?;
            Ok(vk::ImageView::from_raw(image.as_raw()))
        }
        fn destroy_view(&self, view: vk::ImageView) {
            self.note(format!("-view {}", view.as_raw())).unwrap();
        }
        fn destroy_image(&self, image: vk::Image) {
            self.note(format!("-image {}", image.as_raw())).unwrap();
        }
        fn free_memory(&self, memory: vk::DeviceMemory) {
            self.note(format!("-memory {}", memory.as_raw())).unwrap();
        }
    }

    /// 型 0 は host だけ、型 1 は `DEVICE_LOCAL`。どちらのヒープも足りる。
    const TYPES: [vk::MemoryType; 2] = [
        vk::MemoryType {
            property_flags: vk::MemoryPropertyFlags::HOST_VISIBLE,
            heap_index: 0,
        },
        vk::MemoryType {
            property_flags: vk::MemoryPropertyFlags::DEVICE_LOCAL,
            heap_index: 0,
        },
    ];
    const MEMORY: MemoryTable<'static> = MemoryTable {
        types: &TYPES,
        heap_sizes: &[1024],
        max_allocation_size: 1024,
    };

    /// 上限を照らしてから作る。
    fn create(
        calls: &Recorder,
        specs: &[TargetSpec],
        admit: impl FnMut(usize) -> bool,
    ) -> Result<Vec<RawTarget>, ContractError> {
        let checked = CheckedTargets::new(calls, (MAX, MAX), specs.to_vec())?;
        create_raw_targets(calls, MEMORY, &checked, admit)
    }

    fn context(version_supported: bool) -> TargetContext {
        TargetContext {
            enabled: true,
            version_supported,
            physical: vk::PhysicalDevice::null(),
            max_framebuffer: (MAX, MAX),
            probe: probe::TargetProbe::default(),
        }
    }

    fn recorder() -> Recorder {
        Recorder {
            type_bits: ALL_TYPES,
            ..Recorder::default()
        }
    }

    #[test]
    fn plan_rejects_zero_and_over_limit_sizes() {
        for (w, h) in [(0, 720), (1280, 0), (MAX + 1, 1), (1, MAX + 1)] {
            for depth in [None, Some(DepthFormat::Depth32Float)] {
                assert!(matches!(
                    plan(w, h, depth),
                    Err(ContractError::InvalidArgument(_))
                ));
            }
        }
        assert!(plan(MAX, MAX, None).is_ok());
    }

    #[test]
    fn plan_rejects_a_byte_count_overflow() {
        let overflowing = plan_targets(
            &request(u32::MAX, u32::MAX, PixelFormat::Rgba32Float, None),
            u32::MAX,
        );
        assert!(matches!(
            overflowing,
            Err(ContractError::InvalidArgument(_))
        ));
    }

    #[test]
    fn plan_gives_the_color_image_and_then_the_depth_image() {
        let specs = specs(true);
        let [color, depth] = specs.as_slice() else {
            panic!("expected 2 specs, got {}", specs.len());
        };
        assert!(color.format == vk::Format::R8G8B8A8_UNORM);
        assert!(
            color.usage
                == vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC
        );
        assert!(color.aspect == vk::ImageAspectFlags::COLOR);
        assert!(depth.format == vk::Format::D32_SFLOAT);
        assert!(depth.usage == vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT);
        assert!(depth.aspect == vk::ImageAspectFlags::DEPTH);
        for spec in [color, depth] {
            assert_eq!(
                (spec.width, spec.height, spec.bytes),
                (1280, 720, 3_686_400)
            );
            assert_eq!(spec.op, OP);
        }
    }

    #[test]
    fn plan_maps_every_color_format() {
        for (format, expected, bytes) in [
            (PixelFormat::Rgba8Unorm, vk::Format::R8G8B8A8_UNORM, 24),
            (PixelFormat::Bgra8Unorm, vk::Format::B8G8R8A8_UNORM, 24),
            (
                PixelFormat::Rgba32Float,
                vk::Format::R32G32B32A32_SFLOAT,
                96,
            ),
        ] {
            let specs = plan_targets(&request(3, 2, format, None), MAX).unwrap();
            assert_eq!(specs.len(), 1);
            assert!(specs[0].format == expected);
            assert_eq!(specs[0].bytes, bytes);
        }
    }

    #[test]
    fn limits_accept_the_exact_extent_and_reject_one_more() {
        let spec = specs(false)[0];
        let check = |extent: (u32, u32), framebuffer: (u32, u32)| {
            check_target_limits(&spec, framebuffer, Ok(properties(extent.0, extent.1)))
        };
        assert_eq!(check((1280, 720), (1280, 720)), Ok(()));
        for (extent, framebuffer) in [
            ((1279, 720), (MAX, MAX)),
            ((1280, 719), (MAX, MAX)),
            ((MAX, MAX), (1279, 720)),
            ((MAX, MAX), (1280, 719)),
        ] {
            assert!(matches!(
                check(extent, framebuffer),
                Err(ContractError::InvalidArgument(_))
            ));
        }
    }

    #[test]
    fn limits_map_the_query_failure() {
        let spec = specs(false)[0];
        let check = |p| check_target_limits(&spec, (MAX, MAX), p);
        assert_eq!(
            check(Err(vk::Result::ERROR_FORMAT_NOT_SUPPORTED)),
            Err(unsupported(OP))
        );
        assert_eq!(
            check(Err(vk::Result::ERROR_OUT_OF_HOST_MEMORY)),
            Err(ContractError::AllocationFailed {
                requested_bytes: 3_686_400
            })
        );
        assert!(matches!(
            check(Err(vk::Result::ERROR_UNKNOWN)),
            Err(ContractError::BackendFailure { op: OP, .. })
        ));
    }

    #[test]
    fn limits_reject_an_answer_without_a_single_sample_2d_image() {
        let spec = specs(false)[0];
        let full = properties(MAX, MAX);
        let mut no_depth = full;
        no_depth.max_extent.depth = 0;
        for p in [
            vk::ImageFormatProperties {
                max_mip_levels: 0,
                ..full
            },
            vk::ImageFormatProperties {
                max_array_layers: 0,
                ..full
            },
            vk::ImageFormatProperties {
                sample_counts: vk::SampleCountFlags::TYPE_4,
                ..full
            },
            no_depth,
        ] {
            assert_eq!(
                check_target_limits(&spec, (MAX, MAX), Ok(p)),
                Err(unsupported(OP))
            );
        }
    }

    #[test]
    fn a_pair_is_created_in_order_and_released_view_image_memory() {
        let calls = Recorder {
            type_bits: ALL_TYPES,
            ..Recorder::default()
        };
        let mut asked = Vec::new();
        let created = create(&calls, &specs(true), |made| {
            asked.push(made);
            true
        })
        .unwrap_or_else(|e| panic!("create failed: {e:?}"));
        assert_eq!(asked, [0, 1]);
        assert_eq!(
            calls.log(),
            [
                "query color",
                "query depth",
                "image 1",
                "allocate 1",
                "bind 1",
                "view 1",
                "image 2",
                "allocate 2",
                "bind 2",
                "view 2"
            ]
        );
        calls.log.borrow_mut().clear();
        for raw in created {
            destroy_raw_target(&calls, raw);
        }
        assert_eq!(
            calls.log(),
            [
                "-view 1",
                "-image 1",
                "-memory 1",
                "-view 2",
                "-image 2",
                "-memory 2"
            ]
        );
    }

    #[test]
    fn a_rejected_depth_limit_creates_no_image() {
        let queried = ["query color", "query depth"];
        for extent in [(1279, 720), (1280, 719)] {
            let calls = Recorder {
                type_bits: ALL_TYPES,
                depth_extent: Some(extent),
                ..Recorder::default()
            };
            assert!(matches!(
                create(&calls, &specs(true), |_| true),
                Err(ContractError::InvalidArgument(_))
            ));
            assert_eq!(calls.log(), queried);
        }
        let calls = Recorder::failing("query depth", vk::Result::ERROR_FORMAT_NOT_SUPPORTED);
        assert_eq!(
            create(&calls, &specs(true), |_| true).err(),
            Some(unsupported(OP))
        );
        assert_eq!(calls.log(), queried);
    }

    #[test]
    fn a_failure_releases_only_what_was_created_and_returns_the_failed_target_bytes() {
        let oom = vk::Result::ERROR_OUT_OF_DEVICE_MEMORY;
        for (call, released) in [
            ("image", vec![]),
            ("allocate", vec!["-image"]),
            ("bind", vec!["-image", "-memory"]),
            ("view", vec!["-image", "-memory"]),
        ] {
            for failed in [1, 2] {
                let name = format!("{call} {failed}");
                for code in [oom, vk::Result::ERROR_UNKNOWN] {
                    let calls = Recorder::failing(&name, code);
                    // 深度の 1 画素のバイト数と違う色の形式で、失敗した側の値が返ることを見分ける。
                    let specs = plan_targets(
                        &request(
                            4,
                            4,
                            PixelFormat::Rgba32Float,
                            Some(DepthFormat::Depth32Float),
                        ),
                        MAX,
                    )
                    .unwrap();
                    let error = create(&calls, &specs, |_| true).err().unwrap();
                    if code == oom {
                        let requested_bytes = if failed == 1 { 256 } else { 64 };
                        assert_eq!(error, ContractError::AllocationFailed { requested_bytes });
                    } else {
                        assert!(matches!(
                            error,
                            ContractError::BackendFailure { op: OP, .. }
                        ));
                    }
                    let log = calls.log();
                    let at = log.iter().position(|c| *c == name).unwrap();
                    let mut expected: Vec<String> =
                        released.iter().map(|c| format!("{c} {failed}")).collect();
                    if failed == 2 {
                        expected.extend(["-view 1", "-image 1", "-memory 1"].map(String::from));
                    }
                    assert_eq!(log[at + 1..], expected, "{name}");
                }
            }
        }
    }

    #[test]
    fn without_a_memory_type_the_image_is_destroyed_and_nothing_is_allocated() {
        // 型 0（host だけ）しか許さない image。
        let calls = Recorder {
            type_bits: 1,
            ..Recorder::default()
        };
        assert_eq!(
            create(&calls, &specs(false), |_| true).err(),
            Some(ContractError::AllocationFailed {
                requested_bytes: 3_686_400
            })
        );
        assert_eq!(calls.log(), ["query color", "image 1", "-image 1"]);
    }

    #[test]
    fn a_refused_allocation_count_calls_nothing_and_releases_the_color() {
        let calls = Recorder {
            type_bits: ALL_TYPES,
            ..Recorder::default()
        };
        assert!(create(&calls, &specs(true), |_| false).is_err());
        assert_eq!(calls.log(), ["query color", "query depth"]);
        calls.log.borrow_mut().clear();

        assert_eq!(
            create(&calls, &specs(true), |made| made == 0).err(),
            Some(ContractError::AllocationFailed {
                requested_bytes: 3_686_400
            })
        );
        assert_eq!(
            calls.log()[6..],
            ["-view 1", "-image 1", "-memory 1"].map(String::from)
        );
    }

    #[test]
    fn the_request_is_checked_in_order_before_any_query() {
        let valid = request(
            1280,
            720,
            PixelFormat::Rgba8Unorm,
            Some(DepthFormat::Depth32Float),
        );
        let invalid = TargetRequest { width: 0, ..valid };
        let lost = ContractError::DeviceLost { generation: 7 };
        let check = |(open, supported): (bool, bool), request: &TargetRequest, loss| {
            let calls = recorder();
            let open = open.then_some(&calls);
            let error = check_target_request(open, &context(supported), MAX, request, || loss)
                .map(|_| ())
                .err();
            (error, calls.log())
        };

        // 前の照らしに落ちるものが、後の照らしに落ちるものより先に返る。問合せは最後。
        for open in [false, true] {
            assert_eq!(
                check((open, false), &invalid, Err(lost.clone())),
                (Some(lost.clone()), vec![])
            );
            let (error, log) = check((open, false), &invalid, Ok(()));
            assert!(matches!(error, Some(ContractError::InvalidArgument(_))));
            assert!(log.is_empty());
            assert_eq!(
                check((open, false), &valid, Ok(())),
                (Some(unsupported(OP)), vec![])
            );
        }
        let (error, log) = check((false, true), &valid, Ok(()));
        assert!(matches!(error, Some(ContractError::DeviceUnavailable(_))));
        assert!(log.is_empty());
        assert_eq!(
            check((true, true), &valid, Ok(())),
            (
                None,
                ["query color", "query depth"].map(String::from).to_vec()
            )
        );
    }

    #[test]
    fn created_targets_enter_the_table_with_consecutive_ids() {
        let calls = recorder();
        let checked = CheckedTargets::new(&calls, (MAX, MAX), specs(true)).unwrap();
        let mut buffers = Buffers::default();
        buffers.targets.last_id = 4;
        let ids = create_and_register(&calls, MEMORY, &checked, &mut buffers, 9, |buffers, _| {
            // 作り終えた分は、全部を作り終えるまで表に入らない。識別子は作成の前に払い出してある。
            assert_eq!(buffers.targets.allocations(), 0);
            assert_eq!(buffers.targets.last_id, 6);
            true
        });
        assert_eq!(ids, Ok(vec![5, 6]));
        let entries: Vec<_> = buffers
            .targets
            .map
            .iter()
            .map(|(id, entry)| (*id, entry.raw.image.as_raw(), entry.generation))
            .collect();
        assert_eq!(entries, [(5, 1, 9), (6, 2, 9)]);
        let facts = |format: vk::Format, depth| TargetFacts {
            format: format.as_raw(),
            width: 1280,
            height: 720,
            depth,
        };
        let table = &buffers.targets;
        assert_eq!(
            table.facts(9, 5),
            Some(facts(vk::Format::R8G8B8A8_UNORM, None))
        );
        let depth = config(DepthFormat::Depth32Float);
        assert_eq!(
            table.facts(9, 6),
            Some(facts(vk::Format::D32_SFLOAT, Some(depth)))
        );
        assert_eq!(table.facts(8, 5), None);
        assert_eq!(table.facts(9, 7), None);
    }

    #[test]
    fn a_failed_creation_leaves_the_table_empty_and_does_not_reissue_its_ids() {
        let calls = Recorder::failing("view 2", vk::Result::ERROR_OUT_OF_DEVICE_MEMORY);
        let checked = CheckedTargets::new(&calls, (MAX, MAX), specs(true)).unwrap();
        let mut buffers = Buffers::default();
        let failed = create_and_register(&calls, MEMORY, &checked, &mut buffers, 1, |_, _| true);
        assert!(matches!(
            failed,
            Err(ContractError::AllocationFailed { .. })
        ));
        assert_eq!(buffers.targets.allocations(), 0);

        let calls = recorder();
        let next = create_and_register(&calls, MEMORY, &checked, &mut buffers, 1, |_, _| true);
        assert_eq!(next, Ok(vec![3, 4]));
    }

    #[test]
    fn exhausted_ids_create_nothing() {
        let calls = recorder();
        let checked = CheckedTargets::new(&calls, (MAX, MAX), specs(true)).unwrap();
        calls.log.borrow_mut().clear();
        let mut buffers = Buffers::default();
        buffers.targets.last_id = u64::MAX - 1;
        let failed = create_and_register(&calls, MEMORY, &checked, &mut buffers, 1, |_, _| true);
        assert_eq!(
            failed,
            Err(ContractError::AllocationFailed {
                requested_bytes: 3_686_400
            })
        );
        assert!(calls.log().is_empty());
        assert_eq!(buffers.targets.allocations(), 0);
    }

    #[test]
    fn take_ignores_foreign_stale_and_unknown_handles() {
        const DEVICE: u64 = 3;
        let handle =
            |generation, id, device| RenderTargetHandle::__backend_new(generation, id, device);
        let calls = recorder();
        let checked = CheckedTargets::new(&calls, (MAX, MAX), specs(false)).unwrap();
        let mut buffers = Buffers::default();
        create_and_register(&calls, MEMORY, &checked, &mut buffers, 5, |_, _| true).unwrap();
        let table = &mut buffers.targets;

        for ignored in [
            handle(5, 1, DEVICE + 1),
            handle(4, 1, DEVICE),
            handle(6, 1, DEVICE),
            handle(5, 2, DEVICE),
        ] {
            assert!(take_target(table, DEVICE, &ignored).is_none());
            assert_eq!(table.allocations(), 1);
        }
        let taken = take_target(table, DEVICE, &handle(5, 1, DEVICE)).unwrap();
        assert_eq!(taken.raw.image.as_raw(), 1);
        assert_eq!(table.allocations(), 0);
        assert!(take_target(table, DEVICE, &handle(5, 1, DEVICE)).is_none());
    }

    #[test]
    fn the_table_issues_ids_from_one_and_never_wraps() {
        let mut table = TargetTable::default();
        assert_eq!(table.issue(1), Some(1));
        assert_eq!(table.issue(2), Some(2));
        assert_eq!(table.issue(1), Some(4));
        table.last_id = u64::MAX - 1;
        assert_eq!(table.issue(2), None);
        assert_eq!(table.last_id, u64::MAX - 1);
        assert_eq!(table.issue(1), Some(u64::MAX));
        assert_eq!(table.issue(1), None);
    }

    #[test]
    fn targets_count_as_allocations_in_use() {
        let mut buffers = Buffers::default();
        assert_eq!(buffers.in_use_allocations(), 0);
        for id in [1, 2] {
            buffers.targets.map.insert(
                id,
                TargetEntry {
                    raw: RawTarget {
                        image: vk::Image::null(),
                        memory: vk::DeviceMemory::null(),
                        view: vk::ImageView::null(),
                    },
                    generation: 1,
                    facts: TargetFacts {
                        format: vk::Format::R8G8B8A8_UNORM.as_raw(),
                        width: 1,
                        height: 1,
                        depth: None,
                    },
                    uses: InFlightUses::default(),
                    contents: None,
                },
            );
        }
        assert_eq!(buffers.in_use_allocations(), 2);
    }

    /// 描画先が覚える番号は、次の番号を足すときに終わった番号を外すので、投入の数で増え続けない。
    #[test]
    fn a_target_forgets_finished_submissions_when_one_is_added() {
        let calls = recorder();
        let checked = CheckedTargets::new(&calls, (MAX, MAX), specs(true)).unwrap();
        let mut buffers = Buffers::default();
        create_and_register(&calls, MEMORY, &checked, &mut buffers, 5, |_, _| true).unwrap();
        for sequence in 1..=100u64 {
            buffers
                .targets
                .mark_submitted(1, sequence, |s| s + 2 >= sequence);
        }
        assert_eq!(buffers.targets.map[&1].uses.sequences, [98, 99, 100]);
    }

    /// 解放を遅らせた描画先は、投入が終わるまで使用中の確保に数え、終わったものから view・image・メモリの順に解放する。
    #[test]
    fn a_delayed_target_is_counted_until_its_submission_finishes() {
        let calls = recorder();
        let checked = CheckedTargets::new(&calls, (MAX, MAX), specs(true)).unwrap();
        let mut buffers = Buffers::default();
        create_and_register(&calls, MEMORY, &checked, &mut buffers, 5, |_, _| true).unwrap();
        for (id, sequence) in [(1, 7), (2, 6)] {
            let entry = buffers.targets.map.remove(&id).unwrap();
            buffers.targets.pending.push(sequence, entry.raw);
        }
        let made = calls.log().len();
        assert_eq!(buffers.in_use_allocations(), 2);
        assert_eq!(buffers.targets.pending_len(), 2);

        release_finished_with(&calls, &mut buffers.targets, |_| true);
        assert_eq!(calls.log().len(), made);
        release_finished_with(&calls, &mut buffers.targets, |sequence| sequence == 7);
        assert_eq!(calls.log().len(), made + 3);
        assert_eq!(buffers.in_use_allocations(), 1);
        release_finished_with(&calls, &mut buffers.targets, |_| false);
        assert_eq!(calls.log().len(), made + 6);
        assert_eq!(buffers.targets.pending_len(), 0);
        assert_eq!(buffers.in_use_allocations(), 0);
    }

    #[test]
    fn the_create_infos_describe_a_single_2d_image_and_its_whole_view() {
        for spec in specs(true) {
            let info = image_create_info(&spec);
            assert!(info.p_next.is_null());
            assert!(info.flags.is_empty());
            assert!(info.image_type == vk::ImageType::TYPE_2D);
            assert!(info.format == spec.format);
            assert_eq!(
                (info.extent.width, info.extent.height, info.extent.depth),
                (1280, 720, 1)
            );
            assert_eq!((info.mip_levels, info.array_layers), (1, 1));
            assert!(info.samples == vk::SampleCountFlags::TYPE_1);
            assert!(info.tiling == vk::ImageTiling::OPTIMAL);
            assert!(info.usage == spec.usage);
            assert!(info.sharing_mode == vk::SharingMode::EXCLUSIVE);
            assert!(info.initial_layout == vk::ImageLayout::UNDEFINED);

            let image = vk::Image::from_raw(7);
            let view = view_create_info(image, &spec);
            assert!(view.p_next.is_null());
            assert!(view.flags.is_empty());
            assert_eq!(view.image, image);
            assert!(view.view_type == vk::ImageViewType::TYPE_2D);
            assert!(view.format == spec.format);
            let range = view.subresource_range;
            assert!(range.aspect_mask == spec.aspect);
            assert_eq!((range.base_mip_level, range.level_count), (0, 1));
            assert_eq!((range.base_array_layer, range.layer_count), (0, 1));
        }
    }

    /// device の要る試験が使う包みは、呼び出しを順に控えて中へ渡し、失敗させる呼び出しだけを中へ渡さない。
    #[test]
    fn the_probe_notes_each_call_and_withholds_only_the_failed_one() {
        let probe = probe::TargetProbe::default();
        for fail in [None, Some("view 2")] {
            probe.restart(fail.map(|call| (call.to_owned(), vk::Result::ERROR_UNKNOWN)));
            let probed = probe::Probed {
                calls: recorder(),
                probe: &probe,
            };
            let checked = CheckedTargets::new(&probed, (MAX, MAX), specs(true)).unwrap();
            let created = create_raw_targets(&probed, MEMORY, &checked, |_| true);
            assert_eq!(created.is_ok(), fail.is_none());
            for raw in created.unwrap_or_default() {
                destroy_raw_target(&probed, raw);
            }
            let inner = probed.calls.log();
            let mut noted = probe.take_calls();
            assert!(probe.take_calls().is_empty());
            noted.retain(|call| Some(call.as_str()) != fail);
            assert_eq!(noted, inner);
            let made = probe.made();
            assert_eq!(made.len(), 2);
            assert_eq!(made[1].requirements.size, 64);
            assert_eq!(made[1].allocation, Some((64, 1)));
            assert_eq!(made[0].memory, Some(vk::DeviceMemory::from_raw(1)));
            assert_eq!(made[1].view.is_some(), fail.is_none());
        }
    }

    /// 破棄した後に同じ値の handle が返っても、控えは後から作った側の番号と内容に付ける。
    #[test]
    fn the_probe_numbers_a_reused_handle_as_the_later_target() {
        let probe = probe::TargetProbe::default();
        let probed = probe::Probed {
            calls: recorder(),
            probe: &probe,
        };
        let checked = CheckedTargets::new(&probed, (MAX, MAX), specs(false)).unwrap();
        probe.take_calls();
        for number in [1, 2] {
            // 中の記録を空にすると、`Recorder` は同じ番号の handle をもう一度返す。
            probed.calls.log.borrow_mut().clear();
            let raw = create_raw_targets(&probed, MEMORY, &checked, |_| true)
                .unwrap()
                .pop()
                .unwrap();
            assert_eq!(raw.image, vk::Image::from_raw(1));
            assert_eq!(raw.memory, vk::DeviceMemory::from_raw(1));
            assert_eq!(raw.view, vk::ImageView::from_raw(1));
            destroy_raw_target(&probed, raw);
            let expected = [
                "image", "allocate", "bind", "view", "-view", "-image", "-memory",
            ]
            .map(|call| format!("{call} {number}"));
            assert_eq!(probe.take_calls(), expected);
            let made = probe.made();
            assert_eq!(made.len(), number);
            for target in &made {
                assert_eq!(target.requirements.size, 64);
                assert_eq!(target.allocation, Some((64, 1)));
                assert_eq!(target.memory, Some(vk::DeviceMemory::from_raw(1)));
                assert_eq!(target.view, Some(vk::ImageView::from_raw(1)));
            }
        }
    }
}

/// 描画先の作成・後始末・破棄を公開の口から device で通す試験（TASK-393 のポインタ）。`--ignored` を付けたときだけ走る。
///
/// 下位の呼び出しの控え（`probe`）と非公開の表を読むので lib の中に置く。実効の版が 1.3 以上の device が要る。
#[cfg(test)]
mod device_tests {
    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{DeviceOwnership, DeviceRequest, Profile};
    use fandhe_silicon_core::graphics::CompareFunction;
    use fandhe_silicon_core::memory::{BufferUsage, MemoryOps};

    use super::super::{EXCLUDED_MEMORY_PROPERTIES, open_device};
    use super::*;

    const PAIR_OP: &str = "create_offscreen_target_with_depth";
    /// 1280 × 720 の 1 画素 4 バイト。
    const BYTES: u64 = 3_686_400;
    /// 1280 × 720 の 1 画素 16 バイト（`Rgba32Float`）。
    const RGBA32F_BYTES: u64 = 14_745_600;
    /// 描画先 1 つを作る呼び出し。番号を付けて使う。
    const CREATE: [&str; 4] = ["image", "allocate", "bind", "view"];
    /// 描画先 1 つを解放する呼び出し。番号を付けて使う。
    const RELEASE: [&str; 3] = ["-view", "-image", "-memory"];

    fn open() -> VulkanDevice {
        open_device(&DeviceRequest {
            backend: BackendKind::Vulkan,
            profile: Profile::Graphics,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("open_device")
    }

    fn color(device: &VulkanDevice) -> Result<RenderTargetHandle, ContractError> {
        device.create_offscreen_target(1280, 720, PixelFormat::Rgba8Unorm)
    }

    fn pair(
        device: &VulkanDevice,
    ) -> Result<(RenderTargetHandle, RenderTargetHandle), ContractError> {
        device.create_offscreen_target_with_depth(
            1280,
            720,
            PixelFormat::Rgba8Unorm,
            DepthConfig {
                format: DepthFormat::Depth32Float,
                clear_value: 1.0,
                compare: CompareFunction::Less,
                write_enabled: true,
            },
        )
    }

    /// 同じ値の handle をもう 1 つ作る。
    fn again(target: &RenderTargetHandle) -> RenderTargetHandle {
        RenderTargetHandle::__backend_new(
            target.__backend_generation(),
            target.__backend_id(),
            target.__backend_device_id(),
        )
    }

    fn target_count(device: &VulkanDevice) -> usize {
        device.lock().targets.allocations()
    }

    /// `kinds` の呼び出しに番号 `number` を付けた並び。
    fn numbered(kinds: &[&str], number: usize) -> Vec<String> {
        kinds.iter().map(|k| format!("{k} {number}")).collect()
    }

    /// 問合せの後に、`count` 個の描画先を順に作る並び。
    fn creation(queries: &[&str], count: usize) -> Vec<String> {
        let mut calls: Vec<String> = queries.iter().map(|q| (*q).to_owned()).collect();
        calls.extend((1..=count).flat_map(|n| numbered(&CREATE, n)));
        calls
    }

    /// `number` 番目に作った image に渡した値と、Vulkan が返した要るメモリ・選んだメモリ型を照らし、1 行出す。
    /// `target` は、その image を持つはずの handle。
    fn check_made(
        device: &VulkanDevice,
        number: usize,
        target: &RenderTargetHandle,
        format: vk::Format,
        usage: vk::ImageUsageFlags,
        aspect: vk::ImageAspectFlags,
    ) {
        let made = device.graphics.probe.made().swap_remove(number - 1);
        assert!(made.spec.format == format);
        assert_eq!((made.spec.width, made.spec.height), (1280, 720));
        assert!(made.spec.usage == usage);
        assert!(made.spec.aspect == aspect);
        let required = made.requirements;
        assert!(required.size >= BYTES, "required size {}", required.size);
        let (size, index) = made.allocation.expect("allocation");
        assert_eq!(size, required.size);
        assert_ne!(required.memory_type_bits & (1 << index), 0);
        let index = usize::try_from(index).expect("index");
        let memory_type = device.memory_types[index];
        let flags = memory_type.property_flags;
        assert!(flags.contains(vk::MemoryPropertyFlags::DEVICE_LOCAL));
        assert!(!flags.intersects(EXCLUDED_MEMORY_PROPERTIES));
        let heap = usize::try_from(memory_type.heap_index).expect("heap");
        assert!(size <= device.heap_sizes[heap]);
        println!(
            "target {number}: vk_format={} extent={}x{} required_size={size} memory_type={index} memory_flags={:#x}",
            made.spec.format.as_raw(),
            made.spec.width,
            made.spec.height,
            flags.as_raw()
        );

        let buffers = device.lock();
        let entry = &buffers.targets.map[&target.__backend_id()];
        assert_eq!(entry.generation, target.__backend_generation());
        assert_eq!(entry.raw.image, made.image);
        assert_eq!(Some(entry.raw.memory), made.memory);
        assert_eq!(Some(entry.raw.view), made.view);
    }

    /// 色だけの作成は、問合せ・image・確保・結び付け・view を 1 回ずつ呼び、`R8G8B8A8_UNORM` の 1280 × 720 の image を作る。
    /// 破棄は view・image・メモリの順に 1 回ずつ解放する。
    // TEX-2
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_color_target_is_an_rgba8_image_in_device_local_memory() {
        let device = open();
        let target = color(&device).expect("create color target");
        let probe = &device.graphics.probe;
        assert_eq!(probe.take_calls(), creation(&["query color"], 1));
        check_made(
            &device,
            1,
            &target,
            vk::Format::R8G8B8A8_UNORM,
            vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC,
            vk::ImageAspectFlags::COLOR,
        );
        assert_eq!(device.lock().in_use_allocations(), 1);
        device.destroy_offscreen_target(target);
        assert_eq!(probe.take_calls(), numbered(&RELEASE, 1));
        assert_eq!(target_count(&device), 0);
    }

    /// `Bgra8Unorm` の色だけの作成は、問合せ・image・確保・結び付け・view を 1 回ずつ呼び、
    /// `B8G8R8A8_UNORM` の 1280 × 720 の image を作る。破棄は view・image・メモリの順に行う。
    // TEX-7
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_bgra8_color_target_is_a_b8g8r8a8_image_in_device_local_memory() {
        let device = open();
        let target = device
            .create_offscreen_target(1280, 720, PixelFormat::Bgra8Unorm)
            .expect("create bgra8 color target");
        let probe = &device.graphics.probe;
        assert_eq!(probe.take_calls(), creation(&["query color"], 1));
        check_made(
            &device,
            1,
            &target,
            vk::Format::B8G8R8A8_UNORM,
            vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC,
            vk::ImageAspectFlags::COLOR,
        );
        assert_eq!(device.lock().in_use_allocations(), 1);
        device.destroy_offscreen_target(target);
        assert_eq!(probe.take_calls(), numbered(&RELEASE, 1));
        assert_eq!(target_count(&device), 0);
    }

    /// 深度つきの作成は、両方を問い合わせてから色・深度の順に作る。深度は `D32_SFLOAT` で、幅と高さは色と同じ。
    // TEX-4
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_depth_target_is_a_d32_sfloat_image_of_the_color_size() {
        let device = open();
        let (color, depth) = pair(&device).expect("create color and depth targets");
        let probe = &device.graphics.probe;
        assert_eq!(
            probe.take_calls(),
            creation(&["query color", "query depth"], 2)
        );
        check_made(
            &device,
            1,
            &color,
            vk::Format::R8G8B8A8_UNORM,
            vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC,
            vk::ImageAspectFlags::COLOR,
        );
        check_made(
            &device,
            2,
            &depth,
            vk::Format::D32_SFLOAT,
            vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT,
            vk::ImageAspectFlags::DEPTH,
        );
        assert_eq!(device.lock().in_use_allocations(), 2);
        // 片方ずつ、どちらの順でも破棄できる。
        device.destroy_offscreen_target(color);
        assert_eq!(probe.take_calls(), numbered(&RELEASE, 1));
        assert_eq!(target_count(&device), 1);
        device.destroy_offscreen_target(depth);
        assert_eq!(probe.take_calls(), numbered(&RELEASE, 2));
        assert_eq!(target_count(&device), 0);
    }

    /// `Rgba32Float` の色だけの作成は、問合せ・image・確保・結び付け・view を 1 回ずつ呼び、
    /// `R32G32B32A32_SFLOAT` の 1280 × 720 の image を作る。要る大きさは 1 画素 16 バイトの分以上。
    // TEX-7
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_color_target_in_rgba32float_is_an_r32g32b32a32_sfloat_image() {
        let device = open();
        let target = device
            .create_offscreen_target(1280, 720, PixelFormat::Rgba32Float)
            .expect("create Rgba32Float color target");
        let probe = &device.graphics.probe;
        assert_eq!(probe.take_calls(), creation(&["query color"], 1));
        check_made(
            &device,
            1,
            &target,
            vk::Format::R32G32B32A32_SFLOAT,
            vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC,
            vk::ImageAspectFlags::COLOR,
        );
        let made = probe.made().swap_remove(0);
        assert_eq!(made.spec.bytes, RGBA32F_BYTES);
        assert!(
            made.requirements.size >= RGBA32F_BYTES,
            "required size {}",
            made.requirements.size
        );
        assert_eq!(device.lock().in_use_allocations(), 1);
        device.destroy_offscreen_target(target);
        assert_eq!(probe.take_calls(), numbered(&RELEASE, 1));
        assert_eq!(target_count(&device), 0);
    }

    /// 深度つきの作成の途中の 1 つを失敗させると、実物の資源のうち作り終えた分だけを 1 回ずつ解放し、表に何も残さない。
    /// 同じ device で次の作成が通り、失敗した作成の識別子は使わない。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_failure_partway_releases_the_created_resources_and_the_device_keeps_creating() {
        let device = open();
        let probe = &device.graphics.probe;
        let mut issued = 0;
        for (call, released) in [
            ("image", &RELEASE[..0]),
            ("allocate", &RELEASE[1..2]),
            ("bind", &RELEASE[1..]),
            ("view", &RELEASE[1..]),
        ] {
            for failed in [1, 2] {
                for code in [
                    vk::Result::ERROR_OUT_OF_DEVICE_MEMORY,
                    vk::Result::ERROR_UNKNOWN,
                ] {
                    let name = format!("{call} {failed}");
                    probe.restart(Some((name.clone(), code)));
                    let error = pair(&device).map(|_| ()).expect_err("injected failure");
                    if code == vk::Result::ERROR_UNKNOWN {
                        assert!(
                            matches!(error, ContractError::BackendFailure { op: PAIR_OP, .. }),
                            "{name}: {error:?}"
                        );
                    } else {
                        assert_eq!(
                            error,
                            ContractError::AllocationFailed {
                                requested_bytes: BYTES
                            },
                            "{name}"
                        );
                    }
                    let calls = probe.take_calls();
                    let at = calls.iter().position(|c| *c == name).expect("failed call");
                    let mut expected = numbered(released, failed);
                    if failed == 2 {
                        expected.extend(numbered(&RELEASE, 1));
                    }
                    assert_eq!(calls[at + 1..], expected, "{name}");
                    assert_eq!(target_count(&device), 0, "{name}");
                    issued += 2;
                }
            }
        }
        probe.restart(None);
        let (color, depth) = pair(&device).expect("create after the failures");
        assert_eq!(
            (color.__backend_id(), depth.__backend_id()),
            (issued + 1, issued + 2)
        );
        device.destroy_offscreen_target(color);
        device.destroy_offscreen_target(depth);
        assert_eq!(target_count(&device), 0);
    }

    /// 確保の数の上限を 2 に下げた device で、バッファと描画先が同じ上限を分け合う。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn buffers_and_targets_share_the_allocation_count_limit() {
        let mut device = open();
        device.max_memory_allocation_count = 2;
        let probe = &device.graphics.probe;
        let refused = Some(ContractError::AllocationFailed {
            requested_bytes: BYTES,
        });
        let buffer = device.allocate(16, BufferUsage::STORAGE).expect("allocate");
        let target = color(&device).expect("create within the limit");
        probe.restart(None);

        // 上限に届いているので、描画先もバッファも確保しない。
        assert_eq!(color(&device).err(), refused);
        assert_eq!(probe.take_calls(), ["query color"]);
        let buffer_calls = device.test_native_allocation_calls();
        assert_eq!(
            device.allocate(32, BufferUsage::STORAGE).err(),
            Some(ContractError::AllocationFailed {
                requested_bytes: 32
            })
        );
        assert_eq!(device.test_native_allocation_calls(), buffer_calls);

        // 1 つ空けると、組の色までは作れて、深度で拒まれ、色を解放する。
        device.destroy_offscreen_target(target);
        probe.restart(None);
        assert_eq!(pair(&device).err(), refused);
        let mut expected = creation(&["query color", "query depth"], 1);
        expected.extend(numbered(&RELEASE, 1));
        assert_eq!(probe.take_calls(), expected);
        assert_eq!(target_count(&device), 0);

        // 再利用の一覧のバッファは、足りないときに解放されて場所を空ける。
        device.free(buffer);
        assert_eq!(device.lock().pool.len(), 1);
        let (color, depth) = pair(&device).expect("create after releasing the pool");
        assert_eq!(device.lock().pool.len(), 0);
        assert_eq!(target_count(&device), 2);
        device.destroy_offscreen_target(color);
        device.destroy_offscreen_target(depth);
    }

    /// 別の device・世代違い・識別子違い・破棄した後の handle は、下位の API を呼ばず、表も変えない。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn destroying_a_foreign_stale_or_released_handle_does_nothing() {
        let device = open();
        let other = open();
        let target = color(&device).expect("create on the device");
        let foreign = color(&other).expect("create on the other device");
        let (generation, id) = (target.__backend_generation(), target.__backend_id());
        let released = again(&target);
        let probe = &device.graphics.probe;
        probe.take_calls();
        // 別の device の handle は、世代と識別子を合わせても device の識別子で分かれる。
        for handle in [
            again(&foreign),
            RenderTargetHandle::__backend_new(generation, id, foreign.__backend_device_id()),
            RenderTargetHandle::__backend_new(generation + 1, id, device.id),
            RenderTargetHandle::__backend_new(generation, id + 1, device.id),
        ] {
            device.destroy_offscreen_target(handle);
            assert!(probe.take_calls().is_empty());
            assert_eq!(target_count(&device), 1);
        }
        device.destroy_offscreen_target(target);
        assert_eq!(probe.take_calls(), numbered(&RELEASE, 1));
        device.destroy_offscreen_target(released);
        assert!(probe.take_calls().is_empty());
        assert_eq!(target_count(&other), 1);
        other.destroy_offscreen_target(foreign);
        assert_eq!(target_count(&other), 0);
    }

    /// 破棄しなかった描画先は、device の破棄の中で、作った順に view・image・メモリの順で 1 回ずつ解放する。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn dropping_the_device_releases_the_remaining_targets() {
        let device = open();
        let probe = device.graphics.probe.clone();
        let first = color(&device).expect("create the first target");
        pair(&device).expect("create color and depth targets");
        device.destroy_offscreen_target(first);
        probe.take_calls();
        drop(device);
        let mut expected = numbered(&RELEASE, 2);
        expected.extend(numbered(&RELEASE, 3));
        assert_eq!(probe.take_calls(), expected);
    }

    /// 門で止めた投入を、`target` が使った投入として書き込む。
    #[cfg(feature = "fault-injection")]
    fn hold(
        device: &VulkanDevice,
        target: &RenderTargetHandle,
    ) -> fandhe_silicon_core::execution::SubmitToken {
        use fandhe_silicon_core::device::Device;
        use fandhe_silicon_core::execution::CommandQueue;
        use fandhe_silicon_core::fault::{HookFault, inject};

        assert_eq!(inject(device.fault_hooks(), HookFault::ArmGate), Ok(()));
        let token = device.submit(device.create_encoder(), &[]).expect("submit");
        let mut buffers = device.lock();
        let entry = buffers.targets.map.get_mut(&target.__backend_id());
        entry
            .expect("the target")
            .uses
            .add(token.sequence, |_| true);
        token
    }

    /// 終わっていない投入が使う描画先は、破棄で表から外れるが解放されず、投入が終わった後の `poll` の中で 1 回だけ解放される。
    #[cfg(feature = "fault-injection")]
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_target_in_use_is_released_after_its_submission_finishes() {
        use fandhe_silicon_core::device::Device;
        use fandhe_silicon_core::error::CompletionState;
        use fandhe_silicon_core::execution::CommandQueue;
        use fandhe_silicon_core::fault::{HookFault, inject};

        let device = open();
        let probe = &device.graphics.probe;
        let target = color(&device).expect("create");
        let released = again(&target);
        let token = hold(&device, &target);
        probe.take_calls();
        assert_eq!(device.pending_release_count(), Some(0));
        device.destroy_offscreen_target(target);
        device.destroy_offscreen_target(released);
        assert!(device.lock().targets.map.is_empty());
        assert_eq!(device.pending_release_count(), Some(1));
        assert_eq!(target_count(&device), 1);
        assert_eq!(device.poll(token), CompletionState::Pending);
        assert!(probe.take_calls().is_empty());

        assert_eq!(inject(device.fault_hooks(), HookFault::OpenGate), Ok(()));
        let start = std::time::Instant::now();
        while device.poll(token) != CompletionState::Complete {
            assert!(start.elapsed().as_secs() < 30, "the submission is stuck");
        }
        assert_eq!(device.poll(token), CompletionState::Complete);
        assert_eq!(probe.take_calls(), numbered(&RELEASE, 1));
        assert_eq!(device.pending_release_count(), Some(0));
        assert_eq!(target_count(&device), 0);
    }

    /// 解放を遅らせたまま device を破棄すると、投入を待った後に 1 回だけ解放する。
    #[cfg(feature = "fault-injection")]
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn dropping_the_device_releases_a_delayed_target() {
        let device = open();
        let probe = device.graphics.probe.clone();
        let target = color(&device).expect("create");
        hold(&device, &target);
        device.destroy_offscreen_target(target);
        probe.take_calls();
        drop(device);
        assert_eq!(probe.take_calls(), numbered(&RELEASE, 1));
    }

    /// 模擬のロストの後の作成は、下位の API を呼ばずに今の世代の `DeviceLost` を返す。ロストの前に作った描画先は、破棄と
    /// device の破棄のどちらでも 1 回ずつ解放される。
    #[cfg(feature = "fault-injection")]
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn after_a_simulated_loss_creation_is_rejected_and_earlier_targets_are_released() {
        use fandhe_silicon_core::device::Device;
        use fandhe_silicon_core::error::DeviceLostReason;
        use fandhe_silicon_core::fault::{HookFault, inject};

        let device = open();
        let probe = device.graphics.probe.clone();
        let (color_target, _depth) = pair(&device).expect("create before the loss");
        let released = again(&color_target);
        assert_eq!(
            inject(
                device.fault_hooks(),
                HookFault::DeviceLost(DeviceLostReason::Unknown)
            ),
            Ok(())
        );
        let lost = Some(ContractError::DeviceLost {
            generation: device.generation(),
        });
        assert!(color_target.__backend_generation() < device.generation());
        probe.take_calls();
        assert_eq!(color(&device).err(), lost);
        assert_eq!(pair(&device).err(), lost);
        assert!(probe.take_calls().is_empty());
        assert_eq!(target_count(&device), 2);

        device.destroy_offscreen_target(color_target);
        assert_eq!(probe.take_calls(), numbered(&RELEASE, 1));
        device.destroy_offscreen_target(released);
        assert!(probe.take_calls().is_empty());
        assert_eq!(target_count(&device), 1);
        drop(device);
        assert_eq!(probe.take_calls(), numbered(&RELEASE, 2));
    }

    /// 作る大きさ（幅, 高さ）。いずれも最小の保証の 4096 以下。
    const SIZES: [(u32, u32); 4] = [(1, 1), (640, 480), (1920, 1080), (4096, 4096)];

    /// 控えの 1 件目の image の要る大きさ。無ければ `none`。
    fn required_size(device: &VulkanDevice) -> String {
        device
            .graphics
            .probe
            .made()
            .first()
            .map_or_else(|| "none".to_owned(), |m| m.requirements.size.to_string())
    }

    /// 控えの 1 件目が `Rgba8Unorm` の幅 × 高さの image で、要る大きさが `bytes` 以上であることを照らす。
    fn check_size(device: &VulkanDevice, width: u32, height: u32, bytes: u64) {
        let made = device.graphics.probe.made();
        assert_eq!(made.len(), 1);
        let first = &made[0];
        assert!(first.spec.format == vk::Format::R8G8B8A8_UNORM);
        assert_eq!((first.spec.width, first.spec.height), (width, height));
        assert!(
            first.requirements.size >= bytes,
            "required size {}",
            first.requirements.size
        );
    }

    /// 1280 × 720 以外の大きさでも、作った image の要る大きさは幅 × 高さ × 4 バイト以上で、確保の大きさと等しい。
    // TEX-38
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn targets_of_other_sizes_are_created_with_the_bytes_of_their_image() {
        let device = open();
        for (width, height) in SIZES {
            assert!(
                width <= device.limits.max_texture_size && height <= device.limits.max_texture_size
            );
            device.graphics.probe.restart(None);
            let target = device
                .create_offscreen_target(width, height, PixelFormat::Rgba8Unorm)
                .expect("create");
            let bytes = u64::from(width) * u64::from(height) * 4;
            assert_eq!(offscreen_target_bytes(width, height, 4), Ok(bytes));
            check_size(&device, width, height, bytes);
            let allocation = device.graphics.probe.made()[0]
                .allocation
                .expect("allocation");
            assert_eq!(
                allocation.0,
                device.graphics.probe.made()[0].requirements.size
            );
            println!(
                "target_size: {width}x{height} bytes={bytes} required_size={}",
                required_size(&device)
            );
            device.destroy_offscreen_target(target);
            assert_eq!(target_count(&device), 0);
        }
    }

    /// 上限ちょうどの大きさは、作れるか、上限の検査で拒まれるか、確保できずに要る大きさを返すかのどれかで、表には残らない。
    // TEX-38
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_target_at_the_size_limit_is_created_or_reports_its_exact_cause() {
        let device = open();
        let max = device.limits.max_texture_size;
        let bytes = offscreen_target_bytes(max, max, 4).expect("bytes");
        device.graphics.probe.restart(None);
        let outcome = match device.create_offscreen_target(max, max, PixelFormat::Rgba8Unorm) {
            Ok(target) => {
                check_size(&device, max, max, bytes);
                device.destroy_offscreen_target(target);
                "created"
            }
            Err(ContractError::InvalidArgument(_)) => {
                let calls = device.graphics.probe.take_calls();
                assert!(calls.iter().all(|call| !call.starts_with("image")));
                "invalid_argument"
            }
            Err(ContractError::AllocationFailed { requested_bytes }) => {
                assert_eq!(requested_bytes, bytes);
                "failed"
            }
            Err(other) => panic!("{other:?}"),
        };
        assert_eq!(target_count(&device), 0);
        println!(
            "target_size_limit: {outcome} {max}x{max} Rgba8Unorm required_size={}",
            required_size(&device)
        );
    }
}

/// 模擬のロストの後の描画先の破棄を Vulkan の device で照らす試験（TASK-402 のポインタ）。`--ignored` を付けたときだけ走る。
#[cfg(all(test, feature = "graphics", feature = "fault-injection"))]
mod target_destroy_lost_device_tests {
    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{Device, DeviceOwnership, DeviceRequest, Profile};
    use fandhe_silicon_core::error::DeviceLostReason;
    use fandhe_silicon_core::fault::{HookFault, inject};
    use fandhe_silicon_core::graphics::CompareFunction;

    use super::super::open_device;
    use super::*;

    fn open() -> VulkanDevice {
        open_device(&DeviceRequest {
            backend: BackendKind::Vulkan,
            profile: Profile::Graphics,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("open_device")
    }

    fn lose(device: &VulkanDevice) {
        assert_eq!(
            inject(
                device.fault_hooks(),
                HookFault::DeviceLost(DeviceLostReason::Unknown)
            ),
            Ok(())
        );
    }

    /// 色の描画先を作る。作れない device（`Unsupported`）では `None`。
    fn color(device: &VulkanDevice) -> Option<RenderTargetHandle> {
        match device.create_offscreen_target(64, 64, PixelFormat::Rgba8Unorm) {
            Ok(target) => Some(target),
            Err(ContractError::Unsupported {
                op: "create_offscreen_target",
                backend: BackendKind::Vulkan,
            }) => None,
            Err(other) => panic!("{other:?}"),
        }
    }

    /// 色と深度の組を作る。作れない device（`Unsupported`）では `None`。
    fn pair(device: &VulkanDevice) -> Option<(RenderTargetHandle, RenderTargetHandle)> {
        match device.create_offscreen_target_with_depth(
            64,
            64,
            PixelFormat::Rgba8Unorm,
            DepthConfig {
                format: DepthFormat::Depth32Float,
                clear_value: 1.0,
                compare: CompareFunction::Less,
                write_enabled: true,
            },
        ) {
            Ok(both) => Some(both),
            Err(ContractError::Unsupported {
                op: "create_offscreen_target_with_depth",
                ..
            }) => None,
            Err(other) => panic!("{other:?}"),
        }
    }

    /// 同じ値の handle をもう 1 つ作る。
    fn again(target: &RenderTargetHandle) -> RenderTargetHandle {
        RenderTargetHandle::__backend_new(
            target.__backend_generation(),
            target.__backend_id(),
            target.__backend_device_id(),
        )
    }

    fn table_len(device: &VulkanDevice) -> usize {
        device.lock().targets.allocations()
    }

    fn in_table(device: &VulkanDevice, id: u64) -> bool {
        device.lock().targets.map.contains_key(&id)
    }

    fn allocations(device: &VulkanDevice) -> usize {
        device.lock().in_use_allocations()
    }

    /// 表の件数と確保の数。
    fn state(device: &VulkanDevice) -> (usize, usize) {
        (table_len(device), allocations(device))
    }

    // TEX-13
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn target_made_before_the_loss_is_released_by_destroy_after_it() {
        let device = open();
        let (len0, allocs0) = state(&device);
        let Some(target) = color(&device) else {
            return;
        };
        let id = target.__backend_id();
        assert_eq!(state(&device), (len0 + 1, allocs0 + 1));
        assert!(in_table(&device, id));
        lose(&device);
        assert!(target.__backend_generation() < device.generation());
        assert_eq!(state(&device), (len0 + 1, allocs0 + 1));

        device.destroy_offscreen_target(target);

        assert_eq!(state(&device), (len0, allocs0));
        assert!(!in_table(&device, id));
    }

    // TEX-13
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn destroying_after_the_loss_twice_changes_nothing() {
        let device = open();
        let (len0, allocs0) = state(&device);
        let Some(target) = color(&device) else {
            return;
        };
        let Some((pair_color, pair_depth)) = pair(&device) else {
            device.destroy_offscreen_target(target);
            return;
        };
        let (color_id, depth_id) = (pair_color.__backend_id(), pair_depth.__backend_id());
        assert_eq!(state(&device), (len0 + 3, allocs0 + 3));
        lose(&device);

        let copy = again(&target);
        device.destroy_offscreen_target(target);
        let after_first = state(&device);
        assert_eq!(after_first, (len0 + 2, allocs0 + 2));
        device.destroy_offscreen_target(copy);
        assert_eq!(state(&device), after_first);

        device.destroy_offscreen_target(pair_color);
        assert_eq!(state(&device), (len0 + 1, allocs0 + 1));
        assert!(!in_table(&device, color_id));
        assert!(in_table(&device, depth_id));
        device.destroy_offscreen_target(pair_depth);
        assert_eq!(state(&device), (len0, allocs0));
        assert!(!in_table(&device, depth_id));
    }
}
