//! 束縛の配列の宣言と、束縛の組の配置の旗を、外の crate から公開のパスだけで確かめる統合テスト
//! （TASK-1147 のポインタ）。

use core::num::NonZeroU32;

use fandhe_silicon_core::binding::{
    BindGroupLayout, BindGroupLayoutDescriptor, BindGroupLayoutFlags, BindingDeclaration,
    BindingType, BufferBindingType, PipelineLayout, PipelineLayoutDescriptor, SamplerBindingType,
    ShaderStageSet, StageBindings, StageUse, TextureSampleType, validate_stage_visibility,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::texture::{StorageTextureAccess, TextureViewDimension};
use fandhe_silicon_core::texture_format::TextureFormat;

fn n(v: u32) -> NonZeroU32 {
    NonZeroU32::new(v).expect("non-zero")
}

fn uniform() -> BindingType {
    BindingType::buffer(BufferBindingType::Uniform)
}

fn every_binding_type() -> [BindingType; 8] {
    [
        uniform(),
        BindingType::buffer(BufferBindingType::Storage { read_only: true }),
        BindingType::buffer(BufferBindingType::Storage { read_only: false }),
        BindingType::sampler(SamplerBindingType::Filtering),
        BindingType::texture(
            TextureSampleType::Float { filterable: true },
            TextureViewDimension::D2,
            false,
        ),
        BindingType::storage_texture(
            StorageTextureAccess::ReadWrite,
            TextureFormat::Rgba8Unorm,
            TextureViewDimension::D2,
        ),
        BindingType::acceleration_structure(false),
        BindingType::external_texture(),
    ]
}

fn layout(entries: &[BindingDeclaration], flags: BindGroupLayoutFlags) -> BindGroupLayout {
    BindGroupLayout::__backend_new(
        0,
        &BindGroupLayoutDescriptor::new(entries).with_flags(flags),
    )
}

fn pipeline(group: &BindGroupLayout) -> PipelineLayout {
    PipelineLayout::__backend_new(0, &PipelineLayoutDescriptor::new(&[Some(group)], 0))
}

// COVF-45, COVF-46, COVF-47, COVF-51
#[test]
fn array_keeps_fields_for_every_binding_type() {
    for ty in every_binding_type() {
        for count in [1, 4, u32::MAX] {
            let d = BindingDeclaration::array(3, ShaderStageSet::COMPUTE, ty.clone(), n(count));
            assert_eq!(d.binding, 3);
            assert_eq!(d.visibility, ShaderStageSet::COMPUTE);
            assert_eq!(d.ty, ty);
            assert_eq!(d.count, Some(n(count)));
        }
    }
}

#[test]
fn zero_count_is_not_representable() {
    assert_eq!(NonZeroU32::new(0), None);
}

#[test]
fn count_distinguishes_declarations() {
    let single = BindingDeclaration::new(0, ShaderStageSet::COMPUTE, uniform());
    assert_eq!(single.count, None);

    let one = BindingDeclaration::array(0, ShaderStageSet::COMPUTE, uniform(), n(1));
    let four = BindingDeclaration::array(0, ShaderStageSet::COMPUTE, uniform(), n(4));
    assert_ne!(one, single);
    assert_ne!(one, four);
    assert_eq!(four.clone(), four);

    let mut d = single.clone();
    d.count = Some(n(4));
    assert_eq!(d, four);
    d.count = None;
    assert_eq!(d, single);
}

// COVF-48, COVF-49
#[test]
fn flags_are_a_set() {
    let none = BindGroupLayoutFlags::NONE;
    let non_uniform = BindGroupLayoutFlags::NON_UNIFORM_INDEXING;
    assert!(none.is_empty());
    assert!(!non_uniform.is_empty());

    assert!(none.contains(none));
    assert!(non_uniform.contains(none));
    assert!(non_uniform.contains(non_uniform));
    assert!(!none.contains(non_uniform));

    assert_eq!(none | none, none);
    assert_eq!(none | non_uniform, non_uniform);
    assert_eq!(non_uniform | non_uniform, non_uniform);

    let mut f = none;
    f |= non_uniform;
    assert_eq!(f, non_uniform);
    f |= none;
    assert_eq!(f, non_uniform);
}

#[test]
fn descriptor_flags_default_to_none_and_with_flags_keeps_entries() {
    let entries = [BindingDeclaration::array(
        0,
        ShaderStageSet::COMPUTE,
        uniform(),
        n(4),
    )];
    let d = BindGroupLayoutDescriptor::new(&entries);
    assert_eq!(d.flags, BindGroupLayoutFlags::NONE);

    let d = d.with_flags(BindGroupLayoutFlags::NON_UNIFORM_INDEXING);
    assert_eq!(d.flags, BindGroupLayoutFlags::NON_UNIFORM_INDEXING);
    assert_eq!(d.entries, &entries);

    let d = d.with_flags(BindGroupLayoutFlags::NONE);
    assert_eq!(d.flags, BindGroupLayoutFlags::NONE);
    assert_eq!(d.entries, &entries);
}

#[test]
fn layout_copies_declarations_and_flags() {
    let flags = BindGroupLayoutFlags::NON_UNIFORM_INDEXING;
    let entries = vec![
        BindingDeclaration::new(0, ShaderStageSet::COMPUTE, uniform()),
        BindingDeclaration::array(1, ShaderStageSet::COMPUTE, uniform(), n(4)),
    ];
    let expected = entries.clone();
    let l = layout(&entries, flags);
    drop(entries);
    assert_eq!(l.entries(), expected.as_slice());
    assert_eq!(l.flags(), flags);

    assert_eq!(l, layout(&expected, flags));
    assert_ne!(l, layout(&expected, BindGroupLayoutFlags::NONE));

    let mut other = expected.clone();
    other[1].count = Some(n(5));
    assert_ne!(l, layout(&other, flags));
}

#[test]
fn pipeline_layout_keeps_flags_and_counts() {
    let entries = [
        BindingDeclaration::new(0, ShaderStageSet::COMPUTE, uniform()),
        BindingDeclaration::array(1, ShaderStageSet::COMPUTE, uniform(), n(4)),
    ];
    let p = {
        let l = layout(&entries, BindGroupLayoutFlags::NON_UNIFORM_INDEXING);
        pipeline(&l)
    };
    let group = p.bind_group_layouts()[0].as_ref().expect("group 0");
    assert_eq!(group.flags(), BindGroupLayoutFlags::NON_UNIFORM_INDEXING);
    assert_eq!(group.entries()[0].count, None);
    assert_eq!(group.entries()[1].count, Some(n(4)));
}

#[test]
fn stage_visibility_result_is_same_for_arrays() {
    let single = [BindingDeclaration::new(
        0,
        ShaderStageSet::COMPUTE,
        uniform(),
    )];
    let array = [BindingDeclaration::array(
        0,
        ShaderStageSet::COMPUTE,
        uniform(),
        n(4),
    )];
    let single = pipeline(&layout(&single, BindGroupLayoutFlags::NONE));
    let array = pipeline(&layout(&array, BindGroupLayoutFlags::NON_UNIFORM_INDEXING));

    for (stage, passes) in [
        (ShaderStageSet::COMPUTE, true),
        (ShaderStageSet::VERTEX, false),
    ] {
        let uses = [StageUse {
            stage,
            bindings: StageBindings::Extracted(&[(0, 0)]),
        }];
        let result = validate_stage_visibility(&array, &uses);
        assert_eq!(result, validate_stage_visibility(&single, &uses));
        if passes {
            assert_eq!(result, Ok(()));
        } else {
            assert!(matches!(result, Err(ContractError::InvalidArgument(_))));
        }
    }
}
