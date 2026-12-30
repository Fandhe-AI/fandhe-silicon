//! 一時資源の確保を Metal の device で確かめる試験（TASK-326 のポインタ）。どの試験も ignore 属性付き。

use super::transient_heap::REGION_BYTES;
use super::*;
use crate::transient_cases::{Held, Place, check_handed};

/// 試験の device の確保の上限。領域 1 つより大きい確保を試せる値。
const LIMIT: u64 = 2 * REGION_BYTES;

fn new_device() -> MetalDevice {
    let device = MTLCreateSystemDefaultDevice().expect("default device");
    let queue = device.newCommandQueue().expect("queue");
    MetalDevice::new(
        __backend_next_device_id().expect("id"),
        take_next(&NEXT_GENERATION).expect("generation"),
        String::new(),
        LimitsTable {
            max_buffer_bytes: LIMIT,
            max_dispatch_dims: [u32::MAX; 3],
            max_texture_size: MAX_TEXTURE_SIZE,
        },
        device,
        queue,
    )
}

fn usage() -> BufferUsage {
    BufferUsage::UPLOAD | BufferUsage::DOWNLOAD | BufferUsage::STORAGE
}

fn transient(device: &MetalDevice, byte_len: u64) -> BufferHandle {
    device
        .allocate_transient(byte_len, usage())
        .expect("transient")
}

/// 表と解放の保留の一覧にある、一時資源の場所の全部。
fn held(device: &MetalDevice) -> Vec<(Place, Held)> {
    let buffers = device.lock_buffers();
    let pending = buffers.pending.items.iter().map(|(_, (entry, _))| entry);
    let entries = buffers.map.values().chain(pending);
    entries
        .filter_map(|entry| match &entry.origin {
            BufferOrigin::Transient(range) => Some(range.place()),
            BufferOrigin::Allocated | BufferOrigin::Imported | BufferOrigin::Placed(_) => None,
        })
        .collect()
}

/// 表にある一時資源の場所。ふつうの確保なら `None`。
fn place_of(device: &MetalDevice, handle: &BufferHandle) -> Option<Place> {
    let buffers = device.lock_buffers();
    match &buffers.map[&handle.__backend_id()].origin {
        BufferOrigin::Transient(range) => Some(range.place().0),
        BufferOrigin::Allocated | BufferOrigin::Imported | BufferOrigin::Placed(_) => None,
    }
}

fn read(device: &MetalDevice, handle: &BufferHandle) -> Vec<u8> {
    let slot: Arc<Mutex<Option<Vec<u8>>>> = Arc::default();
    let sink = Arc::clone(&slot);
    let store = move |r: Result<Vec<u8>, ContractError>| {
        *sink.lock().expect("lock") = Some(r.expect("read"));
    };
    device.download_async(handle, 0, handle.size(), Box::new(store));
    let bytes = slot.lock().expect("lock").take();
    bytes.expect("called")
}

/// 計数器と報告が、領域の数・一時資源の数と合うことを照らす。生きている割り当ての無いブロックは再利用の空き、
/// ほかは空きのある領域も全長で使用中に数える。手放しを待つ物と 0 で埋められなかった場所が無いときに呼ぶ。
fn assert_report(device: &MetalDevice, live: &[u64], blocks: usize) {
    use fandhe_silicon_core::allocator_report::{ResourceKind, check_allocator_report};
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
    let total: u64 = report.blocks().iter().map(|b| b.size()).sum();
    let unused = report.blocks().iter().filter(|b| b.used() == 0);
    let cached: u64 = unused.map(|b| b.size()).sum();
    let held = device.memory_report().held();
    assert_eq!(
        (held.in_use_bytes(), held.cached_bytes()),
        (total - cached, cached)
    );
}

/// 生きている一時資源は重ならず、1 つの領域に並び、中身も混ざらない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn live_transients_never_share_memory() {
    let device = new_device();
    let mut handles = Vec::new();
    for (n, byte_len) in [1_u64, 255, 256, 4097, 65536].into_iter().enumerate() {
        let before = held(&device);
        let handle = transient(&device, byte_len);
        let place = place_of(&device, &handle).expect("in a region");
        assert_eq!(check_handed(place, &before), Ok(()));
        assert_eq!(read(&device, &handle), vec![0; byte_len as usize]);
        let fill = vec![n as u8 + 1; byte_len as usize];
        device.upload(&handle, 0, &fill).expect("upload");
        handles.push((handle, fill));
    }
    for (handle, fill) in &handles {
        assert_eq!(read(&device, handle), *fill);
    }
    assert_report(&device, &[1, 255, 256, 4097, 65536], 1);
}

/// `free` と `destroy` のどちらで手放しても、同じ場所が次に渡り、全バイトが 0 で、領域は返らない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_reused_place_reads_zero() {
    type Release = fn(&MetalDevice, BufferHandle);
    let releases: [Release; 2] = [|d, b| d.free(b), |d, b| MemoryOps::destroy(d, b)];
    let device = new_device();
    for release in releases {
        let first = transient(&device, 4096);
        let place = place_of(&device, &first);
        device.upload(&first, 0, &[0xA5; 4096]).expect("upload");
        release(&device, first);
        assert_report(&device, &[], 1);
        let next = transient(&device, 4096);
        assert_eq!(place_of(&device, &next), place);
        assert_eq!(read(&device, &next), vec![0; 4096]);
        release(&device, next);
    }
    assert_eq!(device.test_pool_len(), 0);
}

/// 領域に入らない大きさと export の用途は、ふつうの確保になる。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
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
    for byte_len in [0, LIMIT + 1] {
        assert!(matches!(
            device.allocate_transient(byte_len, usage()),
            Err(ContractError::InvalidArgument(_))
        ));
    }
}

/// 空の領域は 1 つだけ残り、余った領域は返る。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn surplus_regions_are_returned() {
    let device = new_device();
    let handles: Vec<_> = (0..3).map(|_| transient(&device, REGION_BYTES)).collect();
    assert_report(&device, &[REGION_BYTES; 3], 3);
    for handle in handles {
        device.free(handle);
    }
    assert_report(&device, &[], 1);
    let _again = transient(&device, REGION_BYTES);
    assert_report(&device, &[REGION_BYTES], 1);
}

/// 使っている領域は手放さず、空になった領域は再利用の空きに入り、手放すと全長が返る。常駐の合計に領域は残らない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn an_empty_region_is_cached_and_released() {
    let device = new_device();
    assert_eq!(device.release_cached_memory(), Ok(0));
    let first = transient(&device, 4096);
    device.upload(&first, 0, &[0xA5; 4096]).expect("upload");
    let set = device.create_residency_set().expect("set");
    device.residency_set_add(&set, &first).expect("add");
    device.residency_set_commit(&set).expect("commit");
    assert_eq!(device.release_cached_memory(), Ok(0));
    assert_report(&device, &[4096], 1);

    device.free(first);
    assert_report(&device, &[], 1);
    assert_eq!(device.set_residency_limit(Some(0)), Ok(()));
    // 上限を、残した領域より下げた後は、空きに置ける確保も断り、手放した後に通る。
    assert_eq!(device.set_memory_limit(Some(REGION_BYTES - 1)), Ok(()));
    assert_eq!(
        device.allocate_transient(64, usage()).err(),
        Some(ContractError::AllocationFailed {
            requested_bytes: 64
        })
    );
    assert_eq!(device.release_cached_memory(), Ok(REGION_BYTES));
    assert_report(&device, &[], 0);
    assert_eq!(device.memory_report().held().peak_bytes(), REGION_BYTES);
    assert_eq!(device.release_cached_memory(), Ok(0));
    let plain = device.allocate(64, usage()).expect("after release");
    assert_eq!(device.set_memory_limit(None), Ok(()));
    let next = transient(&device, 4096);
    assert_eq!(read(&device, &next), vec![0; 4096]);
    assert_report(&device, &[64, 4096], 2);
    device.free(next);
    device.free(plain);
    assert_report(&device, &[], 2);
    assert_eq!(device.release_cached_memory(), Ok(REGION_BYTES + 64));
    assert_report(&device, &[], 0);
}

/// 投入が使っている一時資源の領域は、`free` の後でも、回収して空になるまで手放さない。
#[cfg(all(feature = "fault-injection", feature = "native-blocking-wait"))]
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_region_used_by_a_submission_is_not_released() {
    use fandhe_silicon_core::fault::{HookFault, inject};
    let device = new_device();
    let freed = transient(&device, 4096);
    let mut encoder = device.create_encoder();
    assert_eq!(device.clear_buffer(&mut encoder, &freed, 0, 4096), Ok(()));
    assert_eq!(inject(device.fault_hooks(), HookFault::ArmGate), Ok(()));
    let token = device.submit(encoder, &[]).expect("submit");
    device.free(freed);
    let held = || {
        let held = device.memory_report().held();
        (held.in_use_bytes(), held.cached_bytes())
    };
    assert_eq!(held(), (REGION_BYTES, 0));
    assert_eq!(device.release_cached_memory(), Ok(0));
    assert_eq!(device.pending_release_count(), Some(1));
    assert_eq!(held(), (REGION_BYTES, 0));

    assert_eq!(inject(device.fault_hooks(), HookFault::OpenGate), Ok(()));
    let limit = std::time::Duration::from_secs(5);
    assert_eq!(device.wait_blocking(token, Some(limit)), Ok(()));
    assert_eq!(device.poll(token), CompletionState::Complete);
    assert_eq!(held(), (0, REGION_BYTES));
    assert_eq!(device.release_cached_memory(), Ok(REGION_BYTES));
    assert_eq!(held(), (0, 0));
}

/// 常駐の集合に入れた一時資源は、場所が次へ渡る前に集合から外れる。同じ領域のほかの一時資源は残る。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_transient_leaves_its_residency_set_before_the_place_is_reused() {
    let device = new_device();
    let native_of = |handle: &BufferHandle| {
        let buffers = device.lock_buffers();
        buffers.map[&handle.__backend_id()].buffer.clone()
    };
    let set = device.create_residency_set().expect("set");
    let holds = |buffer: &ProtocolObject<dyn MTLBuffer>| {
        let residency = device.lock_residency();
        let native = residency.native(set.__backend_id()).expect("live set");
        native.containsAllocation(ProtocolObject::from_ref(buffer))
    };
    let (kept, first) = (transient(&device, 4096), transient(&device, 4096));
    let place = place_of(&device, &first).expect("in a region");
    let (kept_native, first_native) = (native_of(&kept), native_of(&first));
    for buffer in [&kept, &first] {
        device.residency_set_add(&set, buffer).expect("add");
    }
    device.residency_set_commit(&set).expect("commit");
    assert!(holds(&kept_native) && holds(&first_native));
    device.free(first);
    assert!(holds(&kept_native) && !holds(&first_native));
    let next = transient(&device, 4096);
    assert_eq!(place_of(&device, &next), Some(place));
    assert!(!holds(&native_of(&next)));
}

/// 門で止めた投入が使う場所は渡らず、門を開けて回収した後は、同じ場所が 0 で渡る。
#[cfg(all(feature = "fault-injection", feature = "native-blocking-wait"))]
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_place_used_by_an_unfinished_submission_is_not_handed_out() {
    use fandhe_silicon_core::fault::{HookFault, inject};
    type Release = fn(&MetalDevice, BufferHandle);
    let releases: [Release; 2] = [|d, b| d.free(b), |d, b| MemoryOps::destroy(d, b)];
    const LEN: u64 = 4096;
    for release in releases {
        let device = new_device();
        let source = device.allocate(LEN, usage()).expect("source");
        device.upload(&source, 0, &[0xA5; 4096]).expect("upload");
        let first = transient(&device, LEN);
        let place = place_of(&device, &first).expect("in a region");
        let mut encoder = device.create_encoder();
        device
            .copy_buffer_to_buffer(&mut encoder, &source, 0, &first, 0, LEN)
            .expect("record");
        assert_eq!(inject(device.fault_hooks(), HookFault::ArmGate), Ok(()));
        let token = device.submit(encoder, &[]).expect("submit");
        release(&device, first);
        assert_eq!(device.pending_release_count(), Some(1));

        let before = held(&device);
        assert_eq!(before, [(place, Held::Released)]);
        let during = transient(&device, LEN);
        let handed = place_of(&device, &during).expect("in a region");
        assert_eq!(check_handed(handed, &before), Ok(()));

        assert_eq!(inject(device.fault_hooks(), HookFault::OpenGate), Ok(()));
        let limit = std::time::Duration::from_secs(5);
        assert_eq!(device.wait_blocking(token, Some(limit)), Ok(()));
        // 待ちが完了を見て戻った時点では回収が済んでいるとは限らないので、回収の点を 1 回通す。
        assert_eq!(device.poll(token), CompletionState::Complete);
        assert_eq!(device.pending_release_count(), Some(0));
        assert_eq!(read(&device, &during), vec![0; LEN as usize]);

        let after = transient(&device, LEN);
        let reused = place_of(&device, &after);
        println!("first={place:?} during={handed:?} after={reused:?}");
        assert_eq!(reused, Some(place));
        assert_eq!(read(&device, &after), vec![0; LEN as usize]);
    }
}

/// 常駐の合計は領域を全長で 1 回だけ数え、ふつうの確保になった一時資源は確保の長さで数える。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_region_counts_once_toward_the_residency_limit() {
    let invalid = |result| matches!(result, Err(ContractError::InvalidArgument(_)));
    let device = new_device();
    let (first, second) = (transient(&device, 4096), transient(&device, 4096));
    assert_report(&device, &[4096, 4096], 1);
    let sets = [(); 2].map(|()| device.create_residency_set().expect("set"));
    let limit = |byte_len| device.set_residency_limit(Some(byte_len));
    assert_eq!(limit(REGION_BYTES - 1), Ok(()));
    device.residency_set_add(&sets[0], &first).expect("add");
    assert!(invalid(device.residency_set_commit(&sets[0])));
    assert_eq!(limit(REGION_BYTES), Ok(()));
    for set in &sets {
        device.residency_set_add(set, &second).expect("add");
        assert_eq!(device.residency_set_commit(set), Ok(()));
    }
    let plain = device.allocate(64, usage()).expect("allocate");
    device.residency_set_add(&sets[1], &plain).expect("add");
    assert!(invalid(device.residency_set_commit(&sets[1])));
    device
        .residency_set_remove(&sets[1], &plain)
        .expect("remove");
    device.free(first);
    assert!(invalid(limit(REGION_BYTES - 1)));
    device.free(second);
    assert_eq!(limit(0), Ok(()));
    let large = transient(&device, REGION_BYTES + 1);
    assert_eq!(place_of(&device, &large), None);
    device.residency_set_add(&sets[0], &large).expect("add");
    assert_eq!(limit(REGION_BYTES), Ok(()));
    assert!(invalid(device.residency_set_commit(&sets[0])));
    assert_eq!(limit(REGION_BYTES + 1), Ok(()));
    assert_eq!(device.residency_set_commit(&sets[0]), Ok(()));
}
