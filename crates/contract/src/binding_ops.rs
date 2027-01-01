//! 束縛の組と 2 つの配置を作る操作の、背後実装によらない本体（TASK-152 のポインタ）。
//!
//! 背後実装は `BindingHost` で自分の事実を渡し、`BindingOps` の 3 操作をここの関数へ渡す。
//! 作る値は純粋なデータで、下位の API は呼ばず、`unsafe` を持たない。上限と `offset` の整列は照らさない。

use std::collections::{HashMap, HashSet};

use fandhe_silicon_core::binding::{
    BindGroup, BindGroupDescriptor, BindGroupLayout, BindGroupLayoutDescriptor, BindingResource,
    BindingType, BufferBindingType, PipelineLayout, PipelineLayoutDescriptor,
    check_acceleration_structure_capability, check_binding_type, check_external_texture_capability,
    check_visibility_capability, validate_bind_group_entries,
};
use fandhe_silicon_core::capability::{
    API_DEVICE_CREATE_BIND_GROUP, API_DEVICE_CREATE_BIND_GROUP_LAYOUT,
    API_DEVICE_CREATE_PIPELINE_LAYOUT, BackendKind, Capabilities, CapabilityLevel, CapabilityQuery,
    FeatureId,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage, UsageRole, validate_usage_for_role};

use crate::object_label::check_label;

/// 表にある、発行済みのバッファの事実。
pub(crate) struct LiveBuffer {
    pub(crate) byte_len: u64,
    pub(crate) usage: BufferUsage,
}

/// 本体が背後実装に求める事実。
pub(crate) trait BindingHost: Capabilities {
    fn backend_kind(&self) -> BackendKind;
    fn device_id(&self) -> u64;
    /// ロスト済みなら `DeviceLost`。錠を持たずに呼ぶ。
    fn ensure_not_lost(&self) -> Result<(), ContractError>;
    /// 描画の口を持つか。
    fn has_graphics(&self) -> bool;
    /// ハンドルを表と照らし、表の長さと用途を返す。
    fn live_buffer(&self, handle: &BufferHandle) -> Result<LiveBuffer, ContractError>;
}

/// 作る操作の 3 つの鍵の値。ほかの鍵は `None`。`captured` は能力の値を捕捉できたか。
pub(crate) fn create_query(captured: bool, feature: FeatureId) -> Option<CapabilityQuery> {
    let is_create = feature == API_DEVICE_CREATE_BIND_GROUP
        || feature == API_DEVICE_CREATE_BIND_GROUP_LAYOUT
        || feature == API_DEVICE_CREATE_PIPELINE_LAYOUT;
    is_create.then_some(CapabilityQuery {
        level: if captured {
            CapabilityLevel::S2
        } else {
            CapabilityLevel::S0
        },
        unsupported_reason: None,
        evidence: None,
    })
}

/// 束縛の組の配置を作る。照らす順はロスト、名前、種類、番号の重なり、段と能力。
pub(crate) fn create_bind_group_layout<H: BindingHost>(
    host: &H,
    desc: &BindGroupLayoutDescriptor<'_>,
) -> Result<BindGroupLayout, ContractError> {
    const OP: &str = "create_bind_group_layout";
    host.ensure_not_lost()?;
    check_optional_label("bind group layout label", desc.label)?;
    for declaration in desc.entries {
        check_binding_type(&declaration.ty)?;
    }
    let mut numbers = HashSet::new();
    if let Some(repeated) = desc.entries.iter().find(|d| !numbers.insert(d.binding)) {
        return Err(ContractError::InvalidArgument(format!(
            "binding {} is declared more than once in the layout",
            repeated.binding
        )));
    }
    let backend = host.backend_kind();
    for declaration in desc.entries {
        check_visibility_capability(
            declaration.visibility,
            host.has_graphics(),
            OP,
            backend,
            host,
            |_| CapabilityLevel::S1,
        )?;
        match declaration.ty {
            BindingType::AccelerationStructure { vertex_return, .. } => {
                check_acceleration_structure_capability(vertex_return, host, |_| {
                    CapabilityLevel::S1
                })?;
            }
            BindingType::ExternalTexture { .. } => {
                check_external_texture_capability(host, |_| CapabilityLevel::S1)?;
            }
            BindingType::Buffer { .. }
            | BindingType::Sampler { .. }
            | BindingType::Texture { .. }
            | BindingType::StorageTexture { .. } => {}
            _ => return Err(ContractError::Unsupported { op: OP, backend }),
        }
    }
    Ok(BindGroupLayout::__backend_new(host.device_id(), desc))
}

/// パイプラインの配置を作る。照らす順はロスト、配置の device、名前、`immediate_size`。
pub(crate) fn create_pipeline_layout<H: BindingHost>(
    host: &H,
    desc: &PipelineLayoutDescriptor<'_>,
) -> Result<PipelineLayout, ContractError> {
    host.ensure_not_lost()?;
    for layout in desc.bind_group_layouts.iter().flatten() {
        check_device(host, layout.__backend_device_id())?;
    }
    check_optional_label("pipeline layout label", desc.label)?;
    if !desc.immediate_size.is_multiple_of(4) {
        return Err(ContractError::InvalidArgument(format!(
            "immediate_size {} is not a multiple of 4",
            desc.immediate_size
        )));
    }
    if desc.immediate_size != 0 {
        return Err(ContractError::Unsupported {
            op: "create_pipeline_layout",
            backend: host.backend_kind(),
        });
    }
    Ok(PipelineLayout::__backend_new(host.device_id(), desc))
}

/// 束縛の組を作る。照らす順はロスト、配置と資源の device、名前、表のハンドル、項目と範囲、用途。
///
/// 長さと用途は、ハンドルの申告でなく表の値を使う。
pub(crate) fn create_bind_group<'a, H: BindingHost>(
    host: &H,
    desc: &BindGroupDescriptor<'a>,
) -> Result<BindGroup<'a>, ContractError> {
    host.ensure_not_lost()?;
    check_device(host, desc.layout.__backend_device_id())?;
    let mut handles = Vec::with_capacity(desc.entries.len());
    for entry in desc.entries {
        match &entry.resource {
            BindingResource::Buffer(binding) => {
                check_device(host, binding.buffer.__backend_device_id())?;
                handles.push((entry.binding, binding.buffer));
            }
            _ => return Err(unsupported_group(host)),
        }
    }
    check_optional_label("bind group label", desc.label)?;
    let mut live = HashMap::new();
    for (_, handle) in &handles {
        live.insert(handle.__backend_id(), host.live_buffer(handle)?);
    }
    validate_bind_group_entries(desc.layout, desc.entries, |handle| {
        Ok(found(&live, handle)?.byte_len)
    })?;
    for (number, handle) in &handles {
        let role = desc
            .layout
            .entries()
            .iter()
            .find(|d| d.binding == *number)
            .and_then(|d| match &d.ty {
                BindingType::Buffer { ty, .. } => match ty {
                    BufferBindingType::Uniform => Some(UsageRole::UniformBinding),
                    BufferBindingType::Storage { .. } => Some(UsageRole::StorageBinding),
                    _ => None,
                },
                _ => None,
            })
            .ok_or_else(|| unsupported_group(host))?;
        validate_usage_for_role(found(&live, handle)?.usage, role)?;
    }
    Ok(BindGroup::__backend_new(
        host.device_id(),
        desc.layout,
        desc.entries,
    ))
}

fn check_optional_label(what: &str, label: Option<&str>) -> Result<(), ContractError> {
    label.map_or(Ok(()), |label| check_label(what, label))
}

fn check_device<H: BindingHost>(host: &H, device_id: u64) -> Result<(), ContractError> {
    if device_id == host.device_id() {
        Ok(())
    } else {
        Err(ContractError::DeviceMismatch)
    }
}

fn unsupported_group<H: BindingHost>(host: &H) -> ContractError {
    ContractError::Unsupported {
        op: "create_bind_group",
        backend: host.backend_kind(),
    }
}

/// 引き終えた表の値を、ハンドルの識別子で取り出す。
fn found<'m>(
    live: &'m HashMap<u64, LiveBuffer>,
    handle: &BufferHandle,
) -> Result<&'m LiveBuffer, ContractError> {
    live.get(&handle.__backend_id())
        .ok_or_else(|| ContractError::InvalidArgument("unknown buffer handle".into()))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use fandhe_silicon_core::binding::{
        BindGroupEntry, BindingDeclaration, BufferBinding, ShaderStageSet, TextureSampleType,
    };
    use fandhe_silicon_core::capability::LimitsTable;
    use fandhe_silicon_core::feature_key::{
        FEATURE_EXPERIMENTAL_RAY_QUERY, FEATURE_EXTERNAL_TEXTURE,
    };
    use fandhe_silicon_core::sampler::SamplerHandle;
    use fandhe_silicon_core::texture::{
        TextureDescriptor, TextureDimension, TextureExtent, TextureHandle, TextureUsage,
        TextureView, TextureViewDimension,
    };
    use fandhe_silicon_core::texture_format::TextureFormat;

    use super::*;

    const DEVICE: u64 = 7;
    const BACKEND: BackendKind = BackendKind::Vulkan;

    static LIMITS: LimitsTable = LimitsTable {
        max_buffer_bytes: 0,
        max_dispatch_dims: [0, 0, 0],
        max_texture_size: 0,
    };

    /// 表・ロスト・能力・描画の有無を持つ作り物。
    struct Host {
        lost: bool,
        graphics: bool,
        level: CapabilityLevel,
        buffers: BTreeMap<u64, (u64, BufferUsage)>,
    }

    impl Capabilities for Host {
        fn query(&self, _: FeatureId) -> CapabilityLevel {
            self.level
        }
        fn limits(&self) -> &LimitsTable {
            &LIMITS
        }
    }

    impl BindingHost for Host {
        fn backend_kind(&self) -> BackendKind {
            BACKEND
        }
        fn device_id(&self) -> u64 {
            DEVICE
        }
        fn ensure_not_lost(&self) -> Result<(), ContractError> {
            if self.lost {
                Err(ContractError::DeviceLost { generation: 3 })
            } else {
                Ok(())
            }
        }
        fn has_graphics(&self) -> bool {
            self.graphics
        }
        fn live_buffer(&self, handle: &BufferHandle) -> Result<LiveBuffer, ContractError> {
            self.buffers
                .get(&handle.__backend_id())
                .map(|&(byte_len, usage)| LiveBuffer { byte_len, usage })
                .ok_or_else(|| ContractError::InvalidArgument("unknown buffer handle".into()))
        }
    }

    /// 識別子 1 は 64 バイトの storage、2 は 64 バイトの uniform。
    fn host() -> Host {
        Host {
            lost: false,
            graphics: false,
            level: CapabilityLevel::Unsupported,
            buffers: BTreeMap::from([
                (1, (64, BufferUsage::STORAGE)),
                (2, (64, BufferUsage::UNIFORM)),
            ]),
        }
    }

    fn handle(id: u64, device: u64, size: u64, usage: BufferUsage) -> BufferHandle {
        BufferHandle::__backend_new(0, id, device, size, usage)
    }

    fn storage(binding: u32, visibility: ShaderStageSet) -> BindingDeclaration {
        BindingDeclaration::new(
            binding,
            visibility,
            BindingType::buffer(BufferBindingType::Storage { read_only: false }),
        )
    }

    fn entry(binding: u32, buffer: &BufferHandle, offset: u64) -> BindGroupEntry<'_> {
        BindGroupEntry::new(
            binding,
            BindingResource::Buffer(BufferBinding::new(buffer, offset, None)),
        )
    }

    /// `count` 件の storage の宣言を持つ、`device` の配置。
    fn layout_on(device: u64, count: u32) -> BindGroupLayout {
        let declarations: Vec<_> = (0..count)
            .map(|n| storage(n, ShaderStageSet::COMPUTE))
            .collect();
        BindGroupLayout::__backend_new(device, &BindGroupLayoutDescriptor::new(&declarations))
    }

    fn group(
        host: &Host,
        layout: &BindGroupLayout,
        entries: &[BindGroupEntry<'_>],
    ) -> Result<(), ContractError> {
        create_bind_group(host, &BindGroupDescriptor::new(layout, entries)).map(|_| ())
    }

    fn pipeline(
        host: &Host,
        layouts: &[Option<&BindGroupLayout>],
        immediate_size: u32,
        label: Option<&str>,
    ) -> Result<PipelineLayout, ContractError> {
        let mut desc = PipelineLayoutDescriptor::new(layouts, immediate_size);
        desc.label = label;
        create_pipeline_layout(host, &desc)
    }

    #[track_caller]
    fn assert_invalid<T: std::fmt::Debug>(result: Result<T, ContractError>) {
        assert!(
            matches!(result, Err(ContractError::InvalidArgument(_))),
            "{result:?}"
        );
    }

    #[test]
    fn a_lost_device_is_reported_first() {
        let host = Host {
            lost: true,
            ..host()
        };
        let lost = ContractError::DeviceLost { generation: 3 };
        let twice = [
            storage(0, ShaderStageSet::VERTEX),
            storage(0, ShaderStageSet::VERTEX),
        ];
        let mut desc = BindGroupLayoutDescriptor::new(&twice);
        desc.label = Some("\0");
        assert_eq!(
            create_bind_group_layout(&host, &desc).err(),
            Some(lost.clone())
        );
        let foreign = layout_on(DEVICE + 1, 1);
        assert_eq!(
            pipeline(&host, &[Some(&foreign)], 2, Some("\0")).err(),
            Some(lost.clone())
        );
        assert_eq!(group(&host, &foreign, &[]), Err(lost));
    }

    #[test]
    fn layouts_and_resources_of_another_device_are_refused() {
        let host = host();
        let own = layout_on(DEVICE, 2);
        let foreign = layout_on(DEVICE + 1, 2);
        assert_eq!(
            pipeline(&host, &[Some(&own), None, Some(&foreign)], 0, Some("\0")).err(),
            Some(ContractError::DeviceMismatch)
        );
        assert_eq!(
            group(&host, &foreign, &[]),
            Err(ContractError::DeviceMismatch)
        );
        let first = handle(1, DEVICE, 64, BufferUsage::STORAGE);
        let other = handle(9, DEVICE + 1, 64, BufferUsage::STORAGE);
        let entries = [entry(0, &first, 0), entry(1, &other, 0)];
        let mut desc = BindGroupDescriptor::new(&own, &entries);
        desc.label = Some("\0");
        assert_eq!(
            create_bind_group(&host, &desc).err(),
            Some(ContractError::DeviceMismatch)
        );
    }

    #[test]
    fn a_repeated_binding_number_is_refused() {
        let twice = [
            storage(4, ShaderStageSet::COMPUTE),
            storage(4, ShaderStageSet::COMPUTE),
        ];
        assert_invalid(create_bind_group_layout(
            &host(),
            &BindGroupLayoutDescriptor::new(&twice),
        ));
    }

    #[test]
    fn a_contradictory_declaration_is_refused() {
        let run = |dimension| {
            let ty = BindingType::texture(TextureSampleType::Depth, dimension, true);
            let declarations = [BindingDeclaration::new(0, ShaderStageSet::COMPUTE, ty)];
            create_bind_group_layout(&host(), &BindGroupLayoutDescriptor::new(&declarations))
        };
        assert!(run(TextureViewDimension::D2).is_ok());
        assert_invalid(run(TextureViewDimension::D2Array));
    }

    #[test]
    fn a_binding_type_the_device_does_not_offer_is_refused() {
        for (ty, feature) in [
            (
                BindingType::acceleration_structure(false),
                FEATURE_EXPERIMENTAL_RAY_QUERY,
            ),
            (BindingType::external_texture(), FEATURE_EXTERNAL_TEXTURE),
        ] {
            let declarations = [BindingDeclaration::new(0, ShaderStageSet::COMPUTE, ty)];
            let desc = BindGroupLayoutDescriptor::new(&declarations);
            assert_eq!(
                create_bind_group_layout(&host(), &desc).err(),
                Some(ContractError::CapabilityInsufficient {
                    feature,
                    required: CapabilityLevel::S1,
                    actual: CapabilityLevel::Unsupported,
                })
            );
            let offering = Host {
                level: CapabilityLevel::S1,
                ..host()
            };
            assert!(create_bind_group_layout(&offering, &desc).is_ok());
        }
    }

    #[test]
    fn missing_extra_and_repeated_entries_are_refused() {
        let host = host();
        let layout = layout_on(DEVICE, 1);
        let buffer = handle(1, DEVICE, 64, BufferUsage::STORAGE);
        assert_eq!(group(&host, &layout, &[entry(0, &buffer, 0)]), Ok(()));
        assert_invalid(group(&host, &layout, &[]));
        assert_invalid(group(
            &host,
            &layout,
            &[entry(0, &buffer, 0), entry(1, &buffer, 0)],
        ));
        assert_invalid(group(
            &host,
            &layout,
            &[entry(0, &buffer, 0), entry(0, &buffer, 0)],
        ));
    }

    #[test]
    fn views_and_samplers_are_unsupported_before_the_table_is_read() {
        let size = TextureExtent {
            width: 8,
            height: 8,
            depth_or_array_layers: 1,
        };
        let desc = TextureDescriptor::new(
            TextureDimension::D2,
            size,
            TextureFormat::Rgba8Unorm,
            TextureUsage::TEXTURE_BINDING,
        );
        let texture = TextureHandle::__backend_new(0, 1, DEVICE, &desc);
        let view = TextureView::__backend_new(&texture, 0, 2, DEVICE);
        let sampler = SamplerHandle::__backend_new(0, 3, DEVICE);
        // 表に無いバッファ。表を引けば `InvalidArgument` になる。
        let unknown = handle(9, DEVICE, 64, BufferUsage::STORAGE);
        let layout = layout_on(DEVICE, 2);
        for resource in [
            BindingResource::Sampler(&sampler),
            BindingResource::TextureView(&view),
        ] {
            let entries = [entry(0, &unknown, 0), BindGroupEntry::new(1, resource)];
            assert_eq!(
                group(&host(), &layout, &entries),
                Err(ContractError::Unsupported {
                    op: "create_bind_group",
                    backend: BACKEND,
                })
            );
        }
    }

    #[test]
    fn a_range_past_the_buffer_is_refused() {
        let layout = layout_on(DEVICE, 1);
        // ハンドルの大きさは表より大きく偽る。
        let buffer = handle(1, DEVICE, 1024, BufferUsage::STORAGE);
        assert_invalid(group(&host(), &layout, &[entry(0, &buffer, 128)]));
    }

    #[test]
    fn a_range_below_the_declared_minimum_is_refused() {
        let buffer = handle(2, DEVICE, 64, BufferUsage::UNIFORM);
        // 表の長さは 64 なので、開始位置 48 から末尾までは 16 バイト。
        let run = |min| {
            let ty = BindingType::buffer_with_min_binding_size(
                BufferBindingType::Uniform,
                false,
                core::num::NonZeroU64::new(min).unwrap(),
            );
            let declarations = [BindingDeclaration::new(0, ShaderStageSet::COMPUTE, ty)];
            let layout = BindGroupLayout::__backend_new(
                DEVICE,
                &BindGroupLayoutDescriptor::new(&declarations),
            );
            group(&host(), &layout, &[entry(0, &buffer, 48)])
        };
        assert_eq!(run(16), Ok(()));
        assert_invalid(run(17));
    }

    #[test]
    fn a_released_buffer_is_refused() {
        let layout = layout_on(DEVICE, 1);
        let buffer = handle(9, DEVICE, 64, BufferUsage::STORAGE);
        assert_invalid(group(&host(), &layout, &[entry(0, &buffer, 0)]));
    }

    #[test]
    fn a_buffer_without_the_usage_is_refused() {
        let layout = layout_on(DEVICE, 1);
        // 2 番の表の用途は uniform だけ。ハンドルの申告は storage を持つ。
        for (id, declared) in [(2, BufferUsage::UNIFORM), (2, BufferUsage::STORAGE)] {
            let buffer = handle(id, DEVICE, 64, declared);
            assert_invalid(group(&host(), &layout, &[entry(0, &buffer, 0)]));
        }
    }

    #[test]
    fn a_uniform_declaration_asks_for_the_uniform_usage() {
        let declarations = [BindingDeclaration::new(
            0,
            ShaderStageSet::COMPUTE,
            BindingType::buffer(BufferBindingType::Uniform),
        )];
        let layout =
            BindGroupLayout::__backend_new(DEVICE, &BindGroupLayoutDescriptor::new(&declarations));
        // 表の用途は 1 番が storage、2 番が uniform。ハンドルの申告は表と逆にする。
        let buffer = handle(2, DEVICE, 64, BufferUsage::STORAGE);
        assert_eq!(group(&host(), &layout, &[entry(0, &buffer, 0)]), Ok(()));
        let buffer = handle(1, DEVICE, 64, BufferUsage::UNIFORM);
        assert_invalid(group(&host(), &layout, &[entry(0, &buffer, 0)]));
    }

    #[test]
    fn a_label_with_a_nul_is_refused_without_its_text() {
        let host = host();
        let layout = layout_on(DEVICE, 0);
        let run = |label| {
            let mut bgl = BindGroupLayoutDescriptor::new(&[]);
            bgl.label = Some(label);
            let mut bg = BindGroupDescriptor::new(&layout, &[]);
            bg.label = Some(label);
            [
                create_bind_group_layout(&host, &bgl).map(|_| ()),
                pipeline(&host, &[], 0, Some(label)).map(|_| ()),
                create_bind_group(&host, &bg).map(|_| ()),
            ]
        };
        for result in run("") {
            assert_eq!(result, Ok(()));
        }
        for result in run("secret\0tail") {
            let Err(ContractError::InvalidArgument(message)) = result else {
                panic!("a NUL label was accepted: {result:?}");
            };
            assert!(message.contains("byte offset 6"), "{message}");
            assert!(!message.contains("secret"), "{message}");
        }
    }

    #[test]
    fn an_immediate_size_is_refused_unless_it_is_zero() {
        let host = host();
        assert!(pipeline(&host, &[], 0, None).is_ok());
        assert_invalid(pipeline(&host, &[], 2, None));
        assert_eq!(
            pipeline(&host, &[], 4, None).err(),
            Some(ContractError::Unsupported {
                op: "create_pipeline_layout",
                backend: BACKEND
            })
        );
    }

    #[test]
    fn a_stage_the_device_does_not_offer_is_refused() {
        let run = |host: &Host, visibility| {
            let declarations = [storage(0, visibility)];
            create_bind_group_layout(host, &BindGroupLayoutDescriptor::new(&declarations))
                .map(|_| ())
        };
        let graphics = Host {
            graphics: true,
            ..host()
        };
        assert_eq!(run(&host(), ShaderStageSet::COMPUTE), Ok(()));
        assert_eq!(
            run(&host(), ShaderStageSet::VERTEX),
            Err(ContractError::Unsupported {
                op: "create_bind_group_layout",
                backend: BACKEND
            })
        );
        assert!(matches!(
            run(&graphics, ShaderStageSet::MESH),
            Err(ContractError::CapabilityInsufficient { .. })
        ));
    }

    #[test]
    fn the_create_keys_have_two_values() {
        for key in [
            API_DEVICE_CREATE_BIND_GROUP,
            API_DEVICE_CREATE_BIND_GROUP_LAYOUT,
            API_DEVICE_CREATE_PIPELINE_LAYOUT,
        ] {
            for (captured, level) in [(true, CapabilityLevel::S2), (false, CapabilityLevel::S0)] {
                let got = create_query(captured, key).expect("a create key has a value");
                assert_eq!(got.level, level);
                assert_eq!(got.unsupported_reason, None);
                assert_eq!(got.evidence, None);
            }
        }
        let other = fandhe_silicon_core::capability::API_DEVICE_CREATE_TEXTURE;
        assert_eq!(create_query(true, other), None);
    }
}
