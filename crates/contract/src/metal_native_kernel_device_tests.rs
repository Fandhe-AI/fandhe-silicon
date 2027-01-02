//! N・G のカーネルの出力の形の試験（TASK-933 のポインタ）。
//!
//! 単体試験のビルドの中にだけ置く（投入の門が開くため）。値は比べず、出力の長さと区切り・番兵・印だけを確かめる。
//! 読み戻した印・投入の回数・出力の列を `route_evidence` の道具で照らす試験も持つ（TASK-922 のポインタ）。
//! 純粋な部品とその試験はどの OS でも流れる。device の要る試験は macOS の `device` module にあり、すべて `#[ignore]` 付き。

use std::ops::Range;

use fandhe_silicon_core::capability::CapabilityLevel;
use fandhe_silicon_core::native_kernel::{NativeKernelOp, NativeKernelRequest, NativeKernelRoute};
use fandhe_silicon_core::parity::binary16::f32_to_binary16_bits;
use fandhe_silicon_core::parity::fallback_inputs::SUBGROUP_SUM_BLOCK;
use fandhe_silicon_core::route_evidence::{
    CallCheck, CallEvidence, EvidenceTally, ReportedRoute, RunCounts,
};

/// 出力の範囲に置く番兵のバイト。
const SENTINEL_BYTE: u8 = 0xA5;
/// 出力の後ろに置く番兵の余白のバイト数（4 の倍数）。
const TAIL_BYTES: u64 = 64;
/// 走らせる 4 つの操作。
const OPS: [NativeKernelOp; 4] = [
    NativeKernelOp::F16Fma,
    NativeKernelOp::SubgroupSumU32,
    NativeKernelOp::SubgroupSumF32,
    NativeKernelOp::AtomicAdd,
];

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

/// 1 回の呼び出しの前後に読み戻した値。
#[derive(Debug, Clone)]
struct Observed {
    /// 試験が呼んだ経路。回数を入れる欄はこれで決める。
    called: NativeKernelRoute,
    /// 呼び出しが `Ok` を返したか。
    returned_ok: bool,
    /// 印のバッファの 4 バイト。
    marker: [u8; 4],
    /// この呼び出しが増やした投入の数。
    submitted: u64,
    /// 出力のバッファの全体（後ろの余白を含む）。
    buffer: Vec<u8>,
    /// `buffer` の先頭から、カーネルが書く範囲のバイト数。
    written_len: usize,
}

impl Observed {
    /// 返された経路。`Ok` なら呼んだ経路、`Err` なら経路なし。
    fn reported(&self) -> Option<ReportedRoute> {
        if !self.returned_ok {
            return None;
        }
        Some(match self.called {
            NativeKernelRoute::Native => ReportedRoute::Native,
            NativeKernelRoute::GpuEmulated => ReportedRoute::GpuEmulated,
            other => panic!("unknown route {other:?}"),
        })
    }

    /// 道具の入力に直す。出力の列は書く範囲だけで、余白は含めない。
    /// N と G は同じ MSL のソースから作るので、成果物の SHA-256 は比べられない（`None`）。
    fn evidence(&self) -> CallEvidence<'_> {
        let mut after = RunCounts::default();
        match self.called {
            NativeKernelRoute::Native => after.native = self.submitted,
            NativeKernelRoute::GpuEmulated => after.gpu_emulated = self.submitted,
            other => panic!("unknown route {other:?}"),
        }
        CallEvidence {
            marker: u32::from_le_bytes(self.marker),
            before: RunCounts::default(),
            after,
            output: &self.buffer[..self.written_len],
            artifact: None,
        }
    }

    /// 突き合わせて 1 件数える。
    fn record(&self, tally: &mut EvidenceTally) -> CallCheck {
        tally
            .record_call(self.reported(), &self.evidence(), None)
            .expect("record the call")
    }
}

/// 呼び出しの前後に取った空の投入の通し番号から、間に入った投入の数を出す。
/// 後ろの空の投入の分の 1 を引く。
fn submissions_between(before: u64, after: u64) -> u64 {
    after
        .checked_sub(before)
        .and_then(|difference| difference.checked_sub(1))
        .expect("the sequence number advances with every submission")
}

mod pure_tests {
    use super::*;
    use fandhe_silicon_core::parity::fallback_inputs::{
        ATOMIC_ADD_OUTPUT_COUNTS, FALLBACK_LENGTHS,
    };
    use fandhe_silicon_core::route_evidence;
    use fandhe_silicon_core::test_frame::{RunResult, Verdict};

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

    /// 呼び出しが `Ok` で、すべて一致する読み戻しの値。
    fn good_observed(route: NativeKernelRoute) -> Observed {
        let mut buffer = vec![SENTINEL_BYTE; 8];
        buffer[..4].fill(1);
        Observed {
            called: route,
            returned_ok: true,
            marker: route.marker().to_le_bytes(),
            submitted: 1,
            buffer,
            written_len: 4,
        }
    }

    /// 突き合わせの欄を（印、回数、出力）の順に返す。
    fn fields(observed: &Observed) -> (bool, bool, bool) {
        let check = observed.record(&mut EvidenceTally::new());
        assert_eq!(check.artifact(), None);
        (check.marker(), check.counts(), check.output())
    }

    #[test]
    fn each_read_back_value_flips_only_its_field() {
        for route in [NativeKernelRoute::Native, NativeKernelRoute::GpuEmulated] {
            let good = good_observed(route);
            assert_eq!(fields(&good), (true, true, true), "{route:?}");

            let marker = Observed {
                marker: [0; 4],
                ..good.clone()
            };
            assert_eq!(fields(&marker), (false, true, true), "{route:?}");

            for submitted in [0, 2] {
                let counts = Observed {
                    submitted,
                    ..good.clone()
                };
                assert_eq!(fields(&counts), (true, false, true), "{route:?}");
            }

            // 余白が書き換わっていても、書く範囲が番兵のままなら出力の不一致になる。
            let mut output = good.clone();
            output.buffer[..4].fill(SENTINEL_BYTE);
            output.buffer[4..].fill(0);
            assert_eq!(fields(&output), (true, true, false), "{route:?}");
        }
    }

    #[test]
    fn a_refused_call_expects_no_marker_submission_or_write() {
        let refused = Observed {
            returned_ok: false,
            marker: initial_marker(),
            submitted: 0,
            buffer: vec![SENTINEL_BYTE; 8],
            ..good_observed(NativeKernelRoute::Native)
        };
        assert_eq!(refused.reported(), None);
        assert_eq!(fields(&refused), (true, true, true));
        let submitted = Observed {
            submitted: 1,
            ..refused
        };
        assert_eq!(fields(&submitted), (true, false, true));
    }

    #[test]
    fn the_marker_of_the_other_route_is_counted_as_one_mismatch() {
        let native = good_observed(NativeKernelRoute::Native);
        let swapped = Observed {
            marker: good_observed(NativeKernelRoute::GpuEmulated).marker,
            ..native
        };
        let mut tally = EvidenceTally::new();
        swapped.record(&mut tally);
        assert_eq!((tally.mismatched(), tally.marker_mismatches()), (1, 1));
        assert_eq!(tally.run_result(), RunResult::Verdict(Verdict::Mismatch));
    }

    #[test]
    fn submissions_between_excludes_the_closing_empty_submission() {
        assert_eq!(submissions_between(3, 4), 0);
        assert_eq!(submissions_between(3, 5), 1);
    }

    #[test]
    fn sentinel_and_marker_values_agree_with_the_evidence_tool() {
        assert_eq!(SENTINEL_BYTE, route_evidence::SENTINEL_BYTE);
        assert_eq!(
            NativeKernelRoute::Native.marker(),
            route_evidence::MARKER_NATIVE
        );
        assert_eq!(
            NativeKernelRoute::GpuEmulated.marker(),
            route_evidence::MARKER_GPU_EMULATED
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

#[cfg(all(target_os = "macos", feature = "native-blocking-wait"))]
mod device {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    use crate::backend_metal::MetalDeviceProvider;
    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{
        Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
    };
    use fandhe_silicon_core::error::ContractError;
    use fandhe_silicon_core::memory::{BufferHandle, BufferUsage, MemoryOps};
    use fandhe_silicon_core::parity::fallback_inputs::FALLBACK_LENGTHS;
    use fandhe_silicon_core::test_frame::{RunResult, Verdict};

    const LIMIT: Duration = Duration::from_secs(30);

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
        MetalDeviceProvider::request(DeviceRequest {
            backend: BackendKind::Metal,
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

    /// 1 回の呼び出しを流し、結果に応じて形を判定する。
    fn run_case(device: &dyn Device, op: NativeKernelOp, route: NativeKernelRoute, n: u64, m: u64) {
        let ops = device.native_kernels().expect("native kernel port");
        let memory = device.memory();
        let input_handles: Vec<BufferHandle> = inputs_for(op, n)
            .iter()
            .map(|bytes| buffer_with(memory, bytes))
            .collect();
        let inputs: Vec<&BufferHandle> = input_handles.iter().collect();
        let initial = sentinel_buffer(op, n, m);
        let output = buffer_with(memory, &initial);
        let marker = buffer_with(memory, &initial_marker());
        let request = request_for(op, route, n, m);
        let result = ops.run(&request, &inputs, &output, &marker);
        let read = |h: &BufferHandle, len: usize| {
            memory
                .download_blocking(h, 0, len as u64)
                .expect("download")
        };
        let after = read(&output, initial.len());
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
                    && backend == BackendKind::Metal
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
    #[ignore = "requires a Metal device"]
    fn rejected_requests_leave_the_output_and_the_marker_untouched() {
        within(|| {
            let device = open();
            let ops = device.native_kernels().expect("native kernel port");
            let memory = device.memory();
            let (n, m) = (257, 64);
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

    /// 空の記録を `Device::queue()` に投入して完了まで待ち、その通し番号を返す。
    fn empty_submission(device: &dyn Device) -> u64 {
        let queue = device.queue();
        let token = queue
            .submit(queue.create_encoder(), &[])
            .expect("empty submit");
        queue
            .wait_blocking(token, None)
            .expect("wait for the empty submission");
        token.sequence
    }

    /// `n` の大きさで用意したバッファに `request` を 1 回流し、読み戻した値と戻り値を返す。
    ///
    /// `run` は同じ queue に投入して完了を待ってから戻るので、読み戻しは投入の後になる。
    /// device はこの試験だけが使うので、前後の通し番号の差にはこの呼び出しの投入だけが入る。
    fn observe_call(
        device: &dyn Device,
        request: &NativeKernelRequest,
        n: u64,
        m: u64,
    ) -> (Observed, Result<(), ContractError>) {
        let op = request.op;
        let ops = device.native_kernels().expect("native kernel port");
        let memory = device.memory();
        let input_handles: Vec<BufferHandle> = inputs_for(op, n)
            .iter()
            .map(|bytes| buffer_with(memory, bytes))
            .collect();
        let inputs: Vec<&BufferHandle> = input_handles.iter().collect();
        let initial = sentinel_buffer(op, n, m);
        let output = buffer_with(memory, &initial);
        let marker = buffer_with(memory, &initial_marker());
        let before = empty_submission(device);
        let result = ops.run(request, &inputs, &output, &marker);
        let after = empty_submission(device);
        let read = |h: &BufferHandle| memory.download_blocking(h, 0, h.size()).expect("download");
        let observed = Observed {
            called: request.route,
            returned_ok: result.is_ok(),
            marker: read(&marker).try_into().expect("a 4-byte marker"),
            submitted: submissions_between(before, after),
            buffer: read(&output),
            written_len: output_bytes(op, n, m),
        };
        drop(inputs);
        for handle in input_handles {
            memory.free(handle);
        }
        memory.free(output);
        memory.free(marker);
        (observed, result)
    }

    /// 4 操作 × 2 経路の呼び出しと、操作ごとに 1 回の断られる呼び出しを突き合わせる。
    /// 操作ごとに、`Native` の値の印だけを `GpuEmulated` で読んだ印に替えた 1 件が不一致になることも照らす。
    #[test]
    #[ignore = "requires a Metal device"]
    fn route_evidence_matches_the_values_read_back_from_the_device() {
        within(|| {
            let device = open();
            let (n, m) = (257, 64);
            let mut tally = EvidenceTally::new();
            for op in OPS {
                let mut read_back = Vec::new();
                for route in [NativeKernelRoute::Native, NativeKernelRoute::GpuEmulated] {
                    let request = request_for(op, route, n, m);
                    let (observed, result) = observe_call(device.as_ref(), &request, n, m);
                    match result {
                        Ok(()) => {}
                        Err(ContractError::Unsupported { op: name, backend })
                            if route == NativeKernelRoute::Native
                                && backend == BackendKind::Metal
                                && name == op.name() =>
                        {
                            let level = device.query_ex(op.feature()).level;
                            assert!(!level_is_runnable(level), "unsupported at level {level:?}");
                        }
                        Err(e) => panic!("run failed for {request:?}: {e:?}"),
                    }
                    let check = observed.record(&mut tally);
                    assert!(check.is_match(), "{request:?}: {check:?}");
                    // 余白は道具に渡さないので、ここで見る。
                    let shape = if observed.returned_ok {
                        check_shape(op, n, m, route, &observed.buffer, &observed.marker)
                    } else {
                        check_untouched(op, n, m, &observed.buffer, &observed.marker)
                    };
                    shape.unwrap_or_else(|e| panic!("{request:?}: {e:?}"));
                    read_back.push(observed);
                }

                // 要素数が 1 つ多い要求は、バッファが足りないので投入の前に断られる。
                let over = request_for(op, NativeKernelRoute::Native, n + 1, m);
                let (observed, result) = observe_call(device.as_ref(), &over, n, m);
                assert!(
                    matches!(result, Err(ContractError::InvalidArgument(_))),
                    "{over:?}: {result:?}"
                );
                let check = observed.record(&mut tally);
                assert!(check.is_match(), "{over:?}: {check:?}");
                check_untouched(op, n, m, &observed.buffer, &observed.marker)
                    .unwrap_or_else(|e| panic!("{over:?}: {e:?}"));

                let swapped = Observed {
                    marker: read_back[1].marker,
                    ..read_back[0].clone()
                };
                let mut injected = EvidenceTally::new();
                swapped.record(&mut injected);
                assert_eq!((injected.calls(), injected.mismatched()), (1, 1), "{op:?}");
                assert_eq!(
                    (
                        injected.marker_mismatches(),
                        injected.count_mismatches(),
                        injected.output_mismatches(),
                        injected.artifact_mismatches(),
                    ),
                    (1, 0, 0, 0),
                    "{op:?}"
                );
                assert_eq!(
                    injected.run_result(),
                    RunResult::Verdict(Verdict::Mismatch),
                    "{op:?}"
                );
            }
            assert_eq!(
                (tally.calls(), tally.matched(), tally.mismatched()),
                (12, 12, 0)
            );
            assert_eq!(tally.artifact_not_compared(), 12);
            assert_eq!(tally.run_result(), RunResult::Verdict(Verdict::Match));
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
            #[ignore = "requires a Metal device"]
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
