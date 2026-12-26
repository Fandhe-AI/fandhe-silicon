//! グループの数をバッファから読む dispatch の、Metal の device に触る試験（TASK-777 のポインタ）。どの試験も ignore 属性付き。

#[cfg(feature = "fault-injection")]
use super::super::GATE_EXPIRY;
use super::*;
use fandhe_silicon_core::execution::{Binding, ConstantBinding};
use std::time::{Duration, Instant};

/// `mark` は、各グループが自分の番号の語に、グループの数から作った値を足す。`count` は、各スレッドが先頭の語に 1 を足す。
/// `write_groups` は、`out` の先頭の 3 語にグループの数を書く。`overwrite` は、各グループが自分の番号の語を 7 にする。
const MSL: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    kernel void mark(device atomic_uint* out [[buffer(0)]], uint3 g [[threadgroup_position_in_grid]], uint3 n [[threadgroups_per_grid]], uint i [[thread_index_in_threadgroup]]) {\n\
        uint at = g.x + n.x * (g.y + n.y * g.z);\n\
        if (i == 0 && at < 64) { atomic_fetch_add_explicit(out + at, 1 + n.x + 10 * n.y + 100 * n.z, memory_order_relaxed); }\n\
    }\n\
    kernel void count(device atomic_uint* out [[buffer(0)]]) { atomic_fetch_add_explicit(out, 1, memory_order_relaxed); }\n\
    kernel void write_groups(device packed_uint3* out [[buffer(0)]], constant packed_uint3& groups [[buffer(1)]]) { out[0] = groups; }\n\
    kernel void overwrite(device uint* out [[buffer(0)]], uint3 g [[threadgroup_position_in_grid]], uint i [[thread_index_in_threadgroup]]) {\n\
        if (i == 0 && g.x < 8) { out[g.x] = 7; }\n\
    }\n";

/// 完了を待つ上限。
const LIMIT: Duration = Duration::from_secs(10);

fn device_with_dims(max_dispatch_dims: [u32; 3]) -> MetalDevice {
    let device = MTLCreateSystemDefaultDevice().expect("default device");
    let queue = device.newCommandQueue().expect("queue");
    MetalDevice::new(
        __backend_next_device_id().expect("id"),
        take_next(&NEXT_GENERATION).expect("generation"),
        String::new(),
        LimitsTable {
            max_buffer_bytes: 1 << 20,
            max_dispatch_dims,
            max_texture_size: MAX_TEXTURE_SIZE,
        },
        device,
        queue,
    )
}

fn device() -> MetalDevice {
    device_with_dims([u32::MAX; 3])
}

fn pipeline(d: &MetalDevice, entry_point: &str, slots: Vec<u32>) -> PipelineHandle {
    let input = PipelineInput::Msl {
        source: MSL,
        entry_point,
    };
    d.create_pipeline(input, &BindingLayout::new(slots))
        .expect("create_pipeline")
}

/// `words` を書いた、束縛にもグループの数にも使えるバッファ。
fn buffer(d: &MetalDevice, words: &[u32]) -> BufferHandle {
    let usage =
        BufferUsage::STORAGE | BufferUsage::INDIRECT | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    let handle = d.allocate(bytes.len() as u64, usage).expect("allocate");
    d.upload(&handle, 0, &bytes).expect("upload");
    handle
}

fn read(d: &MetalDevice, handle: &BufferHandle) -> Vec<u32> {
    let bytes = d
        .read_range("download_blocking", handle, 0, handle.size())
        .expect("read_range");
    let (words, rest) = bytes.as_chunks::<4>();
    assert!(rest.is_empty());
    words.iter().map(|w| u32::from_le_bytes(*w)).collect()
}

fn wait(d: &MetalDevice, token: SubmitToken) {
    let started = Instant::now();
    loop {
        match d.poll(token) {
            CompletionState::Pending => {}
            state => {
                assert_eq!(state, CompletionState::Complete);
                return;
            }
        }
        assert!(started.elapsed() < LIMIT, "the submission did not complete");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn submit_and_wait(d: &MetalDevice, encoder: CommandEncoder) {
    wait(d, d.submit(encoder, &[]).expect("submit"));
}

/// slot 0 に `out` を束縛し、グループの数を `groups` の `offset` から読む dispatch を記録する。
fn indirect(
    d: &MetalDevice,
    encoder: &mut CommandEncoder,
    pipeline: &PipelineHandle,
    out: &BufferHandle,
    groups: &BufferHandle,
    offset: u64,
) -> Result<(), ContractError> {
    d.dispatch_indirect_ex(
        encoder,
        pipeline,
        &[Binding::new(0, out, 0)],
        &[],
        groups,
        offset,
        [4, 1, 1],
        &[],
    )
}

fn direct(
    d: &MetalDevice,
    encoder: &mut CommandEncoder,
    pipeline: &PipelineHandle,
    out: &BufferHandle,
    dims: [u32; 3],
) {
    let bindings = [Binding::new(0, out, 0)];
    d.dispatch_ex(encoder, pipeline, &bindings, &[], dims, [4, 1, 1], &[])
        .expect("dispatch_ex");
}

fn write_groups(
    d: &MetalDevice,
    encoder: &mut CommandEncoder,
    pipeline: &PipelineHandle,
    out: &BufferHandle,
    dims: [u32; 3],
) {
    let bytes: Vec<u8> = dims.iter().flat_map(|w| w.to_le_bytes()).collect();
    d.dispatch_ex(
        encoder,
        pipeline,
        &[Binding::new(0, out, 0)],
        &[ConstantBinding::new(1, &bytes)],
        [1, 1, 1],
        [1, 1, 1],
        &[],
    )
    .expect("dispatch_ex");
}

/// バッファに置いた数の dispatch の出力が、同じ数を直接渡した dispatch の出力と一致する。開始位置は先頭と末尾の両方。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn an_indirect_dispatch_writes_the_same_output_as_a_direct_one() {
    let d = device();
    let mark = pipeline(&d, "mark", vec![0]);
    for dims in [[3, 1, 1], [2, 3, 1], [2, 2, 4]] {
        let expected = buffer(&d, &[0; 64]);
        let mut e = d.create_encoder();
        direct(&d, &mut e, &mark, &expected, dims);
        submit_and_wait(&d, e);
        let expected = read(&d, &expected);
        assert_ne!(expected, [0; 64]);
        let [x, y, z] = dims;
        for (words, offset) in [(vec![x, y, z, 9, 9], 0), (vec![9, 9, x, y, z], 8)] {
            let groups = buffer(&d, &words);
            let out = buffer(&d, &[0; 64]);
            let mut e = d.create_encoder();
            indirect(&d, &mut e, &mark, &out, &groups, offset).expect("dispatch_indirect_ex");
            submit_and_wait(&d, e);
            assert_eq!(read(&d, &out), expected, "{dims:?} at {offset}");
            assert_eq!(read(&d, &groups), words);
        }
    }
}

/// どの軸も、65,535 を超える数で、直接の dispatch と同じ数のスレッドが走る。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn more_than_65535_groups_run_like_a_direct_dispatch() {
    let d = device();
    let count = pipeline(&d, "count", vec![0]);
    for dims in [[65_537, 1, 1], [1, 65_537, 1], [1, 1, 65_537]] {
        let groups = buffer(&d, &dims);
        let outs = [buffer(&d, &[0]), buffer(&d, &[0])];
        let mut e = d.create_encoder();
        direct(&d, &mut e, &count, &outs[0], dims);
        indirect(&d, &mut e, &count, &outs[1], &groups, 0).expect("dispatch_indirect_ex");
        submit_and_wait(&d, e);
        for out in &outs {
            assert_eq!(read(&d, out), [4 * 65_537], "{dims:?}");
        }
    }
}

/// 同じ記録先の前の dispatch が書いた数を、続く dispatch がそれぞれ読む。待たずに続けた次の投入も同じ。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn each_indirect_dispatch_reads_the_groups_written_just_before_it() {
    let d = device();
    let mark = pipeline(&d, "mark", vec![0]);
    let write = pipeline(&d, "write_groups", vec![0, 1]);
    let groups = buffer(&d, &[9; 3]);
    let outs = [2_u32, 5, 3].map(|x| (x, buffer(&d, &[0; 64])));
    let mut first = d.create_encoder();
    for (x, out) in &outs[..2] {
        write_groups(&d, &mut first, &write, &groups, [*x, 1, 1]);
        indirect(&d, &mut first, &mark, out, &groups, 0).expect("dispatch_indirect_ex");
    }
    write_groups(&d, &mut first, &write, &groups, [3, 1, 1]);
    let mut second = d.create_encoder();
    indirect(&d, &mut second, &mark, &outs[2].1, &groups, 0).expect("dispatch_indirect_ex");
    d.submit(first, &[]).expect("submit");
    submit_and_wait(&d, second);
    for (x, out) in &outs {
        let mut expected = [0; 64];
        expected[..*x as usize].fill(111 + x);
        assert_eq!(read(&d, out), expected, "{x}");
    }
}

/// 同じ dispatch が自分のグループの数を書き換えても、書き換える前の数で走る。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_dispatch_that_overwrites_its_own_groups_uses_the_initial_values() {
    let d = device();
    let overwrite = pipeline(&d, "overwrite", vec![0]);
    let shared = buffer(&d, &[5, 1, 1, 0, 0, 0, 0, 0]);
    let mut e = d.create_encoder();
    indirect(&d, &mut e, &overwrite, &shared, &shared, 0).expect("dispatch_indirect_ex");
    submit_and_wait(&d, e);
    assert_eq!(read(&d, &shared), [7, 7, 7, 7, 7, 0, 0, 0]);
}

/// 0 の次元のある数は何も実行せず、エラーも返さない。後ろの dispatch は走る。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn zero_groups_run_nothing_and_later_work_still_runs() {
    let d = device();
    let count = pipeline(&d, "count", vec![0]);
    let one = buffer(&d, &[1, 1, 1]);
    for dims in [[0, 1, 1], [1, 0, 1], [1, 1, 0], [0, 0, 0], [0, u32::MAX, 1]] {
        let groups = buffer(&d, &dims);
        let (skipped, out) = (buffer(&d, &[0]), buffer(&d, &[0]));
        let mut e = d.create_encoder();
        indirect(&d, &mut e, &count, &skipped, &groups, 0).expect("dispatch_indirect_ex");
        indirect(&d, &mut e, &count, &out, &one, 0).expect("dispatch_indirect_ex");
        submit_and_wait(&d, e);
        assert_eq!(read(&d, &skipped), [0], "{dims:?}");
        assert_eq!(read(&d, &out), [4], "{dims:?}");
    }
}

/// 記録の時点の拒否は記録先を変えない。投入の前の `free` は、投入で何も積まずに拒む。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn bad_arguments_are_rejected_without_recording_or_submitting() {
    let (d, other) = (device(), device());
    let count = pipeline(&d, "count", vec![0]);
    let out = buffer(&d, &[0]);
    let groups = buffer(&d, &[1, 1, 1]);
    let foreign = buffer(&other, &[1, 1, 1]);
    let plain = d.allocate(12, BufferUsage::STORAGE).expect("allocate");
    let copy_of = |id, size| {
        let usage = BufferUsage::INDIRECT;
        BufferHandle::__backend_new(d.current_generation(), id, d.id, size, usage)
    };
    let oversized = copy_of(groups.__backend_id(), 64);
    let unknown = copy_of(u64::MAX, 12);
    let mut e = d.create_encoder();
    assert_eq!(
        indirect(&d, &mut e, &count, &out, &foreign, 1),
        Err(ContractError::DeviceMismatch)
    );
    for (buffer, offset, word) in [
        (&groups, 2, "not a multiple of 4"),
        (&groups, 4, "exceeds allocation length"),
        (&oversized, 4, "size does not match the buffer length"),
        (&unknown, 0, "not in this device's table"),
        (&plain, 0, "INDIRECT"),
    ] {
        match indirect(&d, &mut e, &count, &out, buffer, offset) {
            Err(ContractError::InvalidArgument(msg)) => assert!(msg.contains(word), "{msg}"),
            other => panic!("{word}: {other:?}"),
        }
    }
    assert_eq!(d.open.lock()[&e.__backend_id()].len(), 0);
    indirect(&d, &mut e, &count, &out, &groups, 0).expect("dispatch_indirect_ex");
    d.free(groups);
    let before = d.test_submitted_count();
    assert_eq!(
        d.submit(e, &[]).err(),
        Some(ContractError::InvalidArgument(
            "the indirect arguments buffer was freed before submit".into()
        ))
    );
    assert_eq!(d.test_submitted_count(), before);
    assert_eq!(read(&d, &out), [0]);
}

/// どれかの次元の上限が `u32::MAX` でない device では、上限の内側の数でも記録しない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_device_with_a_smaller_limit_does_not_record_an_indirect_dispatch() {
    let d = device_with_dims([u32::MAX, 65_535, u32::MAX]);
    let count = pipeline(&d, "count", vec![0]);
    let (out, groups) = (buffer(&d, &[0]), buffer(&d, &[1, 1, 1]));
    let mut e = d.create_encoder();
    assert_eq!(
        indirect(&d, &mut e, &count, &out, &groups, 0),
        Err(ContractError::Unsupported {
            op: "dispatch_indirect_ex",
            backend: BACKEND,
        })
    );
    assert_eq!(d.open.lock()[&e.__backend_id()].len(), 0);
}

/// 終わっていない投入のグループの数のバッファは、書き込めず、読み戻しの待ちの間は記録に使えず、解放しても終わるまで手放されない。
#[cfg(feature = "fault-injection")]
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn the_groups_buffer_is_in_use_until_the_submission_ends() {
    let d = device();
    let count = pipeline(&d, "count", vec![0]);
    let (out, groups) = (buffer(&d, &[0]), buffer(&d, &[2, 1, 1]));
    let mut e = d.create_encoder();
    indirect(&d, &mut e, &count, &out, &groups, 0).expect("dispatch_indirect_ex");
    d.arm_gate().expect("arm_gate");
    let started = Instant::now();
    let token = d.submit(e, &[]).expect("submit");
    match d.upload(&groups, 0, &[0; 12]) {
        Err(ContractError::InvalidArgument(msg)) => {
            assert!(msg.contains("in use by an unfinished submission"), "{msg}")
        }
        other => panic!("{other:?}"),
    }
    let reads = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&reads);
    d.download_async(
        &groups,
        0,
        12,
        Box::new(move |read| sink.lock().expect("sink").push(read)),
    );
    assert!(reads.lock().expect("reads").is_empty());
    let mut next = d.create_encoder();
    assert_eq!(
        indirect(&d, &mut next, &count, &out, &groups, 0),
        Err(ContractError::InvalidArgument(PENDING_READ.into()))
    );
    d.free(groups);
    assert_eq!(reads.lock().expect("reads").len(), 1);
    assert_eq!(d.pending_release_count(), Some(1));
    assert_eq!(d.poll(token), CompletionState::Pending);
    assert!(started.elapsed() < GATE_EXPIRY / 2);
    d.open_gate().expect("open_gate");
    wait(&d, token);
    assert_eq!(d.pending_release_count(), Some(0));
    assert_eq!(read(&d, &out), [8]);
}
