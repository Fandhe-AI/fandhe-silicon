//! バッファの対応付けを Metal の device で照らす試験（TASK-323 のポインタ）。どの試験も ignore 属性付き。

use super::device_tests::dispatch::pipeline;
use super::*;
use fandhe_silicon_core::execution::Binding;
use fandhe_silicon_core::memory::MemoryPlacement;
use std::sync::mpsc::{Receiver, channel};

pub(super) const LEN: u64 = 64;

pub(super) fn new_device() -> MetalDevice {
    let device = MTLCreateSystemDefaultDevice().expect("default device");
    let queue = device.newCommandQueue().expect("queue");
    MetalDevice::new(
        __backend_next_device_id().expect("id"),
        take_next(&NEXT_GENERATION).expect("generation"),
        String::new(),
        LimitsTable {
            max_buffer_bytes: 1 << 20,
            max_dispatch_dims: [u32::MAX; 3],
            max_texture_size: MAX_TEXTURE_SIZE,
        },
        device,
        queue,
    )
}

fn shared_device() -> Box<dyn Device> {
    MetalDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::Shared,
    })
    .expect("request")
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

fn buffer(device: &MetalDevice, usage: BufferUsage) -> BufferHandle {
    device.allocate(LEN, usage).expect("allocate")
}

pub(super) fn map(
    device: &MetalDevice,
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
pub(super) fn map_now(device: &MetalDevice, buffer: &BufferHandle, mode: MapMode) {
    let got = map(device, buffer, mode, 0, LEN).try_recv();
    assert_eq!(got, Ok(Ok(())));
}

pub(super) fn invalid<T>(result: &Result<T, ContractError>) -> bool {
    matches!(result, Err(ContractError::InvalidArgument(_)))
}

fn read(device: &MetalDevice, buffer: &BufferHandle) -> Result<Vec<u8>, ContractError> {
    device.read_range("read", buffer, 0, buffer.size())
}

/// 投入の完了まで `poll` する。
pub(super) fn complete(device: &MetalDevice, token: SubmitToken) {
    while device.poll(token) == CompletionState::Pending {
        std::thread::yield_now();
    }
    assert_eq!(device.poll(token), CompletionState::Complete);
}

/// `src` を `dst` へ写す投入。
fn copy(
    device: &MetalDevice,
    src: &BufferHandle,
    dst: &BufferHandle,
) -> Result<SubmitToken, ContractError> {
    let mut encoder = device.create_encoder();
    device
        .copy_buffer_to_buffer(&mut encoder, src, 0, dst, 0, LEN)
        .expect("record");
    device.submit(encoder, &[])
}

/// 試験専用。落とすと溜めた command buffer を必ず確定する。
pub(super) struct Held<'a>(&'a MetalDevice);

impl Drop for Held<'_> {
    fn drop(&mut self) {
        self.0.release_held_commits();
    }
}

pub(super) fn hold(device: &MetalDevice) -> Held<'_> {
    device.hold_commits();
    Held(device)
}

pub(super) fn finish(device: &MetalDevice, token: SubmitToken) {
    for buffer in device.release_held_commits() {
        buffer.waitUntilCompleted();
    }
    assert_eq!(device.poll(token), CompletionState::Complete);
}

/// 最後に使った投入が呼ぶ前に失敗して終わっていれば、一部だけの `upload` の後でも 3 つの読み出しは失敗する。全体の
/// `upload` の後と、後の投入の成功の後は読める。device はロストへ移らない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn reads_after_a_failed_last_use_fail_until_the_bytes_are_replaced() {
    let device = new_device();
    let src = buffer(&device, readable());
    let mut dst = buffer(&device, readable());
    // 書き込みの向きの対応付けに使う。`dst` と同じ投入が書く。
    let mut written = buffer(&device, writable());
    let fill = |dst: &BufferHandle, written: &BufferHandle| {
        let mut encoder = device.create_encoder();
        for target in [dst, written] {
            device
                .copy_buffer_to_buffer(&mut encoder, &src, 0, target, 0, LEN)
                .expect("record");
        }
        device.submit(encoder, &[]).expect("submit")
    };
    device.upload(&src, 0, &ramp()).expect("upload");
    let failed = |result: Result<(), ContractError>| {
        assert!(
            matches!(result, Err(ContractError::BackendFailure { .. })),
            "{result:?}"
        );
    };
    let download = |buffer: &BufferHandle| {
        let (sender, receiver) = channel();
        device.download_async(
            buffer,
            0,
            LEN,
            Box::new(move |result| sender.send(result).expect("send")),
        );
        receiver.try_recv().expect("called in the call")
    };
    for replace_by_upload in [true, false] {
        device.lock_submissions().arm_failure("injected".into());
        let token = fill(&dst, &written);
        while device.poll(token) == CompletionState::Pending {
            std::thread::yield_now();
        }
        assert_eq!(device.poll(token), CompletionState::Lost);
        device.upload(&dst, 0, &ramp()[..32]).expect("partial");
        failed(download(&dst).map(|_| ()));
        failed(
            map(&device, &dst, MapMode::Read, 0, LEN)
                .try_recv()
                .expect("called in the call"),
        );
        #[cfg(feature = "native-blocking-wait")]
        failed(device.download_blocking(&dst, 0, LEN).map(|_| ()));
        failed(
            map(&device, &written, MapMode::Write, 0, LEN)
                .try_recv()
                .expect("called in the call"),
        );
        if replace_by_upload {
            device.upload(&dst, 0, &ramp()).expect("whole");
            device.upload(&written, 0, &ramp()).expect("whole");
        } else {
            let token = fill(&dst, &written);
            complete(&device, token);
        }
        assert_eq!(download(&dst), Ok(ramp()));
        #[cfg(feature = "native-blocking-wait")]
        assert_eq!(device.download_blocking(&dst, 0, LEN), Ok(ramp()));
        map_now(&device, &dst, MapMode::Read);
        device.unmap(&mut dst).expect("unmap");
        map_now(&device, &written, MapMode::Write);
        device.unmap(&mut written).expect("unmap");
    }
    assert_eq!(device.check_not_lost(), Ok(()));
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_read_view_returns_the_uploaded_bytes() {
    let device = new_device();
    let src = buffer(&device, readable());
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
    let mut src = src;
    assert!(invalid(
        &device.mapped_range_mut(&mut src, 0, LEN).map(drop)
    ));
    assert_eq!(device.unmap(&mut src), Ok(()));
    assert_eq!(device.unmap(&mut src), Ok(()));
    assert!(invalid(&device.mapped_range(&src, 0, LEN)));
}

/// 部分範囲の対応付けは、その範囲の中だけのビューを貸す。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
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

/// 待ちの間にロストした対応付けは `DeviceLost` を受け、ロストの後の操作も同じ値を返す。
#[cfg(feature = "fault-injection")]
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_loss_ends_a_pending_mapping_with_device_lost() {
    use fandhe_silicon_core::error::DeviceLostReason;
    let lost = |r: Result<(), ContractError>| matches!(r, Err(ContractError::DeviceLost { .. }));
    let device = new_device();
    let src = buffer(&device, readable());
    let mut dst = buffer(&device, readable());
    let held = hold(&device);
    let token = copy(&device, &src, &dst).expect("submit");
    let result = map(&device, &dst, MapMode::Read, 0, LEN);
    device
        .simulate_device_lost(DeviceLostReason::Unknown)
        .expect("lose");
    for buffer in device.release_held_commits() {
        buffer.waitUntilCompleted();
    }
    assert_eq!(device.poll(token), CompletionState::Lost);
    assert!(lost(result.try_recv().expect("delivered")));
    assert!(lost(device.unmap(&mut dst)));
    assert!(lost(
        map(&device, &dst, MapMode::Read, 0, LEN)
            .try_recv()
            .expect("now")
    ));
    assert!(lost(device.mapped_range(&dst, 0, LEN).map(drop)));
    drop(held);
}

/// 書き込み用のビューで書いた内容は、解除の後の `download_*` と投入で、`upload` と同じに読める。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn bytes_written_through_a_view_read_back_like_an_upload() {
    let device = new_device();
    let mut src = buffer(&device, writable());
    let dst = buffer(&device, readable());
    map_now(&device, &src, MapMode::Write);
    assert!(invalid(&device.mapped_range(&src, 0, LEN)));
    {
        let mut view = device.mapped_range_mut(&mut src, 0, LEN).expect("view");
        assert_eq!(view.len(), LEN);
        assert!(!view.is_empty());
        view.copy_from_slice(&ramp()).expect("copy");
        assert!(invalid(&view.copy_from_slice(&[0; 3])));
        view.slice(8, 4)
            .expect("slice")
            .copy_from_slice(&[9; 4])
            .expect("part");
        assert!(invalid(&view.slice(LEN, 1).map(drop)));
        assert!(view.slice(LEN, 0).expect("end").is_empty());
    }
    assert_eq!(device.unmap(&mut src), Ok(()));
    let mut expected = ramp();
    expected[8..12].fill(9);
    assert_eq!(read(&device, &src), Ok(expected.clone()));
    #[cfg(feature = "native-blocking-wait")]
    assert_eq!(device.download_blocking(&src, 0, LEN), Ok(expected.clone()));
    let token = copy(&device, &src, &dst).expect("submit");
    complete(&device, token);
    assert_eq!(read(&device, &dst), Ok(expected));
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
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
    assert!(invalid(
        &map(&device, &src, MapMode::Read, 0, LEN)
            .try_recv()
            .expect("now")
    ));
    // 対応付けの前の記録は投入で拒み、対応付け中の記録は記録で拒む。
    assert!(invalid(&device.submit(recorded, &[]).map(drop)));
    let mut encoder = device.create_encoder();
    assert!(invalid(&device.copy_buffer_to_buffer(
        &mut encoder,
        &src,
        0,
        &dst,
        0,
        LEN
    )));
    assert!(invalid(&device.copy_buffer_to_buffer(
        &mut encoder,
        &dst,
        0,
        &src,
        0,
        LEN
    )));
    assert!(invalid(&device.clear_buffer(&mut encoder, &src, 0, LEN)));
    assert_eq!(device.unmap(&mut src), Ok(()));
    let token = copy(&device, &src, &dst).expect("after unmap");
    complete(&device, token);
}

/// 対応付けの待ちの間と対応付け中のバッファは、読む側でも書く側でも dispatch の記録で拒まれ、記録は積まれない。
/// 解除の後は、同じ記録先に同じ dispatch を記録でき、書き先が元と一致する。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_dispatch_of_a_pending_or_mapped_buffer_is_refused_until_unmap() {
    let device = new_device();
    let copy_u32 = pipeline(&device, "copy_u32", vec![0, 1]);
    let src = buffer(&device, readable());
    let mut mapped = buffer(&device, readable());
    let out = buffer(&device, readable());
    device.upload(&src, 0, &ramp()).expect("upload");
    let mut encoder = device.create_encoder();
    let mut dispatch = |from: &BufferHandle, to: &BufferHandle| {
        let bindings = [Binding::new(0, from, 0), Binding::new(1, to, 0)];
        let threads = u32::try_from(LEN / 4).expect("small");
        let result = device.dispatch(&mut encoder, &copy_u32, &bindings, [threads, 1, 1]);
        (result, device.open.lock()[&encoder.__backend_id()].len())
    };
    let refused = Err(ContractError::InvalidArgument(
        "buffer is mapped or has a mapping pending".into(),
    ));
    let held = hold(&device);
    let token = copy(&device, &src, &mapped).expect("submit");
    let result = map(&device, &mapped, MapMode::Read, 0, LEN);
    assert!(result.try_recv().is_err());
    assert_eq!(dispatch(&mapped, &out), (refused.clone(), 0));
    assert_eq!(dispatch(&src, &mapped), (refused.clone(), 0));
    finish(&device, token);
    drop(held);
    assert_eq!(result.try_recv(), Ok(Ok(())));
    assert_eq!(dispatch(&mapped, &out), (refused.clone(), 0));
    assert_eq!(dispatch(&src, &mapped), (refused, 0));
    assert_eq!(device.unmap(&mut mapped), Ok(()));
    assert_eq!(dispatch(&mapped, &out), (Ok(()), 1));
    let token = device.submit(encoder, &[]).expect("after unmap");
    complete(&device, token);
    assert_eq!(read(&device, &out), Ok(ramp()));
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn map_async_checks_its_arguments_and_private_storage() {
    let device = new_device();
    let other = new_device();
    let src = buffer(&device, readable());
    let plain = buffer(&device, BufferUsage::STORAGE | BufferUsage::DOWNLOAD);
    let now = |b: &BufferHandle, mode, offset, len| {
        map(&device, b, mode, offset, len).try_recv().expect("now")
    };
    assert!(invalid(&now(&plain, MapMode::Read, 0, LEN)));
    assert!(invalid(&now(&src, MapMode::Write, 0, LEN)));
    assert!(invalid(&now(&src, MapMode::Read, 0, LEN + 4)));
    assert!(invalid(&now(&src, MapMode::Read, 4, 8)));
    assert!(invalid(&now(&src, MapMode::Read, 0, 2)));
    let foreign = buffer(&other, readable());
    assert_eq!(
        now(&foreign, MapMode::Read, 0, LEN),
        Err(ContractError::DeviceMismatch)
    );
    // `GpuOnly` の置き場は、対応付けの用途との組が確保の時点で断られる。
    let usage = BufferUsage::STORAGE | BufferUsage::MAP_READ;
    let desc = AllocationDescriptor::new(LEN, usage, MemoryPlacement::GpuOnly);
    assert!(device.allocate_placed(&desc).is_err());
    assert_eq!(now(&src, MapMode::Read, 0, LEN), Ok(()));
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn map_async_waits_for_the_submissions_that_use_the_buffer() {
    let device = new_device();
    let src = buffer(&device, readable());
    let mut dst = buffer(&device, readable());
    device.upload(&src, 0, &ramp()).expect("upload");
    let held = hold(&device);
    let token = copy(&device, &src, &dst).expect("submit");
    let result = map(&device, &dst, MapMode::Read, 0, LEN);
    assert!(result.try_recv().is_err());
    assert!(invalid(&device.mapped_range(&dst, 0, LEN)));
    assert!(invalid(&read(&device, &dst)));
    finish(&device, token);
    assert_eq!(result.try_recv(), Ok(Ok(())));
    assert_eq!(
        &device.mapped_range(&dst, 0, LEN).expect("view")[..],
        &ramp()[..]
    );
    assert_eq!(device.unmap(&mut dst), Ok(()));
    drop(held);
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn unmap_and_free_cancel_a_pending_mapping() {
    let device = new_device();
    let src = buffer(&device, readable());
    let mut first = buffer(&device, readable());
    let second = buffer(&device, readable());
    let held = hold(&device);
    let token_first = copy(&device, &src, &first).expect("first");
    let token_second = copy(&device, &src, &second).expect("second");
    let unmapped = map(&device, &first, MapMode::Read, 0, LEN);
    let freed = map(&device, &second, MapMode::Read, 0, LEN);
    assert_eq!(device.unmap(&mut first), Ok(()));
    assert!(invalid(&unmapped.try_recv().expect("cancelled by unmap")));
    device.free(second);
    assert!(invalid(&freed.try_recv().expect("cancelled by free")));
    finish(&device, token_first);
    assert_eq!(device.poll(token_second), CompletionState::Complete);
    assert!(invalid(&device.mapped_range(&first, 0, LEN)));
    assert!(unmapped.try_recv().is_err() && freed.try_recv().is_err());
    drop(held);
}

/// 読み戻しが待っているバッファは対応付けられない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn map_async_is_refused_while_a_read_back_waits() {
    let device = new_device();
    let src = buffer(&device, readable());
    let dst = buffer(&device, readable());
    let held = hold(&device);
    let token = copy(&device, &src, &dst).expect("submit");
    let (sender, downloaded) = channel();
    device.download_async(
        &dst,
        0,
        LEN,
        Box::new(move |r| sender.send(r.map(|_| ())).expect("send")),
    );
    assert!(invalid(
        &map(&device, &dst, MapMode::Read, 0, LEN)
            .try_recv()
            .expect("now")
    ));
    finish(&device, token);
    assert_eq!(downloaded.try_recv(), Ok(Ok(())));
    map_now(&device, &dst, MapMode::Read);
    drop(held);
}

/// ビューを貸している間の `free`・`destroy` は、実体を手放さない。写したハンドルから呼んでも同じ。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn releasing_a_lent_buffer_keeps_its_memory_until_the_view_returns() {
    let device = new_device();
    for destroy in [false, true] {
        let src = buffer(&device, readable());
        device.upload(&src, 0, &ramp()).expect("upload");
        map_now(&device, &src, MapMode::Read);
        let copy_of = BufferHandle::__backend_new(
            src.__backend_generation(),
            src.__backend_id(),
            src.__backend_device_id(),
            src.size(),
            src.usage(),
        );
        let slot = device.test_slot_of(&src);
        let view = device.mapped_range(&src, 0, LEN).expect("view");
        if destroy {
            MemoryOps::destroy(&device, copy_of);
        } else {
            device.free(copy_of);
        }
        assert_eq!(device.pending_release_count(), Some(1));
        // 回収の点を通っても、貸している間は残り、同じ大きさの確保は別のバッファになる。
        let next = buffer(&device, readable());
        assert_ne!(device.test_slot_of(&next), slot);
        assert_eq!(&view[..], &ramp()[..]);
        assert_eq!(device.pending_release_count(), Some(1));
        drop(view);
        let last = buffer(&device, readable());
        assert_eq!(device.pending_release_count(), Some(0));
        device.free(next);
        device.free(last);
    }
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_second_write_view_is_refused_through_a_copied_handle() {
    let device = new_device();
    let mut src = buffer(&device, writable());
    map_now(&device, &src, MapMode::Write);
    let mut copy_of = BufferHandle::__backend_new(
        src.__backend_generation(),
        src.__backend_id(),
        src.__backend_device_id(),
        src.size(),
        src.usage(),
    );
    let view = device.mapped_range_mut(&mut src, 0, LEN).expect("view");
    assert!(invalid(
        &device.mapped_range_mut(&mut copy_of, 0, LEN).map(drop)
    ));
    assert!(invalid(&device.unmap(&mut copy_of)));
    drop(view);
    assert_eq!(device.unmap(&mut copy_of), Ok(()));
}

/// 落とさないビューがあるバッファは、解除を拒み、手放しを遅らせたまま、device を落とせる。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_forgotten_view_keeps_the_buffer_through_the_device_drop() {
    let device = new_device();
    let mut src = buffer(&device, readable());
    map_now(&device, &src, MapMode::Read);
    std::mem::forget(device.mapped_range(&src, 0, LEN).expect("view"));
    assert!(invalid(&device.unmap(&mut src)));
    device.free(src);
    let next = buffer(&device, readable());
    assert_eq!(device.pending_release_count(), Some(1));
    device.free(next);
    drop(device);
}

/// ビューを貸している間にロストしても、ビューは読め、手放したバッファの実体はビューが戻るまで残る。
#[cfg(feature = "fault-injection")]
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_view_stays_readable_through_a_loss_and_a_free() {
    use fandhe_silicon_core::error::DeviceLostReason;
    let device = new_device();
    let src = buffer(&device, readable());
    device.upload(&src, 0, &ramp()).expect("upload");
    map_now(&device, &src, MapMode::Read);
    let copy_of = BufferHandle::__backend_new(
        src.__backend_generation(),
        src.__backend_id(),
        src.__backend_device_id(),
        src.size(),
        src.usage(),
    );
    let view = device.mapped_range(&src, 0, LEN).expect("view");
    let token = SubmitToken::__backend_new(src.__backend_generation(), 0, device.id);
    device
        .simulate_device_lost(DeviceLostReason::Unknown)
        .expect("lose");
    device.free(copy_of);
    assert_eq!(device.poll(token), CompletionState::Lost);
    assert_eq!(device.pending_release_count(), Some(1));
    assert_eq!(&view[..], &ramp()[..]);
    drop(view);
    assert_eq!(device.poll(token), CompletionState::Lost);
    assert_eq!(device.pending_release_count(), Some(0));
}

/// 共有した device の別の値を破棄しても、ビューを貸している値と貸したメモリは使える。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn destroying_another_shared_value_keeps_the_view() {
    let a = shared_device();
    let b = shared_device();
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

/// `STRICT_WEBGPU_COMPLIANCE` を持たせた device でも、WebGPU が認める 4 つの用途の組は、包んだ型の上で対応付けられる。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_strict_device_maps_the_usages_webgpu_has() {
    use fandhe_silicon_core::instance_flags::InstanceFlags;
    use fandhe_silicon_core::scoped_device::__backend_with_flags;
    let device = __backend_with_flags(shared_device(), InstanceFlags::STRICT_WEBGPU_COMPLIANCE);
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
                assert_eq!(
                    memory.mapped_range(&mapped, 0, LEN).expect("view").len(),
                    64
                );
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
