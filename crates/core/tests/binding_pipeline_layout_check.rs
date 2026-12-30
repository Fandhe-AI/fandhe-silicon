//! 配置の番号の重なり・immediate の大きさ・互換の照らしを、外の crate から公開のパスだけで確かめる統合テスト（TASK-2003）。

use core::num::NonZeroU32;

use fandhe_silicon_core::binding::{
    BindGroupLayout, BindGroupLayoutDescriptor, BindGroupLayoutFlags, BindingDeclaration,
    BindingType, BufferBindingType, PipelineLayout, PipelineLayoutDescriptor, ShaderStageSet,
    validate_bind_group_compatibility, validate_bind_group_layout_bindings,
    validate_immediate_size,
};
use fandhe_silicon_core::error::ContractError;

const DEVICE: u64 = 7;

fn declare(binding: u32) -> BindingDeclaration {
    let ty = BindingType::buffer(BufferBindingType::Uniform);
    BindingDeclaration::new(binding, ShaderStageSet::COMPUTE, ty)
}

fn group(entries: &[BindingDeclaration]) -> BindGroupLayout {
    BindGroupLayout::__backend_new(DEVICE, &BindGroupLayoutDescriptor::new(entries))
}

fn pipeline(groups: &[Option<&BindGroupLayout>], immediate_size: u32) -> PipelineLayout {
    let desc = PipelineLayoutDescriptor::new(groups, immediate_size);
    PipelineLayout::__backend_new(DEVICE, &desc)
}

/// `InvalidArgument` であることを照らし、文言を返す。
#[track_caller]
fn assert_refused(result: Result<(), ContractError>) -> String {
    match result {
        Err(ContractError::InvalidArgument(message)) => message,
        other => panic!("expected InvalidArgument, got {other:?}"),
    }
}

#[test]
fn distinct_binding_numbers_are_accepted() {
    for numbers in [&[][..], &[0, 5, 900], &[3, 1, 2], &[u32::MAX, 0]] {
        let entries: Vec<_> = numbers.iter().copied().map(declare).collect();
        let result = validate_bind_group_layout_bindings(&entries);
        assert_eq!(result, Ok(()), "{numbers:?}");
    }
}

#[test]
fn a_repeated_binding_number_is_refused() {
    let mut other_visibility = declare(0);
    other_visibility.visibility = ShaderStageSet::VERTEX;
    let mut other_type = declare(0);
    other_type.ty = BindingType::buffer(BufferBindingType::Storage { read_only: true });
    let mut array = declare(0);
    array.count = NonZeroU32::new(4);

    for entries in [
        vec![declare(0), declare(0)],
        vec![declare(0), declare(1), declare(0)],
        vec![declare(0), other_visibility],
        vec![declare(0), other_type],
        vec![declare(0), array],
    ] {
        assert_refused(validate_bind_group_layout_bindings(&entries));
    }
}

#[test]
fn the_same_number_in_different_groups_is_accepted() {
    let first = group(&[declare(0)]);
    let second = group(&[declare(0)]);
    let layout = pipeline(&[Some(&first), Some(&second)], 0);
    for bind_group_layout in layout.bind_group_layouts().iter().flatten() {
        let result = validate_bind_group_layout_bindings(bind_group_layout.entries());
        assert_eq!(result, Ok(()));
    }
}

#[test]
fn immediate_sizes_up_to_the_limit_are_accepted() {
    for (size, max) in [
        (0, 64),
        (4, 64),
        (60, 64),
        (64, 64),
        (u32::MAX - 3, u64::MAX),
    ] {
        assert_eq!(validate_immediate_size(size, max), Ok(()), "{size} {max}");
    }
}

#[test]
fn an_immediate_size_over_the_limit_is_refused() {
    for (size, max) in [(68, 64), (128, 64)] {
        assert_refused(validate_immediate_size(size, max));
    }
}

#[test]
fn an_immediate_size_that_is_not_a_multiple_of_four_is_refused() {
    for size in [1, 2, 3, 62, 63] {
        assert_refused(validate_immediate_size(size, 64));
    }
}

#[test]
fn a_zero_limit_accepts_only_zero() {
    assert_eq!(validate_immediate_size(0, 0), Ok(()));
    assert_refused(validate_immediate_size(4, 0));
}

#[test]
fn equal_layouts_are_compatible() {
    let expected_first = group(&[declare(0), declare(1)]);
    let expected_second = group(&[declare(2)]);
    let layout = pipeline(&[Some(&expected_first), Some(&expected_second)], 0);
    // 中身が同じ別の値。
    let first = group(&[declare(0), declare(1)]);
    let second = group(&[declare(2)]);
    let bound = [Some(&first), Some(&second)];
    assert_eq!(validate_bind_group_compatibility(&layout, &bound), Ok(()));
}

#[test]
fn unused_groups_and_extra_bound_groups_are_ignored() {
    let used = group(&[declare(0)]);
    let other = group(&[declare(9)]);
    let layout = pipeline(&[None, Some(&used)], 0);
    let cases: [&[Option<&BindGroupLayout>]; 3] = [
        &[None, Some(&used)],
        &[Some(&other), Some(&used)],
        &[None, Some(&used), Some(&other)],
    ];
    for bound in cases {
        assert_eq!(validate_bind_group_compatibility(&layout, bound), Ok(()));
    }

    let empty = pipeline(&[], 0);
    assert_eq!(validate_bind_group_compatibility(&empty, &[]), Ok(()));
    let result = validate_bind_group_compatibility(&empty, &[Some(&other)]);
    assert_eq!(result, Ok(()));
}

#[test]
fn immediate_size_is_not_part_of_compatibility() {
    let used = group(&[declare(0)]);
    for immediate_size in [0, 16] {
        let layout = pipeline(&[Some(&used)], immediate_size);
        let result = validate_bind_group_compatibility(&layout, &[Some(&used)]);
        assert_eq!(result, Ok(()), "{immediate_size}");
    }
}

#[test]
fn a_missing_bind_group_is_refused() {
    let used = group(&[declare(0)]);
    let layout = pipeline(&[Some(&used), Some(&used)], 0);
    let cases: [&[Option<&BindGroupLayout>]; 3] = [&[], &[Some(&used)], &[Some(&used), None]];
    for bound in cases {
        assert_refused(validate_bind_group_compatibility(&layout, bound));
    }
}

#[test]
fn a_difference_in_one_declaration_field_is_refused() {
    let base = [declare(0), declare(1)];
    let expected = group(&base);
    let layout = pipeline(&[Some(&expected)], 0);

    let changed = |change: fn(&mut BindingDeclaration)| {
        let mut entries = base.to_vec();
        change(&mut entries[1]);
        entries
    };
    let cases = [
        ("binding", changed(|d| d.binding = 2)),
        (
            "visibility",
            changed(|d| d.visibility = ShaderStageSet::VERTEX),
        ),
        (
            "ty",
            changed(|d| {
                d.ty = BindingType::buffer(BufferBindingType::Storage { read_only: true });
            }),
        ),
        ("count", changed(|d| d.count = NonZeroU32::new(4))),
        ("one more", vec![declare(0), declare(1), declare(2)]),
        ("one less", vec![declare(0)]),
    ];
    for (name, entries) in cases {
        let bound = group(&entries);
        let result = validate_bind_group_compatibility(&layout, &[Some(&bound)]);
        assert!(
            matches!(result, Err(ContractError::InvalidArgument(_))),
            "{name}: {result:?}"
        );
    }
}

#[test]
fn a_difference_only_in_flags_is_refused() {
    let entries = [declare(0)];
    let expected = group(&entries);
    let layout = pipeline(&[Some(&expected)], 0);
    let desc = BindGroupLayoutDescriptor::new(&entries)
        .with_flags(BindGroupLayoutFlags::NON_UNIFORM_INDEXING);
    let bound = BindGroupLayout::__backend_new(DEVICE, &desc);
    assert_refused(validate_bind_group_compatibility(&layout, &[Some(&bound)]));
}

#[test]
fn a_difference_only_in_declaration_order_is_refused() {
    let expected = group(&[declare(0), declare(1)]);
    let layout = pipeline(&[Some(&expected)], 0);
    let bound = group(&[declare(1), declare(0)]);
    assert_refused(validate_bind_group_compatibility(&layout, &[Some(&bound)]));
}

#[test]
fn a_difference_only_in_the_device_is_refused() {
    let entries = [declare(0)];
    let expected = group(&entries);
    let layout = pipeline(&[Some(&expected)], 0);
    let desc = BindGroupLayoutDescriptor::new(&entries);
    let bound = BindGroupLayout::__backend_new(DEVICE + 1, &desc);
    assert_refused(validate_bind_group_compatibility(&layout, &[Some(&bound)]));
}

#[test]
fn every_mismatched_group_is_reported() {
    let first = group(&[declare(0)]);
    let second = group(&[declare(1)]);
    let layout = pipeline(&[Some(&first), Some(&first), Some(&second)], 0);

    let bound = [Some(&first), Some(&first), Some(&first)];
    let message = assert_refused(validate_bind_group_compatibility(&layout, &bound));
    assert!(message.contains("[2]"), "{message}");

    let bound = [None, Some(&first), Some(&first)];
    let message = assert_refused(validate_bind_group_compatibility(&layout, &bound));
    assert!(message.contains("[0, 2]"), "{message}");
}
