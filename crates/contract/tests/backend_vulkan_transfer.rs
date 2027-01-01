//! Vulkan の device で、`upload`・`download_blocking` の往復・範囲の超過・`u64` のあふれ・用途の検査を
//! 公開の口から照らす試験（TASK-329 のポインタ）。
//!
//! どの試験も device に触るので `#[ignore]` を付ける。どの試験も本体を別のスレッドで流し、上限の時間で打ち切る。
#![cfg(any(not(target_vendor = "apple"), feature = "backend-vulkan-portability"))]
#![cfg(not(target_arch = "wasm32"))]

use fandhe_silicon_contract::backend_vulkan::VulkanDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage, MemoryOps};
use std::sync::mpsc;
use std::time::Duration;

/// 試験 1 本の上限。
const LIMIT: Duration = Duration::from_secs(30);

/// `body` を別のスレッドで流し、`LIMIT` を過ぎたら失敗とする。`body` の panic はそのまま送り直す。
fn within(body: impl FnOnce() + Send + 'static) {
    let (sender, receiver) = mpsc::channel();
    let handle = std::thread::spawn(move || {
        body();
        let _ = sender.send(());
    });
    match receiver.recv_timeout(LIMIT) {
        Ok(()) => {
            let _ = handle.join();
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            if let Err(payload) = handle.join() {
                std::panic::resume_unwind(payload);
            }
            panic!("the test body ended without reporting");
        }
        Err(mpsc::RecvTimeoutError::Timeout) => {
            panic!("the test body did not end within {LIMIT:?}")
        }
    }
}

fn new_device() -> Box<dyn Device> {
    match VulkanDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Vulkan,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    }) {
        Ok(d) => d,
        Err(e) => panic!("request failed: {e:?}"),
    }
}

/// 読み書きの両方を許す用途。
fn rw() -> BufferUsage {
    BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
}

fn allocate(memory: &dyn MemoryOps, len: u64, usage: BufferUsage) -> BufferHandle {
    match memory.allocate(len, usage) {
        Ok(h) => h,
        Err(e) => panic!("allocate failed: len={len} {e:?}"),
    }
}

fn read(memory: &dyn MemoryOps, handle: &BufferHandle, offset: u64, len: u64) -> Vec<u8> {
    match memory.download_blocking(handle, offset, len) {
        Ok(bytes) => bytes,
        Err(e) => panic!("download_blocking failed: offset={offset} len={len} {e:?}"),
    }
}

fn index(v: u64) -> usize {
    match usize::try_from(v) {
        Ok(i) => i,
        Err(e) => panic!("{v} does not fit in usize: {e}"),
    }
}

/// 0 でない値が並ぶ長さ `len` の列。
fn pattern(len: u64) -> Vec<u8> {
    (0..len)
        .map(|i| u8::try_from(i % 251).unwrap_or(0) + 1)
        .collect()
}

fn assert_invalid_argument<T: std::fmt::Debug>(result: Result<T, ContractError>, what: &str) {
    assert!(
        matches!(result, Err(ContractError::InvalidArgument(_))),
        "{what}: {result:?}"
    );
}

// MEM-4
/// 任意の位置から書いた内容が、全体の読み戻しの該当の範囲に現れ、ほかは 0 のまま。
#[test]
#[ignore = "requires a Vulkan device"]
fn upload_at_offsets_reads_back_through_download_blocking() {
    within(|| {
        let device = new_device();
        let memory = device.memory();
        let mib = 1024 * 1024_u64;
        for (len, offset, write_len) in [
            (1_u64, 0_u64, 1_u64),
            (4097, 0, 300),
            (4097, 5, 300),
            (4097, 3797, 300),
            (mib, 0, 4096),
            (mib, 4099, 4096),
        ] {
            let h = allocate(memory, len, rw());
            let src = pattern(write_len);
            if let Err(e) = memory.upload(&h, offset, &src) {
                panic!("upload failed: len={len} offset={offset} {e:?}");
            }
            let mut expected = vec![0_u8; index(len)];
            let start = index(offset);
            expected[start..start + src.len()].copy_from_slice(&src);
            assert_eq!(
                read(memory, &h, 0, len),
                expected,
                "len={len} offset={offset}"
            );
            memory.free(h);
        }
    });
}

// MEM-5
/// 読み戻しの長さは `byte_len` に等しく、中身は書いた内容の該当の範囲。
#[test]
#[ignore = "requires a Vulkan device"]
fn download_blocking_returns_byte_len_bytes_of_the_written_contents() {
    within(|| {
        let device = new_device();
        let memory = device.memory();
        let h = allocate(memory, 4097, rw());
        let src = pattern(4097);
        if let Err(e) = memory.upload(&h, 0, &src) {
            panic!("upload failed: {e:?}");
        }
        for (offset, byte_len) in [(0_u64, 0_u64), (0, 1), (5, 7), (0, 4097)] {
            let got = read(memory, &h, offset, byte_len);
            let start = index(offset);
            let end = start + index(byte_len);
            assert_eq!(got.len(), end - start);
            assert_eq!(got, src[start..end], "offset={offset} byte_len={byte_len}");
        }
        memory.free(h);
    });
}

// MEM-70
/// 終端ちょうどの upload は通り、終端を越える・`u64` があふれる upload は拒まれ、内容は変わらない。
#[test]
#[ignore = "requires a Vulkan device"]
fn upload_past_the_end_or_overflowing_is_rejected_and_leaves_the_contents_unchanged() {
    within(|| {
        let device = new_device();
        let memory = device.memory();
        let h = allocate(memory, 16, rw());
        if let Err(e) = memory.upload(&h, 0, &[0x11; 16]) {
            panic!("upload failed: {e:?}");
        }
        if let Err(e) = memory.upload(&h, 8, &[0x22; 8]) {
            panic!("upload to the end failed: {e:?}");
        }
        let mut expected = vec![0x11_u8; 8];
        expected.extend_from_slice(&[0x22; 8]);
        for (offset, data) in [
            (8_u64, vec![0x33_u8; 9]),
            (17, vec![]),
            (u64::MAX, vec![0x33; 1]),
            (u64::MAX - 7, vec![0x33; 16]),
        ] {
            assert_invalid_argument(
                memory.upload(&h, offset, &data),
                &format!("upload offset={offset} len={}", data.len()),
            );
        }
        assert_eq!(read(memory, &h, 0, 16), expected);
        memory.free(h);
    });
}

// MEM-72
/// 確保長を越える読み戻しは拒まれ、範囲内の窓は書いた内容と一致する。
#[test]
#[ignore = "requires a Vulkan device"]
fn download_blocking_past_the_end_is_rejected_and_in_range_windows_match() {
    within(|| {
        let device = new_device();
        let memory = device.memory();
        let h = allocate(memory, 4097, rw());
        let src = pattern(4097);
        if let Err(e) = memory.upload(&h, 0, &src) {
            panic!("upload failed: {e:?}");
        }
        for (offset, byte_len) in [(4090_u64, 8_u64), (0, 4098), (4098, 0)] {
            assert_invalid_argument(
                memory.download_blocking(&h, offset, byte_len),
                &format!("download_blocking offset={offset} byte_len={byte_len}"),
            );
        }
        for (offset, byte_len) in [(0_u64, 4097_u64), (1, 4096), (4096, 1), (2048, 0)] {
            let start = index(offset);
            let end = start + index(byte_len);
            assert_eq!(
                read(memory, &h, offset, byte_len),
                src[start..end],
                "offset={offset} byte_len={byte_len}"
            );
        }
        memory.free(h);
    });
}

// MEM-75
/// `offset + len` が `u64` であふれる入力は、upload も download_blocking も拒まれ、内容は変わらない。
#[test]
#[ignore = "requires a Vulkan device"]
fn overflowing_offset_plus_len_is_rejected_by_upload_and_download_blocking() {
    within(|| {
        let device = new_device();
        let memory = device.memory();
        let h = allocate(memory, 16, rw());
        let src = pattern(16);
        if let Err(e) = memory.upload(&h, 0, &src) {
            panic!("upload failed: {e:?}");
        }
        for (offset, data) in [(u64::MAX, vec![0x44_u8; 1]), (u64::MAX - 7, vec![0x44; 16])] {
            assert_invalid_argument(
                memory.upload(&h, offset, &data),
                &format!("upload offset={offset} len={}", data.len()),
            );
        }
        for (offset, byte_len) in [(u64::MAX, 1_u64), (1, u64::MAX), (u64::MAX - 7, 16)] {
            assert_invalid_argument(
                memory.download_blocking(&h, offset, byte_len),
                &format!("download_blocking offset={offset} byte_len={byte_len}"),
            );
        }
        assert_eq!(read(memory, &h, 0, 16), src);
        memory.free(h);
    });
}

// MEM-109
/// 用途が足りない upload と読み戻しは拒まれ、内容は変わらない。
#[test]
#[ignore = "requires a Vulkan device"]
fn missing_usage_is_rejected_and_leaves_the_contents_unchanged() {
    within(|| {
        let device = new_device();
        let memory = device.memory();
        let download_only = allocate(memory, 16, BufferUsage::STORAGE | BufferUsage::DOWNLOAD);
        assert_invalid_argument(memory.upload(&download_only, 0, &[0x55]), "upload len=1");
        assert_invalid_argument(memory.upload(&download_only, 0, &[]), "upload len=0");
        assert_eq!(read(memory, &download_only, 0, 16), vec![0_u8; 16]);
        memory.free(download_only);

        let upload_only = allocate(memory, 16, BufferUsage::STORAGE | BufferUsage::UPLOAD);
        if let Err(e) = memory.upload(&upload_only, 0, &[0x55; 16]) {
            panic!("upload failed: {e:?}");
        }
        for byte_len in [1_u64, 0] {
            assert_invalid_argument(
                memory.download_blocking(&upload_only, 0, byte_len),
                &format!("download_blocking byte_len={byte_len}"),
            );
        }
        memory.free(upload_only);

        let none = allocate(memory, 16, BufferUsage::empty());
        assert_invalid_argument(memory.upload(&none, 0, &[0x55]), "upload with no usage");
        assert_invalid_argument(
            memory.download_blocking(&none, 0, 1),
            "download_blocking with no usage",
        );
        memory.free(none);
    });
}

/// 用途の判定は確保のときに記録した値で行い、ハンドルの申告が多くても通らない。
#[test]
#[ignore = "requires a Vulkan device"]
fn the_recorded_usage_decides_even_if_the_handle_claims_more() {
    within(|| {
        let device = new_device();
        let memory = device.memory();
        let h = allocate(memory, 16, BufferUsage::STORAGE);
        let claimed = BufferHandle::__backend_new(
            h.__backend_generation(),
            h.__backend_id(),
            h.__backend_device_id(),
            16,
            rw(),
        );
        for (what, handle) in [("claimed", &claimed), ("original", &h)] {
            assert_invalid_argument(memory.upload(handle, 0, &[1_u8]), &format!("upload {what}"));
            assert_invalid_argument(
                memory.download_blocking(handle, 0, 1),
                &format!("download_blocking {what}"),
            );
        }
        memory.free(h);
    });
}
