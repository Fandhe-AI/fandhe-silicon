//! 集合通信の CPU の参照を固定の値で確かめる公開テスト（TASK-1802）。

use fandhe_silicon_core::collective::ReduceOp;
use fandhe_silicon_core::execution::DType;
use fandhe_silicon_core::parity::binary16::{binary16_bits_to_f32, f32_to_binary16_bits};
use fandhe_silicon_core::parity::collective_reference::{
    reference_all_gather, reference_all_reduce, reference_copy_from_rank, reference_reduce_scatter,
};

fn f32s(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}
fn u32s(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}
fn i32s(values: &[i32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}
fn f16s(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}
fn read_f32(bytes: &[u8]) -> Vec<f32> {
    let words = bytes.as_chunks::<4>().0;
    words.iter().map(|w| f32::from_le_bytes(*w)).collect()
}
fn read_f16(bytes: &[u8]) -> Vec<f32> {
    let halves = bytes.as_chunks::<2>().0;
    halves
        .iter()
        .map(|h| binary16_bits_to_f32(u16::from_le_bytes(*h)))
        .collect()
}
fn slices(inputs: &[Vec<u8>]) -> Vec<&[u8]> {
    inputs.iter().map(Vec::as_slice).collect()
}

#[test]
fn reduction_references_have_fixed_values() {
    use ReduceOp::{Max, Mean, Min, Sum};
    let ints = [
        u32s(&[u32::MAX, 5, 7, 0]),
        u32s(&[2, 9, 7, 1]),
        u32s(&[3, 1, 7, 4]),
    ];
    for (op, want) in [
        (Sum, [4, 15, 21, 5]),
        (Max, [u32::MAX, 9, 7, 4]),
        (Min, [2, 1, 7, 0]),
    ] {
        let got = reference_all_reduce(&slices(&ints), DType::U32, op);
        assert_eq!(got, Ok(u32s(&want)), "{op:?}");
    }
    let signed = [i32s(&[i32::MAX, -5]), i32s(&[1, 3])];
    for (op, want) in [(Sum, [i32::MIN, -2]), (Max, [i32::MAX, 3]), (Min, [1, -5])] {
        let got = reference_all_reduce(&slices(&signed), DType::I32, op);
        assert_eq!(got, Ok(i32s(&want)), "{op:?}");
    }
    // 2^24 に 1 を 2 回足すと、f32 で逐次に足したときは 2^24 のまま。
    let floats = [
        f32s(&[16_777_216.0, 1.0, -4.0]),
        f32s(&[1.0, 2.0, 0.5]),
        f32s(&[1.0, 6.0, 8.0]),
    ];
    for (op, want) in [
        (Sum, [16_777_218.0, 9.0, 4.5]),
        (Mean, [5_592_406.0, 3.0, 1.5]),
        (Max, [16_777_216.0, 6.0, 8.0]),
        (Min, [1.0, 1.0, -4.0]),
    ] {
        let got = reference_all_reduce(&slices(&floats), DType::F32, op);
        assert_eq!(got, Ok(f32s(&want)), "{op:?}");
    }
    // rank の順に足すと 1.0。逆の順では 0.0 になる。
    let ordered = [f32s(&[1e30]), f32s(&[-1e30]), f32s(&[1.0])];
    let got = reference_all_reduce(&slices(&ordered), DType::F32, Sum);
    assert_eq!(got, Ok(f32s(&[1.0])));
    // 1.0・2^-11・2^-11 の和は 1 + 2^-10。binary16 で逐次に足すと 1.0 のまま。
    let halves = [
        f16s(&[0x3C00, 0x7BFF]),
        f16s(&[0x1000, 0x7BFF]),
        f16s(&[0x1000, 0x0000]),
    ];
    for (op, want) in [
        (Sum, [0x3C01, 0x7C00]),
        (Mean, [0x3557, 0x7955]),
        (Max, [0x3C00, 0x7BFF]),
        (Min, [0x1000, 0x0000]),
    ] {
        let got = reference_all_reduce(&slices(&halves), DType::F16, op);
        assert_eq!(got, Ok(f16s(&want)), "{op:?}");
    }
}

// MEM-158
#[test]
fn a_nan_in_any_rank_gives_a_nan() {
    for op in [ReduceOp::Sum, ReduceOp::Mean, ReduceOp::Max, ReduceOp::Min] {
        for at in 0..3 {
            let row = |rank| if rank == at { f32::NAN } else { 1.0 };
            let inputs: Vec<_> = (0..3).map(|rank| f32s(&[row(rank), 2.0])).collect();
            let got = reference_all_reduce(&slices(&inputs), DType::F32, op).expect("f32");
            let got = read_f32(&got);
            assert!(got[0].is_nan() && !got[1].is_nan(), "{op:?} {at}");
            let half = |v| f32_to_binary16_bits(v);
            let inputs: Vec<_> = (0..3)
                .map(|rank| f16s(&[half(row(rank)), half(2.0)]))
                .collect();
            let got = reference_all_reduce(&slices(&inputs), DType::F16, op).expect("f16");
            let got = read_f16(&got);
            assert!(got[0].is_nan() && !got[1].is_nan(), "{op:?} {at}");
        }
    }
}

#[track_caller]
fn assert_invalid<T: std::fmt::Debug>(got: Result<T, fandhe_silicon_core::error::ContractError>) {
    use fandhe_silicon_core::error::ContractError::InvalidArgument;
    assert!(matches!(got, Err(InvalidArgument(_))), "{got:?}");
}

// MEM-159・MEM-160・MEM-161
#[test]
fn copying_references_follow_the_rank_order() {
    let inputs = [vec![1, 2, 3, 4], vec![5, 6, 7, 8], vec![9, 10, 11, 12]];
    let all = slices(&inputs);
    assert_eq!(
        reference_all_gather(&all),
        Ok((1..=12).collect::<Vec<u8>>())
    );
    assert_eq!(reference_copy_from_rank(&all, 1), Ok(vec![5, 6, 7, 8]));
    assert_invalid(reference_copy_from_rank(&all, 3));
    let words = [u32s(&[1, 2, 3, 4]), u32s(&[10, 20, 30, 40])];
    assert_eq!(
        reference_reduce_scatter(&slices(&words), DType::U32),
        Ok(vec![u32s(&[11, 22]), u32s(&[33, 44])])
    );
}

// MEM-158・MEM-160
#[test]
fn references_reject_unusable_inputs() {
    let sum = |inputs: &[&[u8]], dtype| reference_all_reduce(inputs, dtype, ReduceOp::Sum);
    assert_invalid(sum(&[], DType::U32));
    assert_invalid(sum(&[&[], &[]], DType::U32));
    assert_invalid(sum(&[&[0; 4], &[0; 8]], DType::U32));
    assert_invalid(sum(&[&[0; 6]], DType::U32));
    assert_invalid(sum(&[&[0; 4]], DType::Bool));
    assert_invalid(reference_all_reduce(&[&[0; 4]], DType::U32, ReduceOp::Mean));
    assert_invalid(reference_all_gather(&[]));
    assert_invalid(reference_all_gather(&[&[], &[]]));
    assert_invalid(reference_all_gather(&[&[0; 4], &[0; 8]]));
    assert_invalid(reference_reduce_scatter(&[&[0; 4], &[0; 4]], DType::U32));
    // 入力の数が和のバイト数より多い（区間の長さが 0 になる）。
    assert_invalid(reference_reduce_scatter(&[&[0; 4][..]; 5], DType::U32));
    assert_invalid(reference_reduce_scatter(&[], DType::U32));
    assert_invalid(reference_reduce_scatter(&[&[], &[]], DType::U32));
    assert_invalid(reference_reduce_scatter(&[&[0; 4], &[0; 8]], DType::U32));
    assert_invalid(reference_reduce_scatter(&[&[0; 6]], DType::U32));
    assert_invalid(reference_reduce_scatter(&[&[0; 4]], DType::Bool));
    assert_invalid(reference_copy_from_rank(&[], 0));
    assert_invalid(reference_copy_from_rank(&[&[], &[]], 0));
    assert_invalid(reference_copy_from_rank(&[&[0; 4], &[0; 8]], 0));
}
