//! 動的なオフセットの照らしを、外の crate から公開のパスだけで確かめる統合テスト（TASK-2002）。

use core::num::{NonZeroU32, NonZeroU64};
use std::cell::RefCell;

use fandhe_silicon_core::binding::{
    BindGroupEntry, BindGroupLayout, BindGroupLayoutDescriptor, BindingDeclaration,
    BindingResource, BindingType, BufferBinding, BufferBindingLimits, BufferBindingType,
    ResolvedBufferBinding, ShaderStageSet, validate_bind_group_buffers, validate_dynamic_offsets,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};

type Checked = Result<Vec<ResolvedBufferBinding>, ContractError>;

const LIMITS: BufferBindingLimits = BufferBindingLimits {
    min_uniform_buffer_offset_alignment: 8,
    min_storage_buffer_offset_alignment: 4,
    max_uniform_buffer_binding_size: 12,
    max_storage_buffer_binding_size: 16,
};

const PLAIN: BindingType = BindingType::buffer(BufferBindingType::Uniform);
const UNIFORM: BindingType = BindingType::buffer_with_dynamic_offset(BufferBindingType::Uniform);
const STORAGE: BindingType =
    BindingType::buffer_with_dynamic_offset(BufferBindingType::Storage { read_only: false });
const READ_ONLY: BindingType =
    BindingType::buffer_with_dynamic_offset(BufferBindingType::Storage { read_only: true });

fn layout(declarations: &[(u32, BindingType)]) -> BindGroupLayout {
    let entries: Vec<_> = declarations
        .iter()
        .map(|(binding, ty)| BindingDeclaration::new(*binding, ShaderStageSet::COMPUTE, ty.clone()))
        .collect();
    BindGroupLayout::__backend_new(7, &BindGroupLayoutDescriptor::new(&entries))
}

fn range(binding: u32, offset: u64, size: u64) -> ResolvedBufferBinding {
    ResolvedBufferBinding {
        binding,
        offset,
        size: NonZeroU64::new(size).unwrap(),
    }
}

/// 番号 0 の宣言 1 つと範囲 1 つに、値を 1 つ渡す。
fn check_one(ty: &BindingType, offset: u64, size: u64, value: u32, len: u64) -> Checked {
    validate_dynamic_offsets(
        &layout(&[(0, ty.clone())]),
        &[range(0, offset, size)],
        &[value],
        |_| Ok(len),
        &LIMITS,
    )
}

/// 拒否の種類と文を照らす。
#[track_caller]
fn assert_refused(result: Checked, expected: &str) {
    assert_eq!(
        result,
        Err(ContractError::InvalidArgument(expected.to_string()))
    );
}

// BIND-109
#[test]
fn offsets_follow_the_binding_numbers_and_not_the_declaration_order() {
    let layout = layout(&[(9, STORAGE), (4, PLAIN), (2, UNIFORM), (30, READ_ONLY)]);
    // 範囲の並びも、番号の順ではない。
    let bindings = [
        range(30, 4, 4),
        range(4, 8, 4),
        range(9, 0, 4),
        range(2, 8, 4),
    ];
    let asked = RefCell::new(Vec::new());
    let moved = validate_dynamic_offsets(
        &layout,
        &bindings,
        &[16, 100, 1000],
        |binding| {
            asked.borrow_mut().push(binding);
            Ok(4096)
        },
        &LIMITS,
    );
    // 2 に 16、9 に 100、30 に 1000。動的でない 4 は変わらず、長さも聞かれない。
    let expected = vec![
        range(30, 1004, 4),
        range(4, 8, 4),
        range(9, 100, 4),
        range(2, 24, 4),
    ];
    assert_eq!(moved, Ok(expected));
    let mut asked = asked.into_inner();
    asked.sort_unstable();
    assert_eq!(asked, [2, 9, 30]);
}

// BIND-84, BIND-109
#[test]
fn the_number_of_offsets_must_match() {
    let layout = layout(&[(0, UNIFORM), (1, PLAIN), (2, STORAGE)]);
    let bindings = [range(0, 0, 4), range(1, 0, 4), range(2, 0, 4)];
    let check = |offsets: &[u32]| {
        validate_dynamic_offsets(&layout, &bindings, offsets, |_| Ok(64), &LIMITS)
    };
    assert_eq!(check(&[0, 0]), Ok(bindings.to_vec()));
    for offsets in [&[][..], &[0], &[0, 0, 0]] {
        let given = offsets.len();
        assert_refused(
            check(offsets),
            &format!("the bind group takes 2 dynamic offsets, but {given} are given"),
        );
    }
}

// BIND-109
#[test]
fn no_offsets_are_needed_without_a_dynamic_declaration() {
    let bindings = [range(0, 0, 4)];
    let check = |offsets: &[u32]| {
        validate_dynamic_offsets(
            &layout(&[(0, PLAIN)]),
            &bindings,
            offsets,
            |_| panic!("the length is not needed"),
            &LIMITS,
        )
    };
    assert_eq!(check(&[]), Ok(bindings.to_vec()));
    assert_refused(
        check(&[0]),
        "the bind group takes 0 dynamic offsets, but 1 are given",
    );
}

// BIND-109
#[test]
fn an_offset_must_be_aligned_for_its_kind() {
    assert_eq!(check_one(&UNIFORM, 0, 4, 8, 64), Ok(vec![range(0, 8, 4)]));
    assert_refused(
        check_one(&UNIFORM, 0, 4, 4, 64),
        "binding 0 has a dynamic offset 4 that is not a multiple of 8",
    );
    for ty in [STORAGE, READ_ONLY] {
        assert_eq!(check_one(&ty, 0, 4, 4, 64), Ok(vec![range(0, 4, 4)]));
        assert_refused(
            check_one(&ty, 0, 4, 2, 64),
            "binding 0 has a dynamic offset 2 that is not a multiple of 4",
        );
    }
}

// BIND-109
#[test]
fn an_unknown_alignment_only_accepts_zero() {
    let limits = BufferBindingLimits {
        min_uniform_buffer_offset_alignment: 0,
        ..LIMITS
    };
    let layout = layout(&[(0, UNIFORM)]);
    let check =
        |value| validate_dynamic_offsets(&layout, &[range(0, 0, 4)], &[value], |_| Ok(64), &limits);
    assert_eq!(check(0), Ok(vec![range(0, 0, 4)]));
    assert!(check(8).is_err());
}

// BIND-109
#[test]
fn the_moved_range_must_end_within_the_buffer() {
    // 8 + 16 + 8 = 32。
    assert_eq!(check_one(&UNIFORM, 8, 8, 16, 32), Ok(vec![range(0, 24, 8)]));
    assert_refused(
        check_one(&UNIFORM, 8, 8, 16, 31),
        "binding 0 needs 8 bytes from 8 plus the dynamic offset 16, but the buffer length is 31",
    );
    // どの和も 64 ビットで 0 の側に戻らない。
    let top = u64::MAX - 7;
    assert!(check_one(&UNIFORM, top, 1, 8, u64::MAX).is_err());
    assert!(check_one(&UNIFORM, top - 8, 9, 8, u64::MAX).is_err());
    assert_eq!(
        check_one(&UNIFORM, top - 8, 7, 8, u64::MAX),
        Ok(vec![range(0, top, 7)])
    );
}

// BIND-109
#[test]
fn a_range_to_the_end_of_the_buffer_only_accepts_zero() {
    let buffer = BufferHandle::__backend_new(0, 1, 7, 24, BufferUsage::UNIFORM);
    let layout = layout(&[(0, UNIFORM)]);
    let whole = BindGroupEntry::new(
        0,
        BindingResource::Buffer(BufferBinding::new(&buffer, 16, None)),
    );
    let bindings = validate_bind_group_buffers(&layout, &[whole], |_| Ok(24), &LIMITS).unwrap();
    let check = |value| validate_dynamic_offsets(&layout, &bindings, &[value], |_| Ok(24), &LIMITS);
    assert_eq!(check(0), Ok(vec![range(0, 16, 8)]));
    assert!(check(8).is_err());
}

// BIND-109
#[test]
fn small_values_match_an_independent_calculation() {
    for len in 0..=24_u64 {
        for offset in 0..=16_u64 {
            for size in 1..=8_u64 {
                for value in 0..=24_u32 {
                    let fits = value % 4 == 0 && offset + u64::from(value) + size <= len;
                    let moved = check_one(&STORAGE, offset, size, value, len);
                    assert_eq!(moved.is_ok(), fits, "{len} {offset} {size} {value}");
                }
            }
        }
    }
}

// BIND-84
#[test]
fn an_inconsistent_layout_or_range_list_is_refused() {
    let check = |layout: &BindGroupLayout, bindings: &[ResolvedBufferBinding], offsets: &[u32]| {
        validate_dynamic_offsets(layout, bindings, offsets, |_| Ok(64), &LIMITS)
    };
    let one = layout(&[(3, UNIFORM)]);
    assert_refused(
        check(&one, &[], &[0]),
        "binding 3 has a dynamic offset but no range",
    );
    assert_refused(
        check(&one, &[range(3, 0, 4), range(3, 8, 4)], &[0]),
        "binding 3 is given more than once",
    );
    assert_refused(
        check(
            &layout(&[(3, UNIFORM), (3, PLAIN)]),
            &[range(3, 0, 4)],
            &[0],
        ),
        "binding 3 is declared more than once in the layout",
    );
    let count = NonZeroU32::new(1).unwrap();
    let entries = [BindingDeclaration::array(
        3,
        ShaderStageSet::COMPUTE,
        UNIFORM,
        count,
    )];
    let array = BindGroupLayout::__backend_new(7, &BindGroupLayoutDescriptor::new(&entries));
    assert_refused(
        check(&array, &[range(3, 0, 4)], &[0]),
        "binding 3 is an array and cannot have a dynamic offset",
    );
}

// BIND-109
#[test]
fn the_error_of_the_length_is_returned_as_is() {
    let error = ContractError::DeviceUnavailable("gone".to_string());
    let moved = validate_dynamic_offsets(
        &layout(&[(0, UNIFORM)]),
        &[range(0, 0, 4)],
        &[0],
        |_| Err(error.clone()),
        &LIMITS,
    );
    assert_eq!(moved, Err(error));
}
