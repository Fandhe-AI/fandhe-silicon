//! 契約の crate 側で、`ExternalInterop` の拡張の操作の返しを上書きの有無ごとに確かめる（TASK-276・TASK-718・TASK-2129 のポインタ）。
//!
//! `fandhe-silicon-core` の `tests/interop_extension_defaults.rs` と同じ確かめを、契約の crate の側から行う。
//! `ExternalInterop` は core のもので、この crate は再公開しないため core から直接取り込む。
//! 試験用の型はこのファイルの中だけにあり、公開 API ではない。機材には触れず、実際の背後実装の返しは含まない。
//! `RequiredOnly` は必須の 4 操作だけを実装した基盤の外の利用者の型（上書きなし）、
//! `Overriding` は拡張の操作（9 つと、unix だけの 3 つ）を上書きして `Unsupported { op, backend }` を返す試験用の型。

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{ImportedSemaphoreHandle, SubmitToken};
use fandhe_silicon_core::interop::{
    DrmDeviceNumber, DrmFormatModifier, DrmNode, ExternalImageDescriptor, ExternalImageFormat,
    ExternalImageHandle, ExternalImageLayout, ExternalImageTiling, ExternalInterop,
    ExternalMemoryHandle, ExternalSemaphoreHandle, ExternalSharedEventHandle, ImportedImageHandle,
    IpcEventHandle,
};
#[cfg(unix)]
use fandhe_silicon_core::interop::{
    ExternalDmaBufHandle, ExternalDrmImageHandle, ShareableMemoryHandle,
};
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
use fandhe_silicon_core::texture_format::TextureFormat;

// 拡張の操作の名前。`op` の期待値に使う。
const EXPORT_IMAGE: &str = "export_image";
const IMPORT_IMAGE: &str = "import_image";
const EXPORT_TIMELINE: &str = "export_semaphore_timeline";
const IMPORT_TIMELINE: &str = "import_semaphore_timeline";
const FORMAT_MODIFIERS: &str = "drm_format_modifiers";
const DRM_NODE: &str = "drm_node";
const EXPORT_IPC_EVENT: &str = "export_ipc_event";
const EXPORT_SHARED_EVENT: &str = "export_shared_event";
const IMPORT_SHARED_EVENT: &str = "import_shared_event";
#[cfg(unix)]
const EXPORT_IMAGE_DRM: &str = "export_image_drm";
#[cfg(unix)]
const EXPORT_DMA_BUF: &str = "export_memory_dma_buf";
#[cfg(unix)]
const EXPORT_SHAREABLE: &str = "export_memory_shareable";

/// 拡張の操作の名前を呼ぶ順に並べた期待値。
const EXTENSION_OPS: &[&str] = &[
    EXPORT_IMAGE,
    IMPORT_IMAGE,
    EXPORT_TIMELINE,
    IMPORT_TIMELINE,
    FORMAT_MODIFIERS,
    DRM_NODE,
    EXPORT_IPC_EVENT,
    EXPORT_SHARED_EVENT,
    IMPORT_SHARED_EVENT,
    #[cfg(unix)]
    EXPORT_IMAGE_DRM,
    #[cfg(unix)]
    EXPORT_DMA_BUF,
    #[cfg(unix)]
    EXPORT_SHAREABLE,
];

/// 必須の 4 操作の穴埋め。呼ばれない。値に意味はない。
fn unused() -> ContractError {
    ContractError::Unsupported {
        op: "unused",
        backend: BackendKind::Vulkan,
    }
}

/// 必須の 4 操作を `unused()` で埋める本体を、`impl ExternalInterop` の中へ展開する。
macro_rules! required_ops {
    () => {
        fn export_memory(&self, _: &BufferHandle) -> Result<ExternalMemoryHandle, ContractError> {
            Err(unused())
        }

        fn import_memory(
            &self,
            _: ExternalMemoryHandle,
            _: u64,
            _: BufferUsage,
        ) -> Result<BufferHandle, ContractError> {
            Err(unused())
        }

        fn export_semaphore(
            &self,
            _: SubmitToken,
        ) -> Result<ExternalSemaphoreHandle, ContractError> {
            Err(unused())
        }

        fn import_semaphore(
            &self,
            _: ExternalSemaphoreHandle,
        ) -> Result<ImportedSemaphoreHandle, ContractError> {
            Err(unused())
        }
    };
}

/// 必須の 4 操作だけを実装する、基盤の外の利用者の型。
struct RequiredOnly;

impl ExternalInterop for RequiredOnly {
    required_ops!();
}

/// 契約の型の返し方を確かめるための試験用の型。実際の背後実装の返しとは無関係。
/// 拡張の操作を上書きして `Unsupported { op, backend }` を返す。
struct Overriding {
    backend: BackendKind,
}

impl ExternalInterop for Overriding {
    required_ops!();

    fn export_image(
        &self,
        _: ExternalImageDescriptor,
    ) -> Result<ExternalImageHandle, ContractError> {
        Err(ContractError::Unsupported {
            op: EXPORT_IMAGE,
            backend: self.backend,
        })
    }

    fn import_image(
        &self,
        _: ExternalImageHandle,
        _: ExternalImageDescriptor,
    ) -> Result<ImportedImageHandle, ContractError> {
        Err(ContractError::Unsupported {
            op: IMPORT_IMAGE,
            backend: self.backend,
        })
    }

    fn export_semaphore_timeline(
        &self,
        _: SubmitToken,
    ) -> Result<(ExternalSemaphoreHandle, u64), ContractError> {
        Err(ContractError::Unsupported {
            op: EXPORT_TIMELINE,
            backend: self.backend,
        })
    }

    fn import_semaphore_timeline(
        &self,
        _: ExternalSemaphoreHandle,
        _: u64,
    ) -> Result<ImportedSemaphoreHandle, ContractError> {
        Err(ContractError::Unsupported {
            op: IMPORT_TIMELINE,
            backend: self.backend,
        })
    }

    fn drm_format_modifiers(
        &self,
        _: TextureFormat,
    ) -> Result<Vec<DrmFormatModifier>, ContractError> {
        Err(ContractError::Unsupported {
            op: FORMAT_MODIFIERS,
            backend: self.backend,
        })
    }

    fn drm_node(&self) -> Result<DrmNode, ContractError> {
        Err(ContractError::Unsupported {
            op: DRM_NODE,
            backend: self.backend,
        })
    }

    fn export_ipc_event(&self, _: &SubmitToken) -> Result<IpcEventHandle, ContractError> {
        Err(ContractError::Unsupported {
            op: EXPORT_IPC_EVENT,
            backend: self.backend,
        })
    }

    fn export_shared_event(
        &self,
        _: SubmitToken,
    ) -> Result<(ExternalSharedEventHandle, u64), ContractError> {
        Err(ContractError::Unsupported {
            op: EXPORT_SHARED_EVENT,
            backend: self.backend,
        })
    }

    fn import_shared_event(
        &self,
        _: ExternalSharedEventHandle,
        _: u64,
    ) -> Result<ImportedSemaphoreHandle, ContractError> {
        Err(ContractError::Unsupported {
            op: IMPORT_SHARED_EVENT,
            backend: self.backend,
        })
    }

    #[cfg(unix)]
    fn export_image_drm(
        &self,
        _: &ExternalImageDescriptor,
        _: &[u64],
    ) -> Result<ExternalDrmImageHandle, ContractError> {
        Err(ContractError::Unsupported {
            op: EXPORT_IMAGE_DRM,
            backend: self.backend,
        })
    }

    #[cfg(unix)]
    fn export_memory_dma_buf(
        &self,
        _: &BufferHandle,
    ) -> Result<ExternalDmaBufHandle, ContractError> {
        Err(ContractError::Unsupported {
            op: EXPORT_DMA_BUF,
            backend: self.backend,
        })
    }

    #[cfg(unix)]
    fn export_memory_shareable(
        &self,
        _: &BufferHandle,
    ) -> Result<ShareableMemoryHandle, ContractError> {
        Err(ContractError::Unsupported {
            op: EXPORT_SHAREABLE,
            backend: self.backend,
        })
    }
}

fn descriptor() -> ExternalImageDescriptor {
    ExternalImageDescriptor {
        format: ExternalImageFormat::Rgba8Unorm,
        extent: [2, 2, 1],
        tiling: ExternalImageTiling::Optimal,
        initial_layout: ExternalImageLayout::Undefined,
        dedicated: None,
    }
}

fn token() -> SubmitToken {
    SubmitToken::__backend_new(1, 1, 1)
}

/// 拡張の操作を、同じ引数で `dyn` 越しに呼んで各操作のエラーを順に返す。
fn call_extension_ops(interop: &dyn ExternalInterop) -> Vec<ContractError> {
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut errors = vec![
        interop.export_image(descriptor()).unwrap_err(),
        interop
            .import_image(ExternalImageHandle::__backend_new(1, false), descriptor())
            .unwrap_err(),
        interop.export_semaphore_timeline(token()).unwrap_err(),
        interop
            .import_semaphore_timeline(ExternalSemaphoreHandle::__backend_new(1, true), 1)
            .unwrap_err(),
        interop
            .drm_format_modifiers(TextureFormat::Rgba8Unorm)
            .unwrap_err(),
        interop.drm_node().unwrap_err(),
        interop.export_ipc_event(&token()).unwrap_err(),
        interop.export_shared_event(token()).unwrap_err(),
        interop
            .import_shared_event(ExternalSharedEventHandle::__backend_new((), None), 1)
            .unwrap_err(),
    ];
    #[cfg(unix)]
    errors.extend([
        interop.export_image_drm(&descriptor(), &[0]).unwrap_err(),
        interop
            .export_memory_dma_buf(&BufferHandle::__backend_new(
                1,
                1,
                1,
                16,
                BufferUsage::EXPORTABLE_DMA_BUF,
            ))
            .unwrap_err(),
        interop
            .export_memory_shareable(&BufferHandle::__backend_new(
                1,
                1,
                1,
                16,
                BufferUsage::EXPORTABLE,
            ))
            .unwrap_err(),
    ]);
    errors
}

/// 全操作が既定の値を返すときの期待値。
fn all_defaults() -> Vec<ContractError> {
    EXTENSION_OPS
        .iter()
        .map(|&op| ContractError::UnsupportedExtensionDefault { op })
        .collect()
}

/// ERR-17: 上書きしない型では、拡張の操作それぞれが `UnsupportedExtensionDefault { op: <操作の名前> }` を返す。
#[test]
fn non_overriding_type_returns_default_with_each_op_name() {
    assert_eq!(call_extension_ops(&RequiredOnly), all_defaults());
}

/// ERR-17: 上書きした型では、拡張の操作それぞれが `Unsupported { op, backend }` を返す。
#[test]
fn overriding_type_returns_unsupported_with_backend() {
    for backend in [BackendKind::Vulkan, BackendKind::Cuda] {
        let expected: Vec<_> = EXTENSION_OPS
            .iter()
            .map(|&op| ContractError::Unsupported { op, backend })
            .collect();
        assert_eq!(call_extension_ops(&Overriding { backend }), expected);
    }
}

/// ERR-17: 一部だけ上書きした型では、上書きした操作だけが `Unsupported` を返し、残りは既定の値のまま。
#[test]
fn partial_override_changes_only_overridden_op() {
    struct OnlyExportImage;
    impl ExternalInterop for OnlyExportImage {
        required_ops!();

        fn export_image(
            &self,
            _: ExternalImageDescriptor,
        ) -> Result<ExternalImageHandle, ContractError> {
            Err(ContractError::Unsupported {
                op: EXPORT_IMAGE,
                backend: BackendKind::Cuda,
            })
        }
    }

    let mut expected = all_defaults();
    expected[0] = ContractError::Unsupported {
        op: EXPORT_IMAGE,
        backend: BackendKind::Cuda,
    };
    assert_eq!(call_extension_ops(&OnlyExportImage), expected);
}

/// INTEROP-43: 必須の 4 操作だけの外の利用者の型で、拡張の操作が `Box<dyn ExternalInterop>` 越しでも既定の値を返す。
/// コンパイルが通ること自体が、必須の 4 操作の実装だけで足りることの確かめになる。
#[test]
fn required_only_type_gets_default_through_boxed_dyn() {
    let boxed: Box<dyn ExternalInterop> = Box::new(RequiredOnly);
    assert_eq!(call_extension_ops(boxed.as_ref()), all_defaults());
}

/// DRM の問合せは拡張の操作で、上書きしない型では既定の値を返し、片方だけの上書きはもう片方に及ばない。
#[test]
fn drm_queries_are_extension_defaults() {
    struct OnlyDrmNode;
    impl ExternalInterop for OnlyDrmNode {
        required_ops!();

        fn drm_node(&self) -> Result<DrmNode, ContractError> {
            Ok(DrmNode::new(Some(DrmDeviceNumber::new(226, 0)), None))
        }
    }

    let default = |op| ContractError::UnsupportedExtensionDefault { op };
    let format = TextureFormat::Rgba8Unorm;
    assert_eq!(
        RequiredOnly.drm_format_modifiers(format),
        Err(default(FORMAT_MODIFIERS))
    );
    assert_eq!(RequiredOnly.drm_node(), Err(default(DRM_NODE)));
    assert_eq!(
        OnlyDrmNode.drm_format_modifiers(format),
        Err(default(FORMAT_MODIFIERS))
    );
    assert_eq!(
        OnlyDrmNode.drm_node(),
        Ok(DrmNode::new(Some(DrmDeviceNumber::new(226, 0)), None))
    );
}

/// 共有イベントの 2 操作は拡張の操作で、片方だけの上書きはもう片方に及ばない。
#[test]
fn shared_event_ops_are_extension_defaults() {
    struct OnlyExport;
    impl ExternalInterop for OnlyExport {
        required_ops!();

        fn export_shared_event(
            &self,
            _: SubmitToken,
        ) -> Result<(ExternalSharedEventHandle, u64), ContractError> {
            Ok((ExternalSharedEventHandle::__backend_new(5_u32, None), 6))
        }
    }
    struct OnlyImport;
    impl ExternalInterop for OnlyImport {
        required_ops!();

        fn import_shared_event(
            &self,
            _: ExternalSharedEventHandle,
            wait_value: u64,
        ) -> Result<ImportedSemaphoreHandle, ContractError> {
            Ok(ImportedSemaphoreHandle::__backend_new(wait_value))
        }
    }

    let handle = || ExternalSharedEventHandle::__backend_new(5_u32, None);
    let (exported, value) = OnlyExport.export_shared_event(token()).expect("export");
    assert_eq!(
        (exported.__backend_into_payload::<u32>(), value),
        (Some(5), 6)
    );
    assert_eq!(
        OnlyExport.import_shared_event(handle(), 1).unwrap_err(),
        ContractError::UnsupportedExtensionDefault {
            op: IMPORT_SHARED_EVENT
        }
    );
    let imported = OnlyImport.import_shared_event(handle(), 8).expect("import");
    assert_eq!(imported.__backend_id(), 8);
    assert_eq!(
        OnlyImport.export_shared_event(token()).unwrap_err(),
        ContractError::UnsupportedExtensionDefault {
            op: EXPORT_SHARED_EVENT
        }
    );
}

/// 2 つの export は拡張の操作で、片方だけの上書きはもう片方に及ばない。
#[cfg(unix)]
#[test]
fn export_operations_are_extension_defaults() {
    struct OnlyDmaBuf;
    impl ExternalInterop for OnlyDmaBuf {
        required_ops!();

        fn export_memory_dma_buf(
            &self,
            buffer: &BufferHandle,
        ) -> Result<ExternalDmaBufHandle, ContractError> {
            let fd = std::fs::File::open("/dev/null").expect("open").into();
            Ok(ExternalDmaBufHandle::__backend_new(fd, buffer.size(), 4096))
        }
    }

    let buffer = BufferHandle::__backend_new(1, 1, 1, 16, BufferUsage::EXPORTABLE_DMA_BUF);
    let handle = OnlyDmaBuf.export_memory_dma_buf(&buffer).expect("export");
    assert_eq!(handle.byte_len(), 16);
    assert_eq!(
        OnlyDmaBuf
            .export_image_drm(&descriptor(), &[0])
            .unwrap_err(),
        ContractError::UnsupportedExtensionDefault {
            op: EXPORT_IMAGE_DRM
        }
    );
}

/// イベントとメモリの export は拡張の操作で、片方だけの上書きはもう片方に及ばない。
#[cfg(unix)]
#[test]
fn process_exports_are_extension_defaults() {
    struct OnlyIpcEvent;
    impl ExternalInterop for OnlyIpcEvent {
        required_ops!();

        fn export_ipc_event(&self, _: &SubmitToken) -> Result<IpcEventHandle, ContractError> {
            Ok(IpcEventHandle::__backend_new([5; 64], None))
        }
    }
    struct OnlyShareable;
    impl ExternalInterop for OnlyShareable {
        required_ops!();

        fn export_memory_shareable(
            &self,
            buffer: &BufferHandle,
        ) -> Result<ShareableMemoryHandle, ContractError> {
            let fd = std::fs::File::open("/dev/null").expect("open").into();
            Ok(ShareableMemoryHandle::__backend_new(
                fd,
                buffer.size(),
                4096,
                None,
            ))
        }
    }

    let buffer = BufferHandle::__backend_new(1, 1, 1, 16, BufferUsage::EXPORTABLE);
    let event = OnlyIpcEvent.export_ipc_event(&token()).expect("export");
    assert_eq!(event.into_bytes(), [5; 64]);
    assert_eq!(
        OnlyIpcEvent.export_memory_shareable(&buffer).unwrap_err(),
        ContractError::UnsupportedExtensionDefault {
            op: EXPORT_SHAREABLE
        }
    );
    let memory = OnlyShareable
        .export_memory_shareable(&buffer)
        .expect("export");
    assert_eq!(memory.byte_len(), 16);
    assert_eq!(
        OnlyShareable.export_ipc_event(&token()).unwrap_err(),
        ContractError::UnsupportedExtensionDefault {
            op: EXPORT_IPC_EVENT
        }
    );
}
