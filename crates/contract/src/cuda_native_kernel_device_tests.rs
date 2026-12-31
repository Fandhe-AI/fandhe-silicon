//! N・G のカーネルの出力の形の試験（TASK-952 のポインタ）。
//!
//! 単体試験のビルドの中にだけ置く（投入の門が開くため）。値は比べず、出力の長さと区切り・番兵・印だけを確かめる。
//! 純粋な部品とその試験は device に触らない。device の要る試験は `device` module にあり、すべて `#[ignore]` 付き。

use std::ops::Range;

use fandhe_silicon_core::capability::CapabilityLevel;
use fandhe_silicon_core::native_kernel::{NativeKernelOp, NativeKernelRequest, NativeKernelRoute};
use fandhe_silicon_core::parity::binary16::f32_to_binary16_bits;
use fandhe_silicon_core::parity::fallback_inputs::SUBGROUP_SUM_BLOCK;

/// 出力の範囲に置く番兵のバイト。
const SENTINEL_BYTE: u8 = 0xA5;
/// 出力の後ろに置く番兵の余白のバイト数（4 の倍数）。
const TAIL_BYTES: u64 = 64;

/// 形の判定の外れ。
#[derive(Debug, PartialEq, Eq)]
enum ShapeError {
    BufferLength,
    OutputUntouched,
    TailOverwritten,
    MarkerMismatch,
    MarkerLength,
}

fn request_for(
    op: NativeKernelOp,
    route: NativeKernelRoute,
    n: u64,
    m: u64,
) -> NativeKernelRequest {
    NativeKernelRequest {
        op,
        route,
        n,
        m: (op == NativeKernelOp::AtomicAdd).then_some(m),
    }
}

/// 要素 1 個のバイト数。f16 は 2、ほかは 4。
fn elem_bytes(op: NativeKernelOp) -> u64 {
    if op == NativeKernelOp::F16Fma { 2 } else { 4 }
}

/// 出力の要素数。共通の crate の `output_len` とは独立に書く。
fn expected_output_len(op: NativeKernelOp, n: u64, m: u64) -> u64 {
    match op {
        NativeKernelOp::F16Fma => n,
        NativeKernelOp::AtomicAdd => m,
        _ => n.div_ceil(SUBGROUP_SUM_BLOCK as u64),
    }
}

/// 総和のブロックの区切り。ブロック b は `[256b, min(256(b+1), n))`。
fn sum_blocks(n: u64) -> Vec<Range<u64>> {
    let block = SUBGROUP_SUM_BLOCK as u64;
    (0..n.div_ceil(block))
        .map(|b| b * block..((b + 1) * block).min(n))
        .collect()
}

/// atomic の加算で、入力 i が `i % m` へ入るときの各出力の要素へ入る入力の数。
fn atomic_bucket_counts(n: u64, m: u64) -> Vec<u64> {
    let mut counts = vec![0u64; m as usize];
    for i in 0..n {
        counts[(i % m) as usize] += 1;
    }
    counts
}

/// 出力と余白を番兵で埋めたバイト列。
fn sentinel_buffer(op: NativeKernelOp, n: u64, m: u64) -> Vec<u8> {
    let len = expected_output_len(op, n, m) * elem_bytes(op) + TAIL_BYTES;
    vec![SENTINEL_BYTE; len as usize]
}

/// 印のバッファの初期値（呼び出し側が 0 で埋めて渡す）。
fn initial_marker() -> [u8; 4] {
    [0; 4]
}

fn f16_input(v: u32) -> [u8; 2] {
    f32_to_binary16_bits(v as f32).to_le_bytes()
}

/// 操作ごとの入力のバイト列。
/// 結果は小さな非負の値になり、符号の bit が立つ番兵の値には当たらない（atomic は phase 0 が出力を 0 にする）。
fn inputs_for(op: NativeKernelOp, n: u64) -> Vec<Vec<u8>> {
    let gen_f16 =
        |modulus: u32| -> Vec<u8> { (0..n as u32).flat_map(|i| f16_input(i % modulus)).collect() };
    match op {
        NativeKernelOp::F16Fma => vec![gen_f16(7), gen_f16(5), gen_f16(3)],
        NativeKernelOp::SubgroupSumU32 => vec![
            (0..n as u32)
                .flat_map(|i| ((i % 13) + 1).to_le_bytes())
                .collect(),
        ],
        _ => vec![
            (0..n as u32)
                .flat_map(|i| (((i % 13) + 1) as f32).to_le_bytes())
                .collect(),
        ],
    }
}

/// 出力の範囲の長さ（バイト）。
fn output_bytes(op: NativeKernelOp, n: u64, m: u64) -> usize {
    (expected_output_len(op, n, m) * elem_bytes(op)) as usize
}

/// 出力の全体（余白を含む）が番兵のまま、印が 0 のままであること。
fn check_untouched(
    op: NativeKernelOp,
    n: u64,
    m: u64,
    after: &[u8],
    marker: &[u8],
) -> Result<(), ShapeError> {
    if after != sentinel_buffer(op, n, m).as_slice() {
        return Err(ShapeError::OutputUntouched);
    }
    if marker != initial_marker() {
        return Err(ShapeError::MarkerMismatch);
    }
    Ok(())
}

/// 走らせた後の形の判定。長さ・番兵の書き換え・余白・印を見る。
fn check_shape(
    op: NativeKernelOp,
    n: u64,
    m: u64,
    route: NativeKernelRoute,
    after: &[u8],
    marker: &[u8],
) -> Result<(), ShapeError> {
    let out = output_bytes(op, n, m);
    if after.len() != out + TAIL_BYTES as usize {
        return Err(ShapeError::BufferLength);
    }
    let width = elem_bytes(op) as usize;
    if after[..out]
        .chunks_exact(width)
        .any(|e| e.iter().all(|b| *b == SENTINEL_BYTE))
    {
        return Err(ShapeError::OutputUntouched);
    }
    if after[out..].iter().any(|b| *b != SENTINEL_BYTE) {
        return Err(ShapeError::TailOverwritten);
    }
    let word: [u8; 4] = marker.try_into().map_err(|_| ShapeError::MarkerLength)?;
    if u32::from_le_bytes(word) != route.marker() {
        return Err(ShapeError::MarkerMismatch);
    }
    Ok(())
}

/// 能力の段階が走らせる水準（S2〜S6）か。
fn level_is_runnable(level: CapabilityLevel) -> bool {
    matches!(
        level,
        CapabilityLevel::S2
            | CapabilityLevel::S3
            | CapabilityLevel::S4
            | CapabilityLevel::S5
            | CapabilityLevel::S6
    )
}

mod pure_tests {
    use super::*;
    use fandhe_silicon_core::parity::fallback_inputs::{
        ATOMIC_ADD_OUTPUT_COUNTS, FALLBACK_LENGTHS,
    };

    const OPS: [NativeKernelOp; 4] = [
        NativeKernelOp::F16Fma,
        NativeKernelOp::SubgroupSumU32,
        NativeKernelOp::SubgroupSumF32,
        NativeKernelOp::AtomicAdd,
    ];

    #[test]
    fn length_and_output_count_tables_have_the_expected_shape() {
        let mut lengths = FALLBACK_LENGTHS.to_vec();
        lengths.sort_unstable();
        lengths.dedup();
        assert_eq!(lengths.len(), 13);
        assert!(lengths.contains(&(1 << 22)));
        assert_eq!(ATOMIC_ADD_OUTPUT_COUNTS.len(), 3);
    }

    #[test]
    fn expected_output_len_agrees_with_the_request_for_every_case() {
        for op in OPS {
            for n in FALLBACK_LENGTHS {
                for m in ATOMIC_ADD_OUTPUT_COUNTS {
                    for route in [NativeKernelRoute::Native, NativeKernelRoute::GpuEmulated] {
                        let req = request_for(op, route, n as u64, m as u64);
                        assert_eq!(
                            req.output_len().unwrap(),
                            expected_output_len(op, n as u64, m as u64)
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn sum_output_length_at_block_boundaries() {
        for (n, expected) in [(255, 1), (256, 1), (257, 2), (65_539, 257)] {
            assert_eq!(
                expected_output_len(NativeKernelOp::SubgroupSumU32, n, 0),
                expected
            );
            assert_eq!(
                expected_output_len(NativeKernelOp::SubgroupSumF32, n, 0),
                expected
            );
        }
    }

    #[test]
    fn sum_blocks_cover_the_input_without_gaps_or_overlap() {
        for n in FALLBACK_LENGTHS {
            let n = n as u64;
            let blocks = sum_blocks(n);
            assert_eq!(
                blocks.len() as u64,
                expected_output_len(NativeKernelOp::SubgroupSumU32, n, 0)
            );
            let mut next = 0;
            for b in &blocks {
                assert_eq!(b.start, next);
                assert!((1..=256).contains(&(b.end - b.start)));
                next = b.end;
            }
            assert_eq!(next, n);
        }
    }

    #[test]
    fn atomic_buckets_hold_every_input_once() {
        for n in FALLBACK_LENGTHS {
            for m in ATOMIC_ADD_OUTPUT_COUNTS {
                let counts = atomic_bucket_counts(n as u64, m as u64);
                assert_eq!(counts.len(), m);
                assert_eq!(counts.iter().sum::<u64>(), n as u64);
            }
        }
    }

    #[test]
    fn sentinel_buffer_and_initial_marker_start_untouched() {
        for op in OPS {
            let buf = sentinel_buffer(op, 300, 64);
            let expected = expected_output_len(op, 300, 64) * elem_bytes(op) + TAIL_BYTES;
            assert_eq!(buf.len() as u64, expected);
            assert!(buf.iter().all(|b| *b == SENTINEL_BYTE));
        }
        let initial = u32::from_le_bytes(initial_marker());
        assert_ne!(initial, NativeKernelRoute::Native.marker());
        assert_ne!(initial, NativeKernelRoute::GpuEmulated.marker());
    }

    #[test]
    fn inputs_have_the_declared_sizes_and_results_stay_off_the_sentinel() {
        for op in OPS {
            let inputs = inputs_for(op, 300);
            assert_eq!(inputs.len(), op.input_count());
            assert!(
                inputs
                    .iter()
                    .all(|b| b.len() as u64 == 300 * elem_bytes(op))
            );
        }
        // 結果の最大・最小の例が番兵の値と異なる。
        assert_ne!(u16::from_le_bytes(f16_input(26)), 0xA5A5);
        assert_ne!(u16::from_le_bytes(f16_input(0)), 0xA5A5);
        assert_ne!(256 * 13u32, 0xA5A5_A5A5);
        assert_ne!((256.0f32 * 13.0).to_bits(), 0xA5A5_A5A5);
    }

    fn good_buffer(op: NativeKernelOp, n: u64, m: u64) -> Vec<u8> {
        let mut buf = sentinel_buffer(op, n, m);
        buf[..output_bytes(op, n, m)].fill(1);
        buf
    }

    #[test]
    fn check_shape_accepts_a_correct_shape_and_rejects_each_deviation() {
        let op = NativeKernelOp::SubgroupSumU32;
        let route = NativeKernelRoute::Native;
        let marker = route.marker().to_le_bytes();
        let good = good_buffer(op, 600, 0);
        assert_eq!(check_shape(op, 600, 0, route, &good, &marker), Ok(()));

        let mut untouched = good.clone();
        untouched[4..8].fill(SENTINEL_BYTE);
        assert_eq!(
            check_shape(op, 600, 0, route, &untouched, &marker),
            Err(ShapeError::OutputUntouched)
        );

        let mut tail = good.clone();
        *tail.last_mut().unwrap() = 0;
        assert_eq!(
            check_shape(op, 600, 0, route, &tail, &marker),
            Err(ShapeError::TailOverwritten)
        );

        let other = NativeKernelRoute::GpuEmulated.marker().to_le_bytes();
        assert_eq!(
            check_shape(op, 600, 0, route, &good, &other),
            Err(ShapeError::MarkerMismatch)
        );
        assert_eq!(
            check_shape(op, 600, 0, route, &good[1..], &marker),
            Err(ShapeError::BufferLength)
        );
        assert_eq!(
            check_shape(op, 600, 0, route, &good, &marker[..3]),
            Err(ShapeError::MarkerLength)
        );
    }

    #[test]
    fn check_untouched_requires_the_original_sentinel_and_zero_marker() {
        let op = NativeKernelOp::F16Fma;
        let original = sentinel_buffer(op, 5, 0);
        assert_eq!(check_untouched(op, 5, 0, &original, &[0; 4]), Ok(()));
        let mut changed = original.clone();
        changed[0] = 0;
        assert_eq!(
            check_untouched(op, 5, 0, &changed, &[0; 4]),
            Err(ShapeError::OutputUntouched)
        );
        assert_eq!(
            check_untouched(op, 5, 0, &original, &[0x4E, 0, 0, 0]),
            Err(ShapeError::MarkerMismatch)
        );
    }

    #[test]
    fn runnable_levels_are_s2_to_s6() {
        assert!(!level_is_runnable(CapabilityLevel::S0));
        assert!(!level_is_runnable(CapabilityLevel::S1));
        assert!(level_is_runnable(CapabilityLevel::S2));
        assert!(level_is_runnable(CapabilityLevel::S6));
    }
}

mod device {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    use crate::backend_cuda::CudaDeviceProvider;
    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{
        Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
    };
    use fandhe_silicon_core::error::ContractError;
    use fandhe_silicon_core::memory::{BufferHandle, BufferUsage, MemoryOps};
    use fandhe_silicon_core::parity::fallback_inputs::FALLBACK_LENGTHS;

    const LIMIT: Duration = Duration::from_secs(60);

    /// 本体を別のスレッドで流し、上限の時間で打ち切る。
    fn within(body: impl FnOnce() + Send + 'static) {
        let (sender, receiver) = mpsc::channel();
        let handle = std::thread::spawn(move || {
            body();
            let _ = sender.send(());
        });
        match receiver.recv_timeout(LIMIT) {
            Ok(()) => {
                let _ = handle.join();
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                if let Err(payload) = handle.join() {
                    std::panic::resume_unwind(payload);
                }
                panic!("the test body ended without reporting");
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                panic!("the test body did not end within {LIMIT:?}")
            }
        }
    }

    fn open() -> Box<dyn Device> {
        CudaDeviceProvider::request(DeviceRequest {
            backend: BackendKind::Cuda,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .unwrap_or_else(|e| panic!("request failed: {e:?}"))
    }

    fn buffer_with(memory: &dyn MemoryOps, bytes: &[u8]) -> BufferHandle {
        let handle = memory
            .allocate(
                bytes.len() as u64,
                BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD,
            )
            .expect("allocate");
        memory.upload(&handle, 0, bytes).expect("upload");
        handle
    }

    /// 転送で全体に届くように、長さを 4 の倍数へ `fill` で切り上げる。
    fn padded(mut bytes: Vec<u8>, fill: u8) -> Vec<u8> {
        bytes.resize(bytes.len().next_multiple_of(4), fill);
        bytes
    }

    /// 1 回の呼び出しを流し、結果に応じて形を判定する。形は切り上げの前の長さで見る。
    fn run_case(device: &dyn Device, op: NativeKernelOp, route: NativeKernelRoute, n: u64, m: u64) {
        let ops = device.native_kernels().expect("native kernel port");
        let memory = device.memory();
        let input_handles: Vec<BufferHandle> = inputs_for(op, n)
            .into_iter()
            .map(|bytes| buffer_with(memory, &padded(bytes, 0)))
            .collect();
        let inputs: Vec<&BufferHandle> = input_handles.iter().collect();
        let initial = sentinel_buffer(op, n, m);
        let output = buffer_with(memory, &padded(initial.clone(), SENTINEL_BYTE));
        let marker = buffer_with(memory, &initial_marker());
        let request = request_for(op, route, n, m);
        let result = ops.run(&request, &inputs, &output, &marker);
        let read = |h: &BufferHandle, len: usize| {
            memory
                .download_blocking(h, 0, len as u64)
                .expect("download")
        };
        let mut after = read(&output, output.size() as usize);
        let rest = after.split_off(initial.len());
        assert!(rest.iter().all(|b| *b == SENTINEL_BYTE), "{request:?}");
        let marker_after = read(&marker, 4);
        drop(inputs);
        for handle in input_handles {
            memory.free(handle);
        }
        memory.free(output);
        memory.free(marker);
        match result {
            Ok(()) => check_shape(op, n, m, route, &after, &marker_after)
                .unwrap_or_else(|e| panic!("shape check failed for {request:?}: {e:?}")),
            Err(ContractError::Unsupported { op: name, backend })
                if route == NativeKernelRoute::Native
                    && backend == BackendKind::Cuda
                    && name == op.name() =>
            {
                let level = device.query_ex(op.feature()).level;
                assert!(!level_is_runnable(level), "unsupported at level {level:?}");
                check_untouched(op, n, m, &after, &marker_after)
                    .unwrap_or_else(|e| panic!("untouched check failed for {request:?}: {e:?}"));
            }
            Err(e) => panic!("run failed for {request:?}: {e:?}"),
        }
    }

    /// 値で拒む要求は、8 つの入口のどれでも出力と印に触れない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn rejected_requests_leave_the_output_and_the_marker_untouched() {
        within(|| {
            let device = open();
            let ops = device.native_kernels().expect("native kernel port");
            let memory = device.memory();
            // 4 つの操作のどれでも、入力の長さが 4 の倍数になる `n`。
            let (n, m) = (258, 64);
            for op in [
                NativeKernelOp::F16Fma,
                NativeKernelOp::SubgroupSumU32,
                NativeKernelOp::SubgroupSumF32,
                NativeKernelOp::AtomicAdd,
            ] {
                for route in [NativeKernelRoute::Native, NativeKernelRoute::GpuEmulated] {
                    let inputs: Vec<BufferHandle> = inputs_for(op, n)
                        .iter()
                        .map(|bytes| buffer_with(memory, bytes))
                        .collect();
                    let refs: Vec<&BufferHandle> = inputs.iter().collect();
                    let output = buffer_with(memory, &sentinel_buffer(op, n, m));
                    let marker = buffer_with(memory, &initial_marker());
                    let ok = request_for(op, route, n, m);
                    let rejected = |request: &NativeKernelRequest,
                                    inputs: &[&BufferHandle],
                                    output: &BufferHandle,
                                    marker: &BufferHandle,
                                    case: &str| {
                        let got = ops.run(request, inputs, output, marker);
                        assert!(
                            matches!(got, Err(ContractError::InvalidArgument(_))),
                            "{op:?} {route:?} {case}: {got:?}"
                        );
                    };
                    let zero = NativeKernelRequest { n: 0, ..ok };
                    rejected(&zero, &refs, &output, &marker, "n = 0");
                    let over = NativeKernelRequest { n: n + 1, ..ok };
                    rejected(&over, &refs, &output, &marker, "one element over");
                    rejected(&ok, &refs[1..], &output, &marker, "one input fewer");
                    rejected(&ok, &refs, refs[0], &marker, "output is an input");
                    rejected(&ok, &refs, &output, refs[0], "marker is an input");
                    rejected(&ok, &refs, &output, &output, "marker is the output");
                    let read = |h: &BufferHandle| {
                        memory.download_blocking(h, 0, h.size()).expect("download")
                    };
                    check_untouched(op, n, m, &read(&output), &read(&marker))
                        .unwrap_or_else(|e| panic!("{op:?} {route:?}: {e:?}"));
                    drop(refs);
                    for handle in inputs {
                        memory.free(handle);
                    }
                    memory.free(output);
                    memory.free(marker);
                }
            }
        });
    }

    fn run_all_lengths(op: NativeKernelOp, route: NativeKernelRoute, m: u64) {
        within(move || {
            let device = open();
            for n in FALLBACK_LENGTHS {
                run_case(device.as_ref(), op, route, n as u64, m);
            }
        });
    }

    macro_rules! shape_test {
        ($name:ident, $op:expr, $route:expr, $m:expr) => {
            #[test]
            #[ignore = "requires a CUDA device"]
            fn $name() {
                run_all_lengths($op, $route, $m);
            }
        };
    }

    shape_test!(
        f16_fma_native_output_shape,
        NativeKernelOp::F16Fma,
        NativeKernelRoute::Native,
        0
    );
    shape_test!(
        f16_fma_gpu_emulated_output_shape,
        NativeKernelOp::F16Fma,
        NativeKernelRoute::GpuEmulated,
        0
    );
    shape_test!(
        subgroup_sum_u32_native_output_shape,
        NativeKernelOp::SubgroupSumU32,
        NativeKernelRoute::Native,
        0
    );
    shape_test!(
        subgroup_sum_u32_gpu_emulated_output_shape,
        NativeKernelOp::SubgroupSumU32,
        NativeKernelRoute::GpuEmulated,
        0
    );
    shape_test!(
        subgroup_sum_f32_native_output_shape,
        NativeKernelOp::SubgroupSumF32,
        NativeKernelRoute::Native,
        0
    );
    shape_test!(
        subgroup_sum_f32_gpu_emulated_output_shape,
        NativeKernelOp::SubgroupSumF32,
        NativeKernelRoute::GpuEmulated,
        0
    );
    shape_test!(
        atomic_add_native_m1_output_shape,
        NativeKernelOp::AtomicAdd,
        NativeKernelRoute::Native,
        1
    );
    shape_test!(
        atomic_add_native_m64_output_shape,
        NativeKernelOp::AtomicAdd,
        NativeKernelRoute::Native,
        64
    );
    shape_test!(
        atomic_add_native_m4096_output_shape,
        NativeKernelOp::AtomicAdd,
        NativeKernelRoute::Native,
        4096
    );
    shape_test!(
        atomic_add_gpu_emulated_m1_output_shape,
        NativeKernelOp::AtomicAdd,
        NativeKernelRoute::GpuEmulated,
        1
    );
    shape_test!(
        atomic_add_gpu_emulated_m64_output_shape,
        NativeKernelOp::AtomicAdd,
        NativeKernelRoute::GpuEmulated,
        64
    );
    shape_test!(
        atomic_add_gpu_emulated_m4096_output_shape,
        NativeKernelOp::AtomicAdd,
        NativeKernelRoute::GpuEmulated,
        4096
    );
}
