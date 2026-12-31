//! feature `test-support` の裏の試験用の device の、メモリの口の振る舞いを確かめる統合テスト（TASK-156 の 3/5。DEV-34 のポインタ）。
//!
//! 確保・書き込み・読み出し・解放と、範囲・ハンドルの拒否を、公開のパスだけで確かめる。

use std::sync::{Arc, Mutex};

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{
    __BackendStagingRegion, BufferHandle, BufferUsage, MapMode, MemoryOps,
};
use fandhe_silicon_core::stub_device::StubDeviceProvider;

const LIMIT: u64 = 1 << 28;

fn device() -> Box<dyn Device> {
    StubDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::Shared,
    })
    .expect("device")
}

fn usage() -> BufferUsage {
    BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
}

type Downloaded = Vec<Result<Vec<u8>, ContractError>>;

/// `download_async` を流し、callback が呼ばれた回数と最初の結果を返す。
fn download(
    mem: &dyn MemoryOps,
    h: &BufferHandle,
    offset: u64,
    len: u64,
) -> (usize, Result<Vec<u8>, ContractError>) {
    let slot: Arc<Mutex<Downloaded>> = Arc::default();
    let sink = Arc::clone(&slot);
    mem.download_async(
        h,
        offset,
        len,
        Box::new(move |r| sink.lock().expect("lock").push(r)),
    );
    let mut got = slot.lock().expect("lock");
    let count = got.len();
    (count, got.remove(0))
}

/// ハンドルの複製。`BufferHandle` は `Clone` でないので、背後実装向けの口で作り直す。
fn dup(h: &BufferHandle) -> BufferHandle {
    BufferHandle::__backend_new(
        h.__backend_generation(),
        h.__backend_id(),
        h.__backend_device_id(),
        h.size(),
        h.usage(),
    )
}

fn forge(h: &BufferHandle, generation: u64, id: u64, device_id: u64, size: u64) -> BufferHandle {
    BufferHandle::__backend_new(generation, id, device_id, size, h.usage())
}

fn is_invalid(r: Result<(), ContractError>) -> bool {
    matches!(r, Err(ContractError::InvalidArgument(_)))
}

#[test]
fn allocate_returns_zeroed_buffer_with_requested_size_and_usage() {
    let d = device();
    let mem = d.memory();
    let h = mem.allocate(16, usage()).expect("alloc");
    assert_eq!(h.size(), 16);
    assert_eq!(h.usage(), usage());
    let (_, r) = download(mem, &h, 0, 16);
    assert_eq!(r.expect("ok"), vec![0u8; 16]);
}

#[test]
fn upload_then_download_round_trips() {
    let d = device();
    let mem = d.memory();
    let h = mem.allocate(8, usage()).expect("alloc");
    mem.upload(&h, 3, &[7, 8, 9]).expect("upload");
    let (_, r) = download(mem, &h, 0, 8);
    assert_eq!(r.expect("ok"), vec![0, 0, 0, 7, 8, 9, 0, 0]);
    let (_, part) = download(mem, &h, 3, 3);
    assert_eq!(part.expect("ok"), vec![7, 8, 9]);
}

#[test]
fn download_async_calls_callback_once() {
    let d = device();
    let mem = d.memory();
    let h = mem.allocate(4, usage()).expect("alloc");
    let (n_ok, ok) = download(mem, &h, 0, 4);
    assert_eq!(n_ok, 1);
    assert!(ok.is_ok());
    let (n_err, err) = download(mem, &h, 0, 5);
    assert_eq!(n_err, 1);
    assert!(err.is_err());
}

#[test]
fn allocation_over_limit_is_rejected() {
    let d = device();
    let mem = d.memory();
    assert!(matches!(
        mem.allocate(LIMIT + 1, usage()),
        Err(ContractError::InvalidArgument(_))
    ));
    let h = mem.allocate(LIMIT, usage()).expect("alloc at limit");
    assert_eq!(h.size(), LIMIT);
    mem.free(h);
}

#[test]
fn range_end_equal_to_length_is_accepted() {
    let d = device();
    let mem = d.memory();
    let h = mem.allocate(4, usage()).expect("alloc");
    mem.upload(&h, 0, &[1, 2, 3, 4]).expect("whole upload");
    mem.upload(&h, 2, &[9, 9]).expect("tail upload");
    mem.upload(&h, 4, &[]).expect("empty upload at end");
    let (_, r) = download(mem, &h, 0, 4);
    assert_eq!(r.expect("whole download"), vec![1, 2, 9, 9]);
    let (_, tail) = download(mem, &h, 2, 2);
    assert_eq!(tail.expect("tail download"), vec![9, 9]);
    let (_, empty) = download(mem, &h, 4, 0);
    assert_eq!(empty.expect("empty download"), Vec::<u8>::new());
}

#[test]
fn range_past_end_or_overflow_is_rejected_without_change() {
    let d = device();
    let mem = d.memory();
    let h = mem.allocate(4, usage()).expect("alloc");
    mem.upload(&h, 0, &[1, 2, 3, 4]).expect("pattern");
    assert!(is_invalid(mem.upload(&h, 1, &[0, 0, 0, 0])));
    assert!(is_invalid(mem.upload(&h, 5, &[])));
    assert!(is_invalid(mem.upload(&h, u64::MAX - 1, &[0, 0, 0])));
    assert!(is_invalid(mem.upload(&h, u64::MAX, &[0])));
    for (offset, len) in [(0, 5), (1, 4), (5, 0), (u64::MAX - 1, 3), (u64::MAX, 1)] {
        let (n, r) = download(mem, &h, offset, len);
        assert_eq!(n, 1);
        assert!(
            matches!(r, Err(ContractError::InvalidArgument(_))),
            "{offset} {len}"
        );
    }
    let (_, r) = download(mem, &h, 0, 4);
    assert_eq!(r.expect("unchanged"), vec![1, 2, 3, 4]);
}

#[test]
fn handle_from_other_device_is_device_mismatch() {
    let owner = device();
    let other = device();
    let h = owner.memory().allocate(4, usage()).expect("alloc");
    assert!(matches!(
        other.memory().upload(&h, 0, &[1]),
        Err(ContractError::DeviceMismatch)
    ));
    let (n, r) = download(other.memory(), &h, 0, 1);
    assert_eq!(n, 1);
    assert!(matches!(r, Err(ContractError::DeviceMismatch)));
}

#[test]
fn forged_handles_are_invalid_argument() {
    let d = device();
    let mem = d.memory();
    let h = mem.allocate(4, usage()).expect("alloc");
    let own = h.__backend_device_id();
    let forged = [
        // 表に無い id
        forge(&h, h.__backend_generation(), h.__backend_id() + 100, own, 4),
        // 生きている id で世代違い
        forge(&h, h.__backend_generation() + 1, h.__backend_id(), own, 4),
        // 生きている id で長さ違い
        forge(&h, h.__backend_generation(), h.__backend_id(), own, 5),
    ];
    for f in &forged {
        assert!(is_invalid(mem.upload(f, 0, &[1])));
        let (n, r) = download(mem, f, 0, 1);
        assert_eq!(n, 1);
        assert!(matches!(r, Err(ContractError::InvalidArgument(_))));
    }
}

#[test]
fn freed_handle_is_invalid_argument() {
    let d = device();
    let mem = d.memory();
    let h = mem.allocate(4, usage()).expect("alloc");
    let copy = dup(&h);
    mem.free(h);
    assert!(is_invalid(mem.upload(&copy, 0, &[1])));
    let (n, r) = download(mem, &copy, 0, 1);
    assert_eq!(n, 1);
    assert!(matches!(r, Err(ContractError::InvalidArgument(_))));
}

#[test]
fn free_ignores_foreign_and_unknown_handles() {
    let owner = device();
    let other = device();
    let mem = owner.memory();
    let h = mem.allocate(4, usage()).expect("alloc");
    mem.upload(&h, 0, &[1, 2, 3, 4]).expect("pattern");
    // 別 device の free に持ち主のハンドルを渡す。
    other.memory().free(dup(&h));
    // 自分の device の表に無い id のハンドルを free に渡す。
    mem.free(forge(
        &h,
        h.__backend_generation(),
        h.__backend_id() + 100,
        h.__backend_device_id(),
        4,
    ));
    let (_, r) = download(mem, &h, 0, 4);
    assert_eq!(r.expect("still readable"), vec![1, 2, 3, 4]);
    mem.upload(&h, 0, &[5]).expect("still writable");
}

#[test]
fn destroyed_handle_is_invalid_argument() {
    let d = device();
    let mem = d.memory();
    let h = mem.allocate(4, usage()).expect("alloc");
    let copy = dup(&h);
    mem.destroy(h);
    assert!(is_invalid(mem.upload(&copy, 0, &[1])));
    let (n, r) = download(mem, &copy, 0, 1);
    assert_eq!(n, 1);
    assert!(matches!(r, Err(ContractError::InvalidArgument(_))));
}

#[test]
fn destroy_ignores_foreign_and_unknown_handles() {
    let owner = device();
    let other = device();
    let mem = owner.memory();
    let h = mem.allocate(4, usage()).expect("alloc");
    mem.upload(&h, 0, &[1, 2, 3, 4]).expect("pattern");
    other.memory().destroy(dup(&h));
    mem.destroy(forge(
        &h,
        h.__backend_generation(),
        h.__backend_id() + 100,
        h.__backend_device_id(),
        4,
    ));
    let (_, r) = download(mem, &h, 0, 4);
    assert_eq!(r.expect("still readable"), vec![1, 2, 3, 4]);
    mem.upload(&h, 0, &[5]).expect("still writable");
}

#[test]
fn pending_release_count_is_none() {
    let d = device();
    assert_eq!(d.memory().pending_release_count(), None);
}

#[cfg(feature = "native-blocking-wait")]
#[test]
fn download_blocking_matches_download_async() {
    let d = device();
    let mem = d.memory();
    let h = mem.allocate(4, usage()).expect("alloc");
    mem.upload(&h, 0, &[1, 2, 3, 4]).expect("pattern");
    let (_, async_ok) = download(mem, &h, 1, 2);
    assert_eq!(mem.download_blocking(&h, 1, 2), async_ok);
    let (_, async_err) = download(mem, &h, 3, 2);
    assert_eq!(mem.download_blocking(&h, 3, 2), async_err);
    assert!(matches!(
        mem.download_blocking(&h, 3, 2),
        Err(ContractError::InvalidArgument(_))
    ));
}

/// 全バイトが 9 の 16 バイトのバッファ。
fn nines(mem: &dyn MemoryOps, usage: BufferUsage) -> BufferHandle {
    let h = mem.allocate(16, usage).expect("alloc");
    mem.upload(&h, 0, &[9; 16]).expect("upload");
    h
}

// TASK-2965 のポインタ。
#[test]
fn a_staging_write_reaches_the_buffer_only_when_it_is_finished() {
    let d = device();
    let mem = d.memory();
    let h = nines(mem, usage());
    let mut write = mem.write_buffer_with(&h, 4, 8).expect("write");
    assert_eq!((write.len(), write.is_empty()), (8, false));
    assert_eq!(format!("{write:?}"), "StagingWrite { len: 8 }");
    write.copy_from_slice(&[1; 8]).expect("same length");
    drop(write);
    assert_eq!(download(mem, &h, 0, 16).1, Ok(vec![9; 16]));

    // 書かなかったバイトは 0 で書かれる。
    let mut write = mem.write_buffer_with(&h, 4, 8).expect("write");
    let mut part = write.slice(2, 3).expect("in range");
    part.copy_from_slice(&[1, 2, 3]).expect("same length");
    write.write_at(7, 4).expect("in range");
    write.iter_mut().next().expect("first").write(5);
    assert_eq!(download(mem, &h, 0, 16).1, Ok(vec![9; 16]));
    assert_eq!(write.finish(), Ok(()));
    let want = vec![9, 9, 9, 9, 5, 0, 1, 2, 3, 0, 0, 4, 9, 9, 9, 9];
    assert_eq!(download(mem, &h, 0, 16).1, Ok(want));
}

// TASK-2965 のポインタ。
#[test]
fn a_staging_write_rejects_the_same_inputs_at_both_calls() {
    let (d, other) = (device(), device());
    let mem = d.memory();
    let h = nines(mem, usage());
    let foreign = nines(other.memory(), usage());
    let freed = nines(mem, usage());
    let freed_copy = dup(&freed);
    mem.free(freed);
    let (generation, id, device_id) = (
        h.__backend_generation(),
        h.__backend_id(),
        h.__backend_device_id(),
    );
    // 用途は、ハンドルの値ではなく確保のときの申告で照らす。
    let no_upload = nines(mem, BufferUsage::DOWNLOAD);
    let claims_upload = BufferHandle::__backend_new(
        no_upload.__backend_generation(),
        no_upload.__backend_id(),
        no_upload.__backend_device_id(),
        no_upload.size(),
        usage(),
    );
    let both = |dst: &BufferHandle, offset: u64, len: u64| {
        let first = mem.write_buffer_with(dst, offset, len).map(drop);
        if let Ok(region) = __BackendStagingRegion::new(len) {
            assert_eq!(mem.finish_buffer_write(dst, offset, region), first);
        }
        first
    };
    // 長さ 0 でも照らす。
    for len in [0, 4] {
        assert_eq!(both(&foreign, 0, len), Err(ContractError::DeviceMismatch));
        for dst in [
            &freed_copy,
            &forge(&h, generation + 1, id, device_id, 16),
            &forge(&h, generation, id, device_id, 32),
            &no_upload,
            &claims_upload,
        ] {
            assert!(is_invalid(both(dst, 0, len)), "{dst:?}");
        }
        assert!(is_invalid(both(&h, 20, len)));
        assert!(is_invalid(both(&h, 2, len)));
    }
    for (offset, len) in [
        (0, 20),
        (16, 4),
        (u64::MAX, 4),
        (4, u64::MAX),
        (0, 2),
        (0, 6),
    ] {
        assert!(is_invalid(both(&h, offset, len)), "{offset} {len}");
    }
    for h in [&h, &no_upload] {
        assert_eq!(download(mem, h, 0, 16).1, Ok(vec![9; 16]));
    }
    assert_eq!(both(&h, 16, 0), Ok(()));
    // 同じ照らしを通る引数なら、直に呼んだ確定も書く。
    let region = __BackendStagingRegion::new(16).expect("region");
    assert_eq!(mem.finish_buffer_write(&h, 0, region), Ok(()));
    assert_eq!(download(mem, &h, 0, 16).1, Ok(vec![0; 16]));
}

// TASK-2965 のポインタ。
#[test]
fn finishing_checks_what_changed_after_the_staging_write_was_made() {
    let d = device();
    let mem = d.memory();
    let h = nines(mem, usage());
    let write = mem.write_buffer_with(&h, 0, 16).expect("write");
    mem.free(dup(&h));
    assert!(is_invalid(write.finish()));

    let mut h = nines(mem, usage() | BufferUsage::MAP_WRITE);
    let write = mem.write_buffer_with(&h, 0, 16).expect("write");
    mem.map_async(
        &h,
        MapMode::Write,
        0,
        8,
        Box::new(|r| assert_eq!(r, Ok(()))),
    );
    assert!(is_invalid(mem.write_buffer_with(&h, 0, 16).map(drop)));
    assert!(is_invalid(write.finish()));
    mem.unmap(&mut h).expect("unmap");
    assert_eq!(download(mem, &h, 0, 16).1, Ok(vec![9; 16]));
}
