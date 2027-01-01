//! GL の device の束縛の組の作成と、記録先への設定（TASK-2655 のポインタ）。
//!
//! 公開の口 `BindingOps` は、配置と組を共通の型で作る。`GlDevice` の固有の関数は、GL の内側の型の組を扱う。
//! 組は GL の物を持たないので、表も破棄の操作も無く、数も数えない。GL は呼ばず、context の順番も取らない。

#![forbid(unsafe_code)]

use fandhe_silicon_core::binding::{
    BindGroupDescriptor, BindGroupEntry, BindGroupLayout, BindGroupLayoutDescriptor,
    BindingDeclaration, BindingOps, BindingResource, BindingType, BufferBindingLimits,
    BufferBindingType, PipelineLayout, PipelineLayoutDescriptor, ResolvedBufferBinding,
    check_sampler_binding, check_storage_texture_binding, check_texture_binding,
    validate_bind_group_buffers, validate_dynamic_offsets,
};
use fandhe_silicon_core::memory::{UsageRole, validate_usage_for_role};
use fandhe_silicon_core::texture::TextureView;

use super::super::bind_group::{
    BindGroup, Bound, BufferTarget, Entry, Resource, image, pair, refused, sampled,
};
use super::super::binding::{assign_slots, declarations};
use super::super::encoder::Command;
use super::super::texture::Target;
use super::textures::ViewValue;
use super::*;

impl GlDevice {
    /// 束縛の組を作る。
    ///
    /// - `limits`: バッファの束縛の整列と大きさの限界。
    /// - エラー: ロストの後は `DeviceLost`、ほかの device の配置と資源は `DeviceMismatch`、GL が持たない種類の宣言は
    ///   `CapabilityInsufficient`、GL で見せられない view と GL の buffer を持たないバッファは `Unsupported`。項目が配置に合わない・ハンドルが表に無い・
    ///   範囲や用途が合わないときは `InvalidArgument`。
    /// - 束縛の数の上限は照らさない（配置を作る側が照らす）。
    pub(super) fn create_bind_group<'a>(
        &self,
        layout: &'a BindGroupLayout,
        entries: Vec<Entry<'a>>,
        limits: &BufferBindingLimits,
    ) -> Result<BindGroup<'a>, ContractError> {
        let group = BindGroup {
            device_id: self.id,
            layout,
            entries,
        };
        self.resolve(&group, None, limits)?;
        Ok(group)
    }

    /// `encoder` の記録に、`layout` の `index` 番の組として `group` を束縛する命令を足す。
    ///
    /// - `offsets`: 動的なオフセットを持つ宣言の、束縛の番号の昇順の値。範囲の始まりに足す。
    /// - 資源は組を作った後にも破棄できるので、組の項目をもう 1 回照らす。エラーは `create_bind_group` と同じ。
    /// - ほかのエラー: ほかの device の `layout` は `DeviceMismatch`。`layout` の `index` 番に、組の配置と等しい配置が無い・
    ///   `offsets` の数や値が合わない・`encoder` が記録中でないときは `InvalidArgument`。
    /// - 失敗すると、命令を 1 つも足さない。
    pub(super) fn set_bind_group(
        &self,
        encoder: &CommandEncoder,
        layout: &PipelineLayout,
        index: u32,
        group: &BindGroup<'_>,
        offsets: &[u32],
        limits: &BufferBindingLimits,
    ) -> Result<(), ContractError> {
        self.check_not_lost()?;
        if layout.__backend_device_id() != self.id {
            return Err(ContractError::DeviceMismatch);
        }
        let bound = self.resolve(group, Some(offsets), limits)?;
        let layouts = layout.bind_group_layouts();
        let slots = assign_slots(layouts.iter().map(Option::as_ref))?;
        let mut groups = layouts.iter().zip(&slots);
        let slots = match groups.nth(index as usize) {
            Some((Some(layout), Some(slots))) if layout == group.layout => Some(slots),
            _ => None,
        };
        let slots = slots.ok_or_else(|| {
            ContractError::InvalidArgument(format!(
                "bind group {index} does not have the layout that the pipeline layout has there"
            ))
        })?;
        let commands = bound.into_iter().map(|(binding, bound)| Command::Bind {
            slot: slots.slot(binding),
            bound,
        });
        self.encoders.record_all(encoder.__backend_id(), commands)
    }

    /// 組の全部の項目を照らし、GL に渡す値を束縛の番号の昇順に返す。エラーは `create_bind_group` と同じ。
    ///
    /// `offsets` があれば、その数と値を照らして、バッファの範囲に足す。
    fn resolve(
        &self,
        group: &BindGroup<'_>,
        offsets: Option<&[u32]>,
        limits: &BufferBindingLimits,
    ) -> Result<Vec<(u32, Bound)>, ContractError> {
        self.check_not_lost()?;
        let layout = group.layout;
        if [group.device_id, layout.__backend_device_id()] != [self.id; 2] {
            return Err(ContractError::DeviceMismatch);
        }
        let pairs = pair(layout, &group.entries)?;
        let ranges = self.buffer_ranges(&pairs, offsets, limits)?;
        pairs
            .iter()
            .map(|(declaration, resource)| {
                let bound = match (&declaration.ty, resource) {
                    (BindingType::Buffer { ty, .. }, Resource::Buffer(buffer)) => {
                        let range = ranges
                            .iter()
                            .find(|range| range.binding == declaration.binding)
                            .ok_or_else(|| refused(declaration.binding, "has no buffer range"))?;
                        let bound = bound_buffer(buffer.buffer, ty, range)?;
                        self.require_gl_buffer(buffer.buffer, "create_bind_group")?;
                        bound
                    }
                    (BindingType::Sampler { ty, .. }, Resource::Sampler(sampler)) => {
                        check_sampler_binding(*ty, &self.sampler_value(sampler)?)?;
                        let id = sampler.__backend_id();
                        Bound::Sampler { id }
                    }
                    (
                        BindingType::Texture {
                            sample_type,
                            view_dimension,
                            multisampled,
                            ..
                        },
                        Resource::Texture(view),
                    ) => {
                        let (value, target) = self.bindable_view(declaration.binding, view)?;
                        check_texture_binding(
                            *sample_type,
                            *view_dimension,
                            *multisampled,
                            &value.view,
                            value.source.sample_count,
                            &self.texture_format_features(value.view.format()),
                        )?;
                        sampled(
                            view.texture().__backend_id(),
                            &value.source,
                            target,
                            &value.view,
                        )?
                    }
                    (
                        BindingType::StorageTexture {
                            access,
                            format,
                            view_dimension,
                            ..
                        },
                        Resource::Texture(view),
                    ) => {
                        let (value, target) = self.bindable_view(declaration.binding, view)?;
                        check_storage_texture_binding(*format, *view_dimension, &value.view)?;
                        image(
                            view.texture().__backend_id(),
                            &value.source,
                            target,
                            &value.view,
                            *format,
                            *access,
                            self.context,
                        )?
                    }
                    _ => {
                        let reason = "is declared as another kind of resource";
                        return Err(refused(declaration.binding, reason));
                    }
                };
                Ok((declaration.binding, bound))
            })
            .collect()
    }

    /// バッファの宣言とバッファの対だけを照らし、束縛の番号を持つ範囲を返す。長さは、ハンドルでなく表のもの。
    fn buffer_ranges(
        &self,
        pairs: &[(&BindingDeclaration, &Resource<'_>)],
        offsets: Option<&[u32]>,
        limits: &BufferBindingLimits,
    ) -> Result<Vec<ResolvedBufferBinding>, ContractError> {
        let buffers = pairs.iter().filter_map(|(declaration, resource)| {
            let Resource::Buffer(buffer) = resource else {
                return None;
            };
            let entry =
                BindGroupEntry::new(declaration.binding, BindingResource::Buffer(buffer.clone()));
            let is_buffer = matches!(declaration.ty, BindingType::Buffer { .. });
            is_buffer.then(|| ((*declaration).clone(), entry))
        });
        let (declared, entries): (Vec<_>, Vec<_>) = buffers.unzip();
        let layout =
            BindGroupLayout::__backend_new(self.id, &BindGroupLayoutDescriptor::new(&declared));
        let ranges =
            validate_bind_group_buffers(&layout, &entries, |handle| self.byte_len(handle), limits)?;
        let Some(offsets) = offsets else {
            return Ok(ranges);
        };
        let byte_len = |binding| {
            let handle = pairs
                .iter()
                .find_map(|(declaration, resource)| match resource {
                    Resource::Buffer(buffer) if declaration.binding == binding => {
                        Some(buffer.buffer)
                    }
                    _ => None,
                });
            self.byte_len(handle.ok_or_else(|| refused(binding, "has no buffer"))?)
        };
        validate_dynamic_offsets(&layout, &ranges, offsets, byte_len, limits)
    }

    /// 発行済みのバッファの長さ。
    ///
    /// エラー: ほかの device のハンドルは `DeviceMismatch`、表に無いハンドルは `InvalidArgument`。
    fn byte_len(&self, handle: &BufferHandle) -> Result<u64, ContractError> {
        crate::binding_ops::BindingHost::live_buffer(self, handle).map(|live| live.byte_len)
    }

    /// シェーダーに見せる view の値と、元のテクスチャの target。renderbuffer と既定の framebuffer の view は `InvalidArgument`。
    fn bindable_view(
        &self,
        binding: u32,
        view: &TextureView<'_>,
    ) -> Result<(ViewValue, Target), ContractError> {
        let value = self.view_value(view)?;
        let target = value
            .target
            .ok_or_else(|| refused(binding, "is given an image that shaders cannot access"))?;
        Ok((value, target))
    }
}

impl crate::binding_ops::BindingHost for GlDevice {
    fn backend_kind(&self) -> BackendKind {
        BACKEND
    }

    fn device_id(&self) -> u64 {
        self.id
    }

    fn ensure_not_lost(&self) -> Result<(), ContractError> {
        self.check_not_lost()
    }

    fn has_graphics(&self) -> bool {
        false
    }

    /// エラー: ほかの device のハンドルは `DeviceMismatch`、表に無いハンドルは `InvalidArgument`。
    fn live_buffer(
        &self,
        handle: &BufferHandle,
    ) -> Result<crate::binding_ops::LiveBuffer, ContractError> {
        if handle.__backend_device_id() != self.id {
            return Err(ContractError::DeviceMismatch);
        }
        let buffers = self.lock_buffers();
        let live = buffers.live.get(&handle.__backend_id());
        live.filter(|buffer| buffer.generation == handle.__backend_generation())
            .map(|buffer| crate::binding_ops::LiveBuffer {
                byte_len: buffer.byte_len,
                usage: buffer.usage,
            })
            .ok_or_else(|| unknown("buffer"))
    }
}

/// 上限と `offset` の整列は照らさない。
impl BindingOps for GlDevice {
    fn create_bind_group_layout(
        &self,
        desc: &BindGroupLayoutDescriptor<'_>,
    ) -> Result<BindGroupLayout, ContractError> {
        crate::binding_ops::create_bind_group_layout(self, desc)
    }

    /// 1 つの種類の slot が 255 個を超える配置は `InvalidArgument`。
    fn create_pipeline_layout(
        &self,
        desc: &PipelineLayoutDescriptor<'_>,
    ) -> Result<PipelineLayout, ContractError> {
        let layout = crate::binding_ops::create_pipeline_layout(self, desc)?;
        assign_slots(desc.bind_group_layouts.iter().copied())?;
        Ok(layout)
    }

    /// GL の buffer を持たないバッファは `Unsupported`。
    fn create_bind_group<'a>(
        &self,
        desc: &BindGroupDescriptor<'a>,
    ) -> Result<fandhe_silicon_core::binding::BindGroup<'a>, ContractError> {
        self.check_not_lost()?;
        // ほかの device の配置は、種類より先に断る。
        if desc.layout.__backend_device_id() != self.id {
            return Err(ContractError::DeviceMismatch);
        }
        // 配置の値は誰でも作れるので、GL が持つ種類かをここでも照らす。
        declarations(desc.layout.entries())?;
        let group = crate::binding_ops::create_bind_group(self, desc)?;
        for entry in desc.entries {
            if let BindingResource::Buffer(binding) = &entry.resource {
                self.require_gl_buffer(binding.buffer, "create_bind_group")?;
            }
        }
        Ok(group)
    }
}

/// バッファの用途を照らし、GL に渡す値にする。
fn bound_buffer(
    buffer: &BufferHandle,
    ty: &BufferBindingType,
    range: &ResolvedBufferBinding,
) -> Result<Bound, ContractError> {
    let target = BufferTarget::of(ty)?;
    let role = match target {
        BufferTarget::Uniform => UsageRole::UniformBinding,
        BufferTarget::Storage => UsageRole::StorageBinding,
    };
    validate_usage_for_role(buffer.usage(), role)?;
    // 範囲は表の長さの中にあり、長さは `i32` に収まるので、断られない。
    let gl_size = |value| {
        buffer::gl_size(value)
            .ok_or_else(|| refused(range.binding, "exceeds the GL buffer size limit"))
    };
    Ok(Bound::Buffer {
        id: buffer.__backend_id(),
        target,
        offset: gl_size(range.offset)?,
        size: gl_size(range.size.get())?,
    })
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU64;
    use std::time::Duration;

    use fandhe_silicon_core::binding::{
        BufferBinding, SamplerBindingType, ShaderStageSet, TextureSampleType,
    };
    use fandhe_silicon_core::feature_key::{
        FEATURE_EXPERIMENTAL_RAY_QUERY, FEATURE_EXTERNAL_TEXTURE,
    };
    use fandhe_silicon_core::instance_flags::InstanceFlags;
    use fandhe_silicon_core::sampler::{
        CompareFunction, SamplerDescriptor, SamplerHandle, check_sampler_descriptor,
    };
    use fandhe_silicon_core::texture::{
        ResolvedTextureView, StorageTextureAccess, TextureAspect, TextureDescriptor,
        TextureDimension, TextureExtent, TextureHandle, TextureUsage, TextureViewDescriptor,
        TextureViewDimension, resolve_texture_view,
    };
    use fandhe_silicon_core::texture_format::TextureFormat;
    use fandhe_silicon_core::texture_format_features::{
        TextureFormatFeature, TextureFormatFeatures,
    };

    use super::super::super::bind_group::ImageAccess;
    use super::super::super::context::MarkSource;
    use super::super::super::debug::DebugChoice;
    use super::super::super::simulation::{Call, GlCall, Logged, SimulatedMarks, Simulation};
    use super::super::super::texture::insufficient;
    use super::super::super::values::SAMPLE;
    use super::*;

    const LIMITS: BufferBindingLimits = BufferBindingLimits {
        min_uniform_buffer_offset_alignment: 256,
        min_storage_buffer_offset_alignment: 32,
        max_uniform_buffer_binding_size: 512,
        max_storage_buffer_binding_size: 1024,
    };

    const UNIFORM: BufferBindingType = BufferBindingType::Uniform;
    const STORAGE: BufferBindingType = BufferBindingType::Storage { read_only: false };
    const SHADER: TextureUsage = TextureUsage::TEXTURE_BINDING;
    const IMAGE: TextureUsage = TextureUsage::STORAGE_BINDING;

    /// どの機能も持つ device。
    struct Everything;
    impl Capabilities for Everything {
        fn query(&self, _: FeatureId) -> CapabilityLevel {
            CapabilityLevel::S2
        }
        fn limits(&self) -> &LimitsTable {
            unreachable!()
        }
        fn texture_format_features(&self, _: TextureFormat) -> TextureFormatFeatures {
            let query = CapabilityQuery {
                level: CapabilityLevel::S2,
                unsupported_reason: None,
                evidence: None,
            };
            let all: Vec<_> = TextureFormatFeature::ALL
                .iter()
                .map(|f| (*f, query))
                .collect();
            TextureFormatFeatures::new(query, &all).unwrap()
        }
    }

    struct Fixture {
        source: Arc<SimulatedMarks>,
        part: Arc<GlPart>,
    }

    impl Fixture {
        /// 物を 20 個ずつ作れる context。溜まったエラーは無い。
        fn new() -> Self {
            let names: Vec<u64> = (101..121).collect();
            let simulation = Simulation::new()
                .answering(Call::Gl(GlCall::GenVertexArrays), &[11, 11])
                .answering(Call::Gl(GlCall::GenBuffers), &names)
                .answering(Call::Gl(GlCall::GenFramebuffers), &[33, 44, 33, 44])
                .answering(Call::Gl(GlCall::GenTextures), &names)
                .answering(Call::Gl(GlCall::GenRenderbuffers), &names)
                .answering(Call::Gl(GlCall::GenSamplers), &names)
                .answering(Call::Gl(GlCall::FenceSync), &[81])
                .answering(Call::Gl(GlCall::GetError), &[0; 64]);
            let values = SAMPLE.gl;
            let source = Arc::new(SimulatedMarks { simulation, values });
            let marks = SharedContext::new(Arc::clone(&source) as Arc<dyn MarkSource>);
            let part = Arc::new(GlPart::new(marks.with_limit(Duration::from_millis(20))));
            Self { source, part }
        }

        fn open(&self) -> GlDevice {
            if self.part.context.has_opened() {
                self.source
                    .simulation
                    .answer_next(Call::Gl(GlCall::GetError), 0);
            }
            let request = DeviceRequest {
                backend: BACKEND,
                profile: Profile::ComputeOnly,
                ownership: DeviceOwnership::ProductIndependent,
            };
            let labels = Labels::new(DebugChoice::Skip, InstanceFlags::empty());
            let part = Arc::clone(&self.part);
            let context = ContextVersion::Es((3, 2));
            GlDevice::open(part, String::new(), None, labels, context, request).unwrap()
        }

        fn during<T>(&self, operation: impl FnOnce() -> T) -> (T, Vec<Logged>) {
            self.source.simulation.during(operation)
        }
    }

    fn sampler(device: &GlDevice, compare: Option<CompareFunction>) -> SamplerHandle {
        let mut desc = SamplerDescriptor::default();
        desc.compare = compare;
        let resolved = check_sampler_descriptor(&desc, &Everything, |_| CapabilityLevel::S1);
        device.create_sampler(&resolved.unwrap()).unwrap()
    }

    /// 幅と高さが 8 で、mip が 3 段の `R32Uint`。`layers` は層数か奥行き。
    fn texture(
        device: &GlDevice,
        dimension: TextureDimension,
        layers: u32,
        usage: TextureUsage,
        change: impl FnOnce(&mut TextureDescriptor<'_>),
    ) -> TextureHandle {
        let size = TextureExtent {
            width: 8,
            height: 8,
            depth_or_array_layers: layers,
        };
        let mut desc = TextureDescriptor::new(dimension, size, TextureFormat::R32Uint, usage);
        desc.mip_level_count = 3;
        change(&mut desc);
        device.create_texture(&desc).unwrap()
    }

    fn view<'t>(
        device: &GlDevice,
        texture: &'t TextureHandle,
        dimension: TextureViewDimension,
        [first_level, levels]: [u32; 2],
        [first_layer, layers]: [u32; 2],
    ) -> TextureView<'t> {
        let mut desc = TextureViewDescriptor::new();
        desc.dimension = Some(dimension);
        desc.base_mip_level = first_level;
        desc.mip_level_count = Some(levels);
        desc.base_array_layer = first_layer;
        desc.array_layer_count = Some(layers);
        device.create_view(texture, &desc, &Everything).unwrap()
    }

    fn layout(device: &GlDevice, declared: &[(u32, BindingType)]) -> BindGroupLayout {
        let entries: Vec<BindingDeclaration> = declared
            .iter()
            .map(|(binding, ty)| {
                BindingDeclaration::new(*binding, ShaderStageSet::COMPUTE, ty.clone())
            })
            .collect();
        BindGroupLayout::__backend_new(device.id, &BindGroupLayoutDescriptor::new(&entries))
    }

    /// uniform にも storage にも使えるバッファ。
    fn buffer(device: &GlDevice, len: u64) -> BufferHandle {
        let usage = BufferUsage::UNIFORM | BufferUsage::STORAGE;
        device.allocate(len, usage).unwrap()
    }

    fn whole(buffer: &BufferHandle) -> Resource<'_> {
        part_of(buffer, 0, None)
    }

    fn part_of(buffer: &BufferHandle, offset: u64, size: Option<u64>) -> Resource<'_> {
        let size = size.map(|size| NonZeroU64::new(size).unwrap());
        Resource::Buffer(BufferBinding::new(buffer, offset, size))
    }

    fn entries<const N: usize>(given: [(u32, Resource<'_>); N]) -> Vec<Entry<'_>> {
        given
            .into_iter()
            .map(|(binding, resource)| Entry { binding, resource })
            .collect()
    }

    /// 組を作り、GL に渡す値を返す。
    fn bind<const N: usize>(
        device: &GlDevice,
        declared: &[(u32, BindingType)],
        given: [(u32, Resource<'_>); N],
    ) -> Result<Vec<(u32, Bound)>, ContractError> {
        let layout = layout(device, declared);
        let group = device.create_bind_group(&layout, entries(given), &LIMITS)?;
        device.resolve(&group, None, &LIMITS)
    }

    #[track_caller]
    fn assert_refused<T: std::fmt::Debug>(result: Result<T, ContractError>, reason: &str) {
        let Err(ContractError::InvalidArgument(message)) = &result else {
            panic!("{result:?}");
        };
        assert!(message.contains(reason), "{message}");
    }

    /// `groups` の順の配置と `group` を組ませて、`index` 番に設定し、記録した命令を返す。
    fn set(
        device: &GlDevice,
        groups: &[Option<&BindGroupLayout>],
        index: u32,
        group: &BindGroup<'_>,
        offsets: &[u32],
    ) -> Result<Vec<Command>, ContractError> {
        let layout = pipeline_layout(device, groups);
        let encoder = device.create_encoder();
        let result = device.set_bind_group(&encoder, &layout, index, group, offsets, &LIMITS);
        let id = encoder.__backend_id();
        let recorded = device.encoders.finish(&[id]).unwrap().remove(0);
        if result.is_err() {
            assert_eq!(recorded, [], "a refused group records nothing");
        }
        result.map(|()| recorded)
    }

    fn pipeline_layout(device: &GlDevice, groups: &[Option<&BindGroupLayout>]) -> PipelineLayout {
        PipelineLayout::__backend_new(device.id, &PipelineLayoutDescriptor::new(groups, 0))
    }

    const UINT: TextureSampleType = TextureSampleType::Uint;

    fn sampled_type(dimension: TextureViewDimension) -> BindingType {
        BindingType::texture(UINT, dimension, false)
    }

    // GL-218
    #[test]
    fn a_group_maps_each_kind_to_its_object_without_calling_gl() {
        let fixture = Fixture::new();
        let device = fixture.open();
        let buffer = buffer(&device, 1024);
        let sampler = sampler(&device, None);
        let texture = texture(&device, TextureDimension::D2, 4, SHADER, |_| {});
        let layers = TextureViewDimension::D2Array;
        let view = view(&device, &texture, layers, [1, 2], [0, 4]);
        let declared = [
            (7, BindingType::sampler(SamplerBindingType::NonFiltering)),
            (3, BindingType::buffer(STORAGE)),
            (5, sampled_type(layers)),
            (0, BindingType::buffer(UNIFORM)),
        ];
        let texture_id = texture.__backend_id();
        let (bound, calls) = fixture.during(|| {
            let given = [
                (5, Resource::Texture(&view)),
                (0, part_of(&buffer, 256, Some(16))),
                (7, Resource::Sampler(&sampler)),
                (3, part_of(&buffer, 32, None)),
            ];
            bind(&device, &declared, given).unwrap()
        });
        let targets = [BufferTarget::Uniform, BufferTarget::Storage];
        assert_eq!(targets.map(|target| target as u32), [0x8A11, 0x90D2]);
        let id = buffer.__backend_id();
        // 宣言と項目の並びによらず、束縛の番号の順。
        let expected = [
            (
                0,
                Bound::Buffer {
                    id,
                    target: BufferTarget::Uniform,
                    offset: 256,
                    size: 16,
                },
            ),
            (
                3,
                // 大きさの指定が無ければ、末尾まで。
                Bound::Buffer {
                    id,
                    target: BufferTarget::Storage,
                    offset: 32,
                    size: 992,
                },
            ),
            (
                5,
                Bound::Texture {
                    id: texture_id,
                    target: Target::D2Array,
                    aspect: TextureAspect::All,
                    levels: [1, 2],
                },
            ),
            (
                7,
                Bound::Sampler {
                    id: sampler.__backend_id(),
                },
            ),
        ];
        assert_eq!(bound, expected);
        assert_eq!(calls, []);
    }

    // GL-218
    #[test]
    fn a_view_of_one_aspect_names_that_aspect() {
        let device = Fixture::new().open();
        let texture = texture(&device, TextureDimension::D2, 1, SHADER, |desc| {
            desc.format = TextureFormat::Depth24PlusStencil8;
        });
        let dimension = TextureViewDimension::D2;
        let mut desc = TextureViewDescriptor::new();
        desc.aspect = TextureAspect::StencilOnly;
        let view = device.create_view(&texture, &desc, &Everything).unwrap();
        let given = [(1, Resource::Texture(&view))];
        let bound = bind(&device, &[(1, sampled_type(dimension))], given).unwrap();
        let expected = Bound::Texture {
            id: texture.__backend_id(),
            target: Target::D2,
            aspect: TextureAspect::StencilOnly,
            levels: [0, 2],
        };
        assert_eq!(bound, [(1, expected)]);
    }

    // GL-204
    #[test]
    fn a_storage_texture_is_an_image_of_one_level() {
        use TextureViewDimension::{Cube, CubeArray, D2, D2Array, D3};
        let device = Fixture::new().open();
        let layers = texture(&device, TextureDimension::D2, 4, IMAGE, |_| {});
        let volume = texture(&device, TextureDimension::D3, 8, IMAGE, |_| {});
        let format = TextureFormat::R32Uint;
        for (access, expected, number) in [
            (
                StorageTextureAccess::ReadOnly,
                ImageAccess::ReadOnly,
                0x88B8,
            ),
            (
                StorageTextureAccess::WriteOnly,
                ImageAccess::WriteOnly,
                0x88B9,
            ),
            (
                StorageTextureAccess::ReadWrite,
                ImageAccess::ReadWrite,
                0x88BA,
            ),
            (StorageTextureAccess::Atomic, ImageAccess::ReadWrite, 0x88BA),
        ] {
            assert_eq!(expected as u32, number);
            for (texture, dimension, range, layer) in [
                (&layers, D2, [3, 1], Some(3)),
                (&layers, D2Array, [0, 4], None),
                (&volume, D3, [0, 1], None),
            ] {
                let view = view(&device, texture, dimension, [2, 1], range);
                let declared = [(4, BindingType::storage_texture(access, format, dimension))];
                let bound = bind(&device, &declared, [(4, Resource::Texture(&view))]);
                let expected = Bound::Image {
                    id: texture.__backend_id(),
                    level: 2,
                    layer,
                    access: expected,
                    // `GL_R32UI`。
                    format: 0x8236,
                };
                assert_eq!(bound, Ok(vec![(4, expected)]), "{access:?} {dimension:?}");
            }
        }

        // 全部の層を指さない配列の view は、始まりの層が 0 でも断る。
        let access = StorageTextureAccess::ReadOnly;
        let declared = [(4, BindingType::storage_texture(access, format, D2Array))];
        for range in [[1, 3], [0, 2]] {
            let view = view(&device, &layers, D2Array, [0, 1], range);
            let given = [(4, Resource::Texture(&view))];
            let refused = Err(unsupported("create_bind_group"));
            assert_eq!(bind(&device, &declared, given), refused, "{range:?}");
        }

        // 正方形で層数が 6 の倍数のテクスチャは cube で確保するので、2 次元の配列としては束縛しない。
        for (count, dimension, range, shown) in [
            (6, D2Array, [0, 6], false),
            (12, D2Array, [0, 12], false),
            (6, Cube, [0, 6], true),
            (12, Cube, [0, 6], false),
            (12, Cube, [6, 6], false),
            (6, CubeArray, [0, 6], false),
            (12, CubeArray, [0, 12], true),
        ] {
            let texture = texture(&device, TextureDimension::D2, count, IMAGE, |_| {});
            let view = view(&device, &texture, dimension, [0, 1], range);
            let declared = [(4, BindingType::storage_texture(access, format, dimension))];
            let given = [(4, Resource::Texture(&view))];
            let bound = bind(&device, &declared, given);
            if shown {
                let layer = match bound.as_deref() {
                    Ok([(_, Bound::Image { layer, .. })]) => *layer,
                    _ => panic!("{count} {dimension:?} {range:?}: {bound:?}"),
                };
                assert_eq!(layer, None);
            } else {
                let refused = Err(unsupported("create_bind_group"));
                assert_eq!(bound, refused, "{count} {dimension:?} {range:?}");
            }
        }

        // 層を 1 つに絞る view は、cube で確保したテクスチャでもその面を束縛する。
        let cube = texture(&device, TextureDimension::D2, 6, IMAGE, |_| {});
        let view = view(&device, &cube, D2, [0, 1], [3, 1]);
        let declared = [(4, BindingType::storage_texture(access, format, D2))];
        let bound = bind(&device, &declared, [(4, Resource::Texture(&view))]);
        assert!(
            matches!(
                bound.as_deref(),
                Ok([(_, Bound::Image { layer: Some(3), .. })])
            ),
            "{bound:?}"
        );
    }

    /// 形式が `stored` のテクスチャの値と、形式が `format` の view の値。
    ///
    /// device は、テクスチャと違う形式の view を作らないので、共通の関数で作る。
    fn reinterpreted(
        stored: TextureFormat,
        format: TextureFormat,
        usage: TextureUsage,
    ) -> (TextureDescriptor<'static>, ResolvedTextureView) {
        let size = TextureExtent {
            width: 8,
            height: 8,
            depth_or_array_layers: 1,
        };
        let formats = [format];
        let source = TextureDescriptor::new(TextureDimension::D2, size, stored, usage);
        let mut desc = source.clone();
        desc.view_formats = &formats;
        let mut view = TextureViewDescriptor::new();
        view.format = Some(format);
        let view = resolve_texture_view(&desc, &view, &Everything).unwrap();
        (source, view)
    }

    #[test]
    fn a_format_gl_cannot_bind_as_an_image_is_refused() {
        use TextureFormat as F;
        let device = Fixture::new().open();
        let access = StorageTextureAccess::ReadOnly;
        let refused = Some(unsupported("create_bind_group"));
        for format in [F::R8Unorm, F::Rgba8UnormSrgb, F::Depth32Float] {
            let texture = texture(&device, TextureDimension::D2, 1, IMAGE, |desc| {
                desc.format = format;
            });
            let d2 = TextureViewDimension::D2;
            let view = view(&device, &texture, d2, [0, 1], [0, 1]);
            let declared = [(4, BindingType::storage_texture(access, format, d2))];
            let given = [(4, Resource::Texture(&view))];
            assert_eq!(bind(&device, &declared, given).err(), refused, "{format:?}");
        }
        for [stored, format] in [
            [F::Rgba8UnormSrgb, F::Rgba8Unorm],
            [F::Rgba8Unorm, F::Rgba8UnormSrgb],
            [F::Bc1RgbaUnorm, F::Bc1RgbaUnorm],
        ] {
            let (source, view) = reinterpreted(stored, format, IMAGE);
            let result = image(
                1,
                &source,
                Target::D2,
                &view,
                format,
                access,
                device.context,
            );
            assert_eq!(result.err(), refused, "{stored:?} {format:?}");
        }
    }

    #[test]
    fn a_sampled_view_of_another_format_is_refused() {
        let formats = [TextureFormat::Rgba8Unorm, TextureFormat::Rgba8UnormSrgb];
        let (source, view) = reinterpreted(formats[0], formats[1], SHADER);
        let refused = Err(unsupported("create_bind_group"));
        assert_eq!(sampled(1, &source, Target::D2, &view), refused);
    }

    #[test]
    fn a_view_is_checked_against_the_texture_the_device_made() {
        let device = Fixture::new().open();
        let made = texture(&device, TextureDimension::D2, 4, SHADER | IMAGE, |_| {});
        // 識別子は同じで、層の数だけが違うハンドル。
        let size = TextureExtent {
            width: 8,
            height: 8,
            depth_or_array_layers: 2,
        };
        let format = TextureFormat::R32Uint;
        let desc = TextureDescriptor::new(TextureDimension::D2, size, format, SHADER | IMAGE);
        let [generation, id] = [made.__backend_generation(), made.__backend_id()];
        let altered = TextureHandle::__backend_new(generation, id, device.id, &desc);
        let layers = TextureViewDimension::D2Array;
        let view = view(&device, &altered, layers, [0, 1], [0, 2]);
        let access = StorageTextureAccess::ReadOnly;
        for ty in [
            sampled_type(layers),
            BindingType::storage_texture(access, format, layers),
        ] {
            let result = bind(&device, &[(0, ty.clone())], [(0, Resource::Texture(&view))]);
            assert_eq!(result, Err(unsupported("create_bind_group")), "{ty:?}");
        }
    }

    // GL-218
    #[test]
    fn entries_must_match_the_layout_one_to_one() {
        let device = Fixture::new().open();
        let buffer = buffer(&device, 64);
        let sampler = sampler(&device, None);
        let storage = BindingType::buffer(STORAGE);
        let one = [(2, storage.clone())];
        let declared = bind(&device, &one, [(2, whole(&buffer)), (6, whole(&buffer))]);
        assert_refused(declared, "binding 6 is not declared");
        let repeated = bind(&device, &one, [(2, whole(&buffer)), (2, whole(&buffer))]);
        assert_refused(repeated, "binding 2 is given more than once");
        assert_refused(bind(&device, &one, []), "binding 2 has no entry");
        let other = "binding 2 is declared as another kind of resource";
        let given = [(2, Resource::Sampler(&sampler))];
        assert_refused(bind(&device, &one, given), other);
        let filtering = [(2, BindingType::sampler(SamplerBindingType::Filtering))];
        assert_refused(bind(&device, &filtering, [(2, whole(&buffer))]), other);
        let twice = [one[0].clone(), one[0].clone()];
        assert_refused(
            bind(&device, &twice, [(2, whole(&buffer))]),
            "binding 2 is declared more than once",
        );
        let two = std::num::NonZeroU32::new(2).unwrap();
        for (ty, given) in [
            (storage, whole(&buffer)),
            (filtering[0].1.clone(), Resource::Sampler(&sampler)),
        ] {
            let array = [BindingDeclaration::array(
                2,
                ShaderStageSet::COMPUTE,
                ty,
                two,
            )];
            let array = BindGroupLayoutDescriptor::new(&array);
            let array = BindGroupLayout::__backend_new(device.id, &array);
            let group = device.create_bind_group(&array, entries([(2, given)]), &LIMITS);
            assert_refused(group, "binding 2 is declared as an array");
        }
    }

    // GL-215・GL-334
    #[test]
    fn kinds_gl_does_not_have_are_named_by_their_feature() {
        let device = Fixture::new().open();
        let buffer = buffer(&device, 64);
        for (ty, feature) in [
            (
                BindingType::acceleration_structure(false),
                FEATURE_EXPERIMENTAL_RAY_QUERY,
            ),
            (BindingType::external_texture(), FEATURE_EXTERNAL_TEXTURE),
        ] {
            let declared = [(0, BindingType::buffer(STORAGE)), (1, ty)];
            let given = [(0, whole(&buffer)), (1, whole(&buffer))];
            let result = bind(&device, &declared, given);
            assert_eq!(result, Err(insufficient(feature)));
        }
    }

    #[test]
    fn ranges_and_usages_outside_the_rules_are_refused() {
        let device = Fixture::new().open();
        let buffer = buffer(&device, 2048);
        let storage_only = device.allocate(64, BufferUsage::STORAGE).unwrap();
        let uniform_only = device.allocate(64, BufferUsage::UNIFORM).unwrap();
        for (ty, resource, reason) in [
            (UNIFORM, part_of(&buffer, 32, Some(16)), "multiple of 256"),
            (STORAGE, part_of(&buffer, 16, Some(16)), "multiple of 32"),
            (UNIFORM, part_of(&buffer, 0, Some(513)), "the limit 512"),
            (STORAGE, part_of(&buffer, 0, Some(1028)), "the limit 1024"),
            (STORAGE, part_of(&buffer, 2016, Some(36)), "length is 2048"),
            (UNIFORM, whole(&storage_only), "UNIFORM"),
            (STORAGE, whole(&uniform_only), "STORAGE"),
        ] {
            let declared = [(0, BindingType::buffer(ty))];
            assert_refused(bind(&device, &declared, [(0, resource)]), reason);
        }
        // 長さは、ハンドルの値でなく表のものを使う。
        let forged = BufferHandle::__backend_new(
            uniform_only.__backend_generation(),
            uniform_only.__backend_id(),
            device.id,
            512,
            BufferUsage::UNIFORM,
        );
        let declared = [(0, BindingType::buffer(UNIFORM))];
        let given = [(0, part_of(&forged, 0, Some(128)))];
        assert_refused(bind(&device, &declared, given), "length is 64");
    }

    // GL-336
    #[test]
    fn a_buffer_without_a_gl_name_is_neither_bound_nor_recorded() {
        let device = Fixture::new().open();
        let layout = layout(&device, &[(0, BindingType::buffer(STORAGE))]);
        for (map, held) in [
            (BufferUsage::MAP_READ, true),
            (BufferUsage::MAP_WRITE, false),
        ] {
            let buffer = device.allocate(64, map | BufferUsage::STORAGE).unwrap();
            let expected = if held {
                Ok(())
            } else {
                Err(unsupported("create_bind_group"))
            };
            let given = || entries([(0, whole(&buffer))]);
            let made = device.create_bind_group(&layout, given(), &LIMITS);
            assert_eq!(made.map(drop), expected, "{map:?}");
            // 作成を通らずに組んだ値でも、設定で断る。
            let group = BindGroup {
                device_id: device.id,
                layout: &layout,
                entries: given(),
            };
            let recorded = set(&device, &[Some(&layout)], 0, &group, &[]);
            assert_eq!(
                recorded.map(|commands| commands.len()),
                expected.map(|()| 1)
            );
        }
    }

    #[test]
    fn samplers_and_views_must_match_their_declarations() {
        use TextureViewDimension::{D2, D2Array};
        let device = Fixture::new().open();
        let comparison = sampler(&device, Some(CompareFunction::Less));
        let declared = [(0, BindingType::sampler(SamplerBindingType::Filtering))];
        let given = [(0, Resource::Sampler(&comparison))];
        assert_refused(bind(&device, &declared, given), "comparison sampler");

        let usage = SHADER | IMAGE;
        let texture = texture(&device, TextureDimension::D2, 1, usage, |_| {});
        let one_level = view(&device, &texture, D2, [0, 1], [0, 1]);
        let one_level = || [(0, Resource::Texture(&one_level))];
        let signed = BindingType::texture(TextureSampleType::Sint, D2, false);
        let result = bind(&device, &[(0, signed)], one_level());
        assert_refused(result, "sample type");
        let result = bind(&device, &[(0, sampled_type(D2Array))], one_level());
        assert_refused(result, "dimension does not match");
        let access = StorageTextureAccess::ReadOnly;
        let image = |format| [(0, BindingType::storage_texture(access, format, D2))];
        let result = bind(&device, &image(TextureFormat::R32Sint), one_level());
        assert_refused(result, "format does not match");
        let levels = view(&device, &texture, D2, [0, 2], [0, 1]);
        let given = [(0, Resource::Texture(&levels))];
        let result = bind(&device, &image(TextureFormat::R32Uint), given);
        assert_refused(result, "exactly one mip level");

        // device の形式の問い合わせは、どの形式も filter を通せないと答える。
        let color = self::texture(&device, TextureDimension::D2, 1, SHADER, |desc| {
            desc.format = TextureFormat::Rgba8Unorm;
        });
        let view = view(&device, &color, D2, [0, 1], [0, 1]);
        let attempt = |filterable| {
            let ty = BindingType::texture(TextureSampleType::Float { filterable }, D2, false);
            bind(&device, &[(0, ty)], [(0, Resource::Texture(&view))])
        };
        assert!(attempt(false).is_ok());
        assert_refused(attempt(true), "sample type");
    }

    #[test]
    fn a_view_gl_cannot_show_is_refused() {
        use TextureViewDimension::{Cube, CubeArray, D1, D2, D2Array, D3};
        let device = Fixture::new().open();
        let two = TextureDimension::D2;
        let attempt = |dimension, layers, samples, view_dimension, range: [u32; 2]| {
            let texture = texture(&device, dimension, layers, SHADER, |desc| {
                desc.mip_level_count = 1;
                desc.sample_count = samples;
                if samples > 1 {
                    desc.usage = SHADER | TextureUsage::RENDER_ATTACHMENT;
                }
                if dimension == TextureDimension::D1 {
                    desc.size.height = 1;
                }
            });
            let view = view(&device, &texture, view_dimension, [0, 1], range);
            let multisampled = samples > 1;
            let ty = BindingType::texture(UINT, view_dimension, multisampled);
            bind(&device, &[(0, ty)], [(0, Resource::Texture(&view))])
        };
        for (dimension, layers, samples, view, target) in [
            (TextureDimension::D1, 1, 1, D1, Target::D2),
            (two, 1, 1, D2, Target::D2),
            (two, 1, 4, D2, Target::D2Multisample),
            (two, 6, 1, Cube, Target::CubeMap),
            (two, 12, 1, CubeArray, Target::CubeMapArray),
            (TextureDimension::D3, 4, 1, D3, Target::D3),
        ] {
            let range = [0, if view == D3 { 1 } else { layers }];
            let bound = attempt(dimension, layers, samples, view, range).unwrap();
            let Bound::Texture { target: chosen, .. } = bound[0].1 else {
                panic!("{bound:?}");
            };
            assert_eq!(chosen, target, "{view:?}");
        }
        for (layers, view, range) in [
            (4, D2Array, [1, 3]),
            (4, D2Array, [0, 2]),
            (12, CubeArray, [0, 6]),
            (4, D2, [0, 1]),
            (6, D2Array, [0, 6]),
        ] {
            let result = attempt(two, layers, 1, view, range);
            assert_eq!(result, Err(unsupported("create_bind_group")), "{view:?}");
        }
    }

    #[test]
    fn images_that_are_no_gl_texture_are_refused() {
        let device = Fixture::new().open();
        let attachment = TextureUsage::RENDER_ATTACHMENT;
        let single = |desc: &mut TextureDescriptor<'_>| desc.mip_level_count = 1;
        let renderbuffer = texture(&device, TextureDimension::D2, 1, attachment, single);
        let format = TextureFormat::R32Uint;
        let screen = device.create_default_framebuffer(format).unwrap();
        let dimension = TextureViewDimension::D2;
        // 用途も合わない view だが、先に、シェーダーに見せられない物として断る。
        let views = [&renderbuffer, &screen]
            .map(|texture| view(&device, texture, dimension, [0, 1], [0, 1]));
        let access = StorageTextureAccess::ReadOnly;
        for ty in [
            sampled_type(dimension),
            BindingType::storage_texture(access, format, dimension),
        ] {
            for view in &views {
                let given = [(9, Resource::Texture(view))];
                let result = bind(&device, &[(9, ty.clone())], given);
                assert_refused(result, "binding 9 is given an image");
            }
        }
    }

    /// バッファ・サンプラー・テクスチャを 1 つずつ使う宣言。
    fn one_of_each() -> [(u32, BindingType); 3] {
        [
            (0, BindingType::buffer(STORAGE)),
            (1, BindingType::sampler(SamplerBindingType::Filtering)),
            (2, sampled_type(TextureViewDimension::D2)),
        ]
    }

    #[test]
    fn handles_the_device_does_not_hold_are_refused() {
        let fixture = Fixture::new();
        let [device, other] = [fixture.open(), fixture.open()];
        let make = |device: &GlDevice| {
            let texture = texture(device, TextureDimension::D2, 1, SHADER, |_| {});
            let buffer = buffer(device, 64);
            (buffer, sampler(device, None), texture)
        };
        let (buffer, sampler, texture) = make(&device);
        let (far_buffer, far_sampler, far_texture) = make(&other);
        let d2 = TextureViewDimension::D2;
        let near = || view(&device, &texture, d2, [0, 1], [0, 1]);
        let (view, spare) = (near(), near());
        let far_view = self::view(&other, &far_texture, d2, [0, 1], [0, 1]);
        let attempt = |buffer, sampler, view| {
            let given = [
                (0, whole(buffer)),
                (1, Resource::Sampler(sampler)),
                (2, Resource::Texture(view)),
            ];
            bind(&device, &one_of_each(), given)
        };
        assert!(attempt(&buffer, &sampler, &view).is_ok());
        let mismatch = Err(ContractError::DeviceMismatch);
        assert_eq!(attempt(&far_buffer, &sampler, &view), mismatch);
        assert_eq!(attempt(&buffer, &far_sampler, &view), mismatch);
        assert_eq!(attempt(&buffer, &sampler, &far_view), mismatch);
        // ほかの device の配置も同じ。
        let layout = layout(&other, &one_of_each());
        let group = device.create_bind_group(&layout, Vec::new(), &LIMITS);
        assert_eq!(group.unwrap_err(), ContractError::DeviceMismatch);

        // 世代の違うハンドルは、表に無いものとして扱う。
        let [old_buffer, old_sampler, old_view] = [
            buffer.__backend_generation(),
            sampler.__backend_generation(),
            view.__backend_generation(),
        ]
        .map(|generation| generation + 1);
        let id = buffer.__backend_id();
        let old_buffer = BufferHandle::__backend_new(old_buffer, id, device.id, 64, buffer.usage());
        let id = sampler.__backend_id();
        let old_sampler = SamplerHandle::__backend_new(old_sampler, id, device.id);
        let id = view.__backend_id();
        let old_view = TextureView::__backend_new(&texture, old_view, id, device.id);
        assert_refused(attempt(&old_buffer, &sampler, &view), "unknown buffer");
        assert_refused(attempt(&buffer, &old_sampler, &view), "unknown sampler");
        assert_refused(
            attempt(&buffer, &sampler, &old_view),
            "unknown texture view",
        );

        // 破棄したハンドルも同じ。
        let id = spare.__backend_id();
        let destroyed =
            TextureView::__backend_new(&texture, spare.__backend_generation(), id, device.id);
        assert!(attempt(&buffer, &sampler, &destroyed).is_ok());
        device.destroy_view(spare);
        assert_refused(
            attempt(&buffer, &sampler, &destroyed),
            "unknown texture view",
        );
        device.destroy_texture(&texture);
        assert_refused(attempt(&buffer, &sampler, &view), "unknown texture handle");
        device.destroy_sampler(&sampler);
        assert_refused(attempt(&buffer, &sampler, &view), "unknown sampler");
        device.release(&buffer);
        assert_refused(attempt(&buffer, &sampler, &view), "unknown buffer");
    }

    #[test]
    fn a_lost_device_makes_no_group() {
        let device = Fixture::new().open();
        let layout = layout(&device, &[]);
        assert!(
            device
                .create_bind_group(&layout, Vec::new(), &LIMITS)
                .is_ok()
        );
        let lost = device.lose();
        let group = device.create_bind_group(&layout, Vec::new(), &LIMITS);
        assert_eq!(group.unwrap_err(), lost);
    }

    // GL-219
    #[test]
    fn a_set_group_is_recorded_at_the_slots_of_the_pipeline_layout() {
        let fixture = Fixture::new();
        let device = fixture.open();
        let (buffer, sampler) = (buffer(&device, 64), sampler(&device, None));
        let texture = texture(&device, TextureDimension::D2, 1, SHADER, |_| {});
        let view = view(&device, &texture, TextureViewDimension::D2, [0, 1], [0, 1]);
        let layout = layout(&device, &one_of_each());
        let texture_id = texture.__backend_id();
        let given = [
            (2, Resource::Texture(&view)),
            (1, Resource::Sampler(&sampler)),
            (0, whole(&buffer)),
        ];
        let group = device
            .create_bind_group(&layout, entries(given), &LIMITS)
            .unwrap();
        // 前の組の宣言の分だけ、種類ごとに slot が進む。
        let before = self::layout(
            &device,
            &[
                (0, BindingType::buffer(STORAGE)),
                (1, BindingType::buffer(STORAGE)),
                (2, sampled_type(TextureViewDimension::D2)),
            ],
        );
        let groups = [Some(&before), None, Some(&layout)];
        let (commands, calls) = fixture.during(|| set(&device, &groups, 2, &group, &[]).unwrap());
        let buffer = Bound::Buffer {
            id: buffer.__backend_id(),
            target: BufferTarget::Storage,
            offset: 0,
            size: 64,
        };
        let sampler = Bound::Sampler {
            id: sampler.__backend_id(),
        };
        let texture = Bound::Texture {
            id: texture_id,
            target: Target::D2,
            aspect: TextureAspect::All,
            levels: [0, 0],
        };
        let expected = [(2, buffer), (0, sampler), (1, texture)];
        let expected = expected.map(|(slot, bound)| Command::Bind { slot, bound });
        assert_eq!(commands, expected);
        assert!(calls.is_empty(), "{calls:?}");
    }

    // GL-219
    #[test]
    fn dynamic_offsets_are_added_in_the_order_of_the_binding_numbers() {
        let fixture = Fixture::new();
        let device = fixture.open();
        let buffer = buffer(&device, 1024);
        let moving = BindingType::buffer_with_dynamic_offset;
        let declared = [
            (4, moving(STORAGE)),
            (1, moving(UNIFORM)),
            (3, BindingType::buffer(STORAGE)),
        ];
        let layout = layout(&device, &declared);
        let given = [
            (4, part_of(&buffer, 32, Some(16))),
            (3, part_of(&buffer, 64, Some(16))),
            (1, part_of(&buffer, 256, Some(16))),
        ];
        let group = device
            .create_bind_group(&layout, entries(given), &LIMITS)
            .unwrap();
        let attempt = |offsets: &[u32]| set(&device, &[Some(&layout)], 0, &group, offsets);
        let offsets: Vec<i32> = attempt(&[512, 96])
            .unwrap()
            .iter()
            .map(|command| match command {
                Command::Bind {
                    bound: Bound::Buffer { offset, size, .. },
                    ..
                } => {
                    assert_eq!(*size, 16);
                    *offset
                }
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(offsets, [768, 64, 128]);

        for (offsets, reason) in [
            (&[512][..], "takes 2 dynamic offsets"),
            (&[512, 96, 0], "takes 2 dynamic offsets"),
            (&[128, 96], "not a multiple of 256"),
            (&[512, 16], "not a multiple of 32"),
            (&[768, 96], "the buffer length is 1024"),
        ] {
            assert_refused(attempt(offsets), reason);
        }
    }

    // GL-219
    #[test]
    fn a_group_is_set_only_where_the_pipeline_layout_has_its_layout() {
        let fixture = Fixture::new();
        let [device, other] = [fixture.open(), fixture.open()];
        let buffer = buffer(&device, 64);
        let storage = layout(&device, &[(0, BindingType::buffer(STORAGE))]);
        let uniform = layout(&device, &[(0, BindingType::buffer(UNIFORM))]);
        let given = entries([(0, whole(&buffer))]);
        let group = device.create_bind_group(&storage, given, &LIMITS).unwrap();
        let groups = [Some(&uniform), None, Some(&storage)];
        assert!(set(&device, &groups, 2, &group, &[]).is_ok());
        for index in [0, 1, 3, u32::MAX] {
            let reason = format!("bind group {index} does not have the layout");
            assert_refused(set(&device, &groups, index, &group, &[]), &reason);
        }

        let encoder = device.create_encoder();
        let far = pipeline_layout(&other, &[Some(&storage)]);
        let result = device.set_bind_group(&encoder, &far, 0, &group, &[], &LIMITS);
        assert_eq!(result, Err(ContractError::DeviceMismatch));
        // ほかの device の記録先には積めない。
        let near = pipeline_layout(&device, &[Some(&storage)]);
        let encoder = other.create_encoder();
        let result = device.set_bind_group(&encoder, &near, 0, &group, &[], &LIMITS);
        assert_refused(result, "encoder is not open");
    }

    #[test]
    fn a_group_is_checked_again_when_it_is_set() {
        let fixture = Fixture::new();
        let device = fixture.open();
        let (buffer, sampler) = (buffer(&device, 64), sampler(&device, None));
        let texture = texture(&device, TextureDimension::D2, 1, SHADER, |_| {});
        let view = view(&device, &texture, TextureViewDimension::D2, [0, 1], [0, 1]);
        let layout = layout(&device, &one_of_each());
        let given = [
            (0, whole(&buffer)),
            (1, Resource::Sampler(&sampler)),
            (2, Resource::Texture(&view)),
        ];
        let group = device
            .create_bind_group(&layout, entries(given), &LIMITS)
            .unwrap();
        let attempt = || set(&device, &[Some(&layout)], 0, &group, &[]);
        assert!(attempt().is_ok());
        device.destroy_texture(&texture);
        assert_refused(attempt(), "unknown texture");
        device.destroy_sampler(&sampler);
        assert_refused(attempt(), "unknown sampler");
        let lost = device.lose();
        assert_eq!(attempt(), Err(lost));
    }

    #[test]
    fn a_submission_with_a_set_group_is_refused_without_calling_gl() {
        let released = ["nothing", "buffer", "sampler", "texture", "storage texture"];
        for released in released {
            let fixture = Fixture::new();
            let device = fixture.open();
            let (buffer, sampler) = (buffer(&device, 64), sampler(&device, None));
            let make = |usage| texture(&device, TextureDimension::D2, 1, usage, |_| {});
            let [texture, image] = [SHADER, IMAGE].map(make);
            let d2 = TextureViewDimension::D2;
            let [shown, stored] =
                [&texture, &image].map(|texture| view(&device, texture, d2, [0, 1], [0, 1]));
            let mut declared = one_of_each().to_vec();
            let format = TextureFormat::R32Uint;
            let access = StorageTextureAccess::WriteOnly;
            declared.push((3, BindingType::storage_texture(access, format, d2)));
            let layout = layout(&device, &declared);
            let given = [
                (0, whole(&buffer)),
                (1, Resource::Sampler(&sampler)),
                (2, Resource::Texture(&shown)),
                (3, Resource::Texture(&stored)),
            ];
            let group = device
                .create_bind_group(&layout, entries(given), &LIMITS)
                .unwrap();
            let encoder = device.create_encoder();
            let pipeline = pipeline_layout(&device, &[Some(&layout)]);
            device
                .set_bind_group(&encoder, &pipeline, 0, &group, &[], &LIMITS)
                .unwrap();
            drop(group);
            // 命令はテクスチャを指すので、記録した後の view の破棄は、投入に影響しない。
            device.destroy_view(shown);
            let mut buffer = Some(buffer);
            match released {
                "buffer" => device.free(buffer.take().unwrap()),
                "sampler" => device.destroy_sampler(&sampler),
                "texture" => device.destroy_texture(&texture),
                "storage texture" => device.destroy_texture(&image),
                _ => {}
            }
            let (result, calls) =
                fixture.during(|| device.submit_recorded(vec![encoder], &[], &[]));
            let kind = released.trim_start_matches("storage ");
            match released {
                "nothing" => assert_eq!(result, Err(unsupported("submit"))),
                _ => assert_refused(result, &format!("a recorded {kind} was released")),
            }
            // 順番を取るだけで、残っている物も使用中にしない。
            assert_eq!(calls.len(), 1, "{calls:?}");
            device.destroy_texture(&texture);
            device.destroy_texture(&image);
            device.destroy_sampler(&sampler);
            if let Some(buffer) = buffer {
                device.free(buffer);
            }
            assert_eq!(device.pending_release_count(), Some(0));
            assert_eq!(device.texture_counts().pending, 0);
            assert_eq!(device.sampler_counts().pending, 0);
            // 番号も使わない。
            let encoders = vec![device.create_encoder()];
            let token = device.submit_recorded(encoders, &[], &[]).unwrap();
            assert_eq!(token.sequence, 1);
        }
    }

    /// 公開の口。GL の内側の同じ名前の関数と取り違えないよう、trait を通す。
    fn ops(device: &GlDevice) -> &dyn BindingOps {
        device.bindings().expect("the device has the port")
    }

    /// `visibility` の段の storage buffer を、番号 0 から `count` 件宣言した配置。
    fn public_layout(
        device: &GlDevice,
        visibility: ShaderStageSet,
        count: u32,
    ) -> Result<BindGroupLayout, ContractError> {
        let entries: Vec<_> = (0..count)
            .map(|n| BindingDeclaration::new(n, visibility, BindingType::buffer(STORAGE)))
            .collect();
        ops(device).create_bind_group_layout(&BindGroupLayoutDescriptor::new(&entries))
    }

    /// 宣言 1 件の配置の組を、公開の口から作る。
    fn public_group(
        device: &GlDevice,
        layout: &BindGroupLayout,
        buffer: &BufferHandle,
    ) -> Result<(), ContractError> {
        let binding = BufferBinding::new(buffer, 0, None);
        let entries = [BindGroupEntry::new(0, BindingResource::Buffer(binding))];
        let desc = BindGroupDescriptor::new(layout, &entries);
        ops(device).create_bind_group(&desc).map(|_| ())
    }

    fn public_pipeline_layout(
        device: &GlDevice,
        layout: &BindGroupLayout,
    ) -> Result<PipelineLayout, ContractError> {
        let layouts = [Some(layout)];
        ops(device).create_pipeline_layout(&PipelineLayoutDescriptor::new(&layouts, 0))
    }

    fn new_port_device(fixture: &Fixture, ownership: DeviceOwnership) -> Box<dyn Device> {
        assert!(matches!(ownership, DeviceOwnership::ProductIndependent));
        Box::new(fixture.open())
    }

    #[test]
    fn the_device_makes_a_layout_a_pipeline_layout_and_a_group() {
        let fixture = Fixture::new();
        crate::binding_port_checks::makes_a_layout_a_pipeline_layout_and_a_group(
            |ownership| new_port_device(&fixture, ownership),
            [DeviceOwnership::ProductIndependent],
        );
    }

    #[test]
    fn a_freed_buffer_and_a_foreign_layout_are_refused() {
        let fixture = Fixture::new();
        crate::binding_port_checks::refuses_a_freed_buffer_and_a_foreign_layout(|ownership| {
            new_port_device(&fixture, ownership)
        });
    }

    #[test]
    fn the_port_calls_no_gl_function() {
        let fixture = Fixture::new();
        let device = fixture.open();
        let buffer = buffer(&device, 64);
        let ((), calls) = fixture.during(|| {
            let layout = public_layout(&device, ShaderStageSet::COMPUTE, 1).unwrap();
            public_pipeline_layout(&device, &layout).unwrap();
            public_group(&device, &layout, &buffer).unwrap();
        });
        assert_eq!(calls, []);
    }

    #[test]
    fn the_port_does_not_take_a_view_or_a_sampler() {
        let fixture = Fixture::new();
        let device = fixture.open();
        let layout = public_layout(&device, ShaderStageSet::COMPUTE, 1).unwrap();
        let sampler = SamplerHandle::__backend_new(0, 1, device.id);
        let desc = TextureDescriptor::new(
            TextureDimension::D2,
            TextureExtent {
                width: 8,
                height: 8,
                depth_or_array_layers: 1,
            },
            TextureFormat::R32Uint,
            TextureUsage::TEXTURE_BINDING,
        );
        let texture = TextureHandle::__backend_new(0, 2, device.id, &desc);
        let view = TextureView::__backend_new(&texture, 0, 3, device.id);
        for resource in [
            BindingResource::Sampler(&sampler),
            BindingResource::TextureView(&view),
        ] {
            let entries = [BindGroupEntry::new(0, resource)];
            let group = BindGroupDescriptor::new(&layout, &entries);
            let (made, calls) =
                fixture.during(|| ops(&device).create_bind_group(&group).map(|_| ()));
            assert_eq!(made, Err(unsupported("create_bind_group")));
            assert_eq!(calls, []);
        }
    }

    #[test]
    fn a_device_without_graphics_offers_only_the_compute_stage() {
        let device = Fixture::new().open();
        assert!(!crate::binding_ops::BindingHost::has_graphics(&device));
        #[cfg(feature = "graphics")]
        assert!(device.graphics().is_none());
        let both = ShaderStageSet::VERTEX | ShaderStageSet::COMPUTE;
        for visibility in [ShaderStageSet::VERTEX, ShaderStageSet::FRAGMENT, both] {
            let refused = ContractError::Unsupported {
                op: "create_bind_group_layout",
                backend: BACKEND,
            };
            assert_eq!(public_layout(&device, visibility, 1).err(), Some(refused));
        }
        assert!(public_layout(&device, ShaderStageSet::COMPUTE, 1).is_ok());
    }

    #[test]
    fn the_port_names_the_feature_of_a_kind_gl_does_not_have() {
        let device = Fixture::new().open();
        let buffer = buffer(&device, 64);
        for (ty, feature) in [
            (
                BindingType::acceleration_structure(false),
                FEATURE_EXPERIMENTAL_RAY_QUERY,
            ),
            (
                BindingType::acceleration_structure(true),
                FEATURE_EXPERIMENTAL_RAY_QUERY,
            ),
            (BindingType::external_texture(), FEATURE_EXTERNAL_TEXTURE),
        ] {
            let declared = [BindingDeclaration::new(0, ShaderStageSet::COMPUTE, ty)];
            let desc = BindGroupLayoutDescriptor::new(&declared);
            let made = ops(&device).create_bind_group_layout(&desc).map(|_| ());
            // 配置の値は、口を通さなくても作れる。
            let forged = BindGroupLayout::__backend_new(device.id, &desc);
            let foreign = BindGroupLayout::__backend_new(device.id + 1, &desc);
            assert_eq!(
                public_group(&device, &foreign, &buffer),
                Err(ContractError::DeviceMismatch)
            );
            for result in [made, public_group(&device, &forged, &buffer)] {
                let Err(ContractError::CapabilityInsufficient {
                    feature: named,
                    actual,
                    ..
                }) = result
                else {
                    panic!("{result:?}");
                };
                assert_eq!((named, actual), (feature, CapabilityLevel::Unsupported));
            }
        }
    }

    #[test]
    fn a_lost_device_refuses_the_three_operations() {
        let device = Fixture::new().open();
        let buffer = buffer(&device, 64);
        let layout = public_layout(&device, ShaderStageSet::COMPUTE, 1).unwrap();
        let lost = device.lose();
        assert!(matches!(lost, ContractError::DeviceLost { .. }));
        let results = [
            public_layout(&device, ShaderStageSet::COMPUTE, 1).map(|_| ()),
            public_pipeline_layout(&device, &layout).map(|_| ()),
            public_group(&device, &layout, &buffer),
        ];
        assert_eq!(results, [(); 3].map(|()| Err(lost.clone())));
    }

    #[test]
    fn the_port_refuses_a_buffer_without_a_gl_name() {
        let device = Fixture::new().open();
        let layout = public_layout(&device, ShaderStageSet::COMPUTE, 1).unwrap();
        let allocate = |map| device.allocate(64, map | BufferUsage::STORAGE).unwrap();
        let without = allocate(BufferUsage::MAP_WRITE);
        assert_eq!(
            public_group(&device, &layout, &without),
            Err(unsupported("create_bind_group"))
        );
        let with = allocate(BufferUsage::MAP_READ);
        assert_eq!(public_group(&device, &layout, &with), Ok(()));
    }

    #[test]
    fn a_pipeline_layout_has_at_most_255_slots_of_one_kind() {
        let device = Fixture::new().open();
        let run = |count| {
            let layout = public_layout(&device, ShaderStageSet::COMPUTE, count).unwrap();
            public_pipeline_layout(&device, &layout)
        };
        assert!(run(255).is_ok());
        assert_refused(run(256), "more than 255");
    }
}
