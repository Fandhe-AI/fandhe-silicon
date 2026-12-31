//! `CpuVisible` の置き場（ページロックしたホストのメモリ）を CUDA の device で照らす試験（TASK-1816 のポインタ）。
//! どの試験も ignore 属性付き。番地の値は出力しない。

use super::dispatch_device_tests::{SCALE, pipeline, read_floats, within};
use super::host_memory::HostMemory;
use super::*;
use fandhe_silicon_core::launch_attributes::LaunchAttributes;
use std::sync::mpsc::channel;

fn open() -> CudaDevice {
    open_device(DeviceRequest {
        backend: BACKEND,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    })
    .expect("CUDA device")
}

fn usage() -> BufferUsage {
    BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
}

fn descriptor(byte_len: u64, usage: BufferUsage) -> AllocationDescriptor {
    AllocationDescriptor::new(byte_len, usage, MemoryPlacement::CpuVisible)
}

/// write-combined の指定の両方の値。
const WRITE_COMBINED: [bool; 2] = [false, true];

fn allocate(
    d: &CudaDevice,
    byte_len: u64,
    usage: BufferUsage,
    write_combined: bool,
) -> BufferHandle {
    d.allocate_placed(&descriptor(byte_len, usage).with_write_combined(write_combined))
        .expect("CPU-visible")
}

/// 解放は印の完了の後なので、同期してから回収の点を通す。
fn settle(d: &CudaDevice) {
    d.stream.synchronize().expect("synchronize");
    d.release_cached_memory().expect("release");
    assert_eq!(d.pending_release_count(), Some(0));
}

fn returned(d: &CudaDevice) -> u64 {
    d.returned_buffers.load(Ordering::SeqCst)
}

/// 確保を読む。
fn with_memory<R>(d: &CudaDevice, h: &BufferHandle, f: impl FnOnce(&HostMemory) -> R) -> R {
    match &*d.lock().map[&h.__backend_id()].slice {
        BufferMemory::Host(memory) => f(memory),
        _ => panic!("not a host allocation"),
    }
}

/// 確保のときの指定が下位の API に届き、`is_write_combined` が同じ値を返す。device の番地とホストの番地が同じかは
/// 決まりとせず、出力だけにする。
#[test]
#[ignore = "requires a CUDA device"]
fn the_driver_reports_the_flags_each_allocation_was_given() {
    use cudarc::driver::sys::{self, CUdevice_attribute as Attr};
    let d = open();
    let read = |attr| d.stream.context().attribute(attr).expect("attribute");
    let seen = WRITE_COMBINED.map(|write_combined| {
        let buffer = allocate(&d, 4096, usage(), write_combined);
        let (flags, same_address) = with_memory(&d, &buffer, |memory| {
            (memory.driver_flags(), memory.shares_the_host_address())
        });
        let answer = d.is_write_combined(&buffer);
        d.free(buffer);
        (flags, same_address, answer)
    });
    println!(
        "can_map_host_memory={} unified_addressing={} [plain, write-combined](flags, same address, query)={seen:?}",
        read(Attr::CU_DEVICE_ATTRIBUTE_CAN_MAP_HOST_MEMORY),
        read(Attr::CU_DEVICE_ATTRIBUTE_UNIFIED_ADDRESSING),
    );
    for (write_combined, (flags, same_address, answer)) in WRITE_COMBINED.into_iter().zip(seen) {
        assert_eq!(answer, Ok(write_combined));
        assert!(same_address.is_ok());
        let flags = flags.expect("cuMemHostGetFlags");
        assert_ne!(flags & sys::CU_MEMHOSTALLOC_DEVICEMAP, 0);
        let bit = flags & sys::CU_MEMHOSTALLOC_WRITECOMBINED;
        assert_eq!(bit != 0, write_combined);
    }
    settle(&d);
}

/// 確保は 0 で始まり、`upload` と読み戻しが往復し、`free` で再利用の一覧に入らない。
#[test]
#[ignore = "requires a CUDA device"]
fn a_cpu_visible_allocation_is_zeroed_readable_and_never_pooled() {
    let d = open();
    for write_combined in WRITE_COMBINED {
        let buffer = allocate(&d, 4096, usage(), write_combined);
        assert_eq!(d.download_blocking(&buffer, 0, 4096), Ok(vec![0; 4096]));
        d.upload(&buffer, 4, &[7, 8, 9, 10]).expect("upload");
        assert_eq!(
            d.download_blocking(&buffer, 0, 12),
            Ok(vec![0, 0, 0, 0, 7, 8, 9, 10, 0, 0, 0, 0])
        );
        let pooled = d.lock().pool.entries;
        d.free(buffer);
        assert_eq!(d.lock().pool.entries, pooled);
        settle(&d);
    }
}

/// `src` から `peer`・`other` を通って `dst` へ写した値と、クリアの値と、破棄で手放すこと。`src` だけ `Unified` でもよい。
fn copies_clears_and_destroys(
    d: &CudaDevice,
    src: BufferHandle,
    other: BufferHandle,
    write_combined: bool,
) {
    let [peer, dst] = [(); 2].map(|()| allocate(d, 64, usage(), write_combined));
    d.upload(&src, 0, &[5; 64]).expect("upload");
    let mut e = d.create_encoder();
    for (from, to) in [(&src, &peer), (&peer, &other), (&other, &dst)] {
        assert_eq!(d.copy_buffer_to_buffer(&mut e, from, 0, to, 0, 64), Ok(()));
    }
    assert_eq!(d.clear_buffer(&mut e, &peer, 0, 32), Ok(()));
    // 門で止めた投入を待たせて、登録した読み戻しの転送を、device の stream とは別の stream に積ませる。門の無いビルドでは、
    // 投入が先に終わっていれば device の stream で読む。
    #[cfg(feature = "fault-injection")]
    assert_eq!(d.arm_gate(), Ok(()));
    let token = d.submit(e, &[]).expect("submit");
    let (sender, receiver) = channel();
    d.download_async(
        &dst,
        0,
        64,
        Box::new(move |bytes| sender.send(bytes).expect("send")),
    );
    #[cfg(feature = "fault-injection")]
    assert_eq!(d.open_gate(), Ok(()));
    assert_eq!(d.wait_blocking(token, None), Ok(()));
    assert_eq!(receiver.try_recv(), Ok(Ok(vec![5; 64])));
    assert_eq!(d.download_blocking(&other, 0, 64), Ok(vec![5; 64]));
    let mut cleared = vec![0; 32];
    cleared.resize(64, 5);
    assert_eq!(d.download_blocking(&peer, 0, 64), Ok(cleared));

    d.destroy(other);
    settle(d);
    let (before, pooled) = (returned(d), d.lock().pool.entries);
    for buffer in [src, peer, dst] {
        d.destroy(buffer);
    }
    assert_eq!(d.lock().pool.entries, pooled);
    settle(d);
    assert_eq!(returned(d) - before, 3);
}

/// `CpuVisible` のバッファを、`CpuVisible` どうしと device のメモリとの間のコピー・クリア・破棄に通す。
#[test]
#[ignore = "requires a CUDA device"]
fn a_cpu_visible_buffer_is_copied_cleared_and_destroyed() {
    let d = open();
    for write_combined in WRITE_COMBINED {
        let src = allocate(&d, 64, usage(), write_combined);
        let device_only = d.allocate(64, usage()).expect("allocate");
        copies_clears_and_destroys(&d, src, device_only, write_combined);
    }
}

/// `CpuVisible` のバッファと `Unified` のバッファの間を、両方の向きに写す。
#[test]
#[ignore = "requires a CUDA device with managed memory"]
fn a_cpu_visible_buffer_is_copied_to_and_from_a_unified_one() {
    let d = open();
    let desc = AllocationDescriptor::new(64, usage(), MemoryPlacement::Unified);
    for write_combined in WRITE_COMBINED {
        let src = d.allocate_placed(&desc).expect("unified");
        let device_only = d.allocate(64, usage()).expect("allocate");
        copies_clears_and_destroys(&d, src, device_only, write_combined);
        let host = allocate(&d, 64, usage(), write_combined);
        let unified = d.allocate_placed(&desc).expect("unified");
        d.upload(&host, 0, &[9; 64]).expect("upload");
        let mut e = d.create_encoder();
        let copied = d.copy_buffer_to_buffer(&mut e, &host, 0, &unified, 0, 64);
        assert_eq!(copied, Ok(()));
        d.submit(e, &[]).expect("submit");
        assert_eq!(d.download_blocking(&unified, 0, 64), Ok(vec![9; 64]));
        d.free(host);
        d.free(unified);
        settle(&d);
    }
}

/// 対応付けの両方の向き。
#[test]
#[ignore = "requires a CUDA device"]
fn a_cpu_visible_buffer_is_mapped_in_both_directions() {
    let d = open();
    let map = |buffer: &BufferHandle, mode| {
        let (sender, receiver) = channel();
        d.map_async(
            buffer,
            mode,
            0,
            64,
            Box::new(move |result| sender.send(result).expect("send")),
        );
        assert_eq!(receiver.try_recv(), Ok(Ok(())));
    };
    for write_combined in WRITE_COMBINED {
        let mut written = allocate(&d, 64, usage() | BufferUsage::MAP_WRITE, write_combined);
        map(&written, MapMode::Write);
        d.mapped_range_mut(&mut written, 0, 64)
            .expect("write view")
            .copy_from_slice(&[6; 64])
            .expect("copy");
        assert_eq!(d.unmap(&mut written), Ok(()));
        assert_eq!(d.download_blocking(&written, 0, 64), Ok(vec![6; 64]));
        let mut read = allocate(&d, 64, usage() | BufferUsage::MAP_READ, write_combined);
        d.upload(&read, 0, &[3; 64]).expect("upload");
        map(&read, MapMode::Read);
        assert_eq!(
            &d.mapped_range(&read, 0, 64).expect("read view")[..],
            [3; 64]
        );
        assert_eq!(d.unmap(&mut read), Ok(()));
        d.free(written);
        d.free(read);
        settle(&d);
    }
}

/// 問合せの解決（device の stream とは別の stream に積む書き込み）が、device のメモリへの解決と同じ値を書く。
#[test]
#[ignore = "requires a CUDA device"]
fn a_timestamp_is_resolved_into_a_cpu_visible_buffer() {
    use fandhe_silicon_core::query_set::{QuerySetDescriptor, QuerySetOps, QueryType};
    let d = open();
    let set = d
        .create_query_set(&QuerySetDescriptor::new(QueryType::Timestamp, 1))
        .expect("query set");
    let usage = usage() | BufferUsage::QUERY_RESOLVE;
    for write_combined in WRITE_COMBINED {
        let host = allocate(&d, 8, usage, write_combined);
        let plain = d.allocate(8, usage).expect("allocate");
        // 解決が書かなければ、下の 2 つの値は違う。
        d.upload(&host, 0, &[1; 8]).expect("upload");
        let mut e = d.create_encoder();
        assert_eq!(d.write_timestamp(&mut e, &set, 0), Ok(()));
        for dst in [&host, &plain] {
            assert_eq!(d.resolve_query_set(&mut e, &set, 0, 1, dst, 0), Ok(()));
        }
        let token = d.submit(e, &[]).expect("submit");
        assert_eq!(d.wait_blocking(token, None), Ok(()));
        let read = |buffer| d.download_blocking(buffer, 0, 8).expect("download");
        assert_eq!(read(&host), read(&plain));
        d.free(host);
        d.free(plain);
        settle(&d);
    }
}

/// 要素の数。
const LEN: u32 = 1024;

/// `to[i] = from[i] * 2 + 1` を全部の要素に当てる記録。
fn scale(
    d: &CudaDevice,
    e: &mut CommandEncoder,
    p: &PipelineHandle,
    [from, to]: [&BufferHandle; 2],
    attributes: &LaunchAttributes,
) {
    d.dispatch_with_attributes(
        e,
        p,
        &[Binding::new(0, to, 0), Binding::new(1, from, 0)],
        &[
            ConstantBinding::new(2, &2.0_f32.to_ne_bytes()),
            ConstantBinding::new(3, &1.0_f32.to_ne_bytes()),
            ConstantBinding::new(4, &LEN.to_ne_bytes()),
        ],
        [LEN / 32, 1, 1],
        [32, 1, 1],
        &[],
        attributes,
    )
    .expect("dispatch");
}

/// 入力の値を書いたバッファと、その値。
fn ramp(d: &CudaDevice, write_combined: bool) -> (BufferHandle, Vec<f32>) {
    let buffer = allocate(d, u64::from(LEN) * 4, usage(), write_combined);
    let values: Vec<f32> = (0..LEN).map(|i| i as f32).collect();
    let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_ne_bytes()).collect();
    d.upload(&buffer, 0, &bytes).expect("upload");
    (buffer, values)
}

fn scaled(values: &[f32]) -> Vec<f32> {
    values.iter().map(|v| v * 2.0 + 1.0).collect()
}

/// カーネルが `CpuVisible` のバッファを読み書きした値を CPU の参照と照らす。
fn a_kernel_scales(d: &CudaDevice, attributes: &LaunchAttributes) {
    let p = pipeline(d, SCALE, "scale", vec![0, 1, 2, 3, 4]);
    for write_combined in WRITE_COMBINED {
        let (inp, values) = ramp(d, write_combined);
        let out = allocate(d, u64::from(LEN) * 4, usage(), write_combined);
        let mut e = d.create_encoder();
        scale(d, &mut e, &p, [&inp, &out], attributes);
        let token = d.submit(e, &[]).expect("submit");
        d.wait_blocking(token, None).expect("wait");
        assert_eq!(read_floats(d, &out), scaled(&values));
        d.free(inp);
        d.free(out);
        settle(d);
    }
}

#[test]
#[ignore = "requires a CUDA device"]
fn a_kernel_reads_and_writes_cpu_visible_buffers() {
    within(|| a_kernel_scales(&open(), &LaunchAttributes::new()));
}

/// 起動の属性を付けた起動の道でも同じ値になる。cluster の大きさを受けない device では、受けないことだけを出力する。
#[test]
#[ignore = "requires a CUDA device"]
fn a_kernel_launched_with_attributes_uses_cpu_visible_buffers() {
    use fandhe_silicon_core::compute_extension::LaunchAttributeKind;
    within(|| {
        let d = open();
        let kinds = d.compute_extension_values().launch_attribute_kinds();
        let accepted = kinds.contains(LaunchAttributeKind::ClusterSize);
        println!("cluster_size_accepted={accepted}");
        if accepted {
            a_kernel_scales(&d, &LaunchAttributes::new().with_cluster_size([2, 1, 1]));
        }
    });
}

/// 門で止めたカーネルが使うバッファを `free` しても、投入が終わるまで手放さず、出力の値も変わらない。
#[cfg(feature = "fault-injection")]
#[test]
#[ignore = "requires a CUDA device"]
fn a_free_while_a_kernel_is_unfinished_keeps_the_memory() {
    within(|| {
        let d = open();
        let p = pipeline(&d, SCALE, "scale", vec![0, 1, 2, 3, 4]);
        // 読むだけの入力は write-combined、カーネルが書く 2 本は指定なしにする。
        let (inp, values) = ramp(&d, true);
        let [mid, out] = [(); 2].map(|()| allocate(&d, u64::from(LEN) * 4, usage(), false));
        let before = returned(&d);
        let mut e = d.create_encoder();
        let none = LaunchAttributes::new();
        scale(&d, &mut e, &p, [&inp, &mid], &none);
        scale(&d, &mut e, &p, [&mid, &out], &none);
        let started = std::time::Instant::now();
        // 門はカーネルより前に積まれるので、門を開けるまでカーネルは始まらない。
        assert_eq!(d.arm_gate(), Ok(()));
        let token = d.submit(e, &[]).expect("submit");
        d.free(inp);
        d.free(mid);
        assert_eq!(d.release_cached_memory(), Ok(0));
        let (gone, held) = (returned(&d) - before, d.pending_release_count());
        // 状態と時間は最後に読む。門の期限が切れていたら、上の値は未完了の間に読んだ値ではない。
        assert_eq!(d.poll(token), CompletionState::Pending);
        assert!(started.elapsed() < GATE_EXPIRY / 2, "read too late");
        assert_eq!((gone, held), (0, Some(2)));
        assert_eq!(d.open_gate(), Ok(()));
        d.wait_blocking(token, None).expect("wait");
        assert_eq!(read_floats(&d, &out), scaled(&scaled(&values)));
        println!("freed while pending: returned={gone} held={held:?}");
        d.free(out);
        settle(&d);
        assert_eq!(returned(&d) - before, 3);
    });
}

/// 使った投入の無いバッファの `free` も、先に積んだ仕事が門で止まっている間は、stream に積んだ印を待って手放さない。
#[cfg(feature = "fault-injection")]
#[test]
#[ignore = "requires a CUDA device"]
fn a_free_waits_for_its_stream_mark() {
    let d = open();
    let other = d.allocate(64, usage()).expect("allocate");
    let unused = allocate(&d, 4096, usage(), true);
    let before = returned(&d);
    let mut e = d.create_encoder();
    assert_eq!(d.clear_buffer(&mut e, &other, 0, 64), Ok(()));
    let started = std::time::Instant::now();
    assert_eq!(d.arm_gate(), Ok(()));
    let token = d.submit(e, &[]).expect("submit");
    d.free(unused);
    assert_eq!(d.release_cached_memory(), Ok(0));
    let (gone, held) = (returned(&d) - before, d.pending_release_count());
    let in_use = d.memory_report().held().in_use_bytes();
    assert_eq!(d.poll(token), CompletionState::Pending);
    assert!(started.elapsed() < GATE_EXPIRY / 2, "read too late");
    assert_eq!((gone, held, in_use), (0, Some(1), 4160));
    assert_eq!(d.open_gate(), Ok(()));
    settle(&d);
    assert_eq!(returned(&d) - before, 1);
    assert_eq!(d.memory_report().held().in_use_bytes(), 64);
    d.free(other);
}

/// 使用量の上限に数え、heap の報告は変えない。予算の指定がある確保は、何も変えずに断る。
#[test]
#[ignore = "requires a CUDA device"]
fn a_cpu_visible_allocation_counts_against_the_memory_limit() {
    let d = open();
    let desc = descriptor(64, usage());
    let heaps = d.memory_report().heaps().to_vec();
    assert_eq!(d.set_memory_limit(Some(64)), Ok(()));
    let budgeted = d.allocate_placed(&desc.with_within_budget(true));
    assert!(matches!(
        budgeted,
        Err(ContractError::BackendFailure { .. })
    ));
    assert_eq!(d.memory_report().held().in_use_bytes(), 0);
    let buffer = d.allocate_placed(&desc).expect("exactly the limit");
    assert_eq!(d.memory_report().heaps(), heaps);
    assert_eq!(d.memory_report().held().in_use_bytes(), 64);
    let over = d.allocate_placed(&descriptor(4, usage())).map(drop);
    let expected = ContractError::AllocationFailed { requested_bytes: 4 };
    assert_eq!(over, Err(expected));
    d.free(buffer);
    settle(&d);
    assert_eq!(d.memory_report().held().in_use_bytes(), 0);
}

/// 確保か 0 埋めが失敗したら、バッファも使用量も残らない。
#[test]
#[ignore = "requires a CUDA device"]
fn a_failed_cpu_visible_allocation_leaves_nothing() {
    use cudarc::driver::sys::CUresult::CUDA_ERROR_OUT_OF_MEMORY;
    let d = open();
    assert_eq!(d.set_memory_limit(Some(64)), Ok(()));
    let desc = descriptor(64, usage());
    for op in ["alloc_host_memory", "memset_zeros"] {
        d.injection.arm(op, CUDA_ERROR_OUT_OF_MEMORY);
        assert_eq!(
            d.allocate_placed(&desc).map(drop),
            Err(ContractError::AllocationFailed {
                requested_bytes: 64
            }),
            "{op}"
        );
        assert_eq!(d.memory_report().held().in_use_bytes(), 0, "{op}");
    }
    assert_eq!(d.leaked_buffers.load(Ordering::SeqCst), 0);
    let buffer = d.allocate_placed(&desc).expect("exactly the limit");
    d.free(buffer);
}
