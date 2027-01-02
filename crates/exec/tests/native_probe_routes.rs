//! 下-2 の試しの実行を `Native`・`GpuEmulated` で core の `run_f32_probe` へつなぐ配線の試験（TASK-1347）。
//! feature `native-blocking-wait` のビルドにだけ在る（`Cargo.toml` の `[[test]]`）。
//! 置き場の説明は docs/native-probe.md。

#![cfg(feature = "native-blocking-wait")]

use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, CapabilityQuery, FeatureId, LimitsTable,
};
use fandhe_silicon_core::device::{
    Device, DeviceDiagnostics, DeviceOwnership, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{BufferHandle, MemoryOps};
use fandhe_silicon_core::native_kernel::{
    NativeKernelOp, NativeKernelOps, NativeKernelRequest, NativeKernelRoute,
};
use fandhe_silicon_core::stub_device::StubDevice;
use fandhe_silicon_exec::{
    AtomicAddOperands, Exec, F32DenormalBasis, F32DenormalBehavior, OpId, OptIn, Route,
    SubgroupSumF32Operands,
};
use std::cell::Cell;
use std::sync::Mutex;

const OPS: [OpId; 2] = [OpId::SubgroupSumF32, OpId::AtomicAdd];
const N: u64 = 768;

const fn level(level: CapabilityLevel) -> CapabilityQuery {
    CapabilityQuery {
        level,
        unsupported_reason: None,
        evidence: None,
    }
}

const S0: CapabilityQuery = level(CapabilityLevel::S0);
const S2: CapabilityQuery = level(CapabilityLevel::S2);

const fn opt(g: bool, c: bool) -> OptIn {
    OptIn {
        allow_gpu_emulated: g,
        allow_cpu: c,
    }
}

fn stub(profile: Profile) -> &'static StubDevice {
    Box::leak(Box::new(StubDevice::new(DeviceRequest {
        backend: BackendKind::Metal,
        profile,
        ownership: DeviceOwnership::Shared,
    })))
}

/// 要求を検査して記録し、`Ok` を返す口。出力には書かない。
#[derive(Default)]
struct RecordingKernels {
    records: Mutex<Vec<NativeKernelRequest>>,
}

impl NativeKernelOps for RecordingKernels {
    fn run(
        &self,
        request: &NativeKernelRequest,
        inputs: &[&BufferHandle],
        output: &BufferHandle,
        marker: &BufferHandle,
    ) -> Result<(), ContractError> {
        request.check_operands(inputs, output, marker, u64::MAX / 4)?;
        self.records.lock().unwrap().push(*request);
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Kernels {
    Forward,
    Record,
    Absent,
}

/// どの鍵にも同じ `CapabilityQuery` を返し、`native_kernels()` の返しを選べる device。
struct ProbeDevice {
    inner: &'static StubDevice,
    query: CapabilityQuery,
    kernels: Kernels,
    recording: RecordingKernels,
    /// `Some` のとき、この世代でロストへ移った device を装う。
    lost: Cell<Option<u64>>,
}

impl ProbeDevice {
    fn new(inner: &'static StubDevice, query: CapabilityQuery, kernels: Kernels) -> Self {
        Self {
            inner,
            query,
            kernels,
            recording: RecordingKernels::default(),
            lost: Cell::new(None),
        }
    }

    fn recorded(&self) -> Vec<NativeKernelRequest> {
        self.recording.records.lock().unwrap().clone()
    }
}

impl Capabilities for ProbeDevice {
    fn query(&self, _feature: FeatureId) -> CapabilityLevel {
        self.query.level
    }

    fn limits(&self) -> &LimitsTable {
        self.inner.limits()
    }

    fn query_ex(&self, _feature: FeatureId) -> CapabilityQuery {
        self.query
    }
}

impl Device for ProbeDevice {
    fn errors(&self) -> &fandhe_silicon_core::error_scope::ErrorRouter {
        self.inner.errors()
    }

    fn internal_counters(&self) -> fandhe_silicon_core::allocator_report::InternalCounters {
        self.inner.internal_counters()
    }

    fn allocator_report(&self) -> fandhe_silicon_core::allocator_report::AllocatorReport {
        self.inner.allocator_report()
    }

    fn backend(&self) -> BackendKind {
        self.inner.backend()
    }

    fn ownership(&self) -> &DeviceOwnership {
        self.inner.ownership()
    }

    fn generation(&self) -> u64 {
        self.lost.get().unwrap_or_else(|| self.inner.generation())
    }

    fn lost_generation(&self) -> Option<u64> {
        self.lost.get()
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

    fn native_kernels(&self) -> Option<&dyn NativeKernelOps> {
        match self.kernels {
            Kernels::Forward => self.inner.native_kernels(),
            Kernels::Record => Some(&self.recording),
            Kernels::Absent => None,
        }
    }
}

fn request(op: OpId, route: NativeKernelRoute) -> NativeKernelRequest {
    let (op, m) = match op {
        OpId::SubgroupSumF32 => (NativeKernelOp::SubgroupSumF32, None),
        _ => (NativeKernelOp::AtomicAdd, Some(3)),
    };
    NativeKernelRequest { op, route, n: N, m }
}

fn name(op: OpId) -> &'static str {
    match op {
        OpId::SubgroupSumF32 => "subgroup_sum_f32",
        _ => "atomic_add",
    }
}

/// host の形で入口を呼ぶ。出力が変わらないことを確かめるため、先に 7.0 で埋める。
fn call_entry(exec: &Exec<'_>, op: OpId) -> Result<(), ContractError> {
    let x = vec![1.0f32; N as usize];
    let mut out = [7.0f32; 3];
    let r = match op {
        OpId::SubgroupSumF32 => exec.subgroup_sum_f32(
            None,
            N,
            SubgroupSumF32Operands::Host {
                x: &x,
                out: &mut out,
            },
        ),
        _ => exec.atomic_add(
            None,
            N,
            3,
            AtomicAddOperands::Host {
                x: &x,
                out: &mut out,
            },
        ),
    };
    assert_eq!(out, [7.0; 3]);
    r.map(|_| ())
}

fn assert_unsupported(r: Result<impl std::fmt::Debug, ContractError>, op: &str) {
    match r {
        Err(ContractError::Unsupported { op: got, .. }) => assert_eq!(got, op),
        other => panic!("expected Unsupported {{ op: {op} }}, got {other:?}"),
    }
}

#[test]
fn gpu_emulated_is_judged_through_stub_kernels() {
    for op in OPS {
        let inner = stub(Profile::ComputeOnly);
        let dev = ProbeDevice::new(inner, S0, Kernels::Forward);
        let exec = Exec::new(&dev, opt(true, false));
        for _ in 0..2 {
            let r = exec.query_route(op, None).unwrap();
            assert_eq!(r.route, Some(Route::GpuEmulated));
            let j = r.f32_denormal.expect("judgment");
            assert_eq!(j.behavior, F32DenormalBehavior::FlushToZero);
            assert_eq!(j.basis, F32DenormalBasis::Observed);
            assert_eq!(
                inner.native_kernel_requests(),
                vec![request(op, NativeKernelRoute::GpuEmulated)]
            );
        }
        // 本体は同じ口に届く。`StubDevice` の口は印を書かないので、結果を返さない。
        match call_entry(&exec, op) {
            Err(ContractError::BackendFailure { op: got, .. }) => assert_eq!(got, name(op)),
            other => panic!("expected BackendFailure, got {other:?}"),
        }
        assert_eq!(
            inner.native_kernel_requests(),
            vec![request(op, NativeKernelRoute::GpuEmulated); 2]
        );
    }
}

#[test]
fn native_is_judged_through_recording_kernels() {
    for op in OPS {
        let inner = stub(Profile::ComputeOnly);
        let dev = ProbeDevice::new(inner, S2, Kernels::Record);
        let exec = Exec::new(&dev, opt(false, false));
        for _ in 0..2 {
            let r = exec.query_route(op, None).unwrap();
            assert_eq!(r.route, Some(Route::Native));
            let j = r.f32_denormal.expect("judgment");
            assert_eq!(j.behavior, F32DenormalBehavior::FlushToZero);
            assert_eq!(j.basis, F32DenormalBasis::Observed);
            assert_eq!(dev.recorded(), vec![request(op, NativeKernelRoute::Native)]);
        }
        assert!(inner.native_kernel_requests().is_empty());
    }
}

#[test]
fn cpu_is_judged_on_host_without_device_requests() {
    for op in OPS {
        let inner = stub(Profile::ComputeOnly);
        let dev = ProbeDevice::new(inner, S0, Kernels::Forward);
        let exec = Exec::new(&dev, opt(false, true));
        let r = exec.query_route(op, None).unwrap();
        assert_eq!(r.route, Some(Route::Cpu));
        let j = r.f32_denormal.expect("judgment");
        assert_eq!(j.behavior, F32DenormalBehavior::Preserve);
        assert!(inner.native_kernel_requests().is_empty());
    }
}

#[test]
fn stub_native_run_error_is_returned_unchanged() {
    for op in OPS {
        let inner = stub(Profile::ComputeOnly);
        let dev = ProbeDevice::new(inner, S2, Kernels::Forward);
        for opt_in in [opt(false, false), opt(true, true)] {
            let exec = Exec::new(&dev, opt_in);
            for _ in 0..2 {
                assert_unsupported(exec.query_route(op, None), name(op));
            }
        }
        assert!(inner.native_kernel_requests().is_empty());
    }
}

#[test]
fn devices_without_native_kernels_keep_unsupported() {
    for op in OPS {
        let cpu_only = stub(Profile::CpuOnly);
        let inner = stub(Profile::ComputeOnly);
        let without = ProbeDevice::new(inner, S0, Kernels::Absent);
        let devices: [&dyn Device; 2] = [cpu_only, &without];
        for dev in devices {
            let exec = Exec::new(dev, opt(true, false));
            assert_unsupported(exec.query_route(op, None), "query_route");
            assert_unsupported(call_entry(&exec, op), name(op));
        }
        assert!(cpu_only.native_kernel_requests().is_empty());
        assert!(inner.native_kernel_requests().is_empty());
    }
}

#[test]
fn lost_kernels_error_is_not_held() {
    for op in OPS {
        let inner = stub(Profile::ComputeOnly);
        let dev = ProbeDevice::new(inner, S0, Kernels::Forward);
        let exec = Exec::new(&dev, opt(true, false));
        inner.simulate_native_kernels_lost();
        for _ in 0..2 {
            assert!(matches!(
                exec.query_route(op, None),
                Err(ContractError::DeviceLost { .. })
            ));
        }
        assert!(inner.native_kernel_requests().is_empty());
    }
}

#[test]
fn a_held_gpu_judgment_does_not_hide_the_loss_from_the_query() {
    for op in OPS {
        for (query, opt_in, route) in [
            (S2, opt(false, false), Route::Native),
            (S0, opt(true, false), Route::GpuEmulated),
        ] {
            let inner = stub(Profile::ComputeOnly);
            let dev = ProbeDevice::new(inner, query, Kernels::Record);
            let exec = Exec::new(&dev, opt_in);
            assert_eq!(exec.query_route(op, None).unwrap().route, Some(route));
            assert_eq!(dev.recorded().len(), 1);

            dev.lost.set(Some(7));
            assert_eq!(dev.lost_generation(), Some(7));
            assert_eq!(
                exec.query_route(op, None),
                Err(ContractError::DeviceLost { generation: 7 })
            );
            assert_eq!(dev.recorded().len(), 1);
        }
    }
}
