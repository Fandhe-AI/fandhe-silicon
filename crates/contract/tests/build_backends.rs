//! ビルドが持つ背後実装の集合と、要求の戻り値を feature と target の組ごとに確かめる（TASK-139 のポインタ）。
//!
//! device には触らない。provider の `request` の呼び出しの数はプロセスに 1 つなので、
//! provider を呼ぶ試験は 1 本にまとめる。期待の集合は `cfg` の属性で別に書く。
#![cfg(feature = "contract-core")]

use fandhe_silicon_contract::build_backends::{check_backend_in_build, enabled_backends};
use fandhe_silicon_core::backend_set::BackendSet;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{DeviceOwnership, DeviceRequest, Profile};
use fandhe_silicon_core::error::ContractError;

#[cfg(all(feature = "backend-metal", target_os = "macos"))]
const METAL_EXPECTED: u32 = 1;
#[cfg(not(all(feature = "backend-metal", target_os = "macos")))]
const METAL_EXPECTED: u32 = 0;

#[cfg(all(
    all(
        feature = "backend-vulkan",
        any(not(target_vendor = "apple"), feature = "backend-vulkan-portability")
    ),
    not(target_arch = "wasm32")
))]
const VULKAN_EXPECTED: u32 = 2;
#[cfg(not(all(
    all(
        feature = "backend-vulkan",
        any(not(target_vendor = "apple"), feature = "backend-vulkan-portability")
    ),
    not(target_arch = "wasm32")
)))]
const VULKAN_EXPECTED: u32 = 0;

#[cfg(all(feature = "backend-cuda", not(target_arch = "wasm32")))]
const CUDA_EXPECTED: u32 = 4;
#[cfg(not(all(feature = "backend-cuda", not(target_arch = "wasm32"))))]
const CUDA_EXPECTED: u32 = 0;

#[cfg(all(
    feature = "backend-gl",
    not(target_arch = "wasm32"),
    not(target_os = "windows")
))]
const GL_EXPECTED: u32 = 16;
#[cfg(not(all(
    feature = "backend-gl",
    not(target_arch = "wasm32"),
    not(target_os = "windows")
)))]
const GL_EXPECTED: u32 = 0;

fn expected() -> BackendSet {
    BackendSet::from_bits_retain(METAL_EXPECTED | VULKAN_EXPECTED | CUDA_EXPECTED | GL_EXPECTED)
}

const KINDS: [(BackendKind, &str); 5] = [
    (BackendKind::Metal, "Metal"),
    (BackendKind::Vulkan, "Vulkan"),
    (BackendKind::Cuda, "Cuda"),
    (BackendKind::Dx12Compute, "Dx12Compute"),
    (BackendKind::Gl, "Gl"),
];

fn request(backend: BackendKind) -> DeviceRequest {
    DeviceRequest {
        backend,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    }
}

// TASK-139
#[test]
fn enabled_backends_is_a_subset_of_all() {
    assert!(BackendSet::all().contains(enabled_backends()));
    assert_eq!(enabled_backends().bits() & !BackendSet::all().bits(), 0);
}

// TASK-139
#[test]
fn enabled_backends_match_the_features_and_target() {
    assert_eq!(enabled_backends(), expected());
    assert_eq!(
        enabled_backends().bits(),
        METAL_EXPECTED | VULKAN_EXPECTED | CUDA_EXPECTED | GL_EXPECTED
    );
}

// TASK-139
#[test]
fn dx12_compute_is_not_counted() {
    assert!(!enabled_backends().contains(BackendSet::DX12_COMPUTE));
}

// TASK-1408
#[cfg(all(
    feature = "backend-gl",
    not(target_arch = "wasm32"),
    not(target_os = "windows")
))]
#[test]
fn gl_build_off_windows_counts_gl() {
    assert!(enabled_backends().contains(BackendSet::GL));
}

// TASK-1408
#[cfg(not(all(
    feature = "backend-gl",
    not(target_arch = "wasm32"),
    not(target_os = "windows")
)))]
#[test]
fn gl_is_not_counted_without_the_feature_or_on_windows() {
    assert!(!enabled_backends().contains(BackendSet::GL));
}

// TASK-139
#[cfg(target_arch = "wasm32")]
#[test]
fn wasm32_counts_no_backend() {
    assert!(enabled_backends().is_empty());
}

// TASK-139
#[cfg(all(
    all(
        feature = "backend-vulkan",
        any(not(target_vendor = "apple"), feature = "backend-vulkan-portability")
    ),
    not(target_arch = "wasm32")
))]
#[test]
fn vulkan_build_counts_vulkan() {
    assert!(enabled_backends().contains(BackendSet::VULKAN));
}

// TASK-139
#[cfg(not(all(
    all(
        feature = "backend-vulkan",
        any(not(target_vendor = "apple"), feature = "backend-vulkan-portability")
    ),
    not(target_arch = "wasm32")
)))]
#[test]
fn non_vulkan_build_omits_vulkan() {
    assert!(!enabled_backends().contains(BackendSet::VULKAN));
}

// TASK-139
#[cfg(all(feature = "backend-cuda", not(target_arch = "wasm32")))]
#[test]
fn cuda_build_counts_cuda() {
    assert!(enabled_backends().contains(BackendSet::CUDA));
}

// TASK-139
#[cfg(not(all(feature = "backend-cuda", not(target_arch = "wasm32"))))]
#[test]
fn non_cuda_build_omits_cuda() {
    assert!(!enabled_backends().contains(BackendSet::CUDA));
}

// TASK-139
#[cfg(all(feature = "backend-metal", target_os = "macos"))]
#[test]
fn metal_build_on_macos_counts_metal() {
    assert!(enabled_backends().contains(BackendSet::METAL));
}

// TASK-139
#[cfg(not(all(feature = "backend-metal", target_os = "macos")))]
#[test]
fn non_metal_build_omits_metal() {
    assert!(!enabled_backends().contains(BackendSet::METAL));
}

// TASK-139
#[cfg(all(feature = "backend-metal", not(target_os = "macos")))]
#[test]
fn metal_feature_off_macos_is_not_counted() {
    assert!(!enabled_backends().contains(BackendSet::METAL));
}

// TASK-139
#[test]
fn check_backend_in_build_follows_the_expected_set() {
    for (kind, name) in KINDS {
        let result = check_backend_in_build(&request(kind));
        if expected().contains(BackendSet::from_kind(kind)) {
            assert!(result.is_ok(), "{name}: {result:?}");
        } else {
            match result {
                Err(ContractError::InvalidCombination(msg)) => {
                    assert!(msg.contains(name), "{name}: {msg}");
                }
                other => panic!("{name}: expected InvalidCombination, got {other:?}"),
            }
        }
    }
}

#[cfg(all(
    not(target_arch = "wasm32"),
    any(
        all(
            feature = "backend-vulkan",
            any(not(target_vendor = "apple"), feature = "backend-vulkan-portability")
        ),
        feature = "backend-cuda",
        all(feature = "backend-metal", target_os = "macos")
    )
))]
mod providers {
    use super::{KINDS, expected, request};
    use fandhe_silicon_core::backend_set::BackendSet;
    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{
        Device, DeviceOwnership, DeviceProvider, DeviceRequest, NativeDeviceHandle, Profile,
    };
    use fandhe_silicon_core::error::ContractError;

    type RequestFn = fn(DeviceRequest) -> Result<Box<dyn Device>, ContractError>;

    /// 自身の種類の要求を、device に触れずに返す入力の区分。
    #[derive(Clone, Copy)]
    enum Own {
        /// `Imported` を `Unsupported` で拒む（Vulkan の本物だけ）。
        #[allow(dead_code)]
        Unsupported(BackendKind),
        /// 中身の合わない `Imported` を、中身を名指す `InvalidCombination` で拒む（CUDA の本物だけ）。
        #[allow(dead_code)]
        Payload,
        /// 差し込みの provider が `DeviceUnavailable` を返す（`fault-injection` の下だけ）。
        #[allow(dead_code)]
        Unavailable,
        /// device に触れうるので流さない（macOS の本物の Metal だけ）。
        #[allow(dead_code)]
        Skip,
    }

    struct Entry {
        label: &'static str,
        call: RequestFn,
        /// 数える欄（`fault-injection` の下だけ読む）。
        #[allow(dead_code)]
        slot: usize,
        own_kind: BackendKind,
        own: Own,
    }

    /// 呼び出しの数（欄は Metal・Vulkan・CUDA の順。持たない欄は 0 に固定）。
    #[cfg(feature = "fault-injection")]
    fn counts() -> [u64; 3] {
        #[cfg(all(feature = "backend-metal", target_os = "macos"))]
        let metal = fandhe_silicon_contract::backend_metal::request_call_count();
        #[cfg(not(all(feature = "backend-metal", target_os = "macos")))]
        let metal = 0;
        #[cfg(all(
            all(
                feature = "backend-vulkan",
                any(not(target_vendor = "apple"), feature = "backend-vulkan-portability")
            ),
            not(target_arch = "wasm32")
        ))]
        let vulkan = fandhe_silicon_contract::backend_vulkan::request_call_count();
        #[cfg(not(all(
            all(
                feature = "backend-vulkan",
                any(not(target_vendor = "apple"), feature = "backend-vulkan-portability")
            ),
            not(target_arch = "wasm32")
        )))]
        let vulkan = 0;
        #[cfg(all(feature = "backend-cuda", not(target_arch = "wasm32")))]
        let cuda = fandhe_silicon_contract::backend_cuda::request_call_count();
        #[cfg(not(all(feature = "backend-cuda", not(target_arch = "wasm32"))))]
        let cuda = 0;
        [metal, vulkan, cuda]
    }

    /// 入口を 1 回呼ぶ。`fault-injection` の下では `slot` の欄だけがちょうど 1 増えることも確かめる。
    fn counted(entry: &Entry, req: DeviceRequest) -> ContractError {
        #[cfg(feature = "fault-injection")]
        let before = counts();
        let result = (entry.call)(req);
        #[cfg(feature = "fault-injection")]
        {
            let mut want = before;
            want[entry.slot] += 1;
            assert_eq!(counts(), want, "{}", entry.label);
        }
        match result {
            Ok(_) => panic!("{}: request must fail", entry.label),
            Err(e) => e,
        }
    }

    fn entries() -> Vec<Entry> {
        #[allow(unused_mut)]
        let mut v: Vec<Entry> = Vec::new();
        #[cfg(all(
            all(
                feature = "backend-vulkan",
                any(not(target_vendor = "apple"), feature = "backend-vulkan-portability")
            ),
            not(target_arch = "wasm32")
        ))]
        {
            use fandhe_silicon_contract::backend_vulkan as m;
            v.push(Entry {
                label: "VulkanDeviceProvider",
                call: m::VulkanDeviceProvider::request,
                slot: 1,
                own_kind: BackendKind::Vulkan,
                own: Own::Unsupported(BackendKind::Vulkan),
            });
            #[cfg(feature = "fault-injection")]
            v.push(Entry {
                label: "VulkanLoaderMissingProvider",
                call: m::VulkanLoaderMissingProvider::request,
                slot: 1,
                own_kind: BackendKind::Vulkan,
                own: Own::Unavailable,
            });
        }
        #[cfg(all(feature = "backend-cuda", not(target_arch = "wasm32")))]
        {
            use fandhe_silicon_contract::backend_cuda as m;
            v.push(Entry {
                label: "CudaDeviceProvider",
                call: m::CudaDeviceProvider::request,
                slot: 2,
                own_kind: BackendKind::Cuda,
                own: Own::Payload,
            });
            #[cfg(feature = "fault-injection")]
            v.push(Entry {
                label: "CudaDriverMissingProvider",
                call: m::CudaDriverMissingProvider::request,
                slot: 2,
                own_kind: BackendKind::Cuda,
                own: Own::Unavailable,
            });
        }
        #[cfg(all(feature = "backend-metal", target_os = "macos"))]
        {
            use fandhe_silicon_contract::backend_metal as m;
            v.push(Entry {
                label: "MetalDeviceProvider",
                call: m::MetalDeviceProvider::request,
                slot: 0,
                own_kind: BackendKind::Metal,
                own: Own::Skip,
            });
            #[cfg(feature = "fault-injection")]
            v.push(Entry {
                label: "MetalDefaultDeviceNoneProvider",
                call: m::MetalDefaultDeviceNoneProvider::request,
                slot: 0,
                own_kind: BackendKind::Metal,
                own: Own::Unavailable,
            });
        }
        v
    }

    // TASK-139
    #[test]
    fn request_results_per_provider() {
        #[cfg(feature = "fault-injection")]
        assert_eq!(counts(), [0, 0, 0]);

        for entry in entries() {
            // 含まれない背後実装は、名前を含む `InvalidCombination` で拒まれる。
            for (kind, name) in KINDS {
                if expected().contains(BackendSet::from_kind(kind)) {
                    continue;
                }
                match counted(&entry, request(kind)) {
                    ContractError::InvalidCombination(msg) => {
                        assert!(msg.contains(name), "{}: {msg}", entry.label);
                    }
                    other => panic!("{}: {name}: {other:?}", entry.label),
                }
            }
            // 含まれる自身の種類は、拒否でない戻りになる。
            assert!(expected().contains(BackendSet::from_kind(entry.own_kind)));
            match entry.own {
                Own::Unsupported(backend) => {
                    let req = DeviceRequest {
                        backend: entry.own_kind,
                        profile: Profile::ComputeOnly,
                        ownership: DeviceOwnership::Imported {
                            native: NativeDeviceHandle::new(0_u8),
                        },
                    };
                    match counted(&entry, req) {
                        ContractError::Unsupported { backend: b, .. } => {
                            assert_eq!(b, backend, "{}", entry.label);
                        }
                        other => panic!("{}: {other:?}", entry.label),
                    }
                }
                Own::Payload => {
                    let req = DeviceRequest {
                        backend: entry.own_kind,
                        profile: Profile::ComputeOnly,
                        ownership: DeviceOwnership::Imported {
                            native: NativeDeviceHandle::new(0_u8),
                        },
                    };
                    match counted(&entry, req) {
                        ContractError::InvalidCombination(msg) => {
                            assert!(msg.contains("imported payload"), "{}: {msg}", entry.label);
                        }
                        other => panic!("{}: {other:?}", entry.label),
                    }
                }
                Own::Unavailable => {
                    let e = counted(&entry, request(entry.own_kind));
                    assert!(
                        matches!(e, ContractError::DeviceUnavailable(_)),
                        "{}: {e:?}",
                        entry.label
                    );
                }
                Own::Skip => {}
            }
        }
    }
}
