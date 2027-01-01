//! 束縛の組の項目を資源の種類ごとに照らす関数を、外の crate から公開のパスだけで確かめる統合テスト（TASK-2001）。
//!
//! 期待は値のリテラルで書き、製品の関数から作らない。

use core::num::{NonZeroU32, NonZeroU64};
use std::cell::RefCell;
use std::collections::BTreeMap;

use fandhe_silicon_core::binding::{
    BindGroupEntry, BindGroupFacts, BindGroupLayout, BindGroupLayoutDescriptor, BindingDeclaration,
    BindingResource, BindingType, BoundTextureView, BufferBinding, BufferBindingLimits,
    BufferBindingType, ResolvedBufferBinding, SamplerBindingType, ShaderStageSet,
    TextureSampleType, validate_bind_group_resources,
};
use fandhe_silicon_core::capability::{
    Capabilities, CapabilityLevel, CapabilityQuery, FeatureId, LimitsTable,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
use fandhe_silicon_core::sampler::{
    CompareFunction, FilterMode, ResolvedSampler, SamplerDescriptor, SamplerHandle,
    check_sampler_descriptor,
};
use fandhe_silicon_core::texture::{
    StorageTextureAccess, TextureDescriptor, TextureDimension, TextureExtent, TextureHandle,
    TextureUsage, TextureView, TextureViewDescriptor, TextureViewDimension, resolve_texture_view,
};
use fandhe_silicon_core::texture_format::TextureFormat;
use fandhe_silicon_core::texture_format_features::{TextureFormatFeature, TextureFormatFeatures};

type Checked = Result<Vec<ResolvedBufferBinding>, ContractError>;

const LIMITS: BufferBindingLimits = BufferBindingLimits {
    min_uniform_buffer_offset_alignment: 8,
    min_storage_buffer_offset_alignment: 4,
    max_uniform_buffer_binding_size: 12,
    max_storage_buffer_binding_size: 16,
};

static TABLE: LimitsTable = LimitsTable {
    max_buffer_bytes: 0,
    max_dispatch_dims: [0, 0, 0],
    max_texture_size: 0,
};

const UNIFORM: BindingType = BindingType::buffer(BufferBindingType::Uniform);
const STORAGE: BindingType = BindingType::buffer(BufferBindingType::Storage { read_only: false });

fn sampled() -> BindingType {
    BindingType::texture(
        TextureSampleType::Float { filterable: true },
        TextureViewDimension::D2,
        false,
    )
}

fn storage_texture() -> BindingType {
    BindingType::storage_texture(
        StorageTextureAccess::WriteOnly,
        TextureFormat::Rgba8Unorm,
        TextureViewDimension::D2,
    )
}

fn filtering() -> BindingType {
    BindingType::sampler(SamplerBindingType::Filtering)
}

fn query(level: CapabilityLevel) -> CapabilityQuery {
    CapabilityQuery {
        level,
        unsupported_reason: None,
        evidence: None,
    }
}

/// 記録の値を作るための能力。
struct Fixture;

impl Capabilities for Fixture {
    fn query(&self, _: FeatureId) -> CapabilityLevel {
        CapabilityLevel::S2
    }
    fn limits(&self) -> &LimitsTable {
        &TABLE
    }
    fn texture_format_features(&self, _: TextureFormat) -> TextureFormatFeatures {
        TextureFormatFeatures::new(
            query(CapabilityLevel::S2),
            &[(
                TextureFormatFeature::UsageStorageBinding,
                query(CapabilityLevel::S2),
            )],
        )
        .unwrap()
    }
}

/// view の記録の値の素。
#[derive(Clone, Copy)]
struct ViewSpec {
    format: TextureFormat,
    dimension: TextureViewDimension,
    usage: TextureUsage,
    mips: u32,
    sample_count: u32,
    filterable: bool,
}

/// 標本化にも storage にも通る記録。
fn base() -> ViewSpec {
    ViewSpec {
        format: TextureFormat::Rgba8Unorm,
        dimension: TextureViewDimension::D2,
        usage: TextureUsage::TEXTURE_BINDING | TextureUsage::STORAGE_BINDING,
        mips: 1,
        sample_count: 1,
        filterable: true,
    }
}

fn extent(layers: u32) -> TextureExtent {
    TextureExtent {
        width: 8,
        height: 8,
        depth_or_array_layers: layers,
    }
}

fn record(spec: ViewSpec) -> BoundTextureView {
    let layers = if spec.dimension == TextureViewDimension::D2Array {
        2
    } else {
        1
    };
    let mut texture = TextureDescriptor::new(
        TextureDimension::D2,
        extent(layers),
        spec.format,
        spec.usage,
    );
    texture.mip_level_count = spec.mips;
    let mut desc = TextureViewDescriptor::new();
    desc.dimension = Some(spec.dimension);
    let view = resolve_texture_view(&texture, &desc, &Fixture).unwrap();
    let list: &[_] = if spec.filterable {
        &[(TextureFormatFeature::Filterable, query(CapabilityLevel::S2))]
    } else {
        &[]
    };
    let features = TextureFormatFeatures::new(query(CapabilityLevel::S2), list).unwrap();
    BoundTextureView::new(view, spec.sample_count, features)
}

fn sampler_record(edit: impl FnOnce(&mut SamplerDescriptor<'_>)) -> ResolvedSampler {
    let mut desc = SamplerDescriptor::default();
    edit(&mut desc);
    check_sampler_descriptor(&desc, &Fixture, |_| CapabilityLevel::S1).unwrap()
}

fn nearest() -> ResolvedSampler {
    sampler_record(|_| {})
}

/// 記録の値を返し、呼ばれた口を順に残す。view は識別子ごとの値が無ければ `view` を返す。
struct Facts {
    byte_len: Result<u64, ContractError>,
    view: Result<BoundTextureView, ContractError>,
    views: BTreeMap<u64, BoundTextureView>,
    sampler: Result<ResolvedSampler, ContractError>,
    calls: RefCell<Vec<&'static str>>,
}

impl Facts {
    fn new() -> Self {
        Self {
            byte_len: Ok(16),
            view: Ok(record(base())),
            views: BTreeMap::new(),
            sampler: Ok(nearest()),
            calls: RefCell::new(Vec::new()),
        }
    }
}

impl BindGroupFacts for Facts {
    fn buffer_byte_len(&self, _: &BufferHandle) -> Result<u64, ContractError> {
        self.calls.borrow_mut().push("buffer");
        self.byte_len.clone()
    }

    fn texture_view(&self, view: &TextureView<'_>) -> Result<BoundTextureView, ContractError> {
        self.calls.borrow_mut().push("view");
        match self.views.get(&view.__backend_id()) {
            Some(record) => Ok(*record),
            None => self.view.clone(),
        }
    }

    fn sampler(&self, _: &SamplerHandle) -> Result<ResolvedSampler, ContractError> {
        self.calls.borrow_mut().push("sampler");
        self.sampler.clone()
    }
}

/// 項目に渡すハンドル一式。
struct Handles {
    buffer: BufferHandle,
    sampler: SamplerHandle,
    texture: TextureHandle,
}

impl Handles {
    fn new() -> Self {
        let desc = TextureDescriptor::new(
            TextureDimension::D2,
            extent(1),
            TextureFormat::Rgba8Unorm,
            TextureUsage::TEXTURE_BINDING,
        );
        Self {
            buffer: BufferHandle::__backend_new(0, 1, 7, 16, BufferUsage::STORAGE),
            sampler: SamplerHandle::__backend_new(0, 2, 7),
            texture: TextureHandle::__backend_new(0, 3, 7, &desc),
        }
    }

    fn view(&self, id: u64) -> TextureView<'_> {
        TextureView::__backend_new(&self.texture, 0, id, 7)
    }
}

fn buffer(handle: &BufferHandle) -> BindingResource<'_> {
    BindingResource::Buffer(BufferBinding::new(handle, 0, None))
}

fn declare(binding: u32, ty: BindingType) -> BindingDeclaration {
    BindingDeclaration::new(binding, ShaderStageSet::COMPUTE, ty)
}

fn layout(declarations: &[BindingDeclaration]) -> BindGroupLayout {
    BindGroupLayout::__backend_new(7, &BindGroupLayoutDescriptor::new(declarations))
}

/// 番号 0 の宣言 1 つと項目 1 つを、上限を渡さずに照らす。
fn check_one(ty: BindingType, resource: BindingResource<'_>, facts: &Facts) -> Checked {
    let entries = [BindGroupEntry::new(0, resource)];
    validate_bind_group_resources(&layout(&[declare(0, ty)]), &entries, facts, None)
}

#[track_caller]
fn assert_refused(result: Checked, expected: &str) {
    assert_eq!(
        result,
        Err(ContractError::InvalidArgument(expected.to_string()))
    );
}

fn resolved(binding: u32, offset: u64, size: u64) -> ResolvedBufferBinding {
    ResolvedBufferBinding {
        binding,
        offset,
        size: NonZeroU64::new(size).unwrap(),
    }
}

#[test]
fn a_group_of_all_kinds_returns_the_buffer_ranges_in_entry_order() {
    let h = Handles::new();
    let (sampled_view, storage_view) = (h.view(10), h.view(11));
    let mut facts = Facts::new();
    facts.views.insert(
        10,
        record(ViewSpec {
            usage: TextureUsage::TEXTURE_BINDING,
            ..base()
        }),
    );
    facts.views.insert(
        11,
        record(ViewSpec {
            usage: TextureUsage::STORAGE_BINDING,
            ..base()
        }),
    );
    let layout = layout(&[
        declare(0, filtering()),
        declare(1, STORAGE),
        declare(3, sampled()),
        declare(5, storage_texture()),
        declare(7, UNIFORM),
    ]);
    let entries = [
        BindGroupEntry::new(5, BindingResource::TextureView(&storage_view)),
        BindGroupEntry::new(
            7,
            BindingResource::Buffer(BufferBinding::new(&h.buffer, 8, None)),
        ),
        BindGroupEntry::new(0, BindingResource::Sampler(&h.sampler)),
        BindGroupEntry::new(3, BindingResource::TextureView(&sampled_view)),
        BindGroupEntry::new(1, buffer(&h.buffer)),
    ];
    let result = validate_bind_group_resources(&layout, &entries, &facts, Some(&LIMITS));
    assert_eq!(result, Ok(vec![resolved(7, 8, 8), resolved(1, 0, 16)]));
}

#[test]
fn a_resource_of_another_kind_is_refused_without_reading_records() {
    let h = Handles::new();
    let view = h.view(10);
    let resources = [
        buffer(&h.buffer),
        BindingResource::Sampler(&h.sampler),
        BindingResource::TextureView(&view),
    ];
    // 宣言の種類と、受ける資源の `resources` の中の位置。
    let declared = [
        (STORAGE, Some(0)),
        (filtering(), Some(1)),
        (sampled(), Some(2)),
        (storage_texture(), Some(2)),
        (BindingType::acceleration_structure(false), None),
        (BindingType::external_texture(), None),
    ];
    for (ty, accepted) in declared {
        for (index, resource) in resources.iter().enumerate() {
            if accepted == Some(index) {
                continue;
            }
            let facts = Facts::new();
            assert_refused(
                check_one(ty.clone(), resource.clone(), &facts),
                "binding 0 has a resource that does not match the declaration",
            );
            assert!(facts.calls.borrow().is_empty(), "{ty:?} {index}");
        }
    }
}

#[test]
fn an_array_declaration_takes_no_single_resource() {
    let h = Handles::new();
    let view = h.view(10);
    for count in [1, 2] {
        let count = NonZeroU32::new(count).unwrap();
        for (ty, resource) in [
            (STORAGE, buffer(&h.buffer)),
            (filtering(), BindingResource::Sampler(&h.sampler)),
            (sampled(), BindingResource::TextureView(&view)),
            (storage_texture(), BindingResource::TextureView(&view)),
        ] {
            let array = BindingDeclaration::array(0, ShaderStageSet::COMPUTE, ty, count);
            let entries = [BindGroupEntry::new(0, resource)];
            let facts = Facts::new();
            assert_refused(
                validate_bind_group_resources(&layout(&[array]), &entries, &facts, None),
                "binding 0 is declared as an array and cannot take a single resource",
            );
        }
    }
}

#[test]
fn binding_numbers_must_match_one_to_one_for_every_kind() {
    let h = Handles::new();
    let view = h.view(10);
    for (ty, resource) in [
        (STORAGE, buffer(&h.buffer)),
        (filtering(), BindingResource::Sampler(&h.sampler)),
        (sampled(), BindingResource::TextureView(&view)),
    ] {
        let check = |declared: &[u32], given: &[u32]| {
            let declared: Vec<_> = declared.iter().map(|&n| declare(n, ty.clone())).collect();
            let given: Vec<_> = given
                .iter()
                .map(|&n| BindGroupEntry::new(n, resource.clone()))
                .collect();
            validate_bind_group_resources(&layout(&declared), &given, &Facts::new(), None)
        };
        assert!(check(&[2, 7], &[7, 2]).is_ok(), "{ty:?}");
        assert_refused(check(&[2, 7], &[2]), "binding 7 has no entry");
        assert_refused(
            check(&[2], &[2, 7]),
            "binding 7 is not declared in the layout",
        );
        assert_refused(
            check(&[2, 7], &[2, 7, 2]),
            "binding 2 is given more than once",
        );
        assert_refused(
            check(&[2, 2], &[2]),
            "binding 2 is declared more than once in the layout",
        );
    }
}

#[test]
fn a_sampled_texture_is_judged_by_the_record() {
    let h = Handles::new();
    let view = h.view(10);
    let check = |spec| {
        let mut facts = Facts::new();
        facts.view = Ok(record(spec));
        check_one(sampled(), BindingResource::TextureView(&view), &facts)
    };
    assert_eq!(check(base()), Ok(Vec::new()));
    let kind = "binding 0: texture view format does not match the sample type";
    assert_refused(
        check(ViewSpec {
            format: TextureFormat::Rgba8Uint,
            ..base()
        }),
        kind,
    );
    assert_refused(
        check(ViewSpec {
            filterable: false,
            ..base()
        }),
        kind,
    );
    assert_refused(
        check(ViewSpec {
            dimension: TextureViewDimension::D2Array,
            ..base()
        }),
        "binding 0: texture view dimension does not match the binding",
    );
    assert_refused(
        check(ViewSpec {
            sample_count: 4,
            ..base()
        }),
        "binding 0: texture view sample count does not match the binding",
    );
    assert_refused(
        check(ViewSpec {
            usage: TextureUsage::STORAGE_BINDING,
            ..base()
        }),
        "binding 0: texture view requires texture binding usage",
    );
}

#[test]
fn a_storage_texture_is_judged_by_the_record() {
    let h = Handles::new();
    let view = h.view(10);
    let check = |spec| {
        let mut facts = Facts::new();
        facts.view = Ok(record(spec));
        check_one(
            storage_texture(),
            BindingResource::TextureView(&view),
            &facts,
        )
    };
    assert_eq!(check(base()), Ok(Vec::new()));
    assert_refused(
        check(ViewSpec {
            format: TextureFormat::Rgba8Uint,
            ..base()
        }),
        "binding 0: storage texture view format does not match the binding",
    );
    assert_refused(
        check(ViewSpec {
            dimension: TextureViewDimension::D2Array,
            ..base()
        }),
        "binding 0: texture view dimension does not match the binding",
    );
    assert_refused(
        check(ViewSpec { mips: 2, ..base() }),
        "binding 0: storage texture view must have exactly one mip level",
    );
    assert_refused(
        check(ViewSpec {
            usage: TextureUsage::TEXTURE_BINDING,
            ..base()
        }),
        "binding 0: storage texture view requires storage binding usage",
    );
}

#[test]
fn a_sampler_is_judged_by_the_record() {
    let h = Handles::new();
    let linear = sampler_record(|d| d.mag_filter = FilterMode::Linear);
    let comparison = sampler_record(|d| d.compare = Some(CompareFunction::Less));
    // 宣言の種類ごとに、nearest・linear・比較の記録が通るか。
    for (ty, expected) in [
        (SamplerBindingType::Filtering, [true, true, false]),
        (SamplerBindingType::NonFiltering, [true, false, false]),
        (SamplerBindingType::Comparison, [false, false, true]),
    ] {
        for (record, passes) in [nearest(), linear, comparison].into_iter().zip(expected) {
            let mut facts = Facts::new();
            facts.sampler = Ok(record);
            let resource = BindingResource::Sampler(&h.sampler);
            let result = check_one(BindingType::sampler(ty), resource, &facts);
            match result {
                Ok(ranges) => assert!(passes && ranges.is_empty(), "{ty:?}"),
                Err(ContractError::InvalidArgument(message)) => {
                    assert!(!passes && message.starts_with("binding 0: "), "{message}");
                }
                Err(other) => panic!("{other:?}"),
            }
        }
    }
}

#[test]
fn the_values_of_the_handles_are_not_used() {
    let claimed = BufferHandle::__backend_new(0, 1, 7, 1 << 40, BufferUsage::STORAGE);
    let small = BufferHandle::__backend_new(0, 1, 7, 4, BufferUsage::STORAGE);
    for (handle, byte_len) in [(&claimed, 8), (&small, 16)] {
        let mut facts = Facts::new();
        facts.byte_len = Ok(byte_len);
        assert_eq!(
            check_one(STORAGE, buffer(handle), &facts),
            Ok(vec![resolved(0, 0, byte_len)])
        );
    }

    // 元のテクスチャの記述子は、記録と形式・用途・サンプル数が違う。
    let mut desc = TextureDescriptor::new(
        TextureDimension::D2,
        extent(1),
        TextureFormat::Rgba8Uint,
        TextureUsage::empty(),
    );
    desc.sample_count = 4;
    let texture = TextureHandle::__backend_new(0, 3, 7, &desc);
    let view = TextureView::__backend_new(&texture, 0, 10, 7);
    let resource = BindingResource::TextureView(&view);
    assert_eq!(
        check_one(sampled(), resource, &Facts::new()),
        Ok(Vec::new())
    );

    let h = Handles::new();
    let view = h.view(10);
    let mut facts = Facts::new();
    facts.view = Ok(record(ViewSpec {
        format: TextureFormat::Rgba8Uint,
        ..base()
    }));
    let resource = BindingResource::TextureView(&view);
    assert!(check_one(sampled(), resource, &facts).is_err());
}

#[test]
fn errors_from_the_records_are_returned_unchanged() {
    let h = Handles::new();
    let view = h.view(10);
    for error in [
        ContractError::DeviceMismatch,
        ContractError::InvalidArgument("from the record".to_string()),
    ] {
        let mut facts = Facts::new();
        facts.byte_len = Err(error.clone());
        facts.view = Err(error.clone());
        facts.sampler = Err(error.clone());
        for (ty, resource) in [
            (STORAGE, buffer(&h.buffer)),
            (filtering(), BindingResource::Sampler(&h.sampler)),
            (sampled(), BindingResource::TextureView(&view)),
            (storage_texture(), BindingResource::TextureView(&view)),
        ] {
            assert_eq!(check_one(ty, resource, &facts), Err(error.clone()));
        }
    }
}

#[test]
fn offset_alignment_and_size_limits_are_checked_only_with_limits() {
    let h = Handles::new();
    let layout = layout(&[declare(0, STORAGE)]);
    let check = |offset, size, limits| {
        let binding = BufferBinding::new(&h.buffer, offset, NonZeroU64::new(size));
        let entries = [BindGroupEntry::new(0, BindingResource::Buffer(binding))];
        let mut facts = Facts::new();
        facts.byte_len = Ok(64);
        validate_bind_group_resources(&layout, &entries, &facts, limits)
    };
    assert_refused(
        check(6, 4, Some(&LIMITS)),
        "binding 0 has an offset 6 that is not a multiple of 4",
    );
    assert_refused(
        check(0, 20, Some(&LIMITS)),
        "binding 0 has a size 20 that exceeds the limit 16",
    );
    assert_eq!(check(6, 4, None), Ok(vec![resolved(0, 6, 4)]));
    assert_eq!(check(0, 20, None), Ok(vec![resolved(0, 0, 20)]));
    for limits in [Some(&LIMITS), None] {
        assert_refused(
            check(60, 8, limits),
            "binding 0 needs 8 bytes from 60, but the buffer length is 64",
        );
    }
}

#[test]
fn the_records_can_be_passed_as_a_trait_object() {
    let h = Handles::new();
    let facts = Facts::new();
    let facts: &dyn BindGroupFacts = &facts;
    let entries = [BindGroupEntry::new(0, buffer(&h.buffer))];
    let layout = layout(&[declare(0, STORAGE)]);
    let result = validate_bind_group_resources(&layout, &entries, facts, None);
    assert_eq!(result, Ok(vec![resolved(0, 0, 16)]));
}

/// 大きさの下限は、`limits` の有無と動的なオフセットの有無によらず照らす。
#[test]
fn a_buffer_below_the_declared_minimum_is_refused() {
    let h = Handles::new();
    let facts = Facts::new();
    for dynamic in [false, true] {
        for limits in [None, Some(&LIMITS)] {
            // 長さ 16 の記録で、開始位置 8 から末尾までは 8 バイト。
            let check = |min| {
                let ty = BindingType::buffer_with_min_binding_size(
                    BufferBindingType::Uniform,
                    dynamic,
                    NonZeroU64::new(min).unwrap(),
                );
                let resource = BindingResource::Buffer(BufferBinding::new(&h.buffer, 8, None));
                let entries = [BindGroupEntry::new(0, resource)];
                validate_bind_group_resources(&layout(&[declare(0, ty)]), &entries, &facts, limits)
            };
            assert_eq!(check(7), Ok(vec![resolved(0, 8, 8)]));
            assert_eq!(check(8), Ok(vec![resolved(0, 8, 8)]));
            assert_refused(
                check(9),
                "binding 0 has a size 8 that is smaller than the minimum 9",
            );
        }
    }
}
