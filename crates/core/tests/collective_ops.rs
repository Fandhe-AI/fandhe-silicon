//! 集合通信の CPU の参照を固定の値で確かめ、模擬の参加者の結果と比べる公開テスト（TASK-1802）。
//!
//! 模擬の仕事は、参照とは逆の rank の順に、要素の型の精度のまま合わせる。

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::collective::{
    __BackendCollectiveBuffer, __BackendCollectiveMatcher, __BackendCollectiveUses,
    CollectiveGroup, CollectiveRange, CollectiveRequest, CollectiveStatus, ReduceOp,
};
use fandhe_silicon_core::device::{Device, DeviceOwnership, DeviceRequest, Profile};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::DType;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
use fandhe_silicon_core::parity::binary16::{binary16_bits_to_f32, f32_to_binary16_bits};
use fandhe_silicon_core::parity::collective_reference::{
    reference_all_gather, reference_all_reduce, reference_copy_from_rank, reference_reduce_scatter,
};
use fandhe_silicon_core::parity::special_values::compare_f32_with_special_values;
use fandhe_silicon_core::parity::tolerance::T1;
use fandhe_silicon_core::stub_device::StubDevice;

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

#[track_caller]
fn assert_same(dtype: DType, reference: &[u8], actual: &[u8]) {
    let (reference, actual) = match dtype {
        DType::F32 => (read_f32(reference), read_f32(actual)),
        DType::F16 => (read_f16(reference), read_f16(actual)),
        _ => return assert_eq!(reference, actual),
    };
    let compared = compare_f32_with_special_values(&reference, &actual, T1).expect("lengths");
    assert!(compared.is_match(), "{reference:?} {actual:?}");
}

// MEM-158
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
    assert_invalid(sum(&[&[0; 8]], DType::ComplexF32));
    assert_invalid(sum(&[&[0; 4]], DType::ComplexF16));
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
    assert_invalid(reference_reduce_scatter(&[&[0; 8]], DType::ComplexF32));
    assert_invalid(reference_reduce_scatter(&[&[0; 4]], DType::ComplexF16));
    assert_invalid(reference_copy_from_rank(&[], 0));
    assert_invalid(reference_copy_from_rank(&[&[], &[]], 0));
    assert_invalid(reference_copy_from_rank(&[&[0; 4], &[0; 8]], 0));
}

/// 要素の型の精度のまま合わせる 1 歩。
fn step(dtype: DType, op: ReduceOp, a: &[u8], b: &[u8]) -> Vec<u8> {
    let float = |x: f32, y: f32| match op {
        ReduceOp::Sum | ReduceOp::Mean => x + y,
        _ if x.is_nan() || y.is_nan() => f32::NAN,
        ReduceOp::Max => x.max(y),
        ReduceOp::Min => x.min(y),
    };
    let word = |x: [u8; 4], y: [u8; 4]| match (dtype, op) {
        (DType::F32, _) => float(f32::from_le_bytes(x), f32::from_le_bytes(y)).to_le_bytes(),
        (_, ReduceOp::Sum) => u32::from_le_bytes(x)
            .wrapping_add(u32::from_le_bytes(y))
            .to_le_bytes(),
        (DType::U32, _) => {
            let (x, y) = (u32::from_le_bytes(x), u32::from_le_bytes(y));
            if (x > y) == (op == ReduceOp::Max) {
                x
            } else {
                y
            }
            .to_le_bytes()
        }
        _ => {
            let (x, y) = (i32::from_le_bytes(x), i32::from_le_bytes(y));
            if (x > y) == (op == ReduceOp::Max) {
                x
            } else {
                y
            }
            .to_le_bytes()
        }
    };
    if dtype == DType::F16 {
        let pairs = read_f16(a).into_iter().zip(read_f16(b));
        return pairs
            .flat_map(|(x, y)| f32_to_binary16_bits(float(x, y)).to_le_bytes())
            .collect();
    }
    let pairs = a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0);
    pairs.flat_map(|(x, y)| word(*x, *y)).collect()
}

fn reduce(inputs: &[Vec<u8>], dtype: DType, op: ReduceOp) -> Vec<u8> {
    let sum = inputs
        .iter()
        .rev()
        .cloned()
        .reduce(|a, b| step(dtype, op, &a, &b))
        .expect("inputs");
    if op != ReduceOp::Mean {
        return sum;
    }
    let count = inputs.len() as f32;
    match dtype {
        DType::F32 => f32s(&read_f32(&sum).iter().map(|v| v / count).collect::<Vec<_>>()),
        _ => f16s(
            &read_f16(&sum)
                .iter()
                .map(|v| f32_to_binary16_bits(v / count))
                .collect::<Vec<_>>(),
        ),
    }
}

#[derive(Clone, Copy)]
enum Op {
    Reduce(DType, ReduceOp),
    Gather,
    Scatter(DType),
    Copy(u32),
    /// 送り元と送り先。
    Send(u32, u32),
}

/// `inputs[r]` を rank `r` が投入し、終わった後の rank ごとの出力を返す。
fn run(inputs: &[Vec<u8>], op: Op) -> Vec<Vec<u8>> {
    let count = inputs.len();
    let devices: Vec<StubDevice> = (0..count)
        .map(|_| {
            StubDevice::new(DeviceRequest {
                backend: BackendKind::Metal,
                profile: Profile::ComputeOnly,
                ownership: DeviceOwnership::Shared,
            })
        })
        .collect();
    let borrowed: Vec<&dyn Device> = devices.iter().map(|d| d as &dyn Device).collect();
    let group = CollectiveGroup::new("workers", &borrowed).expect("group");
    let mut matcher = __BackendCollectiveMatcher::__backend_new(&group);
    let len = inputs[0].len();
    let out_len = match op {
        Op::Gather => len * count,
        Op::Scatter(_) => len / count,
        _ => len,
    };
    let mut completions = Vec::new();
    let mut outputs = Vec::new();
    for (rank, _) in (0u32..).zip(inputs) {
        if matches!(op, Op::Send(from, to) if rank != from && rank != to) {
            continue;
        }
        let handle = |id, len: usize| {
            let len = len as u64;
            BufferHandle::__backend_new(1, id, u64::from(rank), len, BufferUsage::STORAGE)
        };
        let (input, output) = (handle(1, len), handle(2, out_len));
        let whole = |buffer| CollectiveRange {
            buffer,
            offset: 0,
            size: BufferHandle::size(buffer),
        };
        let request = match op {
            Op::Reduce(dtype, op) => CollectiveRequest::AllReduce {
                range: whole(&input),
                dtype,
                op,
            },
            Op::Gather => CollectiveRequest::AllGather {
                input: whole(&input),
                output: whole(&output),
            },
            Op::Scatter(dtype) => CollectiveRequest::ReduceScatter {
                input: whole(&input),
                output: whole(&output),
                dtype,
            },
            Op::Copy(source) => CollectiveRequest::CopyFromRank {
                range: whole(&input),
                source,
            },
            Op::Send(from, to) if rank == from => CollectiveRequest::Send {
                range: whole(&input),
                to,
            },
            Op::Send(from, _) => CollectiveRequest::Receive {
                range: whole(&input),
                from,
            },
        };
        // 大きさは、ハンドルの申告（`size`）ではなく、id ごとの自分の記録で答える。
        let resolve = |handle: &BufferHandle| {
            let recorded = if handle.__backend_id() == 1 {
                len
            } else {
                out_len
            };
            Ok::<_, ContractError>(__BackendCollectiveBuffer {
                byte_len: recorded as u64,
                allocation: (handle.__backend_device_id(), handle.__backend_id()),
            })
        };
        let uses = __BackendCollectiveUses::default();
        let participant = group.participant(rank).expect("rank");
        let (completion, matched) = matcher
            .submit(&participant, &request, &resolve, &uses, &[], rank)
            .expect("accepted");
        completions.push(completion);
        if let Some(matched) = matched {
            // 投入のときに渡した rank で、そろった仕事の入力を引く。
            let held: Vec<_> = matched
                .payloads
                .iter()
                .map(|rank| inputs[*rank as usize].clone())
                .collect();
            outputs = (0..held.len())
                .map(|at| match op {
                    Op::Reduce(dtype, op) => reduce(&held, dtype, op),
                    Op::Gather => held.iter().flatten().copied().collect(),
                    Op::Scatter(dtype) => {
                        reduce(&held, dtype, ReduceOp::Sum)[at * out_len..][..out_len].to_vec()
                    }
                    Op::Copy(source) => held[source as usize].clone(),
                    Op::Send(..) => held[0].clone(),
                })
                .collect();
            for rank in &matched.payloads {
                matched.operation.report_done(*rank).expect("report");
            }
        }
    }
    for completion in &completions {
        assert_eq!(completion.poll(), Ok(CollectiveStatus::Complete));
    }
    assert_eq!(outputs.len(), completions.len());
    outputs
}

/// rank ごとに違う、`dtype` の 24 要素。
fn sample(dtype: DType, ranks: usize) -> Vec<Vec<u8>> {
    (0..ranks as u32)
        .map(|rank| {
            let ints = (0..24u32).map(|i| (rank + 1).wrapping_mul(0x9E37_79B9).wrapping_mul(i + 1));
            let floats = (0..24u32).map(|i| (rank * 7 + i * 3) as f32 * 0.37 + 0.1);
            match dtype {
                DType::F32 => f32s(&floats.collect::<Vec<_>>()),
                DType::F16 => f16s(&floats.map(f32_to_binary16_bits).collect::<Vec<_>>()),
                _ => u32s(&ints.collect::<Vec<_>>()),
            }
        })
        .collect()
}

// MEM-158・MEM-159・MEM-160・MEM-161・MEM-162
#[test]
fn simulated_participants_agree_with_the_references() {
    for ranks in 1..=4 {
        for dtype in [DType::F32, DType::F16, DType::U32, DType::I32] {
            let inputs = sample(dtype, ranks);
            let all = slices(&inputs);
            for op in [ReduceOp::Sum, ReduceOp::Mean, ReduceOp::Max, ReduceOp::Min] {
                if op == ReduceOp::Mean && matches!(dtype, DType::U32 | DType::I32) {
                    continue;
                }
                let want = reference_all_reduce(&all, dtype, op).expect("reference");
                for got in run(&inputs, Op::Reduce(dtype, op)) {
                    assert_same(dtype, &want, &got);
                }
            }
            let want = reference_reduce_scatter(&all, dtype).expect("reference");
            for (want, got) in want.iter().zip(run(&inputs, Op::Scatter(dtype))) {
                assert_same(dtype, want, &got);
            }
        }
        let inputs = sample(DType::U32, ranks);
        let all = slices(&inputs);
        let want = reference_all_gather(&all).expect("reference");
        assert_eq!(run(&inputs, Op::Gather), vec![want; ranks]);
        for source in 0..ranks {
            let want = reference_copy_from_rank(&all, source).expect("reference");
            assert_eq!(
                run(&inputs, Op::Copy(source as u32)),
                vec![want.clone(); ranks]
            );
            for to in (0..ranks).filter(|to| *to != source) {
                let got = run(&inputs, Op::Send(source as u32, to as u32));
                assert_eq!(got, vec![want.clone(); 2]);
            }
        }
    }
}
