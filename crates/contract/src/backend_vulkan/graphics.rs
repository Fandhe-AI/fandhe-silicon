//! Vulkan の背後実装の描画の口（`GraphicsOps`）。feature `graphics` で有効になる。
//!
//! `Profile::Graphics` で作った device の `graphics()` が返す口で、描画先の作成と破棄だけを行う。パイプラインの作成・記録・
//! 描画・投入・写しの操作は、引数を見ずに `Unsupported` を返す。シェーダーの入力はどの経路でも下位の API に渡さない。
//!
//! 描画先は 2 次元・1 mip・1 層・1 サンプルの image と、それだけに結び付けた `DEVICE_LOCAL` のメモリと、全体を指す view の組。
//! 表はバッファの表と同じ錠（`Buffers` の `targets`）の中に置き、`maxMemoryAllocationCount` の照らしはバッファの確保と同じ判定を使う。
//! 下位の呼び出しは `TargetCalls` の裏に置き、作成の順と途中の失敗の後始末は device に触らない試験で確かめる。
//!
//! spec との対応: TASK-393（ポインタ表記。説明は `docs/vulkan-offscreen-target.md`）。

use std::collections::BTreeMap;

use ash::vk;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    BindingLayout, CommandEncoder, ConstantBinding, ImportedSemaphoreHandle, PipelineHandle,
    PipelineInput, SubmitToken,
};
use fandhe_silicon_core::graphics::{
    DepthConfig, DepthFormat, GraphicsOps, IndexFormat, PixelFormat, RenderEncoder, ScissorRect,
    Viewport, depth_format_bytes, offscreen_target_bytes, pixel_format_bytes,
    validate_offscreen_target_size,
};
use fandhe_silicon_core::memory::BufferHandle;
use fandhe_silicon_core::render_target::RenderTargetHandle;

use super::{BACKEND, Buffers, VulkanDevice, remove_issued, unsupported};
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
    /// メモリのヒープの大きさ。添字は `VkMemoryType::heapIndex`。
    pub(super) heap_sizes: Vec<u64>,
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
}

/// device が持つ描画先の表。識別子は 1 から払い出し、再利用しない。
#[derive(Default)]
pub(super) struct TargetTable {
    last_id: u64,
    map: BTreeMap<u64, TargetEntry>,
}

impl TargetTable {
    /// 表にある描画先の数。1 件に 1 つの `VkDeviceMemory` を持つ。
    pub(super) fn len(&self) -> usize {
        self.map.len()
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
    depth: Option<DepthFormat>,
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
fn color_format(format: PixelFormat) -> Option<vk::Format> {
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
        Some(format) => Some((
            format,
            offscreen_target_bytes(width, height, depth_format_bytes(format))?,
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
        bytes: color_bytes,
    }];
    if let Some((format, bytes)) = depth {
        specs.push(TargetSpec {
            op,
            width,
            height,
            format: depth_format(format).ok_or_else(|| unsupported(op))?,
            usage: vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT,
            aspect: vk::ImageAspectFlags::DEPTH,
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

/// 描画先のメモリ型が持ってはいけない性質。有効にしていない機能の型と、この用途で使えない型を除く。
const EXCLUDED_MEMORY_PROPERTIES: vk::MemoryPropertyFlags = vk::MemoryPropertyFlags::from_raw(
    vk::MemoryPropertyFlags::PROTECTED.as_raw()
        | vk::MemoryPropertyFlags::LAZILY_ALLOCATED.as_raw()
        | vk::MemoryPropertyFlags::DEVICE_COHERENT_AMD.as_raw()
        | vk::MemoryPropertyFlags::DEVICE_UNCACHED_AMD.as_raw(),
);

/// メモリ型を選ぶ材料。どれも `open_device` が捕捉した値。
#[derive(Clone, Copy)]
struct TargetMemory<'a> {
    types: &'a [vk::MemoryType],
    heap_sizes: &'a [u64],
    /// 1 回の `vkAllocateMemory` の上限。
    max_allocation_size: u64,
}

impl TargetMemory<'_> {
    /// 要る大きさとメモリ型のビットから、`DEVICE_LOCAL` の最初のメモリ型の添字を返す。無ければ `None`。
    ///
    /// 要る大きさが 1 回の確保の上限を超えるとき、またはその型のヒープの大きさを超えるときも選ばない。
    fn select(self, required_size: u64, type_bits: u32) -> Option<u32> {
        if required_size > self.max_allocation_size {
            return None;
        }
        self.types
            .iter()
            .enumerate()
            .take(32)
            .find(|(i, t)| {
                type_bits & (1_u32 << i) != 0
                    && t.property_flags
                        .contains(vk::MemoryPropertyFlags::DEVICE_LOCAL)
                    && !t.property_flags.intersects(EXCLUDED_MEMORY_PROPERTIES)
                    && usize::try_from(t.heap_index)
                        .ok()
                        .and_then(|heap| self.heap_sizes.get(heap))
                        .is_some_and(|size| required_size <= *size)
            })
            .and_then(|(i, _)| u32::try_from(i).ok())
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
    memory: TargetMemory<'_>,
    spec: &TargetSpec,
) -> Result<RawTarget, ContractError> {
    let image = calls
        .create_image(spec)
        .map_err(|e| spec.failure("create_image", e))?;
    let requirements = calls.memory_requirements(image);
    let Some(index) = memory.select(requirements.size, requirements.memory_type_bits) else {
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
    memory: TargetMemory<'_>,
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
    memory: TargetMemory<'_>,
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
    let created = create_raw_targets(calls, memory, targets, |made| admit(buffers, made))?;
    Ok((first_id..)
        .zip(created)
        .map(|(id, raw)| {
            buffers
                .targets
                .map
                .insert(id, TargetEntry { raw, generation });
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
) -> Option<RawTarget> {
    if target.__backend_device_id() != device_id {
        return None;
    }
    remove_issued(
        &mut table.map,
        target.__backend_id(),
        target.__backend_generation(),
        |entry| entry.generation,
    )
    .map(|entry| entry.raw)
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
                vk::ImageType::TYPE_2D,
                vk::ImageTiling::OPTIMAL,
                spec.usage,
                vk::ImageCreateFlags::empty(),
            )
        }
    }

    fn create_image(&self, spec: &TargetSpec) -> Result<vk::Image, vk::Result> {
        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(spec.format)
            .extent(vk::Extent3D {
                width: spec.width,
                height: spec.height,
                depth: 1,
            })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(spec.usage)
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(vk::ImageLayout::UNDEFINED);
        // SAFETY: `device` は生きている device。`info` は呼び出しの間だけ生きる局所の値で、`pNext` は無い。幅・高さは 1 以上で
        // （`plan_targets`）、同じ形式・種類・並べ方・用途・旗で問い合わせた `maxExtent` と、framebuffer の幅・高さの上限の
        // 両方以下。1 mip・1 層・1 サンプル・奥行き 1 も同じ問合せの答えの中にある（`check_target_limits`。`create_raw_targets` は、
        // それを全部通した `CheckedTargets` だけを受ける）。共有は `EXCLUSIVE`、初めの配置は `UNDEFINED`。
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
        // メモリを結び付けていない image で、`size` はその要るメモリの大きさそのもの。メモリ型の添字は `TargetMemory::select` が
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
        let info = vk::ImageViewCreateInfo::default()
            .image(image)
            .view_type(vk::ImageViewType::TYPE_2D)
            .format(spec.format)
            .subresource_range(vk::ImageSubresourceRange {
                aspect_mask: spec.aspect,
                base_mip_level: 0,
                level_count: 1,
                base_array_layer: 0,
                layer_count: 1,
            });
        // SAFETY: `image` は直前にこの device から作ってメモリを結び付けた、1 mip・1 層の 2 次元の image。`info` は呼び出しの
        // 間だけ生きる局所の値で、`pNext` は無い。形式は image と同じ、範囲は唯一の mip と層、面は形式の持つもの
        // （色は `COLOR`、深度は `DEPTH`）。用途は image から継ぎ、色か深度の描画先を含む。
        unsafe { self.device.create_image_view(&info, None) }
    }

    fn destroy_view(&self, view: vk::ImageView) {
        // SAFETY: `view` はこの device から作ったもので、`release_target_parts` の呼び出し側が持ち主の値を消費して 1 回だけ渡す。
        // この背後実装には描画先を使う投入が無いので、GPU の処理は view を使っていない。image より先に壊す。
        unsafe { self.device.destroy_image_view(view, None) }
    }

    fn destroy_image(&self, image: vk::Image) {
        // SAFETY: `image` はこの device から作ったもので、持ち主の値を消費して 1 回だけ渡される。指す view は先に壊していて、
        // 描画先を使う投入は無い。結び付けたメモリより先に壊す。
        unsafe { self.device.destroy_image(image, None) }
    }

    fn free_memory(&self, memory: vk::DeviceMemory) {
        // SAFETY: `memory` はこの device から確保したもので、持ち主の値を消費して 1 回だけ渡される。結び付けた image は
        // 先に壊していて、マップはしていない。
        unsafe { self.device.free_memory(memory, None) }
    }
}

/// device の破棄で、表に残る描画先を全部解放する。`Native` が device を破棄する前に呼ぶ。
pub(super) fn destroy_all(
    instance: &ash::Instance,
    context: &TargetContext,
    device: &ash::Device,
    targets: &mut TargetTable,
) {
    let calls = VulkanTargetCalls {
        instance,
        physical: context.physical,
        device,
    };
    for entry in std::mem::take(&mut targets.map).into_values() {
        destroy_raw_target(&calls, entry.raw);
    }
}

impl VulkanDevice {
    /// 開いている device の下位の呼び出しの口を返す。
    fn target_calls(&self) -> Option<VulkanTargetCalls<'_>> {
        self.native.device.as_ref().map(|device| VulkanTargetCalls {
            instance: &self.native.instance,
            physical: self.graphics.physical,
            device,
        })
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
        let memory = TargetMemory {
            types: &self.memory_types,
            heap_sizes: &self.graphics.heap_sizes,
            max_allocation_size: self.max_memory_allocation_size,
        };
        let mut buffers = self.lock();
        let generation = self.current_generation();
        let ids = create_and_register(
            calls,
            memory,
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

    /// 記録先を作らない操作が返す、拒否の値を載せた記録先。
    fn rejected_render_encoder(&self, op: &'static str) -> RenderEncoder {
        RenderEncoder::__backend_new_rejected(
            self.current_generation(),
            0,
            self.id,
            unsupported(op),
        )
    }
}

/// 描画先の作成と破棄だけを行う。ほかの操作は引数を見ずに `Unsupported` を返す（記録先を作る操作は、拒否の値を載せた記録先）。
impl GraphicsOps for VulkanDevice {
    fn create_render_pipeline(
        &self,
        _vs: PipelineInput<'_>,
        _fs: PipelineInput<'_>,
        _layout: &BindingLayout,
    ) -> Result<PipelineHandle, ContractError> {
        Err(unsupported("create_render_pipeline"))
    }

    fn create_render_pipeline_with_depth(
        &self,
        _vs: PipelineInput<'_>,
        _fs: PipelineInput<'_>,
        _layout: &BindingLayout,
        _depth_format: DepthFormat,
    ) -> Result<PipelineHandle, ContractError> {
        Err(unsupported("create_render_pipeline_with_depth"))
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
    /// 色の資源を解放してから、深度のバイト数を載せた値を返す。`depth` の `format` だけを読み、ほかの欄は読まない。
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
                depth: Some(depth.format),
            })?
            .into_iter();
        match (handles.next(), handles.next()) {
            (Some(color), Some(depth)) => Ok((color, depth)),
            _ => Err(missing_target(op)),
        }
    }

    /// 描画先を表から外し、view・image・メモリの順に解放する。描画先を使う投入は無いので、その場で解放する。
    ///
    /// 別の device の handle と、払い出しの世代と識別子の組が表に無い handle は何もしない。ロストの後も、ロストの前に
    /// 作った描画先を解放する。
    fn destroy_offscreen_target(&self, target: RenderTargetHandle) {
        let mut buffers = self.lock();
        if let Some(raw) = take_target(&mut buffers.targets, self.id, &target)
            && let Some(calls) = self.target_calls()
        {
            destroy_raw_target(&calls, raw);
        }
    }

    fn create_render_encoder(&self, _target: &RenderTargetHandle) -> RenderEncoder {
        self.rejected_render_encoder("create_render_encoder")
    }

    fn create_render_encoder_with_depth(
        &self,
        _target: &RenderTargetHandle,
        _depth_target: &RenderTargetHandle,
        _clear_color: [f32; 4],
    ) -> RenderEncoder {
        self.rejected_render_encoder("create_render_encoder_with_depth")
    }

    fn draw(
        &self,
        _encoder: &mut RenderEncoder,
        _pipeline: &PipelineHandle,
        _vertex_buffer: &BufferHandle,
        _vertex_count: u32,
    ) -> Result<(), ContractError> {
        Err(unsupported("draw"))
    }

    fn draw_ex(
        &self,
        _encoder: &mut RenderEncoder,
        _pipeline: &PipelineHandle,
        _vertex_buffer: &BufferHandle,
        _vertex_count: u32,
        _vertex_constants: &[ConstantBinding<'_>],
    ) -> Result<(), ContractError> {
        Err(unsupported("draw_ex"))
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

    fn submit_render(
        &self,
        _encoder: RenderEncoder,
        _wait: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        Err(unsupported("submit_render"))
    }

    fn copy_target_to_buffer(
        &self,
        _encoder: &mut CommandEncoder,
        _target: &RenderTargetHandle,
        _dst: &BufferHandle,
        _dst_offset: u64,
    ) -> Result<(), ContractError> {
        Err(unsupported("copy_target_to_buffer"))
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

/// 描画先の入力の照らし・メモリ型の選び・作成の順と後始末・表の単体試験。device に触らない。
#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use ash::vk::Handle;

    use super::*;

    const MAX: u32 = 16384;
    const OP: &str = "op";
    const ALL_TYPES: u32 = u32::MAX;

    fn specs(depth: bool) -> Vec<TargetSpec> {
        plan(1280, 720, depth.then_some(DepthFormat::Depth32Float)).unwrap()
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
            depth,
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

    fn memory_type(flags: vk::MemoryPropertyFlags, heap_index: u32) -> vk::MemoryType {
        vk::MemoryType {
            property_flags: flags,
            heap_index,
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
    const MEMORY: TargetMemory<'static> = TargetMemory {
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
            heap_sizes: Vec::new(),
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
    fn select_takes_the_first_plain_device_local_type() {
        let local = vk::MemoryPropertyFlags::DEVICE_LOCAL;
        let types = [
            memory_type(vk::MemoryPropertyFlags::HOST_VISIBLE, 0),
            memory_type(local | vk::MemoryPropertyFlags::PROTECTED, 0),
            memory_type(local | vk::MemoryPropertyFlags::LAZILY_ALLOCATED, 0),
            memory_type(local | vk::MemoryPropertyFlags::DEVICE_COHERENT_AMD, 0),
            memory_type(local | vk::MemoryPropertyFlags::DEVICE_UNCACHED_AMD, 0),
            memory_type(local, 0),
            memory_type(local | vk::MemoryPropertyFlags::HOST_VISIBLE, 0),
        ];
        let memory = TargetMemory {
            types: &types,
            heap_sizes: &[100],
            max_allocation_size: 100,
        };
        assert_eq!(memory.select(100, ALL_TYPES), Some(5));
        assert_eq!(memory.select(100, 1 << 6), Some(6));
        assert_eq!(memory.select(100, 0b01_1111), None);
    }

    #[test]
    fn select_respects_the_allocation_limit_and_the_heap_size() {
        let local = vk::MemoryPropertyFlags::DEVICE_LOCAL;
        let types = [
            memory_type(local, 0),
            memory_type(local, 1),
            memory_type(local, 9),
        ];
        let memory = TargetMemory {
            types: &types,
            heap_sizes: &[10, 20],
            max_allocation_size: 15,
        };
        assert_eq!(memory.select(10, ALL_TYPES), Some(0));
        assert_eq!(memory.select(11, ALL_TYPES), Some(1));
        assert_eq!(memory.select(15, ALL_TYPES), Some(1));
        assert_eq!(memory.select(16, ALL_TYPES), None);
        assert_eq!(memory.select(11, 0b101), None);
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
            assert_eq!(buffers.targets.len(), 0);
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
        assert_eq!(buffers.targets.len(), 0);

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
        assert_eq!(buffers.targets.len(), 0);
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
            assert_eq!(table.len(), 1);
        }
        let taken = take_target(table, DEVICE, &handle(5, 1, DEVICE)).unwrap();
        assert_eq!(taken.image.as_raw(), 1);
        assert_eq!(table.len(), 0);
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
                },
            );
        }
        assert_eq!(buffers.in_use_allocations(), 2);
    }
}
