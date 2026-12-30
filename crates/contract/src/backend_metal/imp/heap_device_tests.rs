//! 明示のヒープを Metal の device で確かめる試験（TASK-1817 のポインタ）。どの試験も ignore 属性付き。

use super::*;
use fandhe_silicon_core::memory::{BufferRequirements, HeapDescriptor, HeapHandle};
use objc2::rc::Weak;

/// 試験の device の確保の上限。
const LIMIT: u64 = 8 << 20;
/// 試験のヒープの大きさ。
const HEAP: u64 = 1 << 20;
const LEN: u64 = 4096;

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

fn heap(device: &MetalDevice) -> HeapHandle {
    device
        .create_heap(&HeapDescriptor::new(HEAP, usage()))
        .expect("heap")
}

fn need(device: &MetalDevice, byte_len: u64) -> BufferRequirements {
    device
        .buffer_requirements(byte_len, usage())
        .expect("requirements")
}

fn place(device: &MetalDevice, heap: &HeapHandle, offset: u64, byte_len: u64) -> BufferHandle {
    device
        .place_buffer(heap, offset, byte_len, usage())
        .expect("place")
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

/// （使用中, 再利用の空き）。
fn held(device: &MetalDevice) -> (u64, u64) {
    let held = device.memory_report().held();
    (held.in_use_bytes(), held.cached_bytes())
}

fn invalid<T>(result: Result<T, ContractError>) -> bool {
    matches!(result, Err(ContractError::InvalidArgument(_)))
}

/// 置いたバッファは渡した長さを持ち、全バイトが 0。`free` と `destroy` のどちらで手放しても、同じ場所が 0 で渡る。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_placed_buffer_starts_zeroed_and_keeps_its_length() {
    type Release = fn(&MetalDevice, BufferHandle);
    let releases: [Release; 2] = [|d, b| d.free(b), |d, b| MemoryOps::destroy(d, b)];
    let device = new_device();
    let heap = heap(&device);
    for release in releases {
        let first = place(&device, &heap, 0, 100);
        assert_eq!(first.size(), 100);
        assert_eq!(read(&device, &first), vec![0; 100]);
        device.upload(&first, 0, &[0xA5; 100]).expect("upload");
        release(&device, first);
        let next = place(&device, &heap, 0, 100);
        assert_eq!(read(&device, &next), vec![0; 100]);
        release(&device, next);
    }
    assert_eq!(device.test_pool_len(), 0);
    assert_eq!(held(&device), (HEAP, 0));
}

/// 状態を 2 回読んで同じ値になり、置いたバッファの中身は変わらない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn reading_the_purgeable_state_does_not_change_it() {
    let device = new_device();
    let heap = heap(&device);
    let placed = place(&device, &heap, 0, LEN);
    device.upload(&placed, 0, &[0xA5; 4096]).expect("upload");
    let first = device.heap_purgeable_state(&heap).expect("state");
    let second = device.heap_purgeable_state(&heap).expect("state");
    eprintln!("purgeable state: {first:?}, {second:?}");
    assert_eq!(first, second);
    assert_eq!(read(&device, &placed), vec![0xA5; 4096]);

    let foreign = new_device().heap_purgeable_state(&heap);
    assert_eq!(foreign.err(), Some(ContractError::DeviceMismatch));
    let forged = HeapHandle::__backend_new(device.current_generation(), u64::MAX, device.id);
    assert!(invalid(device.heap_purgeable_state(&forged)));
    // 置いたバッファが残り、ヒープが手放される前でも、解放を受けたヒープは拒む。
    let copy = HeapHandle::__backend_new(
        heap.__backend_generation(),
        heap.__backend_id(),
        heap.__backend_device_id(),
    );
    device.release_heap(heap);
    assert!(invalid(device.heap_purgeable_state(&copy)));
    device.free(placed);
}

/// 途中を占めた状態で、続いた空きの最大の大きさに収まるバッファが置け、超える長さは置けない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn the_largest_free_size_can_be_placed() {
    let device = new_device();
    let heap = heap(&device);
    let align = need(&device, HEAP / 2).alignment();
    let first = place(&device, &heap, HEAP / 4, LEN);
    device.upload(&first, 0, &[0x5A; 4096]).expect("upload");
    let start = (HEAP / 4 + need(&device, LEN).size()).next_multiple_of(align);
    let largest = device.heap_max_available(&heap, align).expect("free");
    assert_eq!(largest, HEAP - start);

    // 要る大きさは長さより大きくてよいので、空きに収まる長さを選ぶ。
    let len = (0..16)
        .map(|step| largest - step * align)
        .find(|&len| need(&device, len).size() <= largest)
        .expect("a length that fits");
    assert!(need(&device, len).alignment() <= align);
    let over = device.place_buffer(&heap, start, largest + 1, usage());
    assert!(invalid(over));
    let placed = place(&device, &heap, start, len);
    let bytes = vec![0xC3; usize::try_from(len).expect("len")];
    device.upload(&placed, 0, &bytes).expect("upload");
    assert_eq!(read(&device, &placed), bytes);
    assert_eq!(read(&device, &first), vec![0x5A; 4096]);
    device.free(placed);
    device.free(first);
}

/// 重なる・ずれた・はみ出す位置、用途の外、別の device と偽ったハンドルは拒み、何も変えない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn overlapping_and_misaligned_places_are_refused_and_change_nothing() {
    let device = new_device();
    let heap = heap(&device);
    let need = need(&device, LEN);
    let kept = place(&device, &heap, need.size(), LEN);
    device.upload(&kept, 0, &[0x5A; 4096]).expect("upload");
    let free = device.heap_max_available(&heap, 1).expect("free");
    let entries = device.lock_buffers().map.len();

    let last = HEAP - need.size() + need.alignment();
    let mut bad = vec![(need.size(), LEN), (0, need.size() + 1), (last, LEN)];
    if need.alignment() > 1 {
        bad.push((1, LEN));
    }
    bad.push((u64::MAX - need.alignment() + 1, LEN));
    for (offset, byte_len) in bad {
        let result = device.place_buffer(&heap, offset, byte_len, usage());
        assert!(invalid(result), "offset={offset} byte_len={byte_len}");
    }
    assert!(invalid(device.place_buffer(&heap, 0, 0, usage())));
    let outside = usage() | BufferUsage::MAP_READ;
    assert!(invalid(device.place_buffer(&heap, 0, LEN, outside)));
    let forged = HeapHandle::__backend_new(device.current_generation(), u64::MAX, device.id);
    assert!(invalid(device.place_buffer(&forged, 0, LEN, usage())));
    let foreign = new_device().place_buffer(&heap, 0, LEN, usage());
    assert_eq!(foreign.err(), Some(ContractError::DeviceMismatch));

    assert_eq!(device.heap_max_available(&heap, 1), Ok(free));
    assert_eq!(device.lock_buffers().map.len(), entries);
    assert_eq!(read(&device, &kept), vec![0x5A; 4096]);
    assert!(invalid(device.heap_max_available(&heap, 3)));
    let export = HeapDescriptor::new(HEAP, usage() | BufferUsage::EXPORTABLE);
    assert!(matches!(
        device.create_heap(&export),
        Err(ContractError::Unsupported { .. })
    ));
    for byte_len in [0, LIMIT + 1] {
        assert!(invalid(
            device.create_heap(&HeapDescriptor::new(byte_len, usage()))
        ));
        assert!(invalid(device.buffer_requirements(byte_len, usage())));
    }
}

/// 解放を受けたヒープは、置いたバッファが残る間は持ち続け、最後のバッファの解放で返す。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_heap_outlives_its_release_while_a_buffer_lives() {
    let device = new_device();
    let heap = heap(&device);
    let forged = HeapHandle::__backend_new(
        heap.__backend_generation(),
        heap.__backend_id(),
        heap.__backend_device_id(),
    );
    let placed = place(&device, &heap, 0, LEN);
    device.upload(&placed, 0, &[0xA5; 4096]).expect("upload");
    // 別の device への解放は何もしない。
    let other = HeapHandle::__backend_new(
        heap.__backend_generation(),
        heap.__backend_id(),
        heap.__backend_device_id(),
    );
    new_device().release_heap(other);
    assert!(device.heap_max_available(&heap, 1).is_ok());
    device.release_heap(heap);
    assert_eq!(held(&device), (HEAP, 0));
    assert!(invalid(device.place_buffer(
        &forged,
        HEAP / 2,
        LEN,
        usage()
    )));
    assert_eq!(read(&device, &placed), vec![0xA5; 4096]);
    device.free(placed);
    assert_eq!(held(&device), (0, 0));
}

/// 使用量の上限と作成の閾値は、ヒープを作るときに全長で照らし、中への配置では数え直さない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn the_memory_limit_counts_the_whole_heap() {
    let mut device = new_device();
    let refused = |byte_len| {
        Some(ContractError::AllocationFailed {
            requested_bytes: byte_len,
        })
    };
    let desc = HeapDescriptor::new(HEAP, usage());
    assert_eq!(device.set_memory_limit(Some(HEAP - 1)), Ok(()));
    assert_eq!(device.create_heap(&desc).err(), refused(HEAP));
    assert_eq!(device.set_memory_limit(Some(HEAP)), Ok(()));
    let heap = heap(&device);
    // 上限ちょうどでも、中への配置は通る。
    let placed = place(&device, &heap, 0, LEN);
    assert_eq!(held(&device), (HEAP, 0));
    assert_eq!(device.allocate(64, usage()).err(), refused(64));
    assert_eq!(device.set_memory_limit(None), Ok(()));

    device.thresholds.for_resource_creation = Some(100);
    device.budget_override = Some(1);
    assert_eq!(device.create_heap(&desc).err(), refused(HEAP));
    let second = place(&device, &heap, HEAP / 2, LEN);
    assert_eq!(held(&device), (HEAP, 0));
    device.free(placed);
    device.free(second);
}

/// 問い合わせた大きさと整列で、置ける。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn returned_requirements_are_enough_to_place() {
    let device = new_device();
    let heap = heap(&device);
    let mut end = 0_u64;
    let mut placed = Vec::new();
    for byte_len in [1, 100, LEN, 65537] {
        let need = need(&device, byte_len);
        println!(
            "byte_len={byte_len} size={} alignment={}",
            need.size(),
            need.alignment()
        );
        assert!(need.size() >= byte_len && need.alignment().is_power_of_two());
        // 値は用途によらない。
        let other = device.buffer_requirements(byte_len, BufferUsage::MAP_READ);
        assert_eq!(other, Ok(need));
        let offset = end.next_multiple_of(need.alignment());
        placed.push(place(&device, &heap, offset, byte_len));
        end = offset + need.size();
    }
    placed.into_iter().for_each(|buffer| device.free(buffer));
    assert_eq!(device.heap_max_available(&heap, 1), Ok(HEAP));
}

/// 常駐の合計はヒープを全長で 1 回だけ数える。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn residency_counts_the_whole_heap_once() {
    let device = new_device();
    let heap = heap(&device);
    let need = need(&device, LEN);
    let first = place(&device, &heap, 0, LEN);
    let second = place(&device, &heap, need.size(), LEN);
    let set = device.create_residency_set().expect("set");
    let limit = |byte_len| device.set_residency_limit(Some(byte_len));
    assert_eq!(limit(HEAP - 1), Ok(()));
    device.residency_set_add(&set, &first).expect("add");
    assert!(invalid(device.residency_set_commit(&set)));
    assert_eq!(limit(HEAP), Ok(()));
    device.residency_set_add(&set, &second).expect("add");
    assert_eq!(device.residency_set_commit(&set), Ok(()));
    device.free(first);
    assert!(invalid(limit(HEAP - 1)));
    device.free(second);
    assert_eq!(limit(0), Ok(()));
}

/// ロストの後の解放は何もせず、ヒープは device が持ったままになる。
#[cfg(feature = "fault-injection")]
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_release_after_a_loss_leaves_the_heap_to_the_device() {
    use fandhe_silicon_core::fault::{HookFault, inject};
    let device = new_device();
    let heap = heap(&device);
    let number = heap.__backend_id();
    assert_eq!(
        inject(
            device.fault_hooks(),
            HookFault::DeviceLost(DeviceLostReason::Unknown)
        ),
        Ok(())
    );
    assert!(matches!(
        device.place_buffer(&heap, 0, LEN, usage()),
        Err(ContractError::DeviceLost { .. })
    ));
    assert!(matches!(
        device.heap_purgeable_state(&heap),
        Err(ContractError::DeviceLost { .. })
    ));
    device.release_heap(heap);
    assert_eq!(device.lock_buffers().heaps.byte_len(number), Some(HEAP));
}

/// 門で止めた投入が使う場所は渡らず、門を開けて回収した後は、同じ場所が 0 で渡る。
#[cfg(all(feature = "fault-injection", feature = "native-blocking-wait"))]
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_place_in_use_by_the_gpu_is_refused() {
    use fandhe_silicon_core::fault::{HookFault, inject};
    type Release = fn(&MetalDevice, BufferHandle);
    let releases: [Release; 2] = [|d, b| d.free(b), |d, b| MemoryOps::destroy(d, b)];
    for release in releases {
        let device = new_device();
        let heap = heap(&device);
        let source = device.allocate(LEN, usage()).expect("source");
        device.upload(&source, 0, &[0xA5; 4096]).expect("upload");
        let first = place(&device, &heap, 0, LEN);
        let mut encoder = device.create_encoder();
        device
            .copy_buffer_to_buffer(&mut encoder, &source, 0, &first, 0, LEN)
            .expect("record");
        assert_eq!(inject(device.fault_hooks(), HookFault::ArmGate), Ok(()));
        let token = device.submit(encoder, &[]).expect("submit");
        release(&device, first);
        assert_eq!(device.pending_release_count(), Some(1));
        assert!(invalid(device.place_buffer(&heap, 0, LEN, usage())));
        let need = need(&device, LEN);
        assert_eq!(device.heap_max_available(&heap, 1), Ok(HEAP - need.size()));

        assert_eq!(inject(device.fault_hooks(), HookFault::OpenGate), Ok(()));
        let limit = std::time::Duration::from_secs(5);
        assert_eq!(device.wait_blocking(token, Some(limit)), Ok(()));
        // 待ちが完了を見て戻った時点では回収が済んでいるとは限らないので、回収の点を 1 回通す。
        assert_eq!(device.poll(token), CompletionState::Complete);
        assert_eq!(device.pending_release_count(), Some(0));
        let after = place(&device, &heap, 0, LEN);
        assert_eq!(read(&device, &after), vec![0; 4096]);
    }
}

/// 置いたバッファは、使う投入が終わるまで書き込みを拒み、対応付けと解放したヒープの扱いを待たせる。
#[cfg(all(feature = "fault-injection", feature = "native-blocking-wait"))]
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_placed_buffer_waits_and_maps_like_an_ordinary_buffer() {
    use fandhe_silicon_core::fault::{HookFault, inject};
    let device = new_device();
    let mapped_usage = BufferUsage::MAP_READ | BufferUsage::STORAGE | BufferUsage::UPLOAD;
    let heap = device
        .create_heap(&HeapDescriptor::new(HEAP, mapped_usage))
        .expect("heap");
    let source = device.allocate(LEN, usage()).expect("source");
    device.upload(&source, 0, &[0xA5; 4096]).expect("upload");
    let placed = device
        .place_buffer(&heap, 0, LEN, mapped_usage)
        .expect("place");
    let mut encoder = device.create_encoder();
    device
        .copy_buffer_to_buffer(&mut encoder, &source, 0, &placed, 0, LEN)
        .expect("record");
    assert_eq!(inject(device.fault_hooks(), HookFault::ArmGate), Ok(()));
    let token = device.submit(encoder, &[]).expect("submit");
    assert!(invalid(device.upload(&placed, 0, &[0; 4096])));
    let result: Arc<Mutex<Option<Result<(), ContractError>>>> = Arc::default();
    let sink = Arc::clone(&result);
    device.map_async(
        &placed,
        MapMode::Read,
        0,
        LEN,
        Box::new(move |r| *sink.lock().expect("lock") = Some(r)),
    );
    assert_eq!(*result.lock().expect("lock"), None);
    device.release_heap(heap);

    assert_eq!(inject(device.fault_hooks(), HookFault::OpenGate), Ok(()));
    let limit = std::time::Duration::from_secs(5);
    assert_eq!(device.wait_blocking(token, Some(limit)), Ok(()));
    assert_eq!(device.poll(token), CompletionState::Complete);
    assert_eq!(*result.lock().expect("lock"), Some(Ok(())));
    let view = device.mapped_range(&placed, 0, LEN).expect("view");
    assert_eq!(&view[..], &[0xA5; 4096][..]);
    drop(view);
    let mut placed = placed;
    assert_eq!(device.unmap(&mut placed), Ok(()));
    device.free(placed);
    assert_eq!(held(&device).0, LEN);
}

/// 落とさずに忘れたビューがある device は、`Drop` の後もヒープを残す。ビューの無いヒープも残す。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_forgotten_view_keeps_the_heaps_through_the_device_drop() {
    let device = new_device();
    let mapped_usage = BufferUsage::MAP_READ | BufferUsage::STORAGE;
    let lent = device
        .create_heap(&HeapDescriptor::new(HEAP, mapped_usage))
        .expect("heap");
    let placed = device
        .place_buffer(&lent, 0, LEN, mapped_usage)
        .expect("place");
    let spare = heap(&device);
    let (heaps, buffers) = {
        let mut table = device.lock_buffers();
        let heaps = [&lent, &spare].map(|heap| {
            let (number, generation) = (heap.__backend_id(), heap.__backend_generation());
            let taken = table.heaps.take_at(number, generation, HEAP / 2, LEN, 1);
            let (place, native) = taken.expect("free");
            let weak = Weak::from_retained(native);
            assert!(table.heaps.cancel(place).is_none());
            weak
        });
        let buffers: Vec<_> = table
            .map
            .values()
            .map(|entry| Weak::from_retained(&entry.buffer))
            .collect();
        (heaps, buffers)
    };
    let mapped = Box::new(|result: Result<(), ContractError>| result.expect("map"));
    device.map_async(&placed, MapMode::Read, 0, LEN, mapped);
    std::mem::forget(device.mapped_range(&placed, 0, LEN).expect("view"));
    drop(device);
    assert_eq!(buffers.len(), 1);
    assert!(buffers.iter().all(|buffer| buffer.load().is_some()));
    assert!(heaps.iter().all(|heap| heap.load().is_some()));
}
