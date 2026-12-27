//! グループの数をバッファから読む dispatch の、device の要る試験（TASK-807 のポインタ）。
//!
//! 各試験は別のスレッドで流し、上限の時間を過ぎたら失敗とする。

use super::*;
use std::sync::mpsc;
use std::time::Duration;

/// 各試験の上限。
const LIMIT: Duration = Duration::from_secs(30);

/// 各グループが、自分の番号の語に、グループの数から作った値を足す。
const MARK: &str = "extern \"C\" __global__ void mark(unsigned int* out) { unsigned int i = blockIdx.x + gridDim.x * (blockIdx.y + gridDim.y * blockIdx.z); if (threadIdx.x == 0 && i < 64) { out[i] += 1u + gridDim.x + 10u * gridDim.y + 100u * gridDim.z; } }";

/// `out` の先頭の 3 語にグループの数を書く。
const WRITE: &str = "extern \"C\" __global__ void write_groups(unsigned int* out, unsigned int x, unsigned int y, unsigned int z) { if (blockIdx.x == 0) { out[0] = x; out[1] = y; out[2] = z; } }";

fn within(body: impl FnOnce() + Send + 'static) {
    let (sender, receiver) = mpsc::channel();
    let handle = std::thread::spawn(move || {
        body();
        let _ = sender.send(());
    });
    match receiver.recv_timeout(LIMIT) {
        Ok(()) => handle.join().expect("join"),
        Err(mpsc::RecvTimeoutError::Disconnected) => match handle.join() {
            Err(payload) => std::panic::resume_unwind(payload),
            Ok(()) => panic!("the test body ended without reporting"),
        },
        Err(mpsc::RecvTimeoutError::Timeout) => {
            panic!("the test body did not end within {LIMIT:?}")
        }
    }
}

fn device() -> CudaDevice {
    open_device(DeviceRequest {
        backend: BACKEND,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    })
    .expect("CUDA device")
}

fn pipeline(d: &CudaDevice, source: &str, entry_point: &str, slots: Vec<u32>) -> PipelineHandle {
    let input = PipelineInput::CudaC {
        source,
        entry_point,
    };
    d.create_pipeline(input, &BindingLayout::new(slots))
        .expect("pipeline")
}

/// `words` を書いた、束縛にもグループの数にも使える一時資源。
fn transient(d: &CudaDevice, words: &[u32]) -> BufferHandle {
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    let handle = d
        .allocate_transient(bytes.len() as u64, usage())
        .expect("transient");
    d.upload(&handle, 0, &bytes).expect("upload");
    handle
}

fn usage() -> BufferUsage {
    BufferUsage::STORAGE | BufferUsage::INDIRECT | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
}

/// `words` を書いた、束縛にもグループの数にも使えるバッファ。
fn buffer(d: &CudaDevice, words: &[u32]) -> BufferHandle {
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    let handle = d.allocate(bytes.len() as u64, usage()).expect("allocate");
    d.upload(&handle, 0, &bytes).expect("upload");
    handle
}

fn read(d: &CudaDevice, handle: &BufferHandle) -> Vec<u32> {
    let bytes = d
        .download_blocking(handle, 0, handle.size())
        .expect("download");
    let (words, rest) = bytes.as_chunks::<4>();
    assert!(rest.is_empty());
    words.iter().map(|w| u32::from_le_bytes(*w)).collect()
}

fn mark_indirect(
    d: &CudaDevice,
    encoder: &mut CommandEncoder,
    mark: &PipelineHandle,
    out: &BufferHandle,
    groups: &BufferHandle,
    offset: u64,
) {
    d.dispatch_indirect_ex(
        encoder,
        mark,
        &[Binding::new(0, out, 0)],
        &[],
        groups,
        offset,
        [4, 1, 1],
        &[],
    )
    .expect("dispatch_indirect_ex");
}

fn write_groups(
    d: &CudaDevice,
    encoder: &mut CommandEncoder,
    write: &PipelineHandle,
    out: &BufferHandle,
    [x, y, z]: [u32; 3],
) {
    let words = [x, y, z].map(u32::to_le_bytes);
    let consts = [
        ConstantBinding::new(1, &words[0]),
        ConstantBinding::new(2, &words[1]),
        ConstantBinding::new(3, &words[2]),
    ];
    d.dispatch_ex(
        encoder,
        write,
        &[Binding::new(0, out, 0)],
        &consts,
        [1, 1, 1],
        [1, 1, 1],
        &[],
    )
    .expect("dispatch_ex");
}

/// バッファに置いた数の dispatch の出力が、同じ数を直接渡した dispatch の出力と一致する。開始位置は先頭と末尾の両方。
#[test]
#[ignore = "requires a CUDA device"]
fn an_indirect_dispatch_writes_the_same_output_as_a_direct_one() {
    within(|| {
        let d = device();
        let mark = pipeline(&d, MARK, "mark", vec![0]);
        for dims in [[3, 1, 1], [2, 3, 1], [2, 2, 4]] {
            let direct = buffer(&d, &[0; 64]);
            let mut e = d.create_encoder();
            d.dispatch_ex(
                &mut e,
                &mark,
                &[Binding::new(0, &direct, 0)],
                &[],
                dims,
                [4, 1, 1],
                &[],
            )
            .expect("dispatch_ex");
            d.submit(e, &[]).expect("submit");
            let expected = read(&d, &direct);
            assert_ne!(expected, [0; 64]);
            let [x, y, z] = dims;
            for (words, offset) in [(vec![x, y, z, 9, 9], 0), (vec![9, 9, x, y, z], 8)] {
                let groups = buffer(&d, &words);
                let out = buffer(&d, &[0; 64]);
                let mut e = d.create_encoder();
                mark_indirect(&d, &mut e, &mark, &out, &groups, offset);
                d.submit(e, &[]).expect("submit");
                assert_eq!(read(&d, &out), expected, "{dims:?} at {offset}");
                assert_eq!(read(&d, &groups), words);
            }
        }
    });
}

/// 同じ記録先の前の dispatch が書いた数を、続く 2 つの dispatch がそれぞれ読む。
#[test]
#[ignore = "requires a CUDA device"]
fn each_indirect_dispatch_reads_the_groups_written_just_before_it() {
    within(|| {
        let d = device();
        let mark = pipeline(&d, MARK, "mark", vec![0]);
        let write = pipeline(&d, WRITE, "write_groups", vec![0, 1, 2, 3]);
        let groups = buffer(&d, &[9; 3]);
        let outs = [buffer(&d, &[0; 64]), buffer(&d, &[0; 64])];
        let mut e = d.create_encoder();
        for (out, dims) in outs.iter().zip([[2, 1, 1], [5, 1, 1]]) {
            write_groups(&d, &mut e, &write, &groups, dims);
            mark_indirect(&d, &mut e, &mark, out, &groups, 0);
        }
        d.submit(e, &[]).expect("submit");
        for (out, x) in outs.iter().zip([2_usize, 5]) {
            let mut expected = [0; 64];
            expected[..x].fill(111 + x as u32);
            assert_eq!(read(&d, out), expected, "{x}");
        }
    });
}

/// 同じ dispatch が自分のグループの数を書き換えても、書き換える前の数で走る。
#[test]
#[ignore = "requires a CUDA device"]
fn a_dispatch_that_overwrites_its_own_groups_uses_the_initial_values() {
    within(|| {
        let d = device();
        let mark = pipeline(&d, MARK, "mark", vec![0]);
        let mut words = [0; 64];
        words[..3].copy_from_slice(&[4, 1, 1]);
        let shared = buffer(&d, &words);
        let mut e = d.create_encoder();
        mark_indirect(&d, &mut e, &mark, &shared, &shared, 0);
        d.submit(e, &[]).expect("submit");
        words[..4].iter_mut().for_each(|w| *w += 115);
        assert_eq!(read(&d, &shared), words);
    });
}

/// 0 と、上限を 1 超える次元のある数は何も実行せず、エラーも返さない。後ろの dispatch は走る。
#[test]
#[ignore = "requires a CUDA device"]
fn zero_or_too_many_groups_run_nothing_and_later_work_still_runs() {
    within(|| {
        let d = device();
        let mark = pipeline(&d, MARK, "mark", vec![0]);
        let max = d.limits().max_dispatch_dims;
        let after = buffer(&d, &[1, 1, 1]);
        for dims in [
            [0, 1, 1],
            [1, 0, 1],
            [1, 1, 0],
            [max[0] + 1, 1, 1],
            [1, max[1] + 1, 1],
            [1, 1, max[2] + 1],
        ] {
            let groups = buffer(&d, &dims);
            let skipped = buffer(&d, &[0; 64]);
            let out = buffer(&d, &[0; 64]);
            let mut e = d.create_encoder();
            mark_indirect(&d, &mut e, &mark, &skipped, &groups, 0);
            mark_indirect(&d, &mut e, &mark, &out, &after, 0);
            let token = d.submit(e, &[]).expect("submit");
            d.wait_blocking(token, None).expect("wait");
            assert_eq!(read(&d, &skipped), [0; 64], "{dims:?}");
            assert_eq!(read(&d, &out)[..2], [112, 0], "{dims:?}");
        }
    });
}

/// 記録の時点の拒否は記録先を変えない。投入の前の `free` は、投入で何も積まずに拒む。
#[test]
#[ignore = "requires a CUDA device"]
fn bad_arguments_are_rejected_without_recording_or_launching() {
    within(|| {
        let (d, other) = (device(), device());
        let mark = pipeline(&d, MARK, "mark", vec![0]);
        let out = buffer(&d, &[0; 64]);
        let groups = buffer(&d, &[1, 1, 1]);
        let foreign = buffer(&other, &[1, 1, 1]);
        let plain = d.allocate(12, BufferUsage::STORAGE).expect("allocate");
        let mut e = d.create_encoder();
        let mut reject = |indirect: &BufferHandle, offset| {
            d.dispatch_indirect_ex(
                &mut e,
                &mark,
                &[Binding::new(0, &out, 0)],
                &[],
                indirect,
                offset,
                [4, 1, 1],
                &[],
            )
        };
        assert_eq!(reject(&foreign, 1), Err(ContractError::DeviceMismatch));
        for (indirect, offset, word) in [
            (&groups, 2, "not a multiple of 4"),
            (&groups, 4, "exceeds allocation length"),
            (&plain, 0, "INDIRECT"),
        ] {
            match reject(indirect, offset) {
                Err(ContractError::InvalidArgument(msg)) => assert!(msg.contains(word), "{msg}"),
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(d.open.lock()[&e.__backend_id()].len(), 0);
        mark_indirect(&d, &mut e, &mark, &out, &groups, 0);
        d.free(groups);
        assert_eq!(
            d.submit(e, &[]).err(),
            Some(ContractError::InvalidArgument(
                "the indirect arguments buffer was freed before submit".into()
            ))
        );
        assert_eq!(read(&d, &out), [0; 64]);
    });
}

/// 仕込んだ門は自分の投入の中では待たれず、投入は `Pending` のまま戻る。閉じた門の後ろの投入は、門の上限で戻る。
#[cfg(feature = "fault-injection")]
#[test]
#[ignore = "requires a CUDA device"]
fn an_armed_gate_does_not_block_its_own_submission() {
    within(|| {
        let d = device();
        let mark = pipeline(&d, MARK, "mark", vec![0]);
        let groups = buffer(&d, &[1, 1, 1]);
        let out = buffer(&d, &[0; 64]);
        let submit = || {
            let mut e = d.create_encoder();
            mark_indirect(&d, &mut e, &mark, &out, &groups, 0);
            d.submit(e, &[]).expect("submit")
        };
        d.arm_gate().expect("arm");
        let start = std::time::Instant::now();
        let first = submit();
        assert!(start.elapsed() < GATE_EXPIRY / 2, "{:?}", start.elapsed());
        assert_eq!(d.poll(first), CompletionState::Pending);
        let second = submit();
        d.open_gate().expect("open");
        d.wait_blocking(second, None).expect("wait");
        assert_eq!(read(&d, &out)[..2], [224, 0]);
    });
}

/// 読み戻しの失敗は握りつぶさずに返し、その dispatch は走らない。
#[test]
#[ignore = "requires a CUDA device"]
fn a_failed_read_of_the_groups_is_returned() {
    within(|| {
        let d = device();
        let mark = pipeline(&d, MARK, "mark", vec![0]);
        let groups = buffer(&d, &[1, 1, 1]);
        let out = buffer(&d, &[0; 64]);
        let mut e = d.create_encoder();
        mark_indirect(&d, &mut e, &mark, &out, &groups, 0);
        d.injection.arm(
            "memcpy_dtoh",
            cudarc::driver::sys::CUresult::CUDA_ERROR_INVALID_VALUE,
        );
        assert!(matches!(
            d.submit(e, &[]),
            Err(ContractError::BackendFailure {
                op: "memcpy_dtoh",
                ..
            })
        ));
        assert_eq!(read(&d, &out), [0; 64]);
    });
}

/// 一時資源をグループの数のバッファにする。束縛と同じ領域の先頭でない場所でも、そのバッファの先頭から開始位置を数え、
/// 範囲はそのバッファの長さで照らす。
#[test]
#[ignore = "requires a CUDA device"]
fn a_transient_groups_buffer_is_read_from_its_own_place() {
    within(|| {
        let d = device();
        let mark = pipeline(&d, MARK, "mark", vec![0]);
        let first = transient(&d, &[9; 16]);
        let groups = transient(&d, &[9, 9, 3, 1, 1]);
        let out = transient(&d, &[0; 64]);
        assert!(d.lock().map[&groups.__backend_id()].slice.is_placed());
        let mut e = d.create_encoder();
        let past = d.dispatch_indirect_ex(
            &mut e,
            &mark,
            &[Binding::new(0, &out, 0)],
            &[],
            &groups,
            12,
            [4, 1, 1],
            &[],
        );
        assert!(matches!(past, Err(ContractError::InvalidArgument(_))));
        mark_indirect(&d, &mut e, &mark, &out, &groups, 8);
        d.submit(e, &[]).expect("submit");
        let mut expected = [0; 64];
        expected[..3].fill(114);
        assert_eq!(read(&d, &out), expected);
        assert_eq!(read(&d, &first), [9; 16]);
    });
}

/// 投入が終わる前に手放した一時資源のグループの数のバッファは、束縛と同じく、終わるまで保留する。
#[cfg(feature = "fault-injection")]
#[test]
#[ignore = "requires a CUDA device"]
fn a_transient_groups_buffer_is_held_until_its_submission_completes() {
    within(|| {
        let d = device();
        let mark = pipeline(&d, MARK, "mark", vec![0]);
        let groups = transient(&d, &[1, 1, 1]);
        let out = buffer(&d, &[0; 64]);
        let mut e = d.create_encoder();
        mark_indirect(&d, &mut e, &mark, &out, &groups, 0);
        d.arm_gate().expect("arm");
        let token = d.submit(e, &[]).expect("submit");
        d.free(groups);
        assert_eq!(d.pending_release_count(), Some(1));
        d.open_gate().expect("open");
        d.wait_blocking(token, None).expect("wait");
        assert_eq!(d.poll(token), CompletionState::Complete);
        assert_eq!(d.pending_release_count(), Some(0));
    });
}
