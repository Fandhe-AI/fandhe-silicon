//! `Device::wgsl_language_features` の答えの公開テスト（TASK-153）。
//!
//! 答えは feature `wgsl` が無くても同じ。`requires` の照らしとの突き合わせだけは `wgsl` の裏に置く。GPU には触れない。

use fandhe_silicon_core::capability::{
    API_INSTANCE_WGSL_LANGUAGE_FEATURES, BackendKind, CUSTOM_PORT_AVAILABLE, Capabilities,
    CapabilityLevel, FeatureId, KeyList, LimitsTable,
};
use fandhe_silicon_core::device::{
    Device, DeviceDiagnostics, DeviceOwnership, DeviceRequest, Profile,
};
use fandhe_silicon_core::instance_flags::InstanceFlags;
use fandhe_silicon_core::memory::MemoryOps;
use fandhe_silicon_core::pipeline_input_kind::{
    PipelineInputKind as K, PipelineInputKinds, accepted_pipeline_inputs,
};
use fandhe_silicon_core::scoped_device::{__backend_scoped, __backend_with_flags};
use fandhe_silicon_core::stub_device::StubDevice;

const NAMES: [&str; 3] = [
    "readonly_and_readwrite_storage_textures",
    "packed_4x8_integer_dot_product",
    "pointer_composite_access",
];
const NONE: [&str; 0] = [];

/// 受け付ける種類だけを差し替える試験用の device。ほかは `StubDevice` に委ねる。
struct KindsDevice {
    inner: StubDevice,
    kinds: PipelineInputKinds,
}

impl Capabilities for KindsDevice {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.inner.query(feature)
    }

    fn limits(&self) -> &LimitsTable {
        self.inner.limits()
    }
}

impl Device for KindsDevice {
    fn backend(&self) -> BackendKind {
        self.inner.backend()
    }

    fn ownership(&self) -> &DeviceOwnership {
        self.inner.ownership()
    }

    fn generation(&self) -> u64 {
        self.inner.generation()
    }

    fn accepted_pipeline_inputs(&self) -> PipelineInputKinds {
        self.kinds
    }

    fn memory(&self) -> &dyn MemoryOps {
        self.inner.memory()
    }

    fn queue(&self) -> &dyn fandhe_silicon_core::execution::CommandQueue {
        self.inner.queue()
    }

    fn diagnostics(&self) -> DeviceDiagnostics {
        self.inner.diagnostics()
    }

    fn errors(&self) -> &fandhe_silicon_core::error_scope::ErrorRouter {
        self.inner.errors()
    }

    fn internal_counters(&self) -> fandhe_silicon_core::allocator_report::InternalCounters {
        self.inner.internal_counters()
    }

    fn allocator_report(&self) -> fandhe_silicon_core::allocator_report::AllocatorReport {
        self.inner.allocator_report()
    }
}

fn stub(backend: BackendKind, profile: Profile) -> StubDevice {
    StubDevice::new(DeviceRequest {
        backend,
        profile,
        ownership: DeviceOwnership::ProductIndependent,
    })
}

fn with_kinds(kinds: PipelineInputKinds) -> Box<dyn Device> {
    Box::new(KindsDevice {
        inner: stub(BackendKind::Metal, Profile::ComputeOnly),
        kinds,
    })
}

/// 種類の集合と、期待する答え。
fn cases() -> Vec<(PipelineInputKinds, &'static [&'static str])> {
    let new = PipelineInputKinds::new;
    let table = accepted_pipeline_inputs;
    vec![
        (new(), &NONE),
        (new().with(K::Wgsl), &NAMES),
        (new().with(K::Msl).with(K::Wgsl), &NAMES),
        (new().with(K::WgslWithOptions), &NONE),
        (new().with(K::Msl).with(K::SpirV).with(K::CudaC), &NONE),
        (table(BackendKind::Metal), &NAMES),
        (table(BackendKind::Cuda), &NAMES),
        (table(BackendKind::Vulkan), &NONE),
        (table(BackendKind::Dx12Compute), &NONE),
        (table(BackendKind::Gl), &NONE),
    ]
}

#[test]
fn the_answer_follows_the_wgsl_kind() {
    for (kinds, expected) in cases() {
        assert_eq!(
            with_kinds(kinds).wgsl_language_features(),
            expected,
            "{kinds:?}"
        );
    }
}

#[test]
fn the_stub_device_answers_by_its_compute_port() {
    for (profile, expected) in [
        (Profile::CpuOnly, &NONE[..]),
        (Profile::ComputeOnly, &NAMES[..]),
        (Profile::Graphics, &NAMES[..]),
    ] {
        let device = stub(BackendKind::Vulkan, profile);
        assert_eq!(device.wgsl_language_features(), expected, "{profile:?}");
    }
}

/// 能力の問合せの答えを、段階と `query_ex` の両方で照らす。
#[track_caller]
fn assert_port_available(device: &dyn Device) {
    let key = API_INSTANCE_WGSL_LANGUAGE_FEATURES;
    assert_eq!(device.query_ex(key), CUSTOM_PORT_AVAILABLE);
    assert_eq!(device.query(key), CapabilityLevel::S2);
}

#[test]
fn the_port_key_is_the_literal_and_outside_every_key_list() {
    let key = API_INSTANCE_WGSL_LANGUAGE_FEATURES;
    assert_eq!(
        key.0,
        "api:wgpu/src/api/instance.rs:wgsl_language_features:136"
    );
    for list in [
        KeyList::Features,
        KeyList::Downlevel,
        KeyList::Limits,
        KeyList::TextureFormats,
    ] {
        assert!(!list.keys().contains(&key), "{list:?}");
    }
}

#[test]
fn the_port_stays_available_over_wrappers_and_the_strict_flag() {
    for backend in [
        BackendKind::Metal,
        BackendKind::Vulkan,
        BackendKind::Cuda,
        BackendKind::Gl,
    ] {
        for profile in [Profile::CpuOnly, Profile::ComputeOnly, Profile::Graphics] {
            assert_port_available(&stub(backend, profile));
        }
        let boxed = || Box::new(stub(backend, Profile::ComputeOnly)) as Box<dyn Device>;
        assert_port_available(&*__backend_scoped(boxed()));
        assert_port_available(&*__backend_with_flags(
            __backend_scoped(boxed()),
            InstanceFlags::STRICT_WEBGPU_COMPLIANCE,
        ));
        #[cfg(feature = "api-validation")]
        assert_port_available(
            &fandhe_silicon_core::validation_layer::ValidationLayer::new(boxed()),
        );
    }
}

#[test]
fn scoped_devices_answer_like_the_inner_device() {
    for (kinds, expected) in cases() {
        let scoped = __backend_scoped(with_kinds(kinds));
        assert_eq!(scoped.wgsl_language_features(), expected, "{kinds:?}");
        let strict = __backend_with_flags(
            __backend_scoped(with_kinds(kinds)),
            InstanceFlags::STRICT_WEBGPU_COMPLIANCE,
        );
        assert_eq!(strict.wgsl_language_features(), expected, "{kinds:?}");
    }
}

#[cfg(feature = "api-validation")]
#[test]
fn the_validation_layer_answers_like_the_inner_device() {
    use fandhe_silicon_core::validation_layer::ValidationLayer;
    for (kinds, expected) in cases() {
        let layer = ValidationLayer::new(with_kinds(kinds));
        assert_eq!(layer.wgsl_language_features(), expected, "{kinds:?}");
    }
}

#[cfg(feature = "wgsl")]
#[test]
fn returned_names_pass_the_requires_check_and_others_do_not() {
    use fandhe_silicon_core::wgsl::{check_language_extensions, parse_source};

    let device = stub(BackendKind::Metal, Profile::ComputeOnly);
    let check = |name: &str| {
        let source = format!("requires {name};");
        let unit = parse_source(&source).expect("parse");
        check_language_extensions(&unit, &source, &device)
    };
    assert_eq!(device.wgsl_language_features(), NAMES);
    for name in device.wgsl_language_features() {
        assert_eq!(check(name), Ok(()), "{name}");
    }
    for name in ["unrestricted_pointer_parameters", "no_such_feature"] {
        assert!(!device.wgsl_language_features().contains(&name), "{name}");
        assert!(check(name).is_err(), "{name}");
    }
}
