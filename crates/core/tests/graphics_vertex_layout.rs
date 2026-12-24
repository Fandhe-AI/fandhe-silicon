//! 頂点バッファの配置の型と検査を、外の crate から公開のパスだけで確かめる統合テスト（TASK-2211）。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::graphics::{
    VERTEX_STRIDE_ALIGNMENT, VertexAttribute, VertexBufferLayout, VertexFormat as F,
    VertexInputLimits, VertexStep, VertexStepMode, validate_vertex_buffers,
};

use VertexStepMode::{Instance, Vertex};

const LIMITS: VertexInputLimits = VertexInputLimits {
    max_vertex_buffers: 4,
    max_vertex_attributes: 8,
    max_array_stride: Some(64),
};

const NO_STRIDE_LIMIT: VertexInputLimits = VertexInputLimits {
    max_array_stride: None,
    ..LIMITS
};

const fn attr(format: F, offset: u64, shader_location: u32) -> VertexAttribute {
    VertexAttribute {
        format,
        offset,
        shader_location,
    }
}

const fn layout(
    array_stride: u64,
    step_mode: VertexStepMode,
    attributes: &[VertexAttribute],
) -> Option<VertexBufferLayout<'_>> {
    Some(VertexBufferLayout {
        array_stride,
        step_mode,
        attributes,
    })
}

type Steps = Vec<Option<VertexStep>>;

/// 1 つの配置だけを照らす。
fn check_one(
    array_stride: u64,
    attributes: &[VertexAttribute],
    limits: &VertexInputLimits,
) -> Result<Steps, ContractError> {
    validate_vertex_buffers(&[layout(array_stride, Vertex, attributes)], limits)
}

/// 拒否の種類を確かめ、文の先頭を照らす。
#[track_caller]
fn assert_refused(result: Result<Steps, ContractError>, prefix: &str) {
    let Err(ContractError::InvalidArgument(message)) = result else {
        panic!("expected InvalidArgument: {result:?}");
    };
    assert!(message.starts_with(prefix), "{message}");
}

const COUNT: &str = "vertex buffer count ";
const STRIDE: &str = "vertex buffer array_stride is not aligned: slot ";
const STRIDE_LIMIT: &str = "vertex buffer array_stride exceeds the limit: slot ";
const OFFSET: &str = "vertex attribute offset is not aligned: slot ";
const FIT: &str = "vertex attribute does not fit in ";
const LOCATION: &str = "vertex attribute location is out of range: slot ";
const DUPLICATE: &str = "vertex attribute location is used more than once: slot ";

// REND-115
#[test]
fn step_mode_defaults_to_vertex() {
    assert_eq!(VertexStepMode::default(), Vertex);
    assert_ne!(Vertex, Instance);
}

// REND-117
#[test]
fn accepted_layouts_return_one_step_per_slot() {
    const PER_VERTEX: [VertexAttribute; 2] = [attr(F::Uint8x2, 14, 3), attr(F::Float32x3, 0, 0)];
    const PER_INSTANCE: [VertexAttribute; 1] = [attr(F::Float32x4, 4, 7)];
    const BUFFERS: [Option<VertexBufferLayout<'static>>; 4] = [
        layout(20, Vertex, &PER_VERTEX),
        None,
        layout(0, Instance, &PER_INSTANCE),
        layout(8, Vertex, &[]),
    ];
    let step = |stride, last_stride, step_mode| {
        Some(VertexStep {
            stride,
            last_stride,
            step_mode,
        })
    };
    assert_eq!(
        validate_vertex_buffers(&BUFFERS, &LIMITS),
        Ok(vec![
            step(20, 16, Vertex),
            None,
            step(0, 20, Instance),
            step(8, 0, Vertex),
        ])
    );
    assert_eq!(validate_vertex_buffers(&[], &LIMITS), Ok(Vec::new()));
}

// REND-117
#[test]
fn slot_count_includes_empty_slots() {
    assert!(validate_vertex_buffers(&[None; 4], &LIMITS).is_ok());
    assert_refused(validate_vertex_buffers(&[None; 5], &LIMITS), COUNT);
    let none = VertexInputLimits {
        max_vertex_buffers: 0,
        ..LIMITS
    };
    assert!(validate_vertex_buffers(&[], &none).is_ok());
    assert_refused(validate_vertex_buffers(&[None], &none), COUNT);
}

// REND-118
#[test]
fn stride_must_be_a_multiple_of_four_within_the_limit() {
    assert_eq!(VERTEX_STRIDE_ALIGNMENT, 4);
    for stride in 0..=64 {
        let result = check_one(stride, &[], &LIMITS);
        if stride % 4 == 0 {
            assert!(result.is_ok(), "{stride}");
        } else {
            assert_refused(result, STRIDE);
        }
    }
    assert_refused(check_one(68, &[], &LIMITS), STRIDE_LIMIT);
    assert!(check_one(68, &[], &NO_STRIDE_LIMIT).is_ok());
    assert!(check_one(u64::MAX - 3, &[], &NO_STRIDE_LIMIT).is_ok());
    assert_refused(check_one(u64::MAX, &[], &NO_STRIDE_LIMIT), STRIDE);
}

// REND-117
#[test]
fn offset_alignment_follows_the_format_size_up_to_four() {
    for &format in F::ALL {
        let alignment = match format.byte_size() {
            1 => 1,
            2 => 2,
            _ => 4,
        };
        for offset in 0..=8 {
            let result = check_one(64, &[attr(format, offset, 0)], &LIMITS);
            if offset % alignment == 0 {
                assert!(result.is_ok(), "{format:?} at {offset}");
            } else {
                assert_refused(result, OFFSET);
            }
        }
    }
}

// REND-117
#[test]
fn attributes_must_end_within_the_stride() {
    assert!(check_one(16, &[attr(F::Float32x2, 8, 0)], &LIMITS).is_ok());
    assert_refused(check_one(16, &[attr(F::Float32x2, 12, 0)], &LIMITS), FIT);
    assert!(check_one(16, &[attr(F::Uint8, 15, 0)], &LIMITS).is_ok());
    assert_refused(check_one(16, &[attr(F::Uint8, 16, 0)], &LIMITS), FIT);
}

// REND-118
#[test]
fn zero_stride_bounds_attributes_by_the_stride_limit() {
    assert!(check_one(0, &[attr(F::Float32x4, 48, 0)], &LIMITS).is_ok());
    assert_refused(check_one(0, &[attr(F::Float32x4, 52, 0)], &LIMITS), FIT);
    assert!(check_one(0, &[attr(F::Float32x4, 52, 0)], &NO_STRIDE_LIMIT).is_ok());
}

// REND-117
#[test]
fn an_overflowing_attribute_end_is_refused() {
    let last = u64::MAX - 3;
    for stride in [0, last] {
        let end = |offset| check_one(stride, &[attr(F::Uint32, offset, 0)], &NO_STRIDE_LIMIT);
        assert!(end(last - 4).is_ok());
        assert_refused(end(last), FIT);
    }
}

// REND-117
#[test]
fn locations_are_below_the_limit_and_unique_across_slots() {
    assert!(check_one(16, &[attr(F::Uint32, 0, 7)], &LIMITS).is_ok());
    assert_refused(check_one(16, &[attr(F::Uint32, 0, 8)], &LIMITS), LOCATION);
    let same_slot = [attr(F::Uint32, 0, 2), attr(F::Uint32, 4, 2)];
    assert_refused(check_one(16, &same_slot, &LIMITS), DUPLICATE);
    let (first, second) = ([attr(F::Uint32, 0, 2)], [attr(F::Uint8, 0, 2)]);
    let buffers = [
        layout(4, Vertex, &first),
        None,
        layout(4, Instance, &second),
    ];
    assert_refused(validate_vertex_buffers(&buffers, &LIMITS), DUPLICATE);
}

// REND-117
#[test]
fn more_attributes_than_the_limit_are_always_refused() {
    let limits = |max_vertex_attributes| VertexInputLimits {
        max_vertex_attributes,
        ..LIMITS
    };
    let attributes: Vec<_> = (0..8).map(|i| attr(F::Uint32, 0, i)).collect();
    let (left, right) = attributes.split_at(3);
    let buffers = [layout(4, Vertex, left), layout(4, Instance, right)];
    assert!(validate_vertex_buffers(&buffers, &limits(8)).is_ok());
    for max in 0..8 {
        assert_refused(validate_vertex_buffers(&buffers, &limits(max)), LOCATION);
    }
    // 番号を上限の中に収めると、重なりで拒まれる。
    let wrapped: Vec<_> = (0..9).map(|i| attr(F::Uint32, 0, i % 8)).collect();
    assert_refused(check_one(4, &wrapped, &limits(8)), DUPLICATE);
}

// REND-117
#[test]
fn rules_are_checked_in_order_over_every_slot() {
    // 規則 6・5・4・3 に外れるスロットの後ろに、規則 2 に外れるスロットを置く。
    let mut attributes = [
        attr(F::Uint32, 0, 0),
        attr(F::Uint32, 0, 0),
        attr(F::Uint32, 0, 8),
        attr(F::Uint32, 8, 1),
        attr(F::Uint32, 2, 2),
    ];
    let check = |attributes: &[VertexAttribute], last_stride, empty_slots| {
        let mut buffers = vec![
            layout(8, Vertex, attributes),
            layout(last_stride, Vertex, &[]),
        ];
        buffers.extend(vec![None; empty_slots]);
        validate_vertex_buffers(&buffers, &LIMITS)
    };
    assert_refused(check(&attributes, 6, 3), COUNT);
    assert_refused(check(&attributes, 6, 0), STRIDE);
    assert_refused(check(&attributes, 68, 0), STRIDE_LIMIT);
    assert_refused(check(&attributes, 8, 0), OFFSET);
    attributes[4].offset = 4;
    assert_refused(check(&attributes, 8, 0), FIT);
    attributes[3].offset = 4;
    assert_refused(check(&attributes, 8, 0), LOCATION);
    attributes[2].shader_location = 3;
    assert_refused(check(&attributes, 8, 0), DUPLICATE);
    attributes[1].shader_location = 4;
    assert!(check(&attributes, 8, 0).is_ok());

    // 規則 3 から 6 も、前のスロットが後の規則に、後のスロットが前の規則に外れるとき、前の規則で拒む。
    let pair = |first: &[VertexAttribute], second: &[VertexAttribute]| {
        validate_vertex_buffers(
            &[layout(8, Vertex, first), layout(8, Vertex, second)],
            &LIMITS,
        )
    };
    let misaligned = [attr(F::Uint32, 2, 1)];
    let too_long = [attr(F::Uint32, 8, 2)];
    let out_of_range = [attr(F::Uint32, 0, 8)];
    let duplicated = [attr(F::Uint32, 0, 0), attr(F::Uint32, 4, 0)];
    assert_refused(pair(&too_long, &misaligned), OFFSET);
    assert_refused(pair(&out_of_range, &too_long), FIT);
    assert_refused(pair(&duplicated, &out_of_range), LOCATION);
}
