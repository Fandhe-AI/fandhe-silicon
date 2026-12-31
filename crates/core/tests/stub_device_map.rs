//! 試験用の device のバッファの対応付けを、公開のパスだけで確かめる試験（TASK-2959 のポインタのみ）。
//!
//! 拒む条件と照らす順、ビューの中身と範囲、貸し出しの数え、書き込み用のビューを貸した後の読み出しの拒否、
//! 対応付け中のほかの操作、包む型を通した動きを確かめる。

use std::sync::{Arc, Mutex};

use fandhe_silicon_core::capability::{BackendKind, Capabilities, CapabilityLevel};
use fandhe_silicon_core::device::{Device, DeviceOwnership, DeviceRequest, Profile};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::feature_key::FEATURE_MAPPABLE_PRIMARY_BUFFERS;
use fandhe_silicon_core::instance_flags::InstanceFlags;
use fandhe_silicon_core::memory::{
    __BackendStagingRegion, BufferHandle, BufferUsage, MapMode, UsageRole, validate_buffer_range,
    validate_map_alignment, validate_usage_for_role,
};
use fandhe_silicon_core::query_set::{QuerySetDescriptor, QueryType};
use fandhe_silicon_core::scoped_device::__backend_with_flags;
use fandhe_silicon_core::stub_device::StubDevice;

/// 試験のバッファの大きさ。中身は `contents()`。
const SIZE: u64 = 32;

fn device(profile: Profile) -> StubDevice {
    StubDevice::new(DeviceRequest {
        backend: BackendKind::Vulkan,
        profile,
        ownership: DeviceOwnership::ProductIndependent,
    })
}

fn dev() -> StubDevice {
    device(Profile::ComputeOnly)
}

fn contents() -> Vec<u8> {
    (0..32).collect()
}

fn both() -> BufferUsage {
    BufferUsage::MAP_READ | BufferUsage::MAP_WRITE
}

/// 中身を `contents()` にしたバッファ。
fn filled(d: &dyn Device, usage: BufferUsage) -> BufferHandle {
    let buffer = d.memory().allocate(SIZE, usage).unwrap();
    d.memory().upload(&buffer, 0, &contents()).unwrap();
    buffer
}

/// 同じバッファを指す別のハンドル。
fn dup(h: &BufferHandle) -> BufferHandle {
    BufferHandle::__backend_new(
        h.__backend_generation(),
        h.__backend_id(),
        h.__backend_device_id(),
        h.size(),
        h.usage(),
    )
}

/// `map_async` を呼び、呼び出しの中でコールバックが 1 回だけ受けた値を返す。
fn map(
    d: &dyn Device,
    buffer: &BufferHandle,
    mode: MapMode,
    offset: u64,
    len: u64,
) -> Result<(), ContractError> {
    let got = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&got);
    let callback = Box::new(move |r| sink.lock().unwrap().push(r));
    d.memory().map_async(buffer, mode, offset, len, callback);
    let mut got = got.lock().unwrap();
    assert_eq!(got.len(), 1, "the callback runs once inside the call");
    got.remove(0)
}

fn read(d: &dyn Device, buffer: &BufferHandle) -> Result<Vec<u8>, ContractError> {
    read_len(d, buffer, buffer.size())
}

/// 先頭から `len` バイトを `download_async` で読み出す。
fn read_len(d: &dyn Device, buffer: &BufferHandle, len: u64) -> Result<Vec<u8>, ContractError> {
    let got = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&got);
    let callback = Box::new(move |r| sink.lock().unwrap().push(r));
    d.memory().download_async(buffer, 0, len, callback);
    got.lock().unwrap().remove(0)
}

fn view_of(
    d: &dyn Device,
    buffer: &BufferHandle,
    offset: u64,
    len: u64,
) -> Result<Vec<u8>, ContractError> {
    let view = d.memory().mapped_range(buffer, offset, len)?;
    Ok(view.to_vec())
}

fn write_len(
    d: &dyn Device,
    buffer: &mut BufferHandle,
    offset: u64,
    len: u64,
) -> Result<u64, ContractError> {
    let view = d.memory().mapped_range_mut(buffer, offset, len)?;
    Ok(view.len())
}

fn is_invalid<T>(r: Result<T, ContractError>) -> bool {
    matches!(r, Err(ContractError::InvalidArgument(_)))
}

fn unsupported<T>(op: &'static str) -> Result<T, ContractError> {
    Err(ContractError::Unsupported {
        op,
        backend: BackendKind::Vulkan,
    })
}

#[test]
fn a_read_view_returns_the_bytes_at_its_offset_from_the_start_of_the_buffer() {
    let d = dev();
    let mut buffer = filled(&d, BufferUsage::MAP_READ);
    assert_eq!(map(&d, &buffer, MapMode::Read, 0, SIZE), Ok(()));
    assert_eq!(view_of(&d, &buffer, 0, SIZE), Ok(contents()));
    assert_eq!(view_of(&d, &buffer, 16, 4), Ok(vec![16, 17, 18, 19]));
    d.memory().unmap(&mut buffer).unwrap();

    // 部分範囲の対応付けでも、ビューの位置はバッファの先頭から数える。
    assert_eq!(map(&d, &buffer, MapMode::Read, 8, 16), Ok(()));
    assert_eq!(view_of(&d, &buffer, 8, 4), Ok(vec![8, 9, 10, 11]));
    assert_eq!(view_of(&d, &buffer, 16, 8), Ok((16..24).collect()));
    assert_eq!(view_of(&d, &buffer, 24, 0), Ok(vec![]));
}

#[test]
fn a_new_mapping_reads_the_contents_written_after_the_last_one() {
    let d = dev();
    let mut buffer = filled(&d, BufferUsage::MAP_READ);
    assert_eq!(map(&d, &buffer, MapMode::Read, 0, 8), Ok(()));
    assert_eq!(view_of(&d, &buffer, 0, 4), Ok(vec![0, 1, 2, 3]));
    d.memory().unmap(&mut buffer).unwrap();
    d.memory().upload(&buffer, 0, &[9; 4]).unwrap();
    assert_eq!(map(&d, &buffer, MapMode::Read, 0, 8), Ok(()));
    assert_eq!(view_of(&d, &buffer, 0, 8), Ok(vec![9, 9, 9, 9, 4, 5, 6, 7]));
}

#[test]
fn map_async_checks_the_handle_then_the_usage_the_range_the_alignment_and_the_state() {
    let d = dev();
    let other = dev();
    let buffer = filled(&d, BufferUsage::MAP_READ);
    let read = |b: &BufferHandle, offset, len| map(&d, b, MapMode::Read, offset, len);

    // 別の device と表に無いハンドルは、用途と範囲より先に断る。
    let foreign = other.memory().allocate(8, BufferUsage::STORAGE).unwrap();
    assert_eq!(read(&foreign, 3, 99), Err(ContractError::DeviceMismatch));
    let gone = d.memory().allocate(8, BufferUsage::STORAGE).unwrap();
    let stale = dup(&gone);
    d.memory().free(gone);
    let not_live = Err(ContractError::InvalidArgument(
        "buffer handle is not live".to_string(),
    ));
    assert_eq!(read(&stale, 3, 99), not_live);

    // 用途、範囲、整列の順。どれも検査の関数の値がそのまま届く。
    let usage = validate_usage_for_role(BufferUsage::MAP_READ, UsageRole::MapWrite);
    assert!(is_invalid(usage.clone()));
    assert_eq!(map(&d, &buffer, MapMode::Write, 3, 99), usage);
    for (offset, len) in [(3, 99), (SIZE, 4), (u64::MAX, 8), (8, u64::MAX)] {
        let range = validate_buffer_range(offset, len, SIZE);
        assert!(is_invalid(range.clone()));
        assert_eq!(read(&buffer, offset, len), range);
    }
    for (offset, len) in [(4, 4), (8, 6), (1, 0)] {
        let alignment = validate_map_alignment(offset, len);
        assert!(is_invalid(alignment.clone()));
        assert_eq!(read(&buffer, offset, len), alignment);
    }

    // 断られた後も対応付けられる。対応付け中の 2 回目は断り、整列の違いが先に当たる。
    assert_eq!(read(&buffer, 0, 8), Ok(()));
    assert!(is_invalid(read(&buffer, 0, 8)));
    assert_eq!(read(&buffer, 4, 4), validate_map_alignment(4, 4));
    assert_eq!(view_of(&d, &buffer, 0, 4), Ok(vec![0, 1, 2, 3]));
}

#[test]
fn a_view_is_rejected_outside_the_mapping_of_its_direction() {
    let d = dev();
    for (mode, other) in [
        (MapMode::Read, MapMode::Write),
        (MapMode::Write, MapMode::Read),
    ] {
        let mut buffer = filled(&d, both());
        let take = |buffer: &mut BufferHandle, mode, offset, len| match mode {
            MapMode::Read => view_of(&d, buffer, offset, len).map(|v| v.len() as u64),
            MapMode::Write => write_len(&d, buffer, offset, len),
        };
        assert!(is_invalid(take(&mut buffer, mode, 0, 4)), "not mapped");
        assert_eq!(map(&d, &buffer, mode, 8, 16), Ok(()));
        // 番号が同じでも、別の device・世代違い・大きさ違いのハンドルには貸さない。
        let id = buffer.__backend_id();
        let alias = |generation, device_id, size| {
            BufferHandle::__backend_new(generation, id, device_id, size, both())
        };
        let (own, foreign) = (d.generation(), dev().generation());
        assert_eq!(
            take(&mut alias(own, foreign, SIZE), mode, 8, 4),
            Err(ContractError::DeviceMismatch)
        );
        for mut handle in [alias(foreign, own, SIZE), alias(own, own, SIZE + 4)] {
            assert!(is_invalid(take(&mut handle, mode, 8, 4)));
        }
        assert!(is_invalid(take(&mut buffer, other, 8, 4)), "direction");
        for (offset, len) in [
            (0, 4),
            (0, 16),
            (8, 20),
            (24, 4),
            (32, 0),
            (u64::MAX, 4),
            (16, u64::MAX),
        ] {
            let taken = take(&mut buffer, mode, offset, len);
            assert!(is_invalid(taken), "{mode:?} {offset} {len}");
        }
        // 整列は範囲の後に照らす。
        assert_eq!(
            take(&mut buffer, mode, 12, 4),
            validate_map_alignment(12, 4).map(|()| 0)
        );
        assert_eq!(
            take(&mut buffer, mode, 8, 6),
            validate_map_alignment(8, 6).map(|()| 0)
        );
        assert_eq!(take(&mut buffer, mode, 8, 16), Ok(16));
        assert_eq!(take(&mut buffer, mode, 16, 8), Ok(8));
        d.memory().unmap(&mut buffer).unwrap();
        assert!(is_invalid(take(&mut buffer, mode, 8, 4)), "unmapped");
    }
}

#[test]
fn unmap_is_accepted_when_nothing_is_mapped_and_rejected_while_a_view_is_alive() {
    let d = dev();
    let memory = d.memory();
    let mut buffer = filled(&d, both());
    assert_eq!(memory.unmap(&mut buffer), Ok(()));
    for mode in [MapMode::Read, MapMode::Write] {
        assert_eq!(map(&d, &buffer, mode, 0, 8), Ok(()));
        let mut copy = dup(&buffer);
        match mode {
            MapMode::Read => {
                let a = memory.mapped_range(&buffer, 0, 4).unwrap();
                let b = memory.mapped_range(&buffer, 0, 8).unwrap();
                assert!(is_invalid(memory.unmap(&mut copy)));
                drop(a);
                assert!(is_invalid(memory.unmap(&mut copy)));
                assert_eq!(b[7], 7);
            }
            MapMode::Write => {
                let view = memory.mapped_range_mut(&mut buffer, 0, 4).unwrap();
                assert!(is_invalid(memory.unmap(&mut copy)));
                drop(view);
            }
        }
        assert_eq!(memory.unmap(&mut copy), Ok(()));
        assert_eq!(memory.unmap(&mut buffer), Ok(()));
    }
    let mut foreign = dev().memory().allocate(8, both()).unwrap();
    let mismatch = Err(ContractError::DeviceMismatch);
    assert_eq!(memory.unmap(&mut foreign), mismatch);
    let mut stale = dup(&buffer);
    memory.free(buffer);
    assert!(is_invalid(memory.unmap(&mut stale)));
}

#[test]
fn a_failed_mapping_leaves_nothing_to_unmap() {
    let d = dev();
    let mut buffer = filled(&d, both());
    assert!(is_invalid(map(&d, &buffer, MapMode::Read, 0, 1 << 20)));
    assert!(is_invalid(view_of(&d, &buffer, 0, 4)));
    assert_eq!(d.memory().unmap(&mut buffer), Ok(()));
    assert_eq!(map(&d, &buffer, MapMode::Read, 0, 8), Ok(()));
}

#[test]
fn a_mapped_buffer_without_views_is_released() {
    for destroy in [false, true] {
        let d = dev();
        let memory = d.memory();
        let buffer = filled(&d, both());
        let mut stale = dup(&buffer);
        assert_eq!(map(&d, &buffer, MapMode::Read, 0, 8), Ok(()));
        if destroy {
            memory.destroy(buffer);
        } else {
            memory.free(buffer);
        }
        assert!(is_invalid(view_of(&d, &stale, 0, 4)));
        assert!(is_invalid(memory.unmap(&mut stale)));
        assert_eq!(memory.pending_release_count(), None);
    }
}

#[test]
fn only_one_write_view_is_lent_even_through_a_copied_handle() {
    let d = dev();
    let memory = d.memory();
    let mut buffer = filled(&d, BufferUsage::MAP_WRITE);
    let mut copy = dup(&buffer);
    assert_eq!(map(&d, &buffer, MapMode::Write, 0, 16), Ok(()));
    let view = memory.mapped_range_mut(&mut buffer, 0, 8).unwrap();
    assert!(is_invalid(write_len(&d, &mut copy, 8, 8)));
    drop(view);
    assert_eq!(write_len(&d, &mut copy, 8, 8), Ok(8));

    // 落とさなかったビューの貸し出しは戻らない。
    std::mem::forget(memory.mapped_range_mut(&mut buffer, 0, 8));
    assert!(is_invalid(write_len(&d, &mut copy, 8, 8)));
    assert!(is_invalid(memory.unmap(&mut copy)));
}

#[test]
fn a_write_view_reports_its_length_and_narrows_its_range() {
    let d = dev();
    let memory = d.memory();
    let mut buffer = filled(&d, BufferUsage::MAP_WRITE);
    assert_eq!(map(&d, &buffer, MapMode::Write, 8, 16), Ok(()));

    let empty = memory.mapped_range_mut(&mut buffer, 24, 0).unwrap();
    assert_eq!((empty.len(), empty.is_empty()), (0, true));
    drop(empty);

    let mut view = memory.mapped_range_mut(&mut buffer, 8, 12).unwrap();
    assert_eq!((view.len(), view.is_empty()), (12, false));
    view.copy_from_slice(&[1; 12]).unwrap();
    for (offset, len) in [(0, 12), (4, 8), (12, 0)] {
        assert_eq!(view.slice(offset, len).map(|v| v.len()), Ok(len));
    }
    for (offset, len) in [(0, 13), (12, 1), (13, 0), (u64::MAX, 1)] {
        assert!(is_invalid(view.slice(offset, len).map(|v| v.len())));
    }
    // 絞ったビューを落としても、元のビューの貸し出しは戻らない。
    let mut copy = BufferHandle::__backend_new(
        d.generation(),
        1,
        d.generation(),
        SIZE,
        BufferUsage::MAP_WRITE,
    );
    assert!(is_invalid(memory.unmap(&mut copy)));
    drop(view);
    assert_eq!(memory.unmap(&mut copy), Ok(()));
}

#[test]
fn a_buffer_that_lent_a_write_view_cannot_be_read_again() {
    // 長さ 0 のビューも、貸したことがあるものとして扱う。
    for len in [0, 8] {
        let d = dev();
        let memory = d.memory();
        let mut buffer = filled(&d, both());
        assert_eq!(map(&d, &buffer, MapMode::Write, 0, 8), Ok(()));
        memory.unmap(&mut buffer).unwrap();
        assert_eq!(read(&d, &buffer), Ok(contents()), "no view was lent");

        assert_eq!(map(&d, &buffer, MapMode::Write, 0, 8), Ok(()));
        assert_eq!(write_len(&d, &mut buffer, 0, len), Ok(len));
        memory.unmap(&mut buffer).unwrap();
        for _ in 0..2 {
            assert_eq!(read(&d, &buffer), unsupported("download_async"));
            #[cfg(feature = "native-blocking-wait")]
            assert_eq!(
                memory.download_blocking(&buffer, 0, 4),
                unsupported("download_blocking")
            );
            assert_eq!(
                map(&d, &buffer, MapMode::Read, 0, 8),
                unsupported("map_async")
            );
            // 上書きしても、読めるようにはならない。
            assert_eq!(memory.upload(&buffer, 0, &contents()), Ok(()));
        }
        // 範囲・4 の倍数・対応付けの状態は、`Unsupported` より先に照らす。
        let mut outside = Vec::new();
        for (offset, len) in [(4, 4), (0, 64)] {
            outside.push(map(&d, &buffer, MapMode::Read, offset, len));
        }
        assert!(outside.into_iter().all(is_invalid));
        assert!(is_invalid(read_len(&d, &buffer, SIZE + 4)));
        assert!(is_invalid(read_len(&d, &buffer, SIZE - 1)));
        assert_eq!(map(&d, &buffer, MapMode::Write, 0, 8), Ok(()));
        assert!(is_invalid(map(&d, &buffer, MapMode::Read, 0, 8)));
        assert!(is_invalid(read(&d, &buffer)));

        let other = filled(&d, both());
        assert_eq!(read(&d, &other), Ok(contents()));
    }
}

#[test]
fn other_operations_are_rejected_while_the_buffer_is_mapped() {
    for mode in [MapMode::Read, MapMode::Write] {
        let d = dev();
        let memory = d.memory();
        let mut buffer = filled(&d, both());
        let other = filled(&d, both());
        assert_eq!(map(&d, &buffer, mode, 0, 8), Ok(()));
        // 対応付けた範囲の外でも断る。
        assert!(is_invalid(memory.upload(&buffer, 16, &[0; 4])));
        assert!(is_invalid(read(&d, &buffer)));
        #[cfg(feature = "native-blocking-wait")]
        assert!(is_invalid(memory.download_blocking(&buffer, 16, 4)));
        assert_eq!(read(&d, &other), Ok(contents()));
        memory.unmap(&mut buffer).unwrap();
        assert_eq!(read(&d, &buffer), Ok(contents()));
    }
}

// TASK-2965 のポインタ。
#[test]
fn a_staging_write_to_an_unconfirmed_resolve_destination_is_rejected_at_both_calls() {
    let d = dev();
    let memory = d.memory();
    let usage = BufferUsage::QUERY_RESOLVE | BufferUsage::UPLOAD;
    let buffer = memory.allocate(256, usage).unwrap();
    let sets = d.query_sets().unwrap();
    let set = sets
        .create_query_set(&QuerySetDescriptor::new(QueryType::Timestamp, 2))
        .unwrap();
    let mut encoder = d.queue().create_encoder();
    sets.resolve_query_set(&mut encoder, &set, 0, 2, &buffer, 0)
        .unwrap();
    let before = memory.write_buffer_with(&buffer, 0, 8).unwrap();
    let token = d.queue().submit(encoder, &[]).unwrap();
    assert!(is_invalid(memory.write_buffer_with(&buffer, 0, 8)));
    assert!(is_invalid(before.finish()));
    let region = __BackendStagingRegion::new(8).unwrap();
    assert!(is_invalid(memory.finish_buffer_write(&buffer, 0, region)));
    d.queue().poll(token);
    let write = memory.write_buffer_with(&buffer, 0, 8).unwrap();
    assert_eq!(write.finish(), Ok(()));
}

#[test]
fn a_mapped_resolve_destination_and_an_unconfirmed_one_are_rejected() {
    let d = dev();
    let usage = BufferUsage::QUERY_RESOLVE | BufferUsage::MAP_READ;
    let mut buffer = d.memory().allocate(256, usage).unwrap();
    let sets = d.query_sets().unwrap();
    let set = sets
        .create_query_set(&QuerySetDescriptor::new(QueryType::Timestamp, 2))
        .unwrap();
    let recorded = || {
        let mut encoder = d.queue().create_encoder();
        sets.resolve_query_set(&mut encoder, &set, 0, 2, &buffer, 0)
            .unwrap();
        encoder
    };
    let (first, second, third) = (recorded(), recorded(), recorded());

    assert_eq!(map(&d, &buffer, MapMode::Read, 0, 8), Ok(()));
    assert!(is_invalid(d.queue().submit(first, &[])));
    assert!(is_invalid(d.queue().submit_many(vec![second], &[], &[])));
    d.memory().unmap(&mut buffer).unwrap();
    let token = d.queue().submit(third, &[]).unwrap();
    assert!(is_invalid(map(&d, &buffer, MapMode::Read, 0, 8)));
    d.queue().poll(token);
    assert_eq!(map(&d, &buffer, MapMode::Read, 0, 8), Ok(()));
}

#[test]
fn a_buffer_is_released_while_a_view_is_alive_and_the_late_return_is_ignored() {
    for destroy in [false, true] {
        let d = dev();
        let memory = d.memory();
        let buffer = filled(&d, BufferUsage::MAP_READ);
        let (stale, borrowed) = (dup(&buffer), dup(&buffer));
        assert_eq!(map(&d, &buffer, MapMode::Read, 0, 8), Ok(()));
        let view = memory.mapped_range(&borrowed, 0, 8).unwrap();
        if destroy {
            memory.destroy(buffer);
        } else {
            memory.free(buffer);
        }
        assert!(is_invalid(read(&d, &stale)));
        assert!(is_invalid(view_of(&d, &stale, 0, 4)));
        assert_eq!(memory.pending_release_count(), None);
        assert_eq!(&view[..], &contents()[..8]);

        let mut next = filled(&d, BufferUsage::MAP_READ);
        assert_eq!(map(&d, &next, MapMode::Read, 0, 8), Ok(()));
        let copy = dup(&next);
        let kept = memory.mapped_range(&copy, 0, 8).unwrap();
        drop(view);
        assert!(is_invalid(memory.unmap(&mut next)));
        drop(kept);
        assert_eq!(memory.unmap(&mut next), Ok(()));
    }
}

#[test]
fn a_view_dropped_on_another_thread_is_returned() {
    let d = dev();
    let mut buffer = filled(&d, both());
    for mode in [MapMode::Read, MapMode::Write] {
        assert_eq!(map(&d, &buffer, mode, 0, 8), Ok(()));
        match mode {
            MapMode::Read => {
                let view = d.memory().mapped_range(&buffer, 0, 8).unwrap();
                std::thread::scope(|s| s.spawn(move || drop(view)).join().unwrap());
            }
            MapMode::Write => {
                let view = d.memory().mapped_range_mut(&mut buffer, 0, 8).unwrap();
                std::thread::scope(|s| s.spawn(move || drop(view)).join().unwrap());
            }
        }
        assert_eq!(d.memory().unmap(&mut buffer), Ok(()));
    }
}

#[test]
fn the_callback_can_call_the_device() {
    let d = Arc::new(dev());
    let buffer = filled(&*d, BufferUsage::MAP_READ);
    let (inner, copy) = (Arc::clone(&d), dup(&buffer));
    let got = Arc::new(Mutex::new(None));
    let sink = Arc::clone(&got);
    let callback = Box::new(move |r: Result<(), ContractError>| {
        let first = r.and_then(|()| view_of(&*inner, &copy, 0, 4));
        *sink.lock().unwrap() = Some(first);
    });
    d.memory().map_async(&buffer, MapMode::Read, 0, 8, callback);
    assert_eq!(got.lock().unwrap().take(), Some(Ok(vec![0, 1, 2, 3])));
}

#[test]
fn a_device_with_many_mappings_is_dropped_on_a_small_stack() {
    let drop_many = || {
        let d = dev();
        let mut buffer = filled(&d, BufferUsage::MAP_READ);
        for _ in 0..4000 {
            assert_eq!(map(&d, &buffer, MapMode::Read, 0, 8), Ok(()));
            assert_eq!(view_of(&d, &buffer, 0, 1 << 2), Ok(vec![0, 1, 2, 3]));
            d.memory().unmap(&mut buffer).unwrap();
        }
    };
    std::thread::Builder::new()
        .stack_size(128 * 1024)
        .spawn(drop_many)
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn the_capability_query_reports_the_mapping_for_every_profile() {
    for profile in [Profile::CpuOnly, Profile::ComputeOnly, Profile::Graphics] {
        let d = device(profile);
        let query = d.query_ex(FEATURE_MAPPABLE_PRIMARY_BUFFERS);
        assert_eq!(query.level, CapabilityLevel::S2);
        assert_eq!(query.unsupported_reason, None);
        assert_eq!(query.evidence, None);
        assert_eq!(
            d.query(FEATURE_MAPPABLE_PRIMARY_BUFFERS),
            CapabilityLevel::S2
        );
        let buffer = filled(&d, BufferUsage::MAP_READ);
        assert_eq!(map(&d, &buffer, MapMode::Read, 0, 8), Ok(()));
    }
}

#[test]
fn strict_devices_map_the_buffers_they_accept() {
    let flags = InstanceFlags::STRICT_WEBGPU_COMPLIANCE;
    let d = __backend_with_flags(Box::new(dev()), flags);
    for (mode, needed, copy) in [
        (MapMode::Read, BufferUsage::MAP_READ, BufferUsage::UPLOAD),
        (
            MapMode::Write,
            BufferUsage::MAP_WRITE,
            BufferUsage::DOWNLOAD,
        ),
    ] {
        for usage in [needed, needed | copy] {
            let mut buffer = filled(&*d, usage);
            assert_eq!(map(&*d, &buffer, mode, 0, 8), Ok(()));
            match mode {
                MapMode::Read => {
                    assert_eq!(view_of(&*d, &buffer, 0, 4), Ok(vec![0, 1, 2, 3]));
                }
                MapMode::Write => assert_eq!(write_len(&*d, &mut buffer, 0, 8), Ok(8)),
            }
            assert_eq!(d.memory().unmap(&mut buffer), Ok(()));
        }
    }
    let mixed = d.memory().allocate(8, both()).map(drop);
    assert_eq!(mixed, unsupported("allocate"));
}

#[test]
fn views_work_through_the_wrappers() {
    type Wrap = fn(Box<dyn Device>) -> Box<dyn Device>;
    let wraps: &[Wrap] = &[
        fandhe_silicon_core::scoped_device::__backend_scoped,
        #[cfg(feature = "api-validation")]
        |d| {
            Box::new(fandhe_silicon_core::validation_layer::ValidationLayer::new(
                d,
            ))
        },
    ];
    for wrap in wraps {
        let d = wrap(Box::new(dev()));
        let usage = both() | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
        let mut buffer = filled(&*d, usage);
        let mut copy = dup(&buffer);
        assert_eq!(map(&*d, &buffer, MapMode::Read, 8, 16), Ok(()));
        let view = d.memory().mapped_range(&buffer, 16, 4).unwrap();
        assert_eq!(&view[..], [16, 17, 18, 19]);
        assert!(is_invalid(d.memory().unmap(&mut copy)));
        drop(view);
        assert_eq!(d.memory().unmap(&mut buffer), Ok(()));
        assert_eq!(map(&*d, &buffer, MapMode::Write, 8, 16), Ok(()));
        assert_eq!(write_len(&*d, &mut buffer, 8, 16), Ok(16));
        assert_eq!(d.memory().unmap(&mut buffer), Ok(()));
        assert_eq!(read(&*d, &buffer), unsupported("download_async"));
    }
}
