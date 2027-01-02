//! device の入力の種類の問合せと、生成の関門との一致の公開テスト（TASK-1706）。
//!
//! 表の関門を `create_pipeline` の最初に呼ぶ試験用の device で、事前の問合せと生成の成否が全入力で一致することを確かめる。機材には触れない。

use std::cell::Cell;

use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, FeatureId, LimitsTable,
};
use fandhe_silicon_core::compute_extension::{ComputeExtensionValues, PipelineExtensionValues};
use fandhe_silicon_core::device::{
    Device, DeviceDiagnostics, DeviceOwnership, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    BindingLayout, CommandQueue, ComputeOps, CudaCOptions, MslFloatFunctions, MslMathMode,
    PipelineHandle, PipelineInput, ThreadgroupMemory,
};
use fandhe_silicon_core::memory::MemoryOps;
use fandhe_silicon_core::pipeline_input_kind::{
    __backend_check_pipeline_input, PipelineInputKind as K, PipelineInputKinds,
};
use fandhe_silicon_core::scoped_device::__backend_scoped;
use fandhe_silicon_core::shader_runtime_checks::WgslOptions;
use fandhe_silicon_core::stub_device::StubDevice;

const BACKENDS: [BackendKind; 5] = [
    BackendKind::Metal,
    BackendKind::Vulkan,
    BackendKind::Cuda,
    BackendKind::Dx12Compute,
    BackendKind::Gl,
];

/// 宣言の順の 12 種。
const ALL: [K; 12] = [
    K::Msl,
    K::SpirV,
    K::CudaC,
    K::Ptx,
    K::Dxil,
    K::Wgsl,
    K::MslSpecialized,
    K::MslWithOptions,
    K::MslSpecializedWithOptions,
    K::CudaCWithOptions,
    K::WgslWithOptions,
    K::Metallib,
];

/// 宣言の順の 12 入力。呼ぶたびに作り直す。
fn inputs() -> [PipelineInput<'static>; 12] {
    let (src, entry) = ("kernel", "main");
    [
        PipelineInput::Msl {
            source: src,
            entry_point: entry,
        },
        PipelineInput::SpirV {
            words: &[],
            entry_point: entry,
        },
        PipelineInput::CudaC {
            source: src,
            entry_point: entry,
        },
        PipelineInput::Ptx {
            source: src,
            entry_point: entry,
        },
        PipelineInput::Dxil {
            bytes: &[],
            entry_point: entry,
        },
        PipelineInput::Wgsl {
            source: src,
            entry_point: entry,
        },
        PipelineInput::MslSpecialized {
            source: src,
            entry_point: entry,
            function_constants: &[],
        },
        PipelineInput::MslWithOptions {
            source: src,
            entry_point: entry,
            math_mode: MslMathMode::Safe,
        },
        PipelineInput::MslSpecializedWithOptions {
            source: src,
            entry_point: entry,
            function_constants: &[],
            math_mode: MslMathMode::Safe,
            float_functions: MslFloatFunctions::Fast,
        },
        PipelineInput::CudaCWithOptions {
            source: src,
            entry_point: entry,
            options: CudaCOptions::new(),
        },
        PipelineInput::WgslWithOptions {
            source: src,
            entry_point: entry,
            options: WgslOptions::new(),
        },
        PipelineInput::Metallib {
            bytes: &[],
            entry_point: entry,
        },
    ]
}

fn kinds(list: &[K]) -> PipelineInputKinds {
    list.iter()
        .fold(PipelineInputKinds::new(), |set, k| set.with(*k))
}

fn request(backend: BackendKind, profile: Profile) -> DeviceRequest {
    DeviceRequest {
        backend,
        profile,
        ownership: DeviceOwnership::ProductIndependent,
    }
}

/// 関門を通ったときだけ下の層の呼び出しを数える `ComputeOps`。
struct Gate {
    backend: BackendKind,
    reached: Cell<u64>,
}

impl ComputeOps for Gate {
    fn create_pipeline(
        &self,
        input: PipelineInput<'_>,
        _layout: &BindingLayout,
    ) -> Result<PipelineHandle, ContractError> {
        __backend_check_pipeline_input(self.backend, &input)?;
        self.reached.set(self.reached.get() + 1);
        Ok(PipelineHandle::__backend_new(1, 1))
    }

    fn compute_extension_values(&self) -> ComputeExtensionValues {
        ComputeExtensionValues::new()
    }

    fn compute_pipeline_extension_values(
        &self,
        _pipeline: &PipelineHandle,
        _threads_per_threadgroup: [u32; 3],
        _threadgroup_memory: &[ThreadgroupMemory],
    ) -> Result<PipelineExtensionValues, ContractError> {
        Err(ContractError::Unsupported {
            op: "compute_pipeline_extension_values",
            backend: self.backend,
        })
    }

    fn pipeline_binding_layout(
        &self,
        _: &fandhe_silicon_core::execution::PipelineHandle,
    ) -> Result<
        fandhe_silicon_core::execution::BindingLayout,
        fandhe_silicon_core::error::ContractError,
    > {
        Err(fandhe_silicon_core::error::ContractError::DeviceMismatch)
    }

    fn pipeline_max_threads(&self, _: &PipelineHandle) -> Result<u32, ContractError> {
        Err(ContractError::Unsupported {
            op: "pipeline_max_threads",
            backend: self.backend,
        })
    }
}

/// `accepted_pipeline_inputs` を上書きしない試験用の device。
struct GatedDevice {
    inner: StubDevice,
    gate: Gate,
    has_compute: bool,
}

impl GatedDevice {
    fn new(backend: BackendKind, has_compute: bool) -> Self {
        Self {
            inner: StubDevice::new(request(backend, Profile::ComputeOnly)),
            gate: Gate {
                backend,
                reached: Cell::new(0),
            },
            has_compute,
        }
    }
}

impl Capabilities for GatedDevice {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.inner.query(feature)
    }

    fn limits(&self) -> &LimitsTable {
        self.inner.limits()
    }
}

impl Device for GatedDevice {
    fn backend(&self) -> BackendKind {
        self.inner.backend()
    }

    fn ownership(&self) -> &DeviceOwnership {
        self.inner.ownership()
    }

    fn generation(&self) -> u64 {
        self.inner.generation()
    }

    fn memory(&self) -> &dyn MemoryOps {
        self.inner.memory()
    }

    fn queue(&self) -> &dyn CommandQueue {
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

    fn compute(&self) -> Option<&dyn ComputeOps> {
        self.has_compute.then_some(&self.gate as &dyn ComputeOps)
    }
}

fn layout() -> BindingLayout {
    BindingLayout::new(Vec::new())
}

/// 拒否の値が関門の返しと同じ形であること。
fn assert_rejection(kind: K, backend: BackendKind, err: &ContractError) {
    match (kind, err) {
        (K::Wgsl | K::WgslWithOptions, ContractError::Unsupported { op, backend: b }) => {
            assert_eq!(*op, "create_pipeline");
            assert_eq!(*b, backend);
        }
        (K::Wgsl | K::WgslWithOptions, other) => panic!("{kind:?} on {backend:?}: {other:?}"),
        (_, ContractError::ArtifactRejected { kind: k, .. }) => {
            assert_eq!(*k, "unsupported-input", "{kind:?} on {backend:?}");
        }
        (_, other) => panic!("{kind:?} on {backend:?}: {other:?}"),
    }
}

// ART-156
#[test]
fn query_matches_creation_for_every_backend_and_input() {
    let mut pairs = 0;
    for backend in BACKENDS {
        for checked in [false, true] {
            let device = GatedDevice::new(backend, true);
            let ops = device.compute().expect("compute");
            for (kind, input) in ALL.into_iter().zip(inputs()) {
                let accepted = device.accepted_pipeline_inputs().contains(kind);
                let before = device.gate.reached.get();
                let result = if checked {
                    ops.create_pipeline_checked(input, &layout(), &[])
                } else {
                    ops.create_pipeline(input, &layout())
                };
                assert_eq!(result.is_ok(), accepted, "{kind:?} on {backend:?}");
                let after = device.gate.reached.get();
                if accepted {
                    assert_eq!(after, before + 1, "{kind:?} on {backend:?}");
                } else {
                    assert_eq!(after, before, "{kind:?} on {backend:?}");
                    assert_rejection(kind, backend, &result.expect_err("rejected"));
                }
                pairs += 1;
            }
        }
    }
    assert_eq!(pairs, 120);
}

#[test]
fn creation_works_after_a_rejection() {
    let device = GatedDevice::new(BackendKind::Metal, true);
    let ops = device.compute().expect("compute");
    let [_, spirv, _, _, _, _, ..] = inputs();
    assert!(ops.create_pipeline(spirv, &layout()).is_err());
    let [msl, ..] = inputs();
    assert!(ops.create_pipeline(msl, &layout()).is_ok());
}

#[test]
fn device_without_compute_reports_an_empty_set() {
    for backend in BACKENDS {
        let device = GatedDevice::new(backend, false);
        assert!(device.compute().is_none());
        assert!(device.accepted_pipeline_inputs().is_empty(), "{backend:?}");
    }
}

#[test]
fn default_query_follows_the_table() {
    assert_eq!(
        GatedDevice::new(BackendKind::Metal, true)
            .accepted_pipeline_inputs()
            .iter()
            .collect::<Vec<_>>(),
        [
            K::Msl,
            K::Wgsl,
            K::MslSpecialized,
            K::MslWithOptions,
            K::MslSpecializedWithOptions,
            K::Metallib
        ]
    );
    assert_eq!(
        GatedDevice::new(BackendKind::Cuda, true)
            .accepted_pipeline_inputs()
            .iter()
            .collect::<Vec<_>>(),
        [K::CudaC, K::Ptx, K::Wgsl, K::CudaCWithOptions]
    );
}

#[test]
fn query_does_not_change_across_creation() {
    let device = GatedDevice::new(BackendKind::Cuda, true);
    let ops = device.compute().expect("compute");
    let before = device.accepted_pipeline_inputs();
    let [msl, _, cuda, ..] = inputs();
    assert!(ops.create_pipeline(msl, &layout()).is_err());
    assert_eq!(device.accepted_pipeline_inputs(), before);
    assert!(ops.create_pipeline(cuda, &layout()).is_ok());
    assert_eq!(device.accepted_pipeline_inputs(), before);
}

#[test]
fn stub_device_accepts_every_kind_when_it_has_compute() {
    for profile in [Profile::ComputeOnly, Profile::Graphics] {
        let device = StubDevice::new(request(BackendKind::Vulkan, profile));
        assert_eq!(device.accepted_pipeline_inputs(), kinds(&ALL));
        let ops = device.compute().expect("compute");
        for (kind, input) in ALL.into_iter().zip(inputs()) {
            assert!(ops.create_pipeline(input, &layout()).is_ok(), "{kind:?}");
        }
    }
    let cpu = StubDevice::new(request(BackendKind::Vulkan, Profile::CpuOnly));
    assert!(cpu.accepted_pipeline_inputs().is_empty());
}

#[test]
fn scoped_device_forwards_the_query() {
    let scoped = __backend_scoped(Box::new(StubDevice::new(request(
        BackendKind::Metal,
        Profile::ComputeOnly,
    ))));
    assert_eq!(scoped.accepted_pipeline_inputs(), kinds(&ALL));
    let cpu = __backend_scoped(Box::new(StubDevice::new(request(
        BackendKind::Metal,
        Profile::CpuOnly,
    ))));
    assert!(cpu.accepted_pipeline_inputs().is_empty());
}
