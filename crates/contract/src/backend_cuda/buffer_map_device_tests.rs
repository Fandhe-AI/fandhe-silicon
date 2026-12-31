//! バッファの対応付けを CUDA の device で照らす試験（TASK-349 のポインタ）。どの試験も ignore 属性付き。

use super::*;
#[cfg(feature = "fault-injection")]
use std::sync::mpsc::RecvTimeoutError;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

const LEN: u64 = 64;

/// 待ちの上限。過ぎたら落とす。
const LIMIT: Duration = Duration::from_secs(20);

fn request(ownership: DeviceOwnership) -> DeviceRequest {
    DeviceRequest {
        backend: BACKEND,
        profile: Profile::ComputeOnly,
        ownership,
    }
}

fn new_device() -> CudaDevice {
    open_device(request(DeviceOwnership::ProductIndependent)).expect("CUDA device")
}

/// 読みで対応付けるバッファの用途。
fn readable() -> BufferUsage {
    BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD | BufferUsage::MAP_READ
}

/// 書きで対応付けるバッファの用途。
fn writable() -> BufferUsage {
    BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD | BufferUsage::MAP_WRITE
}

fn ramp() -> Vec<u8> {
    (0..LEN).map(|i| u8::try_from(i).expect("small")).collect()
}

fn buffer(device: &CudaDevice, usage: BufferUsage) -> BufferHandle {
    device.allocate(LEN, usage).expect("allocate")
}

/// 写したハンドル。
fn copy_of(handle: &BufferHandle) -> BufferHandle {
    BufferHandle::__backend_new(
        handle.__backend_generation(),
        handle.__backend_id(),
        handle.__backend_device_id(),
        handle.size(),
        handle.usage(),
    )
}

fn map(
    device: &CudaDevice,
    buffer: &BufferHandle,
    mode: MapMode,
    offset: u64,
    len: u64,
) -> Receiver<Result<(), ContractError>> {
    let (sender, receiver) = channel();
    device.map_async(
        buffer,
        mode,
        offset,
        len,
        Box::new(move |result| sender.send(result).expect("send")),
    );
    receiver
}

/// その場で成功する対応付け。
fn map_now(device: &CudaDevice, buffer: &BufferHandle, mode: MapMode) {
    let got = map(device, buffer, mode, 0, LEN).try_recv();
    assert_eq!(got, Ok(Ok(())));
}

fn invalid<T>(result: &Result<T, ContractError>) -> bool {
    matches!(result, Err(ContractError::InvalidArgument(_)))
}

fn read(device: &CudaDevice, buffer: &BufferHandle) -> Result<Vec<u8>, ContractError> {
    device.read("download_blocking", buffer, 0, buffer.size())
}

/// `done` が真になるまで `poll` をくり返す。
fn poll_until(device: &CudaDevice, token: SubmitToken, mut done: impl FnMut() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(started.elapsed() < LIMIT, "timed out");
        let _ = device.poll(token);
        std::thread::yield_now();
    }
}

fn complete(device: &CudaDevice, token: SubmitToken) {
    poll_until(device, token, || {
        device.poll(token) == CompletionState::Complete
    });
}

/// `src` を `dst` へ写す投入。
fn copy(
    device: &CudaDevice,
    src: &BufferHandle,
    dst: &BufferHandle,
) -> Result<SubmitToken, ContractError> {
    let mut encoder = device.create_encoder();
    device
        .copy_buffer_to_buffer(&mut encoder, src, 0, dst, 0, LEN)
        .expect("record");
    device.submit(encoder, &[])
}

/// 門で止めた `copy`。
#[cfg(feature = "fault-injection")]
fn held_copy(device: &CudaDevice, src: &BufferHandle, dst: &BufferHandle) -> SubmitToken {
    device.arm_gate().expect("arm");
    copy(device, src, dst).expect("submit")
}

fn slot_of(device: &CudaDevice, handle: &BufferHandle) -> u64 {
    device.lock().map[&handle.__backend_id()].slot
}

#[test]
#[ignore = "requires a CUDA device"]
fn a_read_view_returns_the_uploaded_bytes() {
    let device = new_device();
    let mut src = buffer(&device, readable());
    device.upload(&src, 0, &ramp()).expect("upload");
    map_now(&device, &src, MapMode::Read);
    {
        let all = device.mapped_range(&src, 0, LEN).expect("all");
        let part = device.mapped_range(&src, 8, 16).expect("part");
        assert_eq!(&all[..], &ramp()[..]);
        assert_eq!(&part[..], &ramp()[8..24]);
        assert!(device.mapped_range(&src, 8, 0).expect("empty").is_empty());
        assert!(invalid(&device.mapped_range(&src, 0, LEN + 4)));
        assert!(invalid(&device.mapped_range(&src, 4, 8)));
    }
    assert!(invalid(
        &device.mapped_range_mut(&mut src, 0, LEN).map(drop)
    ));
    assert_eq!(device.unmap(&mut src), Ok(()));
    assert_eq!(device.unmap(&mut src), Ok(()));
    assert!(invalid(&device.mapped_range(&src, 0, LEN)));
    assert_eq!(read(&device, &src), Ok(ramp()));
}

/// 部分範囲の対応付けは、その範囲の中だけのビューを貸し、解除はその範囲だけを書き戻す。
#[test]
#[ignore = "requires a CUDA device"]
fn a_partial_mapping_lends_only_its_own_range() {
    let device = new_device();
    let mut src = buffer(&device, writable());
    device.upload(&src, 0, &ramp()).expect("upload");
    let got = map(&device, &src, MapMode::Write, 8, 16).try_recv();
    assert_eq!(got, Ok(Ok(())));
    assert!(invalid(&device.mapped_range_mut(&mut src, 0, 16).map(drop)));
    assert!(invalid(
        &device.mapped_range_mut(&mut src, 16, 16).map(drop)
    ));
    device
        .mapped_range_mut(&mut src, 16, 8)
        .expect("inside")
        .copy_from_slice(&[7; 8])
        .expect("copy");
    assert_eq!(device.unmap(&mut src), Ok(()));
    let mut expected = ramp();
    expected[16..24].fill(7);
    assert_eq!(read(&device, &src), Ok(expected));
}

/// 書き込み用のビューで書いた内容は、解除の後の読み戻しと投入で、同じ内容の `upload` と同じに読める。
#[test]
#[ignore = "requires a CUDA device"]
fn bytes_written_through_a_view_read_back_like_an_upload() {
    let device = new_device();
    let mut src = buffer(&device, writable());
    let uploaded = buffer(&device, readable());
    let dst = buffer(&device, readable());
    map_now(&device, &src, MapMode::Write);
    assert!(invalid(&device.mapped_range(&src, 0, LEN)));
    device
        .mapped_range_mut(&mut src, 0, LEN)
        .expect("view")
        .copy_from_slice(&ramp())
        .expect("copy");
    assert_eq!(device.unmap(&mut src), Ok(()));
    device.upload(&uploaded, 0, &ramp()).expect("upload");
    let written = read(&device, &src);
    assert_eq!(written, Ok(ramp()));
    assert_eq!(written, read(&device, &uploaded));
    let token = copy(&device, &src, &dst).expect("submit");
    complete(&device, token);
    assert_eq!(read(&device, &dst), Ok(ramp()));
}

/// 書き込み用のビューの長さ・空の判定・絞り。
#[test]
#[ignore = "requires a CUDA device"]
fn a_write_view_reports_its_length_and_narrows() {
    let device = new_device();
    let mut src = buffer(&device, writable());
    device.upload(&src, 0, &ramp()).expect("upload");
    map_now(&device, &src, MapMode::Write);
    {
        let mut view = device.mapped_range_mut(&mut src, 0, LEN).expect("view");
        assert_eq!(view.len(), LEN);
        assert!(!view.is_empty());
        assert!(invalid(&view.copy_from_slice(&[0; 3])));
        {
            let mut part = view.slice(8, 4).expect("slice");
            assert_eq!(part.len(), 4);
            part.copy_from_slice(&[9; 4]).expect("part");
        }
        assert!(invalid(&view.slice(LEN, 1).map(drop)));
        assert!(view.slice(LEN, 0).expect("end").is_empty());
    }
    let empty = device.mapped_range_mut(&mut src, LEN, 0).expect("empty");
    assert_eq!((empty.len(), empty.is_empty()), (0, true));
    drop(empty);
    assert_eq!(device.unmap(&mut src), Ok(()));
    let mut expected = ramp();
    expected[8..12].fill(9);
    assert_eq!(read(&device, &src), Ok(expected));
}

#[test]
#[ignore = "requires a CUDA device"]
fn a_mapped_buffer_is_refused_by_uploads_downloads_and_submissions() {
    let device = new_device();
    let mut src = buffer(&device, readable());
    let dst = buffer(&device, readable());
    let mut recorded = device.create_encoder();
    device
        .copy_buffer_to_buffer(&mut recorded, &src, 0, &dst, 0, LEN)
        .expect("record before the mapping");
    map_now(&device, &src, MapMode::Read);
    assert!(invalid(&device.upload(&src, 0, &[1; 4])));
    assert!(invalid(&read(&device, &src)));
    let (sender, downloaded) = channel();
    device.download_async(
        &src,
        0,
        LEN,
        Box::new(move |r| sender.send(r.map(drop)).expect("send")),
    );
    assert!(invalid(&downloaded.try_recv().expect("now")));
    assert!(invalid(
        &map(&device, &src, MapMode::Read, 0, LEN)
            .try_recv()
            .expect("now")
    ));
    // 対応付けの前の記録は投入で拒み、対応付け中の記録は記録で拒む。
    assert!(invalid(&device.submit(recorded, &[]).map(drop)));
    let mut encoder = device.create_encoder();
    for (from, to) in [(&src, &dst), (&dst, &src)] {
        let recorded = device.copy_buffer_to_buffer(&mut encoder, from, 0, to, 0, LEN);
        assert!(invalid(&recorded));
    }
    assert!(invalid(&device.clear_buffer(&mut encoder, &src, 0, LEN)));
    assert_eq!(device.unmap(&mut src), Ok(()));
    let token = copy(&device, &src, &dst).expect("after unmap");
    complete(&device, token);
}

#[test]
#[ignore = "requires a CUDA device"]
fn map_async_checks_its_arguments() {
    let device = new_device();
    let other = new_device();
    let src = buffer(&device, readable());
    let plain = buffer(&device, BufferUsage::STORAGE | BufferUsage::DOWNLOAD);
    let now = |b: &BufferHandle, mode, offset, len| {
        map(&device, b, mode, offset, len).try_recv().expect("now")
    };
    assert!(invalid(&now(&plain, MapMode::Read, 0, LEN)));
    assert!(invalid(&now(&src, MapMode::Write, 0, LEN)));
    let write_only = buffer(&device, writable());
    assert!(invalid(&now(&write_only, MapMode::Read, 0, LEN)));
    assert!(invalid(&now(&plain, MapMode::Write, 0, LEN)));
    assert!(invalid(&now(&src, MapMode::Read, 0, LEN + 4)));
    assert!(invalid(&now(&src, MapMode::Read, 4, 8)));
    assert!(invalid(&now(&src, MapMode::Read, 0, 2)));
    let resized = BufferHandle::__backend_new(
        src.__backend_generation(),
        src.__backend_id(),
        src.__backend_device_id(),
        LEN * 2,
        src.usage(),
    );
    assert!(invalid(&now(&resized, MapMode::Read, 0, LEN)));
    let foreign = buffer(&other, readable());
    assert_eq!(
        now(&foreign, MapMode::Read, 0, LEN),
        Err(ContractError::DeviceMismatch)
    );
    assert_eq!(now(&src, MapMode::Read, 0, LEN), Ok(()));
}

// MEM-114
/// offset の整列の下限は、直に読み直した対応付けの可否に合い、値が 1 でも `map_async` の offset は 8 の倍数を求める。
#[test]
#[ignore = "requires a CUDA device"]
fn the_offset_alignment_follows_the_mapping_support_and_does_not_relax_the_check() {
    use cudarc::driver::sys::CUdevice_attribute as Attr;
    let device = new_device();
    let native = device
        .stream
        .context()
        .attribute(Attr::CU_DEVICE_ATTRIBUTE_CAN_MAP_HOST_MEMORY)
        .expect("attribute");
    let key = XLIMIT_MIN_MAP_OFFSET_ALIGNMENT;
    let q = device.query_value(key);
    println!("can map host memory: {native}, {q:?}");
    let expected = (native == 1).then_some(LimitValue::Integer(1));
    assert_eq!(q.value(), expected);
    assert_eq!(q.query(), device.query_ex(FEATURE_MAPPABLE_PRIMARY_BUFFERS));
    assert_eq!(q.query(), device.query_ex(FeatureId(key.0)));
    assert_eq!(q.level(), device.query(FeatureId(key.0)));
    if native == 1 {
        let src = buffer(&device, readable());
        for offset in [1, 4] {
            let refused = map(&device, &src, MapMode::Read, offset, 8);
            assert!(invalid(&refused.try_recv().expect("now")), "{offset}");
        }
        let mapped = map(&device, &src, MapMode::Read, 8, 8);
        assert_eq!(mapped.try_recv().expect("now"), Ok(()));
    }
}

/// 書き戻しに失敗した解除は、その失敗を返し、対応付けと書いた内容を残す。
#[test]
#[ignore = "requires a CUDA device"]
fn a_failed_write_back_keeps_the_mapping() {
    let device = new_device();
    let mut src = buffer(&device, writable());
    map_now(&device, &src, MapMode::Write);
    device
        .mapped_range_mut(&mut src, 0, LEN)
        .expect("view")
        .copy_from_slice(&ramp())
        .expect("copy");
    device.injection.arm(
        "memcpy_htod",
        cudarc::driver::sys::CUresult::CUDA_ERROR_INVALID_VALUE,
    );
    assert!(matches!(
        device.unmap(&mut src),
        Err(ContractError::BackendFailure { .. })
    ));
    assert!(invalid(&read(&device, &src)));
    drop(device.mapped_range_mut(&mut src, 0, LEN).expect("again"));
    assert_eq!(device.unmap(&mut src), Ok(()));
    assert_eq!(read(&device, &src), Ok(ramp()));
}

#[cfg(feature = "fault-injection")]
#[test]
#[ignore = "requires a CUDA device"]
fn map_async_waits_for_the_submissions_that_use_the_buffer() {
    let device = new_device();
    let src = buffer(&device, readable());
    let mut dst = buffer(&device, readable());
    device.upload(&src, 0, &ramp()).expect("upload");
    let token = held_copy(&device, &src, &dst);
    let result = map(&device, &dst, MapMode::Read, 0, LEN);
    assert_eq!(device.poll(token), CompletionState::Pending);
    assert!(result.try_recv().is_err());
    // 拒みが壊れていると、下の呼び出しは閉じた門を上限なしで待つ。期限が来たら門を開けて、試験を落とす。
    std::thread::scope(|scope| {
        let (done, watched) = channel::<()>();
        let device = &device;
        scope.spawn(move || {
            if watched.recv_timeout(LIMIT) == Err(RecvTimeoutError::Timeout) {
                let _ = device.open_gate();
            }
        });
        let _done = done;
        assert!(invalid(&device.mapped_range(&dst, 0, LEN)));
        assert!(invalid(&read(device, &dst)));
        assert!(invalid(&device.upload(&dst, 0, &[1; 4])));
    });
    device.open_gate().expect("open");
    let mut got = None;
    poll_until(&device, token, || {
        got = got.take().or_else(|| result.try_recv().ok());
        got.is_some()
    });
    assert_eq!(got, Some(Ok(())));
    assert_eq!(
        &device.mapped_range(&dst, 0, LEN).expect("view")[..],
        &ramp()[..]
    );
    assert_eq!(device.unmap(&mut dst), Ok(()));
    assert!(result.try_recv().is_err());
}

/// 空の範囲の対応付けも、先の投入の完了の後に済む。
#[cfg(feature = "fault-injection")]
#[test]
#[ignore = "requires a CUDA device"]
fn an_empty_mapping_also_waits_for_the_submissions() {
    let device = new_device();
    let src = buffer(&device, readable());
    let mut dst = buffer(&device, readable());
    let token = held_copy(&device, &src, &dst);
    let result = map(&device, &dst, MapMode::Read, 8, 0);
    assert!(result.try_recv().is_err());
    device.open_gate().expect("open");
    let mut got = None;
    poll_until(&device, token, || {
        got = got.take().or_else(|| result.try_recv().ok());
        got.is_some()
    });
    assert_eq!(got, Some(Ok(())));
    assert!(device.mapped_range(&dst, 8, 0).expect("view").is_empty());
    assert_eq!(device.unmap(&mut dst), Ok(()));
}

/// 待ちの間の `unmap`・`free`・`destroy` は、その呼び出しの中で callback に `InvalidArgument` を 1 回渡す。
#[cfg(feature = "fault-injection")]
#[test]
#[ignore = "requires a CUDA device"]
fn ending_or_releasing_a_waiting_mapping_cancels_it_once() {
    let device = new_device();
    let src = buffer(&device, readable());
    let [mut unmapped, freed, destroyed] = [(); 3].map(|()| buffer(&device, readable()));
    device.arm_gate().expect("arm");
    let mut encoder = device.create_encoder();
    for dst in [&unmapped, &freed, &destroyed] {
        device
            .copy_buffer_to_buffer(&mut encoder, &src, 0, dst, 0, LEN)
            .expect("record");
    }
    let token = device.submit(encoder, &[]).expect("submit");
    let results = [&unmapped, &freed, &destroyed].map(|b| map(&device, b, MapMode::Read, 0, LEN));
    assert_eq!(device.unmap(&mut unmapped), Ok(()));
    device.free(freed);
    MemoryOps::destroy(&device, destroyed);
    // `free` と `destroy` で取り消しても、値は `map_async` の名前の同じ取り消し。
    for result in &results {
        let got = result.try_recv().expect("cancelled");
        assert_eq!(got, Err(super::buffer_map::cancelled_map()));
    }
    // 印が残っていなければ、解除した後のバッファはすぐ使える。
    assert_eq!(device.test_readback_marks(&unmapped), 0);
    device.open_gate().expect("open");
    complete(&device, token);
    for result in &results {
        assert!(result.try_recv().is_err());
    }
    assert!(invalid(&device.mapped_range(&unmapped, 0, LEN)));
    device.upload(&unmapped, 0, &ramp()).expect("upload");
}

/// 同じ投入の完了の callback の中から待ちを `unmap` すると、戻った時点でそのバッファへ書ける。`remap` なら対応付け直す。
#[cfg(feature = "fault-injection")]
fn unmap_from_the_completion_callback(remap: bool) {
    let device = Arc::new(new_device());
    let src = buffer(&device, readable());
    let dst = buffer(&device, readable());
    let token = held_copy(&device, &src, &dst);
    let first = map(&device, &dst, MapMode::Read, 0, LEN);
    let (sender, inside) = channel();
    let mut handle = copy_of(&dst);
    let held = Arc::clone(&device);
    device.on_complete(
        token,
        Box::new(move |_| {
            let unmapped = held.unmap(&mut handle);
            let after = if remap {
                Err(map(&held, &handle, MapMode::Read, 0, LEN))
            } else {
                Ok(held.upload(&handle, 0, &ramp()))
            };
            sender.send((unmapped, after)).expect("send");
        }),
    );
    device.open_gate().expect("open");
    let mut got = None;
    poll_until(&device, token, || {
        got = got.take().or_else(|| inside.try_recv().ok());
        got.is_some()
    });
    let (unmapped, after) = got.expect("called");
    assert_eq!(unmapped, Ok(()));
    assert_eq!(
        first.try_recv(),
        Ok(Err(super::buffer_map::cancelled_map()))
    );
    assert!(first.try_recv().is_err());
    match after {
        Ok(uploaded) => assert_eq!(uploaded, Ok(())),
        Err(second) => {
            assert_eq!(second.recv_timeout(LIMIT), Ok(Ok(())));
            assert!(second.try_recv().is_err());
        }
    }
    assert_eq!(device.test_readback_marks(&dst), 0);
}

#[cfg(feature = "fault-injection")]
#[test]
#[ignore = "requires a CUDA device"]
fn unmapping_from_the_completion_callback_leaves_the_buffer_usable() {
    unmap_from_the_completion_callback(false);
}

#[cfg(feature = "fault-injection")]
#[test]
#[ignore = "requires a CUDA device"]
fn remapping_from_the_completion_callback_calls_each_callback_once() {
    unmap_from_the_completion_callback(true);
}

/// 読み戻しが待っているバッファは対応付けられない。
#[cfg(feature = "fault-injection")]
#[test]
#[ignore = "requires a CUDA device"]
fn map_async_is_refused_while_a_read_back_waits() {
    let device = new_device();
    let src = buffer(&device, readable());
    let dst = buffer(&device, readable());
    let token = held_copy(&device, &src, &dst);
    let (sender, downloaded) = channel();
    device.download_async(
        &dst,
        0,
        LEN,
        Box::new(move |r| sender.send(r.map(drop)).expect("send")),
    );
    assert!(invalid(
        &map(&device, &dst, MapMode::Read, 0, LEN)
            .try_recv()
            .expect("now")
    ));
    device.open_gate().expect("open");
    let mut got = None;
    poll_until(&device, token, || {
        got = got.take().or_else(|| downloaded.try_recv().ok());
        got.is_some()
    });
    assert_eq!(got, Some(Ok(())));
    map_now(&device, &dst, MapMode::Read);
}

/// ビューを貸している間の `free`・`destroy` は、実体を手放さない。写したハンドルから呼んでも同じ。
#[test]
#[ignore = "requires a CUDA device"]
fn releasing_a_lent_buffer_keeps_its_memory_until_the_view_returns() {
    let device = new_device();
    for destroy in [false, true] {
        let src = buffer(&device, readable());
        device.upload(&src, 0, &ramp()).expect("upload");
        map_now(&device, &src, MapMode::Read);
        let slot = slot_of(&device, &src);
        let view = device.mapped_range(&src, 0, LEN).expect("view");
        if destroy {
            MemoryOps::destroy(&device, copy_of(&src));
        } else {
            device.free(copy_of(&src));
        }
        assert_eq!(device.pending_release_count(), Some(1));
        // 回収の点を通っても、貸している間は残り、同じ大きさの確保は別のバッファになる。
        let next = buffer(&device, readable());
        assert_ne!(slot_of(&device, &next), slot);
        assert_eq!(&view[..], &ramp()[..]);
        assert_eq!(device.pending_release_count(), Some(1));
        drop(view);
        assert_eq!(device.pending_release_count(), Some(1));
        let last = buffer(&device, readable());
        assert_eq!(device.pending_release_count(), Some(0));
        device.free(next);
        device.free(last);
    }
}

/// 対応付け中でもビューが無ければ、手放しを遅らせない。対応付けも写しも残らず、device はその後も使える。
#[test]
#[ignore = "requires a CUDA device"]
fn releasing_a_mapped_buffer_without_views_ends_its_mapping_at_once() {
    let device = new_device();
    for destroy in [false, true] {
        for (usage, mode) in [(readable(), MapMode::Read), (writable(), MapMode::Write)] {
            let view = |buffer: &mut _| match mode {
                MapMode::Read => device.mapped_range(buffer, 0, LEN).map(drop),
                MapMode::Write => device.mapped_range_mut(buffer, 0, LEN).map(drop),
            };
            let mut src = buffer(&device, usage);
            device.upload(&src, 0, &ramp()).expect("upload");
            map_now(&device, &src, mode);
            assert_eq!(view(&mut src), Ok(()));
            let maps = Arc::strong_count(&device.maps);
            let mut old = copy_of(&src);
            if destroy {
                MemoryOps::destroy(&device, src);
            } else {
                device.free(src);
            }
            assert_eq!(device.pending_release_count(), Some(0));
            assert_eq!(Arc::strong_count(&device.maps), maps);
            assert!(invalid(&view(&mut old)));
            assert!(invalid(&device.unmap(&mut old)));
            // 同じ大きさの確保は、前の対応付けを引き継がない。
            let next = buffer(&device, usage);
            device.upload(&next, 0, &ramp()).expect("upload");
            assert_eq!(read(&device, &next), Ok(ramp()));
            device.free(next);
        }
    }
}

#[test]
#[ignore = "requires a CUDA device"]
fn a_second_write_view_is_refused_through_a_copied_handle() {
    let device = new_device();
    let mut src = buffer(&device, writable());
    map_now(&device, &src, MapMode::Write);
    let mut copied = copy_of(&src);
    let view = device.mapped_range_mut(&mut src, 0, LEN).expect("view");
    assert!(invalid(
        &device.mapped_range_mut(&mut copied, 0, LEN).map(drop)
    ));
    assert!(invalid(&device.unmap(&mut copied)));
    drop(view);
    assert_eq!(device.unmap(&mut copied), Ok(()));
}

/// 落とさないビューがあるバッファは、解除を拒み、手放しを遅らせたまま、device を落とせる。
#[test]
#[ignore = "requires a CUDA device"]
fn a_forgotten_view_keeps_the_copy_through_the_device_drop() {
    let device = new_device();
    let mut src = buffer(&device, readable());
    map_now(&device, &src, MapMode::Read);
    std::mem::forget(device.mapped_range(&src, 0, LEN).expect("view"));
    assert!(invalid(&device.unmap(&mut src)));
    device.free(src);
    let next = buffer(&device, readable());
    assert_eq!(device.pending_release_count(), Some(1));
    device.free(next);
    let maps = Arc::downgrade(&device.maps);
    drop(device);
    assert!(maps.upgrade().is_some());
}

/// 解除せずに device を落とすと、写しも一緒に解放される。
#[test]
#[ignore = "requires a CUDA device"]
fn dropping_the_device_ends_its_mappings() {
    let device = new_device();
    let src = buffer(&device, writable());
    map_now(&device, &src, MapMode::Write);
    let maps = Arc::downgrade(&device.maps);
    drop(device);
    assert!(maps.upgrade().is_none());
}

/// 待ちの間に device を落とすと、callback は 1 回だけ呼ばれ、写しは残らない。
#[cfg(feature = "fault-injection")]
#[test]
#[ignore = "requires a CUDA device"]
fn dropping_the_device_ends_a_waiting_mapping_once() {
    let device = new_device();
    let src = buffer(&device, readable());
    let dst = buffer(&device, readable());
    held_copy(&device, &src, &dst);
    let result = map(&device, &dst, MapMode::Read, 0, LEN);
    assert!(result.try_recv().is_err());
    let maps = Arc::downgrade(&device.maps);
    drop(device);
    assert!(result.try_recv().is_ok());
    assert!(result.try_recv().is_err());
    assert!(maps.upgrade().is_none());
}

/// 待ちの間にロストした対応付けは `DeviceLost` を受け、ロストの後の操作も同じ値を返す。
#[cfg(feature = "fault-injection")]
#[test]
#[ignore = "requires a CUDA device"]
fn a_loss_ends_a_waiting_mapping_with_device_lost() {
    let lost = |r: Result<(), ContractError>| matches!(r, Err(ContractError::DeviceLost { .. }));
    let device = new_device();
    let src = buffer(&device, readable());
    let mut dst = buffer(&device, readable());
    let token = held_copy(&device, &src, &dst);
    let result = map(&device, &dst, MapMode::Read, 0, LEN);
    device
        .simulate_device_lost(DeviceLostReason::Unknown)
        .expect("lose");
    device.open_gate().expect("open");
    assert_eq!(device.poll(token), CompletionState::Lost);
    assert!(lost(result.try_recv().expect("delivered")));
    assert!(result.try_recv().is_err());
    assert!(lost(device.unmap(&mut dst)));
    let again = map(&device, &dst, MapMode::Read, 0, LEN);
    assert!(lost(again.try_recv().expect("now")));
    assert!(lost(device.mapped_range(&dst, 0, LEN).map(drop)));
}

/// ビューを貸している間にロストしても、ビューは読め、手放したバッファの実体はビューが戻るまで残る。
#[cfg(feature = "fault-injection")]
#[test]
#[ignore = "requires a CUDA device"]
fn a_view_stays_readable_through_a_loss_and_a_free() {
    let device = new_device();
    let src = buffer(&device, readable());
    device.upload(&src, 0, &ramp()).expect("upload");
    map_now(&device, &src, MapMode::Read);
    let view = device.mapped_range(&src, 0, LEN).expect("view");
    let token = SubmitToken::__backend_new(src.__backend_generation(), 0, device.id);
    device
        .simulate_device_lost(DeviceLostReason::Unknown)
        .expect("lose");
    device.free(copy_of(&src));
    assert_eq!(device.poll(token), CompletionState::Lost);
    assert_eq!(device.pending_release_count(), Some(1));
    assert_eq!(&view[..], &ramp()[..]);
    drop(view);
    assert_eq!(device.poll(token), CompletionState::Lost);
    assert_eq!(device.pending_release_count(), Some(0));
}

/// 共有した device の別の値を破棄しても、ビューを貸している値と貸したメモリは使える。
#[test]
#[ignore = "requires a CUDA device"]
fn destroying_another_shared_value_keeps_the_view() {
    let open = || CudaDeviceProvider::request(request(DeviceOwnership::Shared)).expect("request");
    let (a, b) = (open(), open());
    assert_eq!(a.generation(), b.generation());
    let src = a.memory().allocate(LEN, readable()).expect("allocate");
    a.memory().upload(&src, 0, &ramp()).expect("upload");
    a.memory()
        .map_async(&src, MapMode::Read, 0, LEN, Box::new(|r| r.expect("map")));
    let view = a.memory().mapped_range(&src, 0, LEN).expect("view");
    b.destroy();
    assert_eq!(&view[..], &ramp()[..]);
    drop(view);
    a.destroy();
}

/// WebGPU が認める 4 つの用途の組は、ほかの用途が無くても対応付けられ、書いた内容が戻る。
#[test]
#[ignore = "requires a CUDA device"]
fn a_strict_device_maps_the_usages_webgpu_has() {
    use fandhe_silicon_core::scoped_device::__backend_with_flags;
    let device = CudaDeviceProvider::request(request(DeviceOwnership::ProductIndependent));
    let device = __backend_with_flags(
        device.expect("request"),
        InstanceFlags::STRICT_WEBGPU_COMPLIANCE,
    );
    let memory = device.memory();
    for (usage, mode) in [
        (BufferUsage::MAP_READ, MapMode::Read),
        (BufferUsage::MAP_READ | BufferUsage::UPLOAD, MapMode::Read),
        (BufferUsage::MAP_WRITE, MapMode::Write),
        (
            BufferUsage::MAP_WRITE | BufferUsage::DOWNLOAD,
            MapMode::Write,
        ),
    ] {
        let mut mapped = memory.allocate(LEN, usage).expect("allocate");
        memory.map_async(&mapped, mode, 0, LEN, Box::new(|r| r.expect("map")));
        match mode {
            MapMode::Read => {
                let view = memory.mapped_range(&mapped, 0, LEN).expect("view");
                assert_eq!(&view[..], &[0; 64]);
            }
            MapMode::Write => {
                let mut view = memory.mapped_range_mut(&mut mapped, 0, LEN).expect("view");
                view.copy_from_slice(&ramp()).expect("copy");
            }
        }
        assert_eq!(memory.unmap(&mut mapped), Ok(()));
        memory.free(mapped);
    }
}
