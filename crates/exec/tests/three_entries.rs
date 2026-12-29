//! 3 つの入口（`Exec::external_interop_shared_memory`・`Exec::hardware_ray_tracing`・`Exec::unified_memory_sharing`）が
//! device に触れないことと、`SEMANTICS_NOT_PRESERVABLE` が入口の報告と一致することの試験（TASK-926）。
//!
//! 公開のパスだけを使う。`Device`・`Capabilities` の呼び出しを数える device を、このファイルの中に置く。
//! feature の要る試験は、ファイルの中の `#[cfg(feature = "...")]` の `mod` に置く。

use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, CapabilityQuery, FeatureId, LimitsTable,
};
use fandhe_silicon_core::compute_extension::SyncCombination;
use fandhe_silicon_core::device::{
    Device, DeviceDiagnostics, DeviceOwnership, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{ContractError, UnsupportedReason};
use fandhe_silicon_core::execution::CommandQueue;
use fandhe_silicon_core::feature_key::FEATURE_QUERY_KEYS;
use fandhe_silicon_core::memory::MemoryOps;
use fandhe_silicon_core::stub_device::StubDevice;
use fandhe_silicon_exec::{
    Exec, OpId, OptIn, Outcome, RouteReport, SEMANTICS_NOT_PRESERVABLE, SubgroupSumU32Operands,
    UnavailableReason,
};
use std::cell::Cell;

const THREE: [OpId; 3] = [
    OpId::ExternalInteropSharedMemory,
    OpId::HardwareRayTracing,
    OpId::UnifiedMemorySharing,
];

const fn opt(g: bool, c: bool) -> OptIn {
    OptIn {
        allow_gpu_emulated: g,
        allow_cpu: c,
    }
}

const DEFAULTS: [OptIn; 4] = [
    opt(false, false),
    opt(true, false),
    opt(false, true),
    opt(true, true),
];

/// 上書きの 5 通り（`None` と既定の 4 通り）。
fn overs() -> [Option<OptIn>; 5] {
    [
        None,
        Some(DEFAULTS[0]),
        Some(DEFAULTS[1]),
        Some(DEFAULTS[2]),
        Some(DEFAULTS[3]),
    ]
}

const fn level(level: CapabilityLevel, reason: Option<UnsupportedReason>) -> CapabilityQuery {
    CapabilityQuery {
        level,
        unsupported_reason: reason,
        evidence: None,
    }
}

const S0: CapabilityQuery = level(CapabilityLevel::S0, None);

/// 能力の答えの 5 通り。
fn answers() -> [CapabilityQuery; 5] {
    use CapabilityLevel::*;
    [
        level(Unsupported, Some(UnsupportedReason::NotSupported)),
        level(S0, None),
        level(S1, None),
        level(S2, None),
        level(S3, None),
    ]
}

fn stub() -> &'static StubDevice {
    Box::leak(Box::new(StubDevice::new(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::Shared,
    })))
}

/// `Device`・`Capabilities` のどの関数が呼ばれても数を 1 増やし、中の `StubDevice` へ渡す device。
struct CountingDevice {
    inner: &'static StubDevice,
    answer: CapabilityQuery,
    calls: Cell<u64>,
}

impl CountingDevice {
    fn new(inner: &'static StubDevice, answer: CapabilityQuery) -> Self {
        Self {
            inner,
            answer,
            calls: Cell::new(0),
        }
    }

    fn bump(&self) {
        self.calls.set(self.calls.get() + 1);
    }

    fn calls(&self) -> u64 {
        self.calls.get()
    }
}

impl Capabilities for CountingDevice {
    fn query(&self, _feature: FeatureId) -> CapabilityLevel {
        self.bump();
        self.answer.level
    }

    fn limits(&self) -> &LimitsTable {
        self.bump();
        self.inner.limits()
    }

    fn query_ex(&self, _feature: FeatureId) -> CapabilityQuery {
        self.bump();
        self.answer
    }

    fn query_sync_combination(&self, combination: SyncCombination) -> CapabilityQuery {
        self.bump();
        self.inner.query_sync_combination(combination)
    }
}

impl Device for CountingDevice {
    fn errors(&self) -> &fandhe_silicon_core::error_scope::ErrorRouter {
        self.bump();
        self.inner.errors()
    }

    fn internal_counters(&self) -> fandhe_silicon_core::allocator_report::InternalCounters {
        self.bump();
        self.inner.internal_counters()
    }

    fn allocator_report(&self) -> fandhe_silicon_core::allocator_report::AllocatorReport {
        self.bump();
        self.inner.allocator_report()
    }

    fn backend(&self) -> BackendKind {
        self.bump();
        self.inner.backend()
    }

    fn ownership(&self) -> &DeviceOwnership {
        self.bump();
        self.inner.ownership()
    }

    fn generation(&self) -> u64 {
        self.bump();
        self.inner.generation()
    }

    fn accepted_pipeline_inputs(
        &self,
    ) -> fandhe_silicon_core::pipeline_input_kind::PipelineInputKinds {
        self.bump();
        self.inner.accepted_pipeline_inputs()
    }

    fn memory(&self) -> &dyn MemoryOps {
        self.bump();
        self.inner.memory()
    }

    fn queue(&self) -> &dyn CommandQueue {
        self.bump();
        self.inner.queue()
    }

    fn diagnostics(&self) -> DeviceDiagnostics {
        self.bump();
        self.inner.diagnostics()
    }

    fn compute(&self) -> Option<&dyn fandhe_silicon_core::execution::ComputeOps> {
        self.bump();
        self.inner.compute()
    }

    fn textures(&self) -> Option<&dyn fandhe_silicon_core::texture::TextureOps> {
        self.bump();
        self.inner.textures()
    }

    fn bindings(&self) -> Option<&dyn fandhe_silicon_core::binding::BindingOps> {
        self.bump();
        self.inner.bindings()
    }

    fn query_sets(&self) -> Option<&dyn fandhe_silicon_core::query_set::QuerySetOps> {
        self.bump();
        self.inner.query_sets()
    }

    fn pipeline_caches(
        &self,
    ) -> Option<&dyn fandhe_silicon_core::pipeline_cache::PipelineCacheOps> {
        self.bump();
        self.inner.pipeline_caches()
    }

    fn fault_hooks(&self) -> Option<&dyn fandhe_silicon_core::fault::FaultHooks> {
        self.bump();
        self.inner.fault_hooks()
    }

    #[cfg(feature = "native-blocking-wait")]
    fn native_kernels(&self) -> Option<&dyn fandhe_silicon_core::native_kernel::NativeKernelOps> {
        self.bump();
        self.inner.native_kernels()
    }
}

fn call(exec: &Exec<'_>, op: OpId, over: Option<OptIn>) -> Result<Outcome, ContractError> {
    match op {
        OpId::ExternalInteropSharedMemory => exec.external_interop_shared_memory(over),
        OpId::HardwareRayTracing => exec.hardware_ray_tracing(over),
        OpId::UnifiedMemorySharing => exec.unified_memory_sharing(over),
        _ => unreachable!(),
    }
}

/// `RouteReport` は `non_exhaustive` なので、6 欄を 1 つずつ期待の値と照らす。
fn assert_report(report: &RouteReport, op: OpId) {
    assert_eq!(report.op, op);
    assert_eq!(report.route, None);
    assert_eq!(
        report.native_reason,
        Some(UnavailableReason::SemanticsNotPreservable)
    );
    assert_eq!(
        report.fallback_reason,
        Some(UnavailableReason::SemanticsNotPreservable)
    );
    assert_eq!(report.observed_level, None);
    assert_eq!(report.f32_denormal, None);
}

fn entry_report(r: Result<Outcome, ContractError>) -> RouteReport {
    match r {
        Ok(Outcome::Unavailable { report }) => report,
        _ => panic!("expected Ok(Outcome::Unavailable)"),
    }
}

#[test]
fn entries_return_fixed_report() {
    for answer in answers() {
        let dev = CountingDevice::new(stub(), answer);
        for default in DEFAULTS {
            let exec = Exec::new(&dev, default);
            for op in THREE {
                for over in overs() {
                    assert_report(&entry_report(call(&exec, op, over)), op);
                }
            }
        }
    }
}

#[test]
fn query_route_equals_entry_report() {
    for answer in answers() {
        let dev = CountingDevice::new(stub(), answer);
        for default in DEFAULTS {
            let exec = Exec::new(&dev, default);
            for op in THREE {
                for over in overs() {
                    let entry = entry_report(call(&exec, op, over));
                    let route = exec.query_route(op, over).expect("query_route is Ok");
                    assert_report(&route, op);
                    assert_eq!(route, entry);
                }
            }
        }
    }
}

#[test]
fn entries_do_not_call_device() {
    for answer in answers() {
        let dev = CountingDevice::new(stub(), answer);
        let before = dev.calls();
        for default in DEFAULTS {
            let exec = Exec::new(&dev, default);
            for op in THREE {
                for over in overs() {
                    let _ = call(&exec, op, over);
                    let _ = exec.query_route(op, over);
                }
            }
        }
        assert_eq!(dev.calls() - before, 0);
    }

    // 対照: 同じ device の別の操作では数が増える。
    let dev = CountingDevice::new(stub(), answers()[3]);
    let exec = Exec::new(&dev, opt(false, true));
    let x = [1u32; 2];
    let mut out = [0u32; 1];
    let before = dev.calls();
    let _ = exec.subgroup_sum_u32(
        None,
        2,
        SubgroupSumU32Operands::Host {
            x: &x,
            out: &mut out,
        },
    );
    assert!(dev.calls() > before);
}

#[test]
fn constant_matches_entry_reports() {
    assert_eq!(SEMANTICS_NOT_PRESERVABLE, &THREE);
    let dev = CountingDevice::new(stub(), S0);
    let exec = Exec::deny_by_default(&dev);
    let ops: Vec<OpId> = THREE
        .iter()
        .map(|&op| entry_report(call(&exec, op, None)).op)
        .collect();
    assert_eq!(ops, SEMANTICS_NOT_PRESERVABLE);
}

/// 下-1 の `StubDevice` を直に呼んで読む値の組。
#[derive(Debug, PartialEq)]
struct LowerLayer {
    keys: Vec<CapabilityQuery>,
    max_buffer_bytes: u64,
    queue_max_buffer_bytes: u64,
    has_compute: bool,
    submit_ok: bool,
    poll: Option<fandhe_silicon_core::error::CompletionState>,
}

fn lower_layer(inner: &StubDevice) -> LowerLayer {
    let queue = inner.queue();
    let token = queue.submit(queue.create_encoder(), &[]);
    LowerLayer {
        keys: FEATURE_QUERY_KEYS
            .iter()
            .map(|&key| inner.query_ex(key))
            .collect(),
        max_buffer_bytes: inner.limits().max_buffer_bytes,
        queue_max_buffer_bytes: queue.max_buffer_bytes(),
        has_compute: inner.compute().is_some(),
        submit_ok: token.is_ok(),
        poll: token.ok().map(|t| queue.poll(t)),
    }
}

#[test]
fn lower_layer_results_are_unchanged() {
    let inner = stub();
    let before = lower_layer(inner);
    assert!(before.submit_ok);
    assert_eq!(
        before.poll,
        Some(fandhe_silicon_core::error::CompletionState::Complete)
    );
    for answer in answers() {
        let dev = CountingDevice::new(inner, answer);
        for default in DEFAULTS {
            let exec = Exec::new(&dev, default);
            for op in THREE {
                for over in overs() {
                    let _ = call(&exec, op, over);
                    let _ = exec.query_route(op, over);
                }
            }
        }
    }
    assert_eq!(lower_layer(inner), before);
}

#[cfg(feature = "fault-injection")]
mod fault_injection {
    use super::*;
    use fandhe_silicon_exec::{DenormalInjection, Route};

    const FOUR: [OpId; 4] = [
        OpId::F16Fma,
        OpId::SubgroupSumU32,
        OpId::SubgroupSumF32,
        OpId::AtomicAdd,
    ];

    /// 3 つの操作を非対応に強制し、`op`・`route` の組へ `judgment` を 1 つだけ差し込む。
    /// 同じ組への差し込みは後勝ちなので、判定ごとに別の `Exec` を作る。
    fn forced_and_injected<'d>(
        dev: &'d CountingDevice,
        default: OptIn,
        injected: (OpId, Route, DenormalInjection),
    ) -> Exec<'d> {
        let mut exec = Exec::new(dev, default);
        for op in THREE {
            exec = exec.force_unsupported(op);
        }
        let (op, route, judgment) = injected;
        exec.inject_denormal(op, route, judgment)
    }

    #[test]
    fn test_ports_do_not_change_reports() {
        for answer in answers() {
            let dev = CountingDevice::new(stub(), answer);
            for default in DEFAULTS {
                let plain = Exec::new(&dev, default);
                let before = dev.calls();
                for injected_op in THREE {
                    for route_kind in [Route::Native, Route::GpuEmulated, Route::Cpu] {
                        for judgment in [
                            DenormalInjection::Preserve,
                            DenormalInjection::FlushToZero,
                            DenormalInjection::Unknown,
                        ] {
                            let touched = forced_and_injected(
                                &dev,
                                default,
                                (injected_op, route_kind, judgment),
                            );
                            for op in THREE {
                                for over in overs() {
                                    let entry = entry_report(call(&touched, op, over));
                                    assert_report(&entry, op);
                                    assert_eq!(entry, entry_report(call(&plain, op, over)));
                                    let route =
                                        touched.query_route(op, over).expect("query_route is Ok");
                                    assert_report(&route, op);
                                    assert_eq!(route, entry);
                                }
                            }
                            assert_eq!(dev.calls() - before, 0);
                        }
                    }
                }

                // 4 つの操作の `query_route` は device に触れるので、数の外で比べる。
                let touched = forced_and_injected(
                    &dev,
                    default,
                    (OpId::F16Fma, Route::Native, DenormalInjection::Unknown),
                );
                for op in FOUR {
                    for over in overs() {
                        let a = format!("{:?}", touched.query_route(op, over));
                        let b = format!("{:?}", plain.query_route(op, over));
                        assert_eq!(a, b);
                    }
                }
            }
        }
    }
}

#[cfg(feature = "native-blocking-wait")]
mod native_blocking_wait {
    use super::*;
    use fandhe_silicon_core::memory::BufferUsage;
    use fandhe_silicon_core::native_kernel::NativeKernelRoute;
    use fandhe_silicon_core::route_evidence::{
        CallEvidence, MARKER_CLEAR, RunCounts, SENTINEL_BYTE, check_call, fill_sentinel,
    };
    use fandhe_silicon_exec::SubgroupSumF32Operands;

    const OUT_LEN: usize = 16;

    fn counts(inner: &StubDevice) -> RunCounts {
        let requests = inner.native_kernel_requests();
        let of = |route| requests.iter().filter(|r| r.route == route).count() as u64;
        RunCounts {
            native: of(NativeKernelRoute::Native),
            gpu_emulated: of(NativeKernelRoute::GpuEmulated),
            cpu: 0,
            probe: 0,
        }
    }

    /// 印（4 バイト）と出力（`OUT_LEN` バイト）の buffer を作る。
    fn buffers(
        inner: &StubDevice,
    ) -> (
        fandhe_silicon_core::memory::BufferHandle,
        fandhe_silicon_core::memory::BufferHandle,
    ) {
        let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
        let mem = inner.memory();
        let marker = mem.allocate(4, usage).unwrap();
        mem.upload(&marker, 0, &MARKER_CLEAR.to_ne_bytes()).unwrap();
        let out = mem.allocate(OUT_LEN as u64, usage).unwrap();
        let mut sentinel = [0u8; OUT_LEN];
        fill_sentinel(&mut sentinel);
        mem.upload(&out, 0, &sentinel).unwrap();
        (marker, out)
    }

    fn check(
        inner: &StubDevice,
        marker: &fandhe_silicon_core::memory::BufferHandle,
        out: &fandhe_silicon_core::memory::BufferHandle,
        before: RunCounts,
    ) -> fandhe_silicon_core::route_evidence::CallCheck {
        let mem = inner.memory();
        let m = mem.download_blocking(marker, 0, 4).unwrap();
        let o = mem.download_blocking(out, 0, OUT_LEN as u64).unwrap();
        let evidence = CallEvidence {
            marker: u32::from_ne_bytes(m.try_into().unwrap()),
            before,
            after: counts(inner),
            output: &o,
            artifact: None,
        };
        check_call(None, &evidence, None).unwrap()
    }

    #[test]
    fn entries_write_nothing_and_run_nothing() {
        for answer in answers() {
            assert_nothing_written(answer, false);
        }
        control_run_is_counted();
    }

    /// 試験用の口で 3 つの操作を非対応に強制しても、印と出力の番兵は変わらない。
    #[cfg(feature = "fault-injection")]
    #[test]
    fn forced_entries_write_nothing_and_run_nothing() {
        for answer in answers() {
            assert_nothing_written(answer, true);
        }
    }

    /// 3 つの入口と `query_route` を呼び、印・数・出力の番兵が変わらないことを読み戻して確かめる。
    /// `forced` が真のときは `force_unsupported` を 3 つの操作にかけた `Exec` で呼ぶ
    /// （`fault-injection` のときだけ。偽のときは強制なし）。
    fn assert_nothing_written(answer: CapabilityQuery, forced: bool) {
        {
            let inner = stub();
            let dev = CountingDevice::new(inner, answer);
            let (marker, out) = buffers(inner);
            let before = counts(inner);
            for default in DEFAULTS {
                #[allow(unused_mut)]
                let mut exec = Exec::new(&dev, default);
                #[cfg(feature = "fault-injection")]
                if forced {
                    for op in THREE {
                        exec = exec.force_unsupported(op);
                    }
                }
                #[cfg(not(feature = "fault-injection"))]
                assert!(!forced);
                for op in THREE {
                    for over in overs() {
                        let r = call(&exec, op, over);
                        assert!(!matches!(r, Ok(Outcome::Ran { .. })));
                        let _ = exec.query_route(op, over);
                    }
                }
            }
            let c = check(inner, &marker, &out, before);
            assert!(c.marker());
            assert!(c.counts());
            assert!(c.output());
            assert!(inner.native_kernel_requests().is_empty());
            let o = inner
                .memory()
                .download_blocking(&out, 0, OUT_LEN as u64)
                .unwrap();
            assert!(o.iter().all(|&b| b == SENTINEL_BYTE));
        }
    }

    fn control_run_is_counted() {
        // 対照: 代わりの実行を要求する経路では数が増える。
        let inner = stub();
        let dev = CountingDevice::new(inner, answers()[0]);
        let (marker, out) = buffers(inner);
        let before = counts(inner);
        let exec = Exec::new(&dev, opt(true, false));
        let _ = exec.query_route(OpId::SubgroupSumF32, None);
        assert!(counts(inner).gpu_emulated > before.gpu_emulated);
        assert!(!check(inner, &marker, &out, before).counts());
    }

    fn reports(exec: &Exec<'_>) -> Vec<(RouteReport, RouteReport)> {
        let mut v = Vec::new();
        for op in THREE {
            for over in overs() {
                v.push((
                    entry_report(call(exec, op, over)),
                    exec.query_route(op, over).expect("query_route is Ok"),
                ));
            }
        }
        v
    }

    #[test]
    fn entries_are_unchanged_after_lost() {
        let inner = stub();
        let dev = CountingDevice::new(inner, S0);
        let exec = Exec::new(&dev, opt(true, false));
        let before = reports(&exec);
        inner.simulate_native_kernels_lost();

        // 対照: ロストの後、計算の入口は `DeviceLost`。判定を保持するので新しい `Exec` で呼ぶ。
        let control = Exec::new(&dev, opt(true, false));
        let x = [1.0f32; 2];
        let mut out = [0.0f32; 1];
        let r = control.subgroup_sum_f32(
            None,
            2,
            SubgroupSumF32Operands::Host {
                x: &x,
                out: &mut out,
            },
        );
        assert!(matches!(r, Err(ContractError::DeviceLost { .. })));

        let calls = dev.calls();
        let after = reports(&exec);
        assert_eq!(dev.calls() - calls, 0);
        assert_eq!(after, before);
        for (entry, route) in &after {
            assert_eq!(entry, route);
        }
    }
}
