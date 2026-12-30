//! 相互運用の公開の型と `ExternalInterop` の trait の形を別の crate から固定する公開テスト（TASK-717）。
//!
//! 試験用のダミーの背後実装はこのファイルの中だけにあり、公開 API ではない。機材には触れない。
//! 確かめるもの: `dyn ExternalInterop` を作れること、必須の 4 操作だけの実装でコンパイルが通ること、
//! 拡張の操作の既定の本体の値、ハンドルの値の出し入れ、`Clone`・`Copy` の有無、unix での fd の所有。

use fandhe_silicon_core::adapter::AdapterLuid;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{ImportedSemaphoreHandle, SubmitToken};
use fandhe_silicon_core::interop::{
    DrmDeviceNumber, DrmFormatModifier, DrmNode, ExportedImageHandle, ExternalImageDescriptor,
    ExternalImageFormat, ExternalImageHandle, ExternalImageLayout, ExternalImageTiling,
    ExternalInterop, ExternalMemoryHandle, ExternalSemaphoreHandle, ExternalSharedEventHandle,
    IpcEventHandle, PhysicalGpuId,
};
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

/// 必須の 4 操作だけを実装するダミー。取り込みはハンドルの値を使って結果を作る。
struct MinimalBackend;

impl ExternalInterop for MinimalBackend {
    fn export_memory(&self, _: &BufferHandle) -> Result<ExternalMemoryHandle, ContractError> {
        Ok(ExternalMemoryHandle::__backend_new(7, true, None))
    }

    fn import_memory(
        &self,
        external: ExternalMemoryHandle,
        byte_len: u64,
        usage: BufferUsage,
    ) -> Result<BufferHandle, ContractError> {
        Ok(BufferHandle::__backend_new(
            1,
            external.__backend_id(),
            1,
            byte_len,
            usage,
        ))
    }

    fn export_semaphore(&self, _: SubmitToken) -> Result<ExternalSemaphoreHandle, ContractError> {
        Ok(ExternalSemaphoreHandle::__backend_new(3, false))
    }

    fn import_semaphore(
        &self,
        external: ExternalSemaphoreHandle,
    ) -> Result<ImportedSemaphoreHandle, ContractError> {
        Ok(ImportedSemaphoreHandle::__backend_new(
            external.__backend_id(),
        ))
    }
}

fn descriptor() -> ExternalImageDescriptor {
    ExternalImageDescriptor {
        format: ExternalImageFormat::Rgba8Unorm,
        extent: [4, 4, 1],
        tiling: ExternalImageTiling::Optimal,
        initial_layout: ExternalImageLayout::Undefined,
        dedicated: None,
    }
}

#[test]
fn required_ops_work_through_dyn() {
    let backend: Box<dyn ExternalInterop> = Box::new(MinimalBackend);
    let buffer = BufferHandle::__backend_new(1, 5, 1, 64, BufferUsage::EXPORTABLE);
    let memory = backend.export_memory(&buffer).expect("export");
    assert!(memory.__backend_dedicated());
    let imported = backend
        .import_memory(memory, 64, BufferUsage::STORAGE)
        .expect("import");
    assert_eq!(imported.size(), 64);
    let semaphore = backend
        .export_semaphore(SubmitToken::__backend_new(1, 1, 1))
        .expect("export semaphore");
    assert!(!semaphore.__backend_timeline());
    assert!(backend.import_semaphore(semaphore).is_ok());
}

#[test]
fn extension_ops_default_to_unsupported_extension_default() {
    let backend = MinimalBackend;
    let name = |e: ContractError| match e {
        ContractError::UnsupportedExtensionDefault { op } => op,
        other => panic!("unexpected error: {other:?}"),
    };
    assert_eq!(
        name(backend.export_image(descriptor()).unwrap_err()),
        "export_image"
    );
    assert_eq!(
        name(
            backend
                .import_image(ExternalImageHandle::__backend_new(1, false), descriptor())
                .unwrap_err()
        ),
        "import_image"
    );
    assert_eq!(
        name(
            backend
                .export_semaphore_timeline(SubmitToken::__backend_new(1, 1, 1))
                .unwrap_err()
        ),
        "export_semaphore_timeline"
    );
    assert_eq!(
        name(
            backend
                .import_semaphore_timeline(ExternalSemaphoreHandle::__backend_new(1, true), 1)
                .unwrap_err()
        ),
        "import_semaphore_timeline"
    );
}

#[test]
fn exported_image_handle_is_copy_and_others_are_not() {
    fn is_copy<T: Copy>() {}
    is_copy::<ExportedImageHandle>();
    is_copy::<PhysicalGpuId>();
    let handle = ExportedImageHandle::__backend_new(9);
    let copy = handle;
    assert_eq!(handle.__backend_id(), copy.__backend_id());
}

#[test]
fn memory_handle_carries_source_gpu() {
    let id = PhysicalGpuId {
        device_uuid: [1; 16],
        driver_uuid: Some([2; 16]),
    };
    let handle = ExternalMemoryHandle::__backend_new(1, false, Some(id));
    assert_eq!(handle.__backend_source_gpu(), Some(&id));
    let none = ExternalMemoryHandle::__backend_new(1, false, None);
    assert_eq!(none.__backend_source_gpu(), None);
}

#[test]
fn ipc_event_handle_gives_its_bytes_once() {
    let bytes: [u8; 64] = std::array::from_fn(|i| i as u8);
    let id = PhysicalGpuId {
        device_uuid: [1; 16],
        driver_uuid: None,
    };
    let handle = IpcEventHandle::__backend_new(bytes, Some(id));
    assert_eq!(handle.__backend_source_gpu(), Some(&id));
    assert_eq!(handle.into_bytes(), bytes);
    let none = IpcEventHandle::__backend_new(bytes, None);
    assert_eq!(none.__backend_source_gpu(), None);
}

#[test]
fn ipc_event_handle_debug_omits_the_bytes() {
    let id = PhysicalGpuId {
        device_uuid: [1; 16],
        driver_uuid: None,
    };
    let shown = format!("{:?}", IpcEventHandle::__backend_new([0xAB; 64], Some(id)));
    assert!(shown.contains("source_gpu"));
    assert!(!shown.contains("171"), "{shown}");
}

/// drop された回数を数える中身。
struct DropCounted(Arc<AtomicU32>);

impl Drop for DropCounted {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

fn shared_event(source_gpu: Option<PhysicalGpuId>) -> (ExternalSharedEventHandle, Arc<AtomicU32>) {
    let drops = Arc::new(AtomicU32::new(0));
    let payload = DropCounted(Arc::clone(&drops));
    let handle = ExternalSharedEventHandle::__backend_new(payload, source_gpu);
    (handle, drops)
}

#[test]
fn shared_event_handle_drops_its_payload_once() {
    let (handle, drops) = shared_event(None);
    assert_eq!(drops.load(Ordering::SeqCst), 0);
    drop(handle);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
}

#[test]
fn shared_event_handle_gives_its_payload_to_the_same_type() {
    let (handle, drops) = shared_event(None);
    let payload = handle
        .__backend_into_payload::<DropCounted>()
        .expect("same type");
    assert!(Arc::ptr_eq(&payload.0, &drops));
    assert_eq!(drops.load(Ordering::SeqCst), 0);
    drop(payload);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
}

#[test]
fn shared_event_handle_refuses_another_type() {
    let (handle, drops) = shared_event(None);
    assert!(handle.__backend_into_payload::<u64>().is_none());
    assert_eq!(drops.load(Ordering::SeqCst), 1);
}

#[test]
fn shared_event_handle_debug_omits_the_payload() {
    #[derive(Debug)]
    struct Secret(#[allow(dead_code)] u32);
    let id = PhysicalGpuId {
        device_uuid: [1; 16],
        driver_uuid: None,
    };
    let shown = format!(
        "{:?}",
        ExternalSharedEventHandle::__backend_new(Secret(424_242), Some(id))
    );
    assert!(shown.contains("source_gpu"));
    assert!(!shown.contains("payload"), "{shown}");
    assert!(!shown.contains("424242"), "{shown}");
}

#[test]
fn shared_event_handle_carries_source_gpu() {
    let id = PhysicalGpuId {
        device_uuid: [1; 16],
        driver_uuid: Some([2; 16]),
    };
    assert_eq!(shared_event(Some(id)).0.__backend_source_gpu(), Some(&id));
    assert_eq!(shared_event(None).0.__backend_source_gpu(), None);
}

#[test]
fn shared_event_handle_is_send_and_sync() {
    fn check<T: Send + Sync>() {}
    check::<ExternalSharedEventHandle>();
}

#[test]
fn memory_handle_carries_exporter_luid() {
    let luid = AdapterLuid::__backend_new([1, 2, 3, 4, 5, 6, 7, 8]);
    let handle = ExternalMemoryHandle::__backend_new(1, false, None);
    assert_eq!(handle.__backend_exporter_luid(), None);
    let handle = handle.__backend_with_exporter_luid(luid);
    assert_eq!(handle.__backend_exporter_luid(), Some(&luid));
    assert_eq!(handle.__backend_id(), 1);
    assert_eq!(handle.__backend_source_gpu(), None);
}

#[test]
fn adapter_luid_is_copy_eq_and_hash() {
    fn check<T: Copy + Eq + std::hash::Hash>() {}
    check::<AdapterLuid>();
}

/// NT ハンドルの口。Windows の target でだけコンパイルする。
#[cfg(windows)]
mod nt_ownership {
    use super::*;
    use fandhe_silicon_core::interop::NtHandleKind;
    use std::os::windows::io::OwnedHandle;

    fn some_handle() -> OwnedHandle {
        OwnedHandle::from(std::fs::File::open("NUL").expect("open"))
    }

    #[test]
    fn memory_handle_gives_its_nt_handle_once() {
        for kind in [
            NtHandleKind::OpaqueNt,
            NtHandleKind::D3D12Resource,
            NtHandleKind::D3D12Heap,
        ] {
            let mut handle = ExternalMemoryHandle::__backend_new(1, false, None);
            assert!(handle.__backend_take_nt().is_none());
            let mut handle = handle.__backend_with_nt(kind, some_handle());
            assert_eq!(
                handle.__backend_take_nt().map(|(taken, _)| taken),
                Some(kind)
            );
            assert!(handle.__backend_take_nt().is_none());
        }
    }

    #[test]
    fn semaphore_and_image_handles_give_their_nt_handle_once() {
        let mut semaphore =
            ExternalSemaphoreHandle::__backend_new(1, true).__backend_with_nt(some_handle());
        assert!(semaphore.__backend_take_nt().is_some());
        assert!(semaphore.__backend_take_nt().is_none());
        let mut image =
            ExternalImageHandle::__backend_new(1, false).__backend_with_nt(some_handle());
        assert!(image.__backend_take_nt().is_some());
        assert!(image.__backend_take_nt().is_none());
    }
}

#[test]
fn drm_format_modifier_keeps_both_fields() {
    let value = DrmFormatModifier::new(0x0100_0000_0000_0001, 3);
    assert_eq!(
        (value.modifier, value.plane_count),
        (0x0100_0000_0000_0001, 3)
    );
}

#[test]
fn drm_node_keeps_both_sides_apart() {
    let primary = DrmDeviceNumber::new(226, 1);
    let render = DrmDeviceNumber::new(226, 128);
    assert_eq!((primary.major, primary.minor), (226, 1));
    let node = DrmNode::new(Some(primary), Some(render));
    assert_eq!((node.primary, node.render), (Some(primary), Some(render)));
    assert_ne!(
        DrmNode::new(Some(primary), None),
        DrmNode::new(None, Some(primary))
    );
}

#[cfg(unix)]
mod fd_ownership {
    use super::*;
    use fandhe_silicon_core::interop::{
        DrmPlaneLayout, ExternalDmaBufHandle, ExternalDrmImageHandle, ShareableMemoryHandle,
    };
    use std::io::{Read, Write};
    use std::os::fd::{AsRawFd, OwnedFd};

    /// `/dev/null` を開いた fd を作る（unsafe を使わない）。
    fn some_fd() -> OwnedFd {
        OwnedFd::from(std::fs::File::open("/dev/null").expect("open"))
    }

    #[test]
    fn take_fd_moves_ownership_once() {
        let fd = some_fd();
        let raw = fd.as_raw_fd();
        let mut handle = ExternalMemoryHandle::__backend_new(1, false, None).__backend_with_fd(fd);
        let taken = handle.__backend_take_fd().expect("first take");
        assert_eq!(taken.as_raw_fd(), raw);
        assert!(handle.__backend_take_fd().is_none());
    }

    #[test]
    fn semaphore_and_image_handles_take_fd_once() {
        let mut semaphore =
            ExternalSemaphoreHandle::__backend_new(1, true).__backend_with_fd(some_fd());
        assert!(semaphore.__backend_take_fd().is_some());
        assert!(semaphore.__backend_take_fd().is_none());
        let mut image = ExternalImageHandle::__backend_new(1, false).__backend_with_fd(some_fd());
        assert!(image.__backend_take_fd().is_some());
        assert!(image.__backend_take_fd().is_none());
    }

    /// `handle` を捨てた後、pipe の読み側が EOF を得る（書き側の fd が閉じた）ことを確かめる。
    fn assert_drop_closes_writer<H>(make: impl FnOnce(OwnedFd) -> H) {
        let (mut reader, writer) = std::io::pipe().expect("pipe");
        drop(make(OwnedFd::from(writer)));
        let mut buf = [0u8; 1];
        assert_eq!(reader.read(&mut buf).expect("read"), 0);
    }

    /// 取り出した fd が元の番号のままで、書ける（開いている）ことを確かめる。
    fn assert_fd_moved_out<H>(make: impl FnOnce(OwnedFd) -> H, take: impl FnOnce(H) -> OwnedFd) {
        let (mut reader, writer) = std::io::pipe().expect("pipe");
        let writer = OwnedFd::from(writer);
        let raw = writer.as_raw_fd();
        let fd = take(make(writer));
        assert_eq!(fd.as_raw_fd(), raw);
        std::fs::File::from(fd).write_all(&[7]).expect("write");
        let mut buf = Vec::new();
        reader.read_to_end(&mut buf).expect("read");
        assert_eq!(buf, [7]);
    }

    #[test]
    fn dma_buf_handle_closes_its_fd_once_when_dropped() {
        assert_drop_closes_writer(|fd| ExternalDmaBufHandle::__backend_new(fd, 16, 4096));
    }

    #[test]
    fn drm_image_handle_closes_its_fd_once_when_dropped() {
        assert_drop_closes_writer(|fd| ExternalDrmImageHandle::__backend_new(fd, 0, Vec::new()));
    }

    #[test]
    fn shareable_memory_handle_closes_its_fd_once_when_dropped() {
        assert_drop_closes_writer(|fd| ShareableMemoryHandle::__backend_new(fd, 16, 4096, None));
    }

    #[test]
    fn shareable_memory_handle_keeps_its_fields_apart() {
        let id = PhysicalGpuId {
            device_uuid: [3; 16],
            driver_uuid: Some([4; 16]),
        };
        let handle = ShareableMemoryHandle::__backend_new(some_fd(), 16, 4096, Some(id));
        assert_eq!((handle.byte_len(), handle.allocation_size()), (16, 4096));
        assert_eq!(handle.__backend_source_gpu(), Some(&id));
        let none = ShareableMemoryHandle::__backend_new(some_fd(), 16, 4096, None);
        assert_eq!(none.__backend_source_gpu(), None);
    }

    #[test]
    fn into_fd_moves_the_fd_out() {
        assert_fd_moved_out(
            |fd| ExternalDmaBufHandle::__backend_new(fd, 16, 4096),
            ExternalDmaBufHandle::into_fd,
        );
        assert_fd_moved_out(
            |fd| ExternalDrmImageHandle::__backend_new(fd, 0, Vec::new()),
            ExternalDrmImageHandle::into_fd,
        );
        assert_fd_moved_out(
            |fd| ShareableMemoryHandle::__backend_new(fd, 16, 4096, None),
            ShareableMemoryHandle::into_fd,
        );
    }

    #[test]
    fn dma_buf_handle_keeps_both_sizes_apart() {
        let handle = ExternalDmaBufHandle::__backend_new(some_fd(), 16, 4096);
        assert_eq!((handle.byte_len(), handle.allocation_size()), (16, 4096));
    }

    #[test]
    fn drm_image_handle_keeps_modifier_and_planes() {
        let plane = DrmPlaneLayout::new(64, 256, 1024);
        assert_eq!((plane.offset, plane.row_pitch, plane.size), (64, 256, 1024));
        let planes = vec![plane, DrmPlaneLayout::new(1088, 128, 512)];
        let handle = ExternalDrmImageHandle::__backend_new(some_fd(), 9, planes.clone());
        assert_eq!((handle.modifier(), handle.planes()), (9, &planes[..]));
    }

    #[test]
    fn handle_without_fd_has_none() {
        let mut handle = ExternalMemoryHandle::__backend_new(1, false, None);
        assert!(handle.__backend_take_fd().is_none());
    }
}
