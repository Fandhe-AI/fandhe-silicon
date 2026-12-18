//! 配列の配置の宣言・形の情報・検査を、別の crate から公開のパスだけで固定する公開テスト（TASK-2004）。
//!
//! 期待はリテラルか、試験の中で `u128` を使った独立の計算で書き、製品の関数から作らない。

use std::collections::HashSet;

use fandhe_silicon_core::binding::{
    ArrayLayout, ArrayLayoutDeclaration, check_array_layout_matches, check_array_layout_range,
};
use fandhe_silicon_core::capability_entries::NumericType as N;
use fandhe_silicon_core::error::ContractError;

/// バイト数のある 15 型と、そのバイト数。
const SIZED: [(N, u64); 15] = [
    (N::Sint8, 1),
    (N::Uint8, 1),
    (N::Float8E4M3, 1),
    (N::Float8E5M2, 1),
    (N::ScaleE8M0, 1),
    (N::Sint16, 2),
    (N::Uint16, 2),
    (N::Float16, 2),
    (N::Bfloat16, 2),
    (N::Sint32, 4),
    (N::Uint32, 4),
    (N::Float32, 4),
    (N::Sint64, 8),
    (N::Uint64, 8),
    (N::Float64, 8),
];

/// バイト数の無い 8 型。
const UNSIZED: [N; 8] = [
    N::Tf32,
    N::Float6E2M3,
    N::Float6E3M2,
    N::Float4E2M1,
    N::Sint4,
    N::Uint4,
    N::Sint2,
    N::Uint2,
];

/// `InvalidArgument` の文言を取り出す。ほかの結果なら panic する。
fn message<T: core::fmt::Debug>(result: Result<T, ContractError>) -> String {
    match result {
        Err(ContractError::InvalidArgument(m)) => m,
        other => panic!("expected InvalidArgument, got {other:?}"),
    }
}

/// 占めるバイトの終わりを `u128` で数える。
fn end_u128(bytes: u64, extents: &[u64], strides: &[u64], offset: u64) -> u128 {
    let last: u128 = extents
        .iter()
        .zip(strides)
        .map(|(e, s)| u128::from(*e - 1) * u128::from(*s))
        .sum();
    u128::from(offset) + (last + 1) * u128::from(bytes)
}

// BIND-146
#[test]
fn declaration_accepts_byte_sized_elements() {
    for (element, _) in SIZED {
        for rank in [1_u32, 4] {
            let d = ArrayLayoutDeclaration::new(element, rank).unwrap();
            assert_eq!(d.element(), element);
            assert_eq!(d.rank(), rank);
        }
    }
    for element in UNSIZED {
        let m = message(ArrayLayoutDeclaration::new(element, 1));
        assert!(m.starts_with("element type has no byte size"), "{m}");
    }
    let m = message(ArrayLayoutDeclaration::new(N::Float32, 0));
    assert!(m.starts_with("rank must not be zero"), "{m}");
}

// BIND-147
#[test]
fn layout_rejects_malformed_shapes() {
    let new = |e: N, ex: &[u64], st: &[u64]| message(ArrayLayout::new(e, ex, st, 0));
    for element in UNSIZED {
        let m = new(element, &[2], &[1]);
        assert!(m.starts_with("element type has no byte size"), "{m}");
    }
    assert!(new(N::Float32, &[], &[]).starts_with("rank must not be zero"));
    assert!(
        new(N::Float32, &[2, 3], &[1]).starts_with("extents and strides must have the same length")
    );
    assert!(new(N::Float32, &[0], &[1]).starts_with("extent must not be zero"));
    assert!(new(N::Float32, &[2], &[0]).starts_with("stride must not be zero"));

    // 2 つの外れを持つ入力では、調べる順の先の文言が出る。
    assert!(new(N::Tf32, &[], &[]).starts_with("element type has no byte size"));
    assert!(new(N::Float32, &[], &[1]).starts_with("rank must not be zero"));
    assert!(
        new(N::Float32, &[0, 2], &[1]).starts_with("extents and strides must have the same length")
    );
    assert!(new(N::Float32, &[0], &[0]).starts_with("extent must not be zero"));
}

// BIND-147
#[test]
fn layout_keeps_its_values() {
    let layout = ArrayLayout::new(N::Float16, &[3, 4], &[4, 1], 6).unwrap();
    assert_eq!(layout.element(), N::Float16);
    assert_eq!(layout.rank(), 2);
    assert_eq!(layout.extents(), &[3, 4]);
    assert_eq!(layout.strides(), &[4, 1]);
    assert_eq!(layout.offset(), 6);

    let again = ArrayLayout::new(N::Float16, &[3, 4], &[4, 1], 6).unwrap();
    assert_eq!(layout, again);
    let set: HashSet<ArrayLayout> = [layout, again].into_iter().collect();
    assert_eq!(set.len(), 1);
}

// BIND-146
#[test]
fn declaration_and_layout_must_match() {
    let layout = ArrayLayout::new(N::Float32, &[2, 2], &[2, 1], 0).unwrap();
    let same = ArrayLayoutDeclaration::new(N::Float32, 2).unwrap();
    assert!(check_array_layout_matches(same, &layout).is_ok());

    let other_element = ArrayLayoutDeclaration::new(N::Uint32, 2).unwrap();
    let m = message(check_array_layout_matches(other_element, &layout));
    assert!(
        m.starts_with("array layout does not match the declaration"),
        "{m}"
    );
    assert!(m.contains("element") && !m.contains("rank"), "{m}");

    let other_rank = ArrayLayoutDeclaration::new(N::Float32, 3).unwrap();
    let m = message(check_array_layout_matches(other_rank, &layout));
    assert!(
        m.starts_with("array layout does not match the declaration"),
        "{m}"
    );
    assert!(m.contains("rank") && !m.contains("element"), "{m}");

    let both = ArrayLayoutDeclaration::new(N::Uint32, 3).unwrap();
    let m = message(check_array_layout_matches(both, &layout));
    assert!(
        m.starts_with("array layout does not match the declaration"),
        "{m}"
    );
    assert!(m.contains("element") && m.contains("rank"), "{m}");
}

// BIND-147
#[test]
fn range_is_the_occupied_bytes() {
    let cases: [(N, &[u64], &[u64], u64); 4] = [
        (N::Uint8, &[5], &[1], 0),
        (N::Float16, &[3, 4], &[4, 1], 2),
        (N::Float32, &[4, 2], &[1, 4], 16),
        (N::Float64, &[2, 3, 2], &[6, 2, 1], 8),
    ];
    for (element, extents, strides, offset) in cases {
        let bytes = SIZED.iter().find(|(e, _)| *e == element).unwrap().1;
        let end = u64::try_from(end_u128(bytes, extents, strides, offset)).unwrap();
        let layout = ArrayLayout::new(element, extents, strides, offset).unwrap();

        assert_eq!(check_array_layout_range(&layout, end).unwrap(), offset..end);
        assert_eq!(
            check_array_layout_range(&layout, end + 8).unwrap(),
            offset..end
        );
        let m = message(check_array_layout_range(&layout, end - 1));
        assert!(m.starts_with("array layout exceeds the buffer"), "{m}");
    }
}

// BIND-146
#[test]
fn range_overflow_is_rejected() {
    let max = u128::from(u64::MAX);
    let cases: [(N, &[u64], &[u64], u64); 3] = [
        // 添字の和で桁があふれる。
        (N::Float32, &[2, 2], &[u64::MAX, 1], 0),
        // バイトへの掛け算で桁があふれる。
        (N::Float32, &[2], &[1 << 62], 0),
        // offset の足し算で桁があふれる。
        (N::Uint8, &[1], &[1], u64::MAX),
    ];
    for (i, (element, extents, strides, offset)) in cases.into_iter().enumerate() {
        let bytes = SIZED.iter().find(|(e, _)| *e == element).unwrap().1;
        let last: u128 = extents
            .iter()
            .zip(strides)
            .map(|(e, s)| u128::from(*e - 1) * u128::from(*s))
            .sum();
        let sum_fits = |x: u128| x <= max;
        match i {
            0 => {
                assert!(sum_fits(u128::from(u64::MAX)) && !sum_fits(last));
            }
            1 => {
                assert!(sum_fits(last + 1) && !sum_fits((last + 1) * u128::from(bytes)));
            }
            _ => {
                let size = (last + 1) * u128::from(bytes);
                assert!(sum_fits(size) && !sum_fits(u128::from(offset) + size));
            }
        }
        let layout = ArrayLayout::new(element, extents, strides, offset).unwrap();
        let m = message(check_array_layout_range(&layout, u64::MAX));
        assert!(m.starts_with("array layout size overflows"), "{m}");
    }
}
