//! 一時資源の確保を CUDA の device で確かめる試験（TASK-352 のポインタ）。どの試験も ignore 属性付き。

use super::transient_memory::REGION_BYTES;
use super::whole_buffer::WholeBuffer;
use super::*;
use crate::transient_cases::{Held as HeldPlace, Place, check_handed};
use fandhe_silicon_core::allocator_report::{ResourceKind, check_allocator_report};

/// 手放し方。`free` と `destroy`。
type Release = fn(&CudaDevice, BufferHandle);
const RELEASES: [Release; 2] = [|d, b| d.free(b), |d, b| MemoryOps::destroy(d, b)];

fn new_device() -> CudaDevice {
    let device = open_device(DeviceRequest {
        backend: BACKEND,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    })
    .expect("CUDA device");
    let pools = device.stream.context().has_async_alloc();
    println!("stream-ordered allocation: {pools}");
    device
}

fn usage() -> BufferUsage {
    BufferUsage::UPLOAD | BufferUsage::DOWNLOAD | BufferUsage::STORAGE
}

fn transient(device: &CudaDevice, byte_len: u64) -> BufferHandle {
    device
        .allocate_transient(byte_len, usage())
        .expect("transient")
}

fn place_in(memory: &BufferMemory) -> Option<(Place, HeldPlace)> {
    match memory {
        BufferMemory::Placed(place) => Some(place.range().place()),
        BufferMemory::Own(_) | BufferMemory::Managed(_) | BufferMemory::Host(_) => None,
    }
}

/// 空きに戻っていない一時資源の場所。生きている物・手放しを待つ物・0 で埋めている物の全部。
fn held(device: &CudaDevice) -> Vec<(Place, HeldPlace)> {
    let buffers = device.lock();
    let pending = buffers.pending.items.iter().map(|(_, held)| &held.entry);
    let entries = buffers.map.values().chain(pending);
    let mut places: Vec<_> = entries.filter_map(|entry| place_in(&entry.slice)).collect();
    places.extend(buffers.zeroing_places().map(|range| range.place()));
    places
}

/// 表にある一時資源の場所。ふつうの確保なら `None`。
fn place_of(device: &CudaDevice, handle: &BufferHandle) -> Option<Place> {
    let buffers = device.lock();
    place_in(&buffers.map[&handle.__backend_id()].slice).map(|(place, _)| place)
}

fn read(device: &CudaDevice, handle: &BufferHandle) -> Vec<u8> {
    device
        .read("download_blocking", handle, 0, handle.size())
        .expect("read")
}

/// 積んだ 0 で埋める仕事の完了を待つ。次の確保の入口が場所を空きへ戻す。
fn settle(device: &CudaDevice) {
    device.stream.synchronize().expect("synchronize");
}

/// 計数器と報告が、生きているバッファの長さと、返していない下位の確保の数に合うことを照らす。
fn assert_report(device: &CudaDevice, live: &[u64], blocks: usize) {
    let report = device.allocator_report();
    assert_eq!(check_allocator_report(&report), Ok(()));
    let sizes: Vec<u64> = report.allocations().iter().map(|a| a.size()).collect();
    assert_eq!(sizes, live);
    assert_eq!(report.blocks().len(), blocks);
    let backend = device.internal_counters().backend(ResourceKind::Buffer);
    assert_eq!(
        backend.lower_allocations() - backend.lower_releases(),
        blocks as u64
    );
}

/// 生きている一時資源は重ならず、1 つの領域に並び、中身も混ざらない。
#[test]
#[ignore = "requires a CUDA device"]
fn live_transients_never_share_memory() {
    let device = new_device();
    let whole = WholeBuffer::new(&device);
    let mut handles = Vec::new();
    for (n, byte_len) in [1_u64, 255, 256, 4097, 65536].into_iter().enumerate() {
        let before = held(&device);
        let handle = transient(&device, byte_len);
        let place = place_of(&device, &handle).expect("in a region");
        assert_eq!(check_handed(place, &before), Ok(()));
        assert_eq!(whole.read(&device, &handle), vec![0; byte_len as usize]);
        let fill = vec![n as u8 + 1; byte_len as usize];
        whole.write(&device, &handle, &fill);
        handles.push((handle, fill));
    }
    for (handle, fill) in &handles {
        assert_eq!(whole.read(&device, handle), *fill);
    }
    whole.destroy(&device);
    assert_report(&device, &[1, 255, 256, 4097, 65536], 1);
}

/// `free` と `destroy` のどちらで手放しても、0 で埋め終えた同じ場所が次に渡り、全バイトが 0 で、領域は返らない。
#[test]
#[ignore = "requires a CUDA device"]
fn a_reused_place_reads_zero() {
    let device = new_device();
    for release in RELEASES {
        let first = transient(&device, 4096);
        let place = place_of(&device, &first);
        device.upload(&first, 0, &[0xA5; 4096]).expect("upload");
        release(&device, first);
        assert_eq!(device.pending_release_count(), Some(0));
        assert_report(&device, &[], 1);
        let held = device.memory_report().held();
        assert_eq!(held.in_use_bytes(), REGION_BYTES);
        settle(&device);
        let next = transient(&device, 4096);
        assert_eq!(place_of(&device, &next), place);
        assert_eq!(read(&device, &next), vec![0; 4096]);
        release(&device, next);
        settle(&device);
    }
    assert_eq!(device.lock().pool.entries, 0);
}

/// 同じ領域の中・領域とふつうのバッファの間・違う領域の間のコピーとクリアが、指した範囲だけを変える。
#[test]
#[ignore = "requires a CUDA device"]
fn copies_and_clears_touch_only_their_ranges() {
    let device = new_device();
    let low = transient(&device, 64);
    let high = transient(&device, 64);
    let whole = transient(&device, REGION_BYTES);
    let ordinary = device.allocate(64, usage()).expect("allocate");
    let source: Vec<u8> = (1..=64).collect();
    device.upload(&low, 0, &source).expect("upload");
    let mut encoder = device.create_encoder();
    for (src, src_offset, dst, dst_offset) in [
        (&low, 0, &high, 32),
        (&high, 32, &low, 32),
        (&low, 32, &whole, 32),
        (&whole, 32, &ordinary, 0),
        (&ordinary, 0, &high, 0),
    ] {
        device
            .copy_buffer_to_buffer(&mut encoder, src, src_offset, dst, dst_offset, 32)
            .expect("record");
    }
    device
        .clear_buffer(&mut encoder, &low, 0, 16)
        .expect("record");
    device.submit(encoder, &[]).expect("submit");
    settle(&device);
    let head = &source[..32];
    assert_eq!(
        read(&device, &low),
        [&[0; 16], &source[16..32], head].concat()
    );
    assert_eq!(read(&device, &high), [head, head].concat());
    assert_eq!(read(&device, &ordinary), [head, &[0; 32]].concat());
    let whole = read(&device, &whole);
    assert_eq!(whole[32..64], *head);
    assert!(whole[..32].iter().chain(&whole[64..]).all(|b| *b == 0));
}

/// 領域に入らない大きさと export の用途は、ふつうの確保になる。長さの照らしは `allocate` と同じ。
#[test]
#[ignore = "requires a CUDA device"]
fn large_and_exportable_requests_are_ordinary_buffers() {
    let device = new_device();
    let large = transient(&device, REGION_BYTES + 1);
    let exportable = [BufferUsage::EXPORTABLE, BufferUsage::EXPORTABLE_DMA_BUF].map(|export| {
        device
            .allocate_transient(64, usage() | export)
            .expect("exportable")
    });
    let whole = transient(&device, REGION_BYTES);
    assert_eq!(place_of(&device, &large), None);
    for handle in &exportable {
        assert_eq!(place_of(&device, handle), None);
    }
    assert!(place_of(&device, &whole).is_some());
    assert_report(&device, &[REGION_BYTES + 1, 64, 64, REGION_BYTES], 4);
    for byte_len in [0, u64::MAX] {
        assert_eq!(
            device.allocate_transient(byte_len, usage()).err(),
            device.allocate(byte_len, usage()).err()
        );
    }
}

/// 領域を足せないときは、求めた長さの `AllocationFailed` を返し、台帳に行を残さない。次の確保は通る。
#[test]
#[ignore = "requires a CUDA device"]
fn a_region_that_cannot_be_allocated_reports_the_requested_length() {
    use cudarc::driver::sys::CUresult::CUDA_ERROR_OUT_OF_MEMORY;
    let device = new_device();
    device
        .injection
        .arm("alloc_zeros", CUDA_ERROR_OUT_OF_MEMORY);
    assert_eq!(
        device.allocate_transient(64, usage()).err(),
        Some(ContractError::AllocationFailed {
            requested_bytes: 64
        })
    );
    assert_report(&device, &[], 0);
    let _next = transient(&device, 64);
    assert_report(&device, &[64], 1);
}

/// 空の領域は 1 つだけ残り、余った領域は GPU に返る。
#[test]
#[ignore = "requires a CUDA device"]
fn surplus_regions_are_returned() {
    let device = new_device();
    let handles: Vec<_> = (0..3).map(|_| transient(&device, REGION_BYTES)).collect();
    assert_report(&device, &[REGION_BYTES; 3], 3);
    for handle in handles {
        device.free(handle);
    }
    settle(&device);
    let _again = transient(&device, REGION_BYTES);
    assert_report(&device, &[REGION_BYTES], 1);
    assert_eq!(device.leaked_buffers.load(Ordering::SeqCst), 0);
}

/// 空の領域は再利用の空きに数え、手放しで GPU に返る。0 で埋め終えたことは手放しの中で確かめる。
#[test]
#[ignore = "requires a CUDA device"]
fn an_empty_region_is_cached_and_released() {
    let device = new_device();
    let amounts = || {
        let held = device.memory_report().held();
        (held.in_use_bytes(), held.cached_bytes())
    };
    let first = transient(&device, 4096);
    assert_eq!(amounts(), (REGION_BYTES, 0));
    assert_eq!(device.release_cached_memory(), Ok(0));
    device.free(first);
    settle(&device);
    // ふつうの確保の入口が、場所を空きへ戻す。
    let ordinary = device.allocate(64, usage()).expect("allocate");
    assert_eq!(amounts(), (64, REGION_BYTES));
    device.free(ordinary);
    settle(&device);
    assert_eq!(device.release_cached_memory(), Ok(REGION_BYTES + 64));
    assert_eq!(amounts(), (0, 0));
    assert_eq!(
        device.memory_report().held().peak_bytes(),
        REGION_BYTES + 64
    );
    assert_report(&device, &[], 0);
    assert_eq!(device.leaked_buffers.load(Ordering::SeqCst), 0);
    let again = transient(&device, 4096);
    assert_eq!(read(&device, &again), vec![0; 4096]);
    device.free(again);
    settle(&device);
    assert_eq!(device.release_cached_memory(), Ok(REGION_BYTES));
}

/// 空の領域を返せたことを確かめられなければ、手放しは失敗し、領域を答えに入れずに使用中に数え続ける。
#[test]
#[ignore = "requires a CUDA device"]
fn an_unconfirmed_release_of_an_empty_region_fails_the_release() {
    use cudarc::driver::sys::CUresult::CUDA_ERROR_INVALID_VALUE;
    let device = new_device();
    device
        .release_as_without_pools
        .store(true, Ordering::SeqCst);
    let first = transient(&device, 4096);
    device.free(first);
    settle(&device);
    device
        .injection
        .arm("release_synchronize", CUDA_ERROR_INVALID_VALUE);
    assert!(matches!(
        device.release_cached_memory(),
        Err(ContractError::BackendFailure {
            op: "release_cached_memory",
            ..
        })
    ));
    let held = device.memory_report().held();
    assert_eq!(
        (held.in_use_bytes(), held.cached_bytes()),
        (REGION_BYTES, 0)
    );
    assert_report(&device, &[], 1);
    assert_eq!(device.release_cached_memory(), Ok(0));
}

/// 手放しの中で余った領域は GPU に返るが、答えに入るのは残した空の領域の全長だけ。
#[test]
#[ignore = "requires a CUDA device"]
fn surplus_regions_are_not_part_of_the_released_amount() {
    let device = new_device();
    let handles: Vec<_> = (0..3).map(|_| transient(&device, REGION_BYTES)).collect();
    for handle in handles {
        device.free(handle);
    }
    settle(&device);
    assert_eq!(device.release_cached_memory(), Ok(REGION_BYTES));
    let held = device.memory_report().held();
    assert_eq!((held.in_use_bytes(), held.cached_bytes()), (0, 0));
    assert_report(&device, &[], 0);
    assert_eq!(device.leaked_buffers.load(Ordering::SeqCst), 0);
}

/// 余った領域を返せたことを確かめられなければ、手放しは失敗し、残した空の領域は返さずに再利用の空きに置く。
#[test]
#[ignore = "requires a CUDA device"]
fn an_unconfirmed_release_of_a_surplus_region_fails_the_release() {
    use cudarc::driver::sys::CUresult::CUDA_ERROR_INVALID_VALUE;
    let device = new_device();
    device
        .release_as_without_pools
        .store(true, Ordering::SeqCst);
    let handles: Vec<_> = (0..2).map(|_| transient(&device, REGION_BYTES)).collect();
    for handle in handles {
        device.free(handle);
    }
    settle(&device);
    device
        .injection
        .arm("release_synchronize", CUDA_ERROR_INVALID_VALUE);
    assert!(matches!(
        device.release_cached_memory(),
        Err(ContractError::BackendFailure {
            op: "release_cached_memory",
            ..
        })
    ));
    let held = device.memory_report().held();
    assert_eq!(
        (held.in_use_bytes(), held.cached_bytes()),
        (REGION_BYTES, REGION_BYTES)
    );
    assert_eq!(device.release_cached_memory(), Ok(REGION_BYTES));
    let held = device.memory_report().held();
    assert_eq!(
        (held.in_use_bytes(), held.cached_bytes()),
        (REGION_BYTES, 0)
    );
    assert_report(&device, &[], 1);
    assert_eq!(device.leaked_buffers.load(Ordering::SeqCst), 1);
}

/// 生きている場所や、二度と渡さない場所のある領域は、再利用の空きに数えず、手放しで返らない。
#[test]
#[ignore = "requires a CUDA device"]
fn a_region_with_a_held_or_lost_place_is_not_released() {
    use cudarc::driver::sys::CUresult::CUDA_ERROR_INVALID_VALUE;
    let device = new_device();
    let kept = transient(&device, 4096);
    let freed = transient(&device, 4096);
    device.upload(&kept, 0, &[0xA5; 4096]).expect("upload");
    device.free(freed);
    settle(&device);
    assert_eq!(device.release_cached_memory(), Ok(0));
    assert_eq!(read(&device, &kept), vec![0xA5; 4096]);
    device
        .injection
        .arm("memset_zeros", CUDA_ERROR_INVALID_VALUE);
    device.free(kept);
    settle(&device);
    assert_eq!(device.release_cached_memory(), Ok(0));
    let held = device.memory_report().held();
    assert_eq!(
        (held.in_use_bytes(), held.cached_bytes()),
        (REGION_BYTES, 0)
    );
    assert_report(&device, &[], 1);
}

/// 読み戻しが写しを持つ間は、手放した場所が渡らず、写しが落ちた後の回収で空きへ戻る。
#[test]
#[ignore = "requires a CUDA device"]
fn a_place_being_read_back_is_not_handed_out() {
    let device = new_device();
    for release in RELEASES {
        let first = transient(&device, 4096);
        let place = place_of(&device, &first).expect("in a region");
        let reader = Arc::clone(&device.lock().map[&first.__backend_id()].slice);
        release(&device, first);
        assert_eq!(device.pending_release_count(), Some(1));
        let before = held(&device);
        let during = transient(&device, 4096);
        let handed = place_of(&device, &during).expect("in a region");
        assert_eq!(check_handed(handed, &before), Ok(()));
        drop(reader);
        device.release_finished();
        assert_eq!(device.pending_release_count(), Some(0));
        settle(&device);
        let after = transient(&device, 4096);
        assert_eq!(place_of(&device, &after), Some(place));
        for handle in [during, after] {
            device.free(handle);
        }
        settle(&device);
    }
}

/// 問合せの解決の転送が残る間は、手放した場所を 0 で埋めずに保留し、無くなった後の回収で空きへ戻す。
#[test]
#[ignore = "requires a CUDA device"]
fn a_place_waits_for_remaining_resolve_transfers() {
    let device = new_device();
    for release in RELEASES {
        let first = transient(&device, 4096);
        let place = place_of(&device, &first).expect("in a region");
        device.lock().unconfirmed_resolve_transfer = true;
        release(&device, first);
        assert_eq!(device.pending_release_count(), Some(1));
        settle(&device);
        let before = held(&device);
        let during = transient(&device, 4096);
        let handed = place_of(&device, &during).expect("in a region");
        assert_eq!(check_handed(handed, &before), Ok(()));
        assert_eq!(device.pending_release_count(), Some(1));
        device.lock().unconfirmed_resolve_transfer = false;
        device.release_finished();
        assert_eq!(device.pending_release_count(), Some(0));
        settle(&device);
        let after = transient(&device, 4096);
        assert_eq!(place_of(&device, &after), Some(place));
        for handle in [during, after] {
            device.free(handle);
        }
        settle(&device);
    }
}

/// 0 で埋める仕事を積めない・完了を確かめられない場所は、二度と渡らない。
#[test]
#[ignore = "requires a CUDA device"]
fn a_place_that_cannot_be_zeroed_is_never_handed_out() {
    use cudarc::driver::sys::CUresult::CUDA_ERROR_INVALID_VALUE;
    let device = new_device();
    let mut lost = Vec::new();
    for op in ["memset_zeros", "record_event", "cuEventQuery"] {
        for release in RELEASES {
            let handle = transient(&device, 4096);
            let place = place_of(&device, &handle).expect("in a region");
            assert_eq!(check_handed(place, &lost), Ok(()), "{op}");
            device.injection.arm(op, CUDA_ERROR_INVALID_VALUE);
            release(&device, handle);
            settle(&device);
            lost.push((place, HeldPlace::Zeroing));
            // `cuEventQuery` の仕込みは、この確保の入口の問合せで外れる。
            let next = transient(&device, 4096);
            let handed = place_of(&device, &next).expect("in a region");
            assert_eq!(check_handed(handed, &lost), Ok(()), "{op}");
            assert_eq!(device.injection.take(op), None, "{op}");
            device.free(next);
            settle(&device);
        }
    }
    assert_report(&device, &[], 1);
}

/// sticky error の後は、一時資源を渡さない。
#[test]
#[ignore = "requires a CUDA device"]
fn a_lost_device_hands_out_no_place() {
    use cudarc::driver::sys::CUresult::CUDA_ERROR_ILLEGAL_ADDRESS;
    let device = new_device();
    let handle = transient(&device, 4096);
    device
        .injection
        .arm("memset_zeros", CUDA_ERROR_ILLEGAL_ADDRESS);
    device.free(handle);
    let result = device.allocate_transient(4096, usage());
    assert!(matches!(result, Err(ContractError::DeviceLost { .. })));
}

/// 門で止めた投入が使う場所は渡らず、門を開けて回収した後は、同じ場所が 0 で渡る。
#[cfg(all(feature = "fault-injection", feature = "native-blocking-wait"))]
#[test]
#[ignore = "requires a CUDA device"]
fn a_place_used_by_an_unfinished_submission_is_not_handed_out() {
    const LEN: u64 = 4096;
    for release in RELEASES {
        let device = new_device();
        let source = device.allocate(LEN, usage()).expect("source");
        device.upload(&source, 0, &[0xA5; 4096]).expect("upload");
        let first = transient(&device, LEN);
        let place = place_of(&device, &first).expect("in a region");
        let mut encoder = device.create_encoder();
        device
            .copy_buffer_to_buffer(&mut encoder, &source, 0, &first, 0, LEN)
            .expect("record");
        assert_eq!(device.arm_gate(), Ok(()));
        let token = device.submit(encoder, &[]).expect("submit");
        release(&device, first);
        assert_eq!(device.pending_release_count(), Some(1));

        let before = held(&device);
        assert_eq!(before.iter().map(|(p, _)| *p).collect::<Vec<_>>(), [place]);
        let during = transient(&device, LEN);
        let handed = place_of(&device, &during).expect("in a region");
        assert_eq!(check_handed(handed, &before), Ok(()));
        // 確保の間に門の期限が切れていたら、上の照らしは使用中の場所を見ていない。
        assert_eq!(device.pending_release_count(), Some(1));

        assert_eq!(device.open_gate(), Ok(()));
        assert_eq!(device.wait_blocking(token, None), Ok(()));
        assert_eq!(device.poll(token), CompletionState::Complete);
        assert_eq!(device.pending_release_count(), Some(0));
        settle(&device);
        assert_eq!(read(&device, &during), vec![0; LEN as usize]);

        let after = transient(&device, LEN);
        let reused = place_of(&device, &after);
        println!("first={place:?} during={handed:?} after={reused:?}");
        assert_eq!(reused, Some(place));
        assert_eq!(read(&device, &after), vec![0; LEN as usize]);
    }
}
