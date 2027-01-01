//! 束縛の組の項目の照らしを、外の crate から公開のパスだけで確かめる統合テスト（TASK-2001）。

use core::num::{NonZeroU32, NonZeroU64};

use fandhe_silicon_core::binding::{
    BindGroupEntry, BindGroupLayout, BindGroupLayoutDescriptor, BindingDeclaration,
    BindingResource, BindingType, BufferBinding, BufferBindingLimits, BufferBindingType,
    ResolvedBufferBinding, STORAGE_BINDING_SIZE_ALIGNMENT, SamplerBindingType, ShaderStageSet,
    TextureSampleType, validate_bind_group_buffers, validate_bind_group_entries,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
use fandhe_silicon_core::sampler::SamplerHandle;
use fandhe_silicon_core::texture::{
    StorageTextureAccess, TextureDescriptor, TextureDimension, TextureExtent, TextureHandle,
    TextureUsage, TextureView, TextureViewDimension,
};
use fandhe_silicon_core::texture_format::TextureFormat;

type Checked = Result<Vec<ResolvedBufferBinding>, ContractError>;

const LIMITS: BufferBindingLimits = BufferBindingLimits {
    min_uniform_buffer_offset_alignment: 8,
    min_storage_buffer_offset_alignment: 4,
    max_uniform_buffer_binding_size: 12,
    max_storage_buffer_binding_size: 16,
};

const UNIFORM: BindingType = BindingType::buffer(BufferBindingType::Uniform);
const STORAGE: BindingType = BindingType::buffer(BufferBindingType::Storage { read_only: false });
const READ_ONLY: BindingType = BindingType::buffer(BufferBindingType::Storage { read_only: true });

fn declare(binding: u32, ty: BindingType) -> BindingDeclaration {
    BindingDeclaration::new(binding, ShaderStageSet::COMPUTE, ty)
}

fn layout(declarations: &[BindingDeclaration]) -> BindGroupLayout {
    BindGroupLayout::__backend_new(7, &BindGroupLayoutDescriptor::new(declarations))
}

/// `size()` が `claimed` を返すハンドル。
fn handle(id: u64, claimed: u64) -> BufferHandle {
    BufferHandle::__backend_new(0, id, 7, claimed, BufferUsage::STORAGE)
}

fn entry(binding: u32, buffer: &BufferHandle, offset: u64, size: u64) -> BindGroupEntry<'_> {
    let size = NonZeroU64::new(size);
    BindGroupEntry::new(
        binding,
        BindingResource::Buffer(BufferBinding::new(buffer, offset, size)),
    )
}

/// 番号 0 の宣言 1 つと項目 1 つを照らす。`size` の 0 は `None`。
fn check_one(
    ty: &BindingType,
    byte_len: u64,
    offset: u64,
    size: u64,
    limits: &BufferBindingLimits,
) -> Checked {
    let buffer = handle(1, u64::MAX);
    validate_bind_group_buffers(
        &layout(&[declare(0, ty.clone())]),
        &[entry(0, &buffer, offset, size)],
        |_| Ok(byte_len),
        limits,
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

fn resolved(binding: u32, offset: u64, size: u64) -> ResolvedBufferBinding {
    ResolvedBufferBinding {
        binding,
        offset,
        size: NonZeroU64::new(size).unwrap(),
    }
}

// BIND-108
#[test]
fn entries_resolve_in_their_own_order() {
    let layout = layout(&[
        declare(5, UNIFORM),
        declare(0, STORAGE),
        declare(9, READ_ONLY),
    ]);
    let (a, b) = (handle(1, 0), handle(2, 0));
    let entries = [entry(9, &a, 4, 8), entry(5, &b, 8, 0), entry(0, &a, 0, 0)];
    let mut asked = Vec::new();
    let result = validate_bind_group_buffers(
        &layout,
        &entries,
        |buffer| {
            asked.push(buffer.__backend_id());
            Ok(if buffer.__backend_id() == 1 { 16 } else { 11 })
        },
        &LIMITS,
    );
    assert_eq!(
        result,
        Ok(vec![
            resolved(9, 4, 8),
            resolved(5, 8, 3),
            resolved(0, 0, 16)
        ])
    );
    assert_eq!(asked, [1, 2, 1]);
    let empty = self::layout(&[]);
    let none = validate_bind_group_buffers(&empty, &[], |_| unreachable!(), &LIMITS);
    assert_eq!(none, Ok(Vec::new()));
}

// BIND-108
#[test]
fn binding_numbers_must_match_one_to_one() {
    let buffer = handle(1, 16);
    let check = |declared: &[u32], given: &[u32]| {
        let declared: Vec<_> = declared.iter().map(|&n| declare(n, STORAGE)).collect();
        let given: Vec<_> = given.iter().map(|&n| entry(n, &buffer, 0, 4)).collect();
        validate_bind_group_buffers(&layout(&declared), &given, |_| Ok(16), &LIMITS)
    };
    assert!(check(&[2, 7], &[7, 2]).is_ok());
    assert_refused(check(&[2, 7], &[2]), "binding 7 has no entry");
    assert_refused(check(&[2], &[]), "binding 2 has no entry");
    assert_refused(
        check(&[2], &[2, 7]),
        "binding 7 is not declared in the layout",
    );
    assert_refused(check(&[], &[0]), "binding 0 is not declared in the layout");
    assert_refused(
        check(&[2, 7], &[2, 7, 2]),
        "binding 2 is given more than once",
    );
    assert_refused(
        check(&[2, 2], &[2]),
        "binding 2 is declared more than once in the layout",
    );
}

// BIND-98
#[test]
fn a_buffer_fits_only_a_single_buffer_declaration() {
    use TextureViewDimension::D2;
    for ty in [UNIFORM, STORAGE, READ_ONLY] {
        assert!(check_one(&ty, 8, 0, 8, &LIMITS).is_ok(), "{ty:?}");
    }
    for ty in [
        BindingType::sampler(SamplerBindingType::Filtering),
        BindingType::texture(TextureSampleType::Depth, D2, false),
        BindingType::storage_texture(
            StorageTextureAccess::ReadOnly,
            TextureFormat::Rgba8Unorm,
            D2,
        ),
        BindingType::acceleration_structure(false),
        BindingType::external_texture(),
    ] {
        let result = check_one(&ty, 8, 0, 8, &LIMITS);
        assert_refused(result, "binding 0 is not declared as a buffer");
    }
    let buffer = handle(1, 8);
    for count in [1, 2] {
        let count = NonZeroU32::new(count).unwrap();
        let array = BindingDeclaration::array(4, ShaderStageSet::COMPUTE, STORAGE, count);
        let result = validate_bind_group_buffers(
            &layout(&[array]),
            &[entry(4, &buffer, 0, 8)],
            |_| Ok(8),
            &LIMITS,
        );
        assert_refused(
            result,
            "binding 4 is declared as an array and cannot take a single buffer",
        );
    }
}

// BIND-107
#[test]
fn ranges_must_end_within_the_buffer() {
    let check = |offset, size| check_one(&STORAGE, 16, offset, size, &LIMITS);
    assert_eq!(check(12, 4), Ok(vec![resolved(0, 12, 4)]));
    assert_eq!(check(12, 0), Ok(vec![resolved(0, 12, 4)]));
    assert_refused(
        check(12, 8),
        "binding 0 needs 8 bytes from 12, but the buffer length is 16",
    );
    assert_refused(
        check(4, u64::MAX),
        "binding 0 needs 18446744073709551615 bytes from 4, but the buffer length is 16",
    );
    for size in [0, 4] {
        assert_refused(
            check(20, size),
            "binding 0 starts at 20, past the buffer length 16",
        );
    }
}

// BIND-107
#[test]
fn a_range_of_zero_bytes_is_refused() {
    for ty in [UNIFORM, STORAGE, READ_ONLY] {
        for byte_len in [0, 16] {
            let result = check_one(&ty, byte_len, byte_len, 0, &LIMITS);
            assert_refused(result, "binding 0 has a size of zero");
        }
    }
}

// BIND-110
#[test]
fn storage_sizes_are_multiples_of_four() {
    assert_eq!(STORAGE_BINDING_SIZE_ALIGNMENT, 4);
    for ty in [STORAGE, READ_ONLY] {
        assert_refused(
            check_one(&ty, 16, 0, 6, &LIMITS),
            "binding 0 has a size 6 that is not a multiple of 4",
        );
        assert_refused(
            check_one(&ty, 15, 0, 0, &LIMITS),
            "binding 0 has a size 15 that is not a multiple of 4",
        );
    }
    assert!(check_one(&UNIFORM, 16, 0, 6, &LIMITS).is_ok());
}

#[test]
fn offsets_and_sizes_follow_the_limits_of_the_kind() {
    assert_refused(
        check_one(&UNIFORM, 64, 4, 4, &LIMITS),
        "binding 0 has an offset 4 that is not a multiple of 8",
    );
    assert_refused(
        check_one(&STORAGE, 64, 6, 4, &LIMITS),
        "binding 0 has an offset 6 that is not a multiple of 4",
    );
    assert_refused(
        check_one(&UNIFORM, 64, 0, 13, &LIMITS),
        "binding 0 has a size 13 that exceeds the limit 12",
    );
    assert_refused(
        check_one(&READ_ONLY, 64, 0, 20, &LIMITS),
        "binding 0 has a size 20 that exceeds the limit 16",
    );
    let zero = BufferBindingLimits {
        min_storage_buffer_offset_alignment: 0,
        ..LIMITS
    };
    assert!(check_one(&STORAGE, 64, 0, 4, &zero).is_ok());
    assert!(check_one(&STORAGE, 64, 4, 4, &zero).is_err());
}

/// 長さ・`offset`・大きさの小さい値の全部の組で、受け入れと返す範囲を、別に書いた計算と比べる。
// BIND-107
#[test]
fn small_values_match_an_independent_calculation() {
    let mut accepted = 0;
    for (ty, alignment, max, multiple) in [
        (UNIFORM, 8, 12, 1),
        (STORAGE, 4, 16, 4),
        (READ_ONLY, 4, 16, 4),
    ] {
        for byte_len in 0..=24_u64 {
            for offset in 0..=26_u64 {
                for size in 0..=26_u64 {
                    let actual = if size == 0 {
                        byte_len.saturating_sub(offset)
                    } else {
                        size
                    };
                    let fits = actual > 0
                        && offset + actual <= byte_len
                        && offset % alignment == 0
                        && actual <= max
                        && actual % multiple == 0;
                    let result = check_one(&ty, byte_len, offset, size, &LIMITS);
                    if fits {
                        assert_eq!(result, Ok(vec![resolved(0, offset, actual)]));
                        accepted += 1;
                    } else {
                        assert!(
                            matches!(result, Err(ContractError::InvalidArgument(_))),
                            "{ty:?} {byte_len} {offset} {size}: {result:?}"
                        );
                    }
                }
            }
        }
    }
    assert!(accepted > 100, "{accepted}");
}

#[test]
fn the_length_comes_from_the_caller() {
    let layout = layout(&[declare(0, STORAGE)]);
    // ハンドルの `size()` は 1 << 40。実際の長さは 8。
    let buffer = handle(1, 1 << 40);
    let check = |entries: &[BindGroupEntry<'_>], byte_len: Result<u64, ContractError>| {
        validate_bind_group_buffers(&layout, entries, |_| byte_len.clone(), &LIMITS)
    };
    assert_refused(
        check(&[entry(0, &buffer, 0, 16)], Ok(8)),
        "binding 0 needs 16 bytes from 0, but the buffer length is 8",
    );
    let whole = check(&[entry(0, &buffer, 0, 0)], Ok(8));
    assert_eq!(whole, Ok(vec![resolved(0, 0, 8)]));
    let mismatch = check(
        &[entry(0, &buffer, 0, 4)],
        Err(ContractError::DeviceMismatch),
    );
    assert_eq!(mismatch, Err(ContractError::DeviceMismatch));
}

#[test]
fn an_item_with_two_faults_is_refused_with_the_first_one() {
    // 整列と 4 の倍数の両方に外れると、整列の文を返す。
    assert_refused(
        check_one(&STORAGE, 64, 2, 6, &LIMITS),
        "binding 0 has an offset 2 that is not a multiple of 4",
    );
    // 上限と 4 の倍数の両方に外れると、上限の文を返す。
    assert_refused(
        check_one(&STORAGE, 64, 0, 18, &LIMITS),
        "binding 0 has a size 18 that exceeds the limit 16",
    );
}

/// 番号 0 の宣言 1 つと項目 1 つを、上限を受けない関数で照らす。`size` の 0 は `None`。
fn check_one_without_limits(ty: &BindingType, byte_len: u64, offset: u64, size: u64) -> Checked {
    let buffer = handle(1, u64::MAX);
    validate_bind_group_entries(
        &layout(&[declare(0, ty.clone())]),
        &[entry(0, &buffer, offset, size)],
        |_| Ok(byte_len),
    )
}

#[test]
fn offset_alignment_and_size_limits_are_not_checked_without_limits() {
    for (ty, offset, size) in [
        (UNIFORM, 4, 4),
        (STORAGE, 6, 4),
        (UNIFORM, 0, 13),
        (READ_ONLY, 0, 20),
    ] {
        assert!(check_one(&ty, 64, offset, size, &LIMITS).is_err());
        assert_eq!(
            check_one_without_limits(&ty, 64, offset, size),
            Ok(vec![resolved(0, offset, size)])
        );
    }
}

#[test]
fn the_other_faults_are_refused_with_the_same_text_without_limits() {
    let buffer = handle(1, 16);
    let check = |declared: &[BindingDeclaration], given: &[u32]| {
        let given: Vec<_> = given.iter().map(|&n| entry(n, &buffer, 0, 4)).collect();
        let layout = layout(declared);
        let without = validate_bind_group_entries(&layout, &given, |_| Ok(16));
        let with = validate_bind_group_buffers(&layout, &given, |_| Ok(16), &LIMITS);
        assert!(without.is_err());
        assert_eq!(without, with);
    };
    let two = [declare(2, STORAGE), declare(7, STORAGE)];
    check(&two, &[2]);
    check(&two[..1], &[2, 7]);
    check(&two, &[2, 7, 2]);
    check(&[declare(2, STORAGE), declare(2, STORAGE)], &[2]);
    check(
        &[declare(
            2,
            BindingType::sampler(SamplerBindingType::Filtering),
        )],
        &[2],
    );
    let count = NonZeroU32::MIN;
    let array = BindingDeclaration::array(2, ShaderStageSet::COMPUTE, STORAGE, count);
    check(&[array], &[2]);
    for (offset, size) in [(12, 8), (20, 4), (16, 0), (4, u64::MAX), (0, 6)] {
        let without = check_one_without_limits(&STORAGE, 16, offset, size);
        assert!(without.is_err());
        assert_eq!(without, check_one(&STORAGE, 16, offset, size, &LIMITS));
    }
}

#[test]
fn small_values_match_an_independent_calculation_without_limits() {
    for (ty, multiple) in [(UNIFORM, 1), (STORAGE, 4), (READ_ONLY, 4)] {
        for byte_len in 0..=24_u64 {
            for offset in 0..=26_u64 {
                for size in 0..=26_u64 {
                    let actual = if size == 0 {
                        byte_len.saturating_sub(offset)
                    } else {
                        size
                    };
                    let fits = actual > 0 && offset + actual <= byte_len && actual % multiple == 0;
                    let result = check_one_without_limits(&ty, byte_len, offset, size);
                    if fits {
                        assert_eq!(result, Ok(vec![resolved(0, offset, actual)]));
                    } else {
                        assert!(
                            matches!(result, Err(ContractError::InvalidArgument(_))),
                            "{ty:?} {byte_len} {offset} {size}: {result:?}"
                        );
                    }
                }
            }
        }
    }
}

/// 大きさの下限が `min` の宣言。
fn with_min(kind: BufferBindingType, dynamic: bool, min: u64) -> BindingType {
    BindingType::buffer_with_min_binding_size(kind, dynamic, NonZeroU64::new(min).unwrap())
}

/// 下限より 1 小さい・等しい・1 大きい大きさを、指定した大きさと、省いた大きさ（開始位置から末尾まで）で照らす。
/// storage は大きさが 4 の倍数なので、下限の側を動かして差を 1 にする。
#[test]
fn a_size_below_the_declared_minimum_is_refused() {
    let storage = BufferBindingType::Storage { read_only: false };
    let read_only = BufferBindingType::Storage { read_only: true };
    for kind in [BufferBindingType::Uniform, storage, read_only] {
        for dynamic in [false, true] {
            for (min, accepted) in [(7, true), (8, true), (9, false)] {
                let ty = with_min(kind.clone(), dynamic, min);
                let buffer = handle(1, u64::MAX);
                // (byte_len, offset, size)。size の 0 は省略。どれも解決した大きさは 8。
                for (byte_len, offset, size) in [(32, 0, 8), (16, 8, 0), (8, 0, 0)] {
                    let expected = if accepted {
                        Ok(vec![resolved(0, offset, 8)])
                    } else {
                        Err(ContractError::InvalidArgument(
                            "binding 0 has a size 8 that is smaller than the minimum 9".to_string(),
                        ))
                    };
                    let layout = layout(&[declare(0, ty.clone())]);
                    let entries = [entry(0, &buffer, offset, size)];
                    let with =
                        validate_bind_group_buffers(&layout, &entries, |_| Ok(byte_len), &LIMITS);
                    let without = validate_bind_group_entries(&layout, &entries, |_| Ok(byte_len));
                    assert_eq!(with, expected, "{kind:?} {dynamic} {min} {offset} {size}");
                    assert_eq!(
                        without, expected,
                        "{kind:?} {dynamic} {min} {offset} {size}"
                    );
                }
            }
        }
    }
}

#[test]
fn a_minimum_does_not_let_an_array_take_a_single_buffer() {
    let ty = with_min(BufferBindingType::Uniform, false, 1);
    let array = BindingDeclaration::array(0, ShaderStageSet::COMPUTE, ty, NonZeroU32::MIN);
    let buffer = handle(1, 8);
    let result =
        validate_bind_group_entries(&layout(&[array]), &[entry(0, &buffer, 0, 8)], |_| Ok(8));
    assert_refused(
        result,
        "binding 0 is declared as an array and cannot take a single buffer",
    );
}

#[test]
fn views_and_samplers_are_refused_by_the_buffer_checks() {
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
    let texture = TextureHandle::__backend_new(0, 1, 7, &desc);
    let view = TextureView::__backend_new(&texture, 0, 2, 7);
    let sampler = SamplerHandle::__backend_new(0, 3, 7);
    let declared = [
        STORAGE,
        BindingType::sampler(SamplerBindingType::Filtering),
        BindingType::texture(
            TextureSampleType::Float { filterable: true },
            TextureViewDimension::D2,
            false,
        ),
    ];
    for ty in declared {
        let layout = layout(&[declare(0, ty)]);
        for resource in [
            BindingResource::Sampler(&sampler),
            BindingResource::TextureView(&view),
        ] {
            let entries = [BindGroupEntry::new(0, resource)];
            let never = |_: &BufferHandle| -> Result<u64, ContractError> { unreachable!() };
            assert_refused(
                validate_bind_group_buffers(&layout, &entries, never, &LIMITS),
                "binding 0 is not given a buffer",
            );
            assert_refused(
                validate_bind_group_entries(&layout, &entries, never),
                "binding 0 is not given a buffer",
            );
        }
    }
}
