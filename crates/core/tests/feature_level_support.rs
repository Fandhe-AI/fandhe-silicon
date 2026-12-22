//! 背後実装の種類と段階の対応の問合せの公開テスト（TASK-1408）。

use fandhe_silicon_core::adapter::{FeatureLevel, FeatureLevelSupport, feature_level_support};
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{Device, DeviceOwnership, DeviceRequest, Profile};
use fandhe_silicon_core::error::UnsupportedReason;
use fandhe_silicon_core::stub_device::StubDevice;

const SUPPORTED: FeatureLevelSupport = FeatureLevelSupport::Supported;
const NEEDS_GL: FeatureLevelSupport =
    FeatureLevelSupport::Unsupported(UnsupportedReason::RequiresBackend {
        backend: BackendKind::Gl,
    });
const NOT_SUPPORTED: FeatureLevelSupport =
    FeatureLevelSupport::Unsupported(UnsupportedReason::NotSupported);

/// 種類ごとの `(Core, Compatibility)` の期待。
const ROWS: [(BackendKind, FeatureLevelSupport, FeatureLevelSupport); 5] = [
    (BackendKind::Metal, SUPPORTED, NEEDS_GL),
    (BackendKind::Vulkan, SUPPORTED, NEEDS_GL),
    (BackendKind::Cuda, SUPPORTED, NEEDS_GL),
    (BackendKind::Dx12Compute, NOT_SUPPORTED, NOT_SUPPORTED),
    (BackendKind::Gl, NOT_SUPPORTED, NOT_SUPPORTED),
];

// DEV-251
#[test]
fn level_support_follows_the_backend_kind() {
    for (backend, core, compatibility) in ROWS {
        for (level, expected) in [
            (FeatureLevel::Core, core),
            (FeatureLevel::Compatibility, compatibility),
        ] {
            assert_eq!(
                feature_level_support(backend, level),
                expected,
                "{backend:?}/{level:?}"
            );
        }
    }
}

// DEV-251
#[test]
fn device_default_answers_by_its_backend_kind() {
    for (backend, core, compatibility) in ROWS {
        let device: Box<dyn Device> = Box::new(StubDevice::new(DeviceRequest {
            backend,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::Shared,
        }));
        for (level, expected) in [
            (FeatureLevel::Core, core),
            (FeatureLevel::Compatibility, compatibility),
        ] {
            assert_eq!(
                device.feature_level_support(level),
                expected,
                "{backend:?}/{level:?}"
            );
        }
    }
}
