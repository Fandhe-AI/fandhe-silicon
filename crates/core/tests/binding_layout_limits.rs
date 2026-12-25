//! 配置の宣言の数と番号の照らしを、外の crate から公開のパスだけで確かめる統合テスト（TASK-2002）。

use core::num::NonZeroU32;

use fandhe_silicon_core::binding::{
    BindGroupLayout, BindGroupLayoutDescriptor, BindingDeclaration, BindingLayoutLimits,
    BindingType, BufferBindingType, PipelineLayoutDescriptor, SamplerBindingType, ShaderStageSet,
    TextureSampleType, validate_bind_group_layout_limits, validate_pipeline_layout_limits,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::texture::TextureViewDimension;

type Checked = Result<(), ContractError>;

const COMPUTE: ShaderStageSet = ShaderStageSet::COMPUTE;
const VERTEX: ShaderStageSet = ShaderStageSet::VERTEX;
const FRAGMENT: ShaderStageSet = ShaderStageSet::FRAGMENT;

const PLAIN: BindingType = BindingType::buffer(BufferBindingType::Uniform);
const UNIFORM: BindingType = BindingType::buffer_with_dynamic_offset(BufferBindingType::Uniform);
const STORAGE: BindingType =
    BindingType::buffer_with_dynamic_offset(BufferBindingType::Storage { read_only: false });
const READ_ONLY: BindingType =
    BindingType::buffer_with_dynamic_offset(BufferBindingType::Storage { read_only: true });
const SAMPLER: BindingType = BindingType::sampler(SamplerBindingType::Filtering);
const TEXTURE: BindingType =
    BindingType::texture(TextureSampleType::Depth, TextureViewDimension::D2, false);

/// 欄ごとに値の違う上限。取り違えると、どれかの試験が落ちる。
const LIMITS: BindingLayoutLimits = BindingLayoutLimits {
    max_bind_groups: 3,
    max_bindings_per_bind_group: 6,
    max_dynamic_uniform_buffers_per_pipeline_layout: 2,
    max_dynamic_storage_buffers_per_pipeline_layout: 4,
    max_binding_array_elements_per_shader_stage: 10,
    max_binding_array_sampler_elements_per_shader_stage: 7,
};

fn array(visibility: ShaderStageSet, ty: BindingType, count: u32) -> BindingDeclaration {
    BindingDeclaration::array(0, visibility, ty, NonZeroU32::new(count).unwrap())
}

/// 番号 0 から並べた宣言。
fn declare(types: &[BindingType]) -> Vec<BindingDeclaration> {
    let numbered = types.iter().zip(0..);
    numbered
        .map(|(ty, binding)| BindingDeclaration::new(binding, COMPUTE, ty.clone()))
        .collect()
}

fn check(entries: &[BindingDeclaration]) -> Checked {
    validate_bind_group_layout_limits(&BindGroupLayoutDescriptor::new(entries), &LIMITS)
}

/// `None` は空きのグループ。
fn check_groups(
    groups: &[Option<Vec<BindingDeclaration>>],
    limits: &BindingLayoutLimits,
) -> Checked {
    let make = |entries: &Vec<_>| {
        BindGroupLayout::__backend_new(7, &BindGroupLayoutDescriptor::new(entries))
    };
    let layouts: Vec<_> = groups.iter().map(|g| g.as_ref().map(make)).collect();
    let refs: Vec<_> = layouts.iter().map(Option::as_ref).collect();
    validate_pipeline_layout_limits(&PipelineLayoutDescriptor::new(&refs, 0), limits)
}

/// 拒否の種類と文を照らす。
#[track_caller]
fn assert_refused(result: Checked, expected: &str) {
    assert_eq!(
        result,
        Err(ContractError::InvalidArgument(expected.to_string()))
    );
}

// BIND-84
#[test]
fn only_the_dynamic_constructor_sets_the_flag() {
    let flag = |ty: &BindingType| match ty {
        BindingType::Buffer {
            has_dynamic_offset, ..
        } => *has_dynamic_offset,
        _ => panic!("not a buffer"),
    };
    assert!(!flag(&PLAIN));
    assert!(flag(&UNIFORM) && flag(&STORAGE) && flag(&READ_ONLY));
    assert_ne!(PLAIN, UNIFORM);
}

// BIND-117
#[test]
fn the_number_of_bindings_in_a_group_is_limited() {
    assert_eq!(check(&declare(&vec![PLAIN; 6])), Ok(()));
    // 7 個目の番号も小さくして、番号ではなく数で断ることを見る。
    let mut entries = declare(&vec![PLAIN; 7]);
    entries[6].binding = 0;
    assert_refused(
        check(&entries),
        "7 bindings in a bind group exceed the limit 6",
    );
    assert_refused(
        check_groups(&[None, Some(entries)], &LIMITS),
        "7 bindings in a bind group exceed the limit 6",
    );
}

// BIND-117
#[test]
fn a_binding_number_must_be_below_the_limit() {
    let at = |binding| vec![BindingDeclaration::new(binding, COMPUTE, PLAIN)];
    assert_eq!(check(&at(5)), Ok(()));
    for binding in [6, u32::MAX] {
        let expected = format!("binding {binding} is not below the limit 6");
        assert_refused(check(&at(binding)), &expected);
        assert_refused(check_groups(&[Some(at(binding))], &LIMITS), &expected);
    }
}

// BIND-117
#[test]
fn the_number_of_groups_counts_the_gaps() {
    let group = || Some(declare(&[PLAIN]));
    assert_eq!(check_groups(&[], &LIMITS), Ok(()));
    assert_eq!(check_groups(&[None, None, group()], &LIMITS), Ok(()));
    for groups in [
        [None, None, None, group()],
        [group(), None, None, None],
        [group(), group(), group(), group()],
    ] {
        assert_refused(
            check_groups(&groups, &LIMITS),
            "4 bind groups exceed the limit 3",
        );
    }
}

// BIND-84, BIND-111
#[test]
fn dynamic_buffers_are_counted_by_kind() {
    let full = [UNIFORM, UNIFORM, STORAGE, READ_ONLY, STORAGE, READ_ONLY];
    assert_eq!(check(&declare(&full)), Ok(()));
    assert_refused(
        check(&declare(&[UNIFORM, UNIFORM, UNIFORM])),
        "3 uniform buffers with a dynamic offset exceed the limit 2",
    );
    assert_refused(
        check(&declare(&[STORAGE, READ_ONLY, STORAGE, READ_ONLY, STORAGE])),
        "5 storage buffers with a dynamic offset exceed the limit 4",
    );
    // 動的なオフセットを持たないバッファと、バッファでない宣言は数えない。
    assert_eq!(
        check(&declare(&[
            UNIFORM, UNIFORM, PLAIN, PLAIN, SAMPLER, TEXTURE
        ])),
        Ok(())
    );
}

// BIND-111
#[test]
fn dynamic_buffers_are_summed_over_the_groups() {
    let uniform = || Some(declare(&[UNIFORM]));
    let storage = || Some(declare(&[STORAGE, READ_ONLY]));
    assert_eq!(check_groups(&[uniform(), None, uniform()], &LIMITS), Ok(()));
    assert_eq!(check_groups(&[storage(), storage()], &LIMITS), Ok(()));
    assert_refused(
        check_groups(&[uniform(), uniform(), uniform()], &LIMITS),
        "3 uniform buffers with a dynamic offset exceed the limit 2",
    );
    assert_refused(
        check_groups(&[storage(), storage(), storage()], &LIMITS),
        "6 storage buffers with a dynamic offset exceed the limit 4",
    );
}

// BIND-84
#[test]
fn an_array_cannot_have_a_dynamic_offset() {
    assert_eq!(check(&[array(COMPUTE, PLAIN, 1)]), Ok(()));
    for ty in [UNIFORM, STORAGE, READ_ONLY] {
        let entries = vec![array(COMPUTE, ty, 1)];
        let expected = "binding 0 is an array and cannot have a dynamic offset";
        assert_refused(check(&entries), expected);
        assert_refused(check_groups(&[Some(entries)], &LIMITS), expected);
    }
}

// BIND-126
#[test]
fn array_elements_are_summed_for_each_stage() {
    // 和はちょうど 10。サンプラーの配列は別に数え、配列でない宣言は数えない。
    let full = [
        array(COMPUTE, PLAIN, 4),
        array(COMPUTE, TEXTURE, 6),
        array(COMPUTE, SAMPLER, 7),
        BindingDeclaration::new(1, COMPUTE, SAMPLER),
        BindingDeclaration::new(2, COMPUTE, TEXTURE),
    ];
    assert_eq!(check(&full), Ok(()));
    assert_refused(
        check(&[array(COMPUTE, PLAIN, 4), array(COMPUTE, TEXTURE, 7)]),
        "11 binding array elements in COMPUTE exceed the limit 10",
    );
    assert_refused(
        check(&[array(COMPUTE, SAMPLER, 8)]),
        "8 binding array samplers in COMPUTE exceed the limit 7",
    );
    // 段が違えば足さない。両方の段から見える配列は、両方に足す。
    let split = |visibility| [array(VERTEX, PLAIN, 6), array(visibility, PLAIN, 6)];
    assert_eq!(check(&split(FRAGMENT)), Ok(()));
    assert_eq!(check(&split(ShaderStageSet::NONE)), Ok(()));
    assert_refused(
        check(&split(ShaderStageSet::VERTEX_FRAGMENT)),
        "12 binding array elements in VERTEX exceed the limit 10",
    );
}

// BIND-126
#[test]
fn every_stage_has_its_own_sum() {
    for stage in [
        VERTEX,
        FRAGMENT,
        COMPUTE,
        ShaderStageSet::TASK,
        ShaderStageSet::MESH,
        ShaderStageSet::RAY_GENERATION,
        ShaderStageSet::ANY_HIT,
        ShaderStageSet::CLOSEST_HIT,
        ShaderStageSet::MISS,
    ] {
        assert_eq!(check(&[array(stage, PLAIN, 10)]), Ok(()));
        assert!(check(&[array(stage, PLAIN, 11)]).is_err(), "{stage:?}");
    }
}

// BIND-126
#[test]
fn array_elements_are_summed_over_the_groups_without_wrapping() {
    let group = |ty: BindingType, count| Some(vec![array(COMPUTE, ty, count)]);
    assert_eq!(
        check_groups(&[group(PLAIN, 5), None, group(PLAIN, 5)], &LIMITS),
        Ok(())
    );
    assert_refused(
        check_groups(&[group(PLAIN, 5), group(PLAIN, 6)], &LIMITS),
        "11 binding array elements in COMPUTE exceed the limit 10",
    );
    assert_refused(
        check_groups(&[group(SAMPLER, 4), group(SAMPLER, 4)], &LIMITS),
        "8 binding array samplers in COMPUTE exceed the limit 7",
    );
    // 32 ビットでは 0 に戻る和。
    let limits = BindingLayoutLimits {
        max_binding_array_elements_per_shader_stage: u64::from(u32::MAX),
        ..LIMITS
    };
    assert_eq!(check_groups(&[group(PLAIN, u32::MAX)], &limits), Ok(()));
    assert_refused(
        check_groups(&[group(PLAIN, u32::MAX), group(PLAIN, 1)], &limits),
        "4294967296 binding array elements in COMPUTE exceed the limit 4294967295",
    );
}
