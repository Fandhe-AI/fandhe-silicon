//! 口の群ごとに、提供しない背後実装の問合せと口の拒否を、公開のパスだけで確かめる
//! （TASK-2741 のポインタ）。
//!
//! 模擬の device は、背後実装の種類と静的な能力の表を持ち、`query_ex` を
//! `query_from_table` と `query_entry_group` で作る。模擬の口は `admit_entry` を通った後だけ、
//! 下位の呼び出しを数えて出力を書く。

use std::cell::Cell;

use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, CapabilityQuery, FeatureId, LimitsTable,
};
use fandhe_silicon_core::capability_rule::check_query_ex;
use fandhe_silicon_core::capability_table::{FeatureRow, UNLISTED_FEATURE_QUERY, query_from_table};
use fandhe_silicon_core::entry_gate::{OperationEntry, ProbeOutcome, admit_entry};
use fandhe_silicon_core::entry_group::{ENTRY_GROUPS, EntryGroup, query_entry_group};
use fandhe_silicon_core::error::{ContractError, UnsupportedReason};
use fandhe_silicon_core::fault::decorator::{FaultInjecting, FaultScript};

const BACKENDS: [BackendKind; 5] = [
    BackendKind::Metal,
    BackendKind::Vulkan,
    BackendKind::Cuda,
    BackendKind::Dx12Compute,
    BackendKind::Gl,
];

/// 模擬の口 1 つ分の行。`source` の欄には口の名前（`ContractError` の `op`）を置く。
const fn port(op: &'static str, key: &'static str, group: EntryGroup) -> FeatureRow<EntryGroup> {
    FeatureRow {
        feature: FeatureId(key),
        rule: group,
        source: op,
    }
}

/// 模擬の口の表。
static PORTS: [FeatureRow<EntryGroup>; 17] = [
    port("mps_kernel", "feature:test-mps-kernel", EntryGroup::Mps),
    port("mps_graph", "feature:test-mps-graph", EntryGroup::MpsGraph),
    port(
        "ml_resource",
        "feature:test-ml-resource",
        EntryGroup::MetalMl,
    ),
    port("ml_encode", "feature:test-ml-encode", EntryGroup::MetalMl),
    port(
        "vk_arm_resource",
        "feature:test-vk-arm-resource",
        EntryGroup::VulkanArm,
    ),
    port(
        "vk_arm_control",
        "feature:test-vk-arm-control",
        EntryGroup::VulkanArm,
    ),
    port(
        "vk_arm_graph",
        "feature:test-vk-arm-graph",
        EntryGroup::VulkanArm,
    ),
    port("directml", "feature:test-directml", EntryGroup::DirectMl),
    port(
        "mlir_program",
        "feature:test-mlir-program",
        EntryGroup::DirectMl,
    ),
    port("cublas", "feature:test-cublas", EntryGroup::CuBlas),
    port("cublas_xt", "feature:test-cublas-xt", EntryGroup::CuBlas),
    port("cublas_lt", "feature:test-cublas-lt", EntryGroup::CuBlas),
    port("cudnn", "feature:test-cudnn", EntryGroup::CuDnn),
    port("cusparse", "feature:test-cusparse", EntryGroup::CuSparse),
    port("cufft", "feature:test-cufft", EntryGroup::CuFft),
    port("curand", "feature:test-curand", EntryGroup::CuRand),
    port("cusolver", "feature:test-cusolver", EntryGroup::CuSolver),
];

static NO_ROWS: [FeatureRow<EntryGroup>; 0] = [];

static LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: 0,
    max_dispatch_dims: [0, 0, 0],
    max_texture_size: 0,
};

/// 模擬の device。`probe` は、群を提供する種類のときだけ使う確かめの結果。
struct MockDevice {
    backend: BackendKind,
    table: &'static [FeatureRow<EntryGroup>],
    probe: ProbeOutcome,
}

impl MockDevice {
    fn new(backend: BackendKind, probe: ProbeOutcome) -> Self {
        Self {
            backend,
            table: &PORTS,
            probe,
        }
    }
}

impl Capabilities for MockDevice {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.query_ex(feature).level
    }

    fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
        query_from_table(self.table, feature, |group| {
            query_entry_group(*group, self.backend, || self.probe.to_query())
        })
    }

    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }
}

/// 操作の前から出力に入っているバイト列。
const BEFORE: [u8; 4] = [0xA5, 0x5A, 0xC3, 0x3C];
/// 通った操作が出力に書くバイト列。
const WRITTEN: [u8; 4] = [1, 2, 3, 4];

/// 模擬の口。`admit_entry` を通った後だけ、下位の呼び出しを数えて出力を書く。
struct MockOp<'a> {
    caps: &'a dyn Capabilities,
    backend: BackendKind,
    lost: Option<u64>,
    argument_error: Option<ContractError>,
    output: [u8; 4],
    lower_calls: u32,
    argument_checks: Cell<u32>,
}

impl<'a> MockOp<'a> {
    fn new(caps: &'a dyn Capabilities, backend: BackendKind) -> Self {
        Self {
            caps,
            backend,
            lost: None,
            argument_error: None,
            output: BEFORE,
            lower_calls: 0,
            argument_checks: Cell::new(0),
        }
    }

    fn run(&mut self, port: &FeatureRow<EntryGroup>) -> Result<(), ContractError> {
        let entry = entry_of(port);
        admit_entry(self.lost, self.caps, self.backend, &entry, || {
            self.argument_checks.set(self.argument_checks.get() + 1);
            self.argument_error.clone().map_or(Ok(Vec::new()), Err)
        })?;
        self.lower_calls += 1;
        self.output = WRITTEN;
        Ok(())
    }

    /// 拒まれた操作が、出力も下位の呼び出しも変えていないことを見る。
    #[track_caller]
    fn assert_untouched(&self, argument_checks: u32) {
        assert_eq!(self.output, BEFORE);
        assert_eq!(self.lower_calls, 0);
        assert_eq!(self.argument_checks.get(), argument_checks);
    }

    /// 通った操作が、下位を 1 回呼んで出力を書いたことを見る。
    #[track_caller]
    fn assert_executed(&self) {
        assert_eq!(self.output, WRITTEN);
        assert_eq!(self.lower_calls, 1);
        assert_eq!(self.argument_checks.get(), 1);
    }
}

/// 口の入口。必要な段階は背後実装に依らず `S2`。
fn entry_of(port: &FeatureRow<EntryGroup>) -> OperationEntry {
    OperationEntry {
        op: port.source,
        feature: port.feature,
        required: CapabilityLevel::S2,
    }
}

/// 群の値。群の入口の口が返したときだけ、群の中の口を呼べる。
struct OpenGroup<'a, 'b> {
    op: &'b mut MockOp<'a>,
}

impl<'a, 'b> OpenGroup<'a, 'b> {
    fn open(op: &'b mut MockOp<'a>, port: &FeatureRow<EntryGroup>) -> Result<Self, ContractError> {
        admit_entry(
            None,
            op.caps,
            op.backend,
            &entry_of(port),
            || Ok(Vec::new()),
        )?;
        Ok(Self { op })
    }

    fn run(&mut self, port: &FeatureRow<EntryGroup>) -> Result<(), ContractError> {
        self.op.run(port)
    }
}

/// 口を提供しない背後実装の種類。
fn other_backends(port: &FeatureRow<EntryGroup>) -> impl Iterator<Item = BackendKind> {
    let provider = port.rule.provider();
    BACKENDS.into_iter().filter(move |b| *b != provider)
}

fn unsupported(port: &FeatureRow<EntryGroup>, backend: BackendKind) -> ContractError {
    ContractError::Unsupported {
        op: port.source,
        backend,
    }
}

#[test]
fn port_table_covers_every_group() {
    for group in ENTRY_GROUPS {
        assert!(PORTS.iter().any(|p| p.rule == *group), "{group:?}");
    }
}

#[test]
fn other_backends_reject_every_port() {
    let mut rejected = 0;
    for port in &PORTS {
        for backend in other_backends(port) {
            let device = MockDevice::new(backend, ProbeOutcome::Available);
            let query = check_query_ex(&device, port.feature);
            assert_eq!(query, Ok(ProbeOutcome::NoApi.to_query()));
            assert_eq!(device.query(port.feature), CapabilityLevel::Unsupported);
            let mut mock = MockOp::new(&device, backend);
            for _ in 0..2 {
                assert_eq!(mock.run(port), Err(unsupported(port, backend)));
                mock.assert_untouched(0);
            }
            rejected += 1;
        }
    }
    assert_eq!(rejected, PORTS.len() * (BACKENDS.len() - 1));
}

#[test]
fn group_entry_port_returns_an_error_and_hides_the_inner_port() {
    for port in &PORTS {
        for backend in other_backends(port) {
            let device = MockDevice::new(backend, ProbeOutcome::Available);
            let mut mock = MockOp::new(&device, backend);
            let result = OpenGroup::open(&mut mock, port).and_then(|mut g| g.run(port));
            assert_eq!(result, Err(unsupported(port, backend)));
            mock.assert_untouched(0);
        }
        // 対照: 提供する種類では、群の値を通して中の口へ届く。
        let backend = port.rule.provider();
        let device = MockDevice::new(backend, ProbeOutcome::Available);
        let mut mock = MockOp::new(&device, backend);
        let result = OpenGroup::open(&mut mock, port).and_then(|mut g| g.run(port));
        assert_eq!(result, Ok(()));
        mock.assert_executed();
    }
}

#[test]
fn missing_row_changes_the_reason_but_not_the_port_error() {
    for port in &PORTS {
        for backend in other_backends(port) {
            let with_row = MockDevice::new(backend, ProbeOutcome::Available);
            let mut without_row = MockDevice::new(backend, ProbeOutcome::Available);
            without_row.table = &NO_ROWS;
            assert_eq!(
                with_row.query_ex(port.feature).unsupported_reason,
                Some(UnsupportedReason::NoApi)
            );
            assert_eq!(without_row.query_ex(port.feature), UNLISTED_FEATURE_QUERY);
            assert_eq!(
                without_row.query_ex(port.feature).unsupported_reason,
                Some(UnsupportedReason::UnknownFeature)
            );
            for device in [with_row, without_row] {
                let mut mock = MockOp::new(&device, backend);
                assert_eq!(mock.run(port), Err(unsupported(port, backend)));
                mock.assert_untouched(0);
            }
        }
    }
}

#[test]
fn provider_backend_runs_or_reports_its_own_reason() {
    for port in &PORTS {
        let backend = port.rule.provider();

        let device = MockDevice::new(backend, ProbeOutcome::Available);
        let mut mock = MockOp::new(&device, backend);
        assert_eq!(mock.run(port), Ok(()));
        mock.assert_executed();

        let device = MockDevice::new(backend, ProbeOutcome::NotSupported);
        assert_eq!(
            check_query_ex(&device, port.feature),
            Ok(ProbeOutcome::NotSupported.to_query())
        );
        let mut mock = MockOp::new(&device, backend);
        assert_eq!(mock.run(port), Err(unsupported(port, backend)));
        mock.assert_untouched(0);
    }
}

#[test]
fn query_failure_is_s0_on_every_backend() {
    let mut checked = 0;
    for port in &PORTS {
        for backend in BACKENDS {
            let failing = FaultInjecting::new(
                MockDevice::new(backend, ProbeOutcome::Available),
                FaultScript::CapabilityQueryFails,
            );
            assert_eq!(
                check_query_ex(&failing, port.feature),
                Ok(ProbeOutcome::Failed.to_query())
            );
            assert_eq!(failing.query(port.feature), CapabilityLevel::S0);
            let mut mock = MockOp::new(&failing, backend);
            let error = mock.run(port);
            assert_eq!(
                error,
                Err(ContractError::CapabilityInsufficient {
                    feature: port.feature,
                    required: CapabilityLevel::S2,
                    actual: CapabilityLevel::S0,
                })
            );
            assert_ne!(error, Err(unsupported(port, backend)));
            mock.assert_untouched(1);
            checked += 1;
        }
    }
    assert_eq!(checked, PORTS.len() * BACKENDS.len());
}

#[test]
fn lost_comes_before_the_entry_and_the_entry_before_arguments() {
    let bad = || Some(ContractError::InvalidArgument("bad".to_string()));
    for port in &PORTS {
        for backend in other_backends(port) {
            let device = MockDevice::new(backend, ProbeOutcome::Available);
            let mut mock = MockOp::new(&device, backend);
            mock.argument_error = bad();
            mock.lost = Some(3);
            assert_eq!(
                mock.run(port),
                Err(ContractError::DeviceLost { generation: 3 })
            );
            mock.assert_untouched(0);
            mock.lost = None;
            assert_eq!(mock.run(port), Err(unsupported(port, backend)));
            mock.assert_untouched(0);
        }
        // 対照: 提供する種類では、同じ引数の誤りが照らされる。
        let backend = port.rule.provider();
        let device = MockDevice::new(backend, ProbeOutcome::Available);
        let mut mock = MockOp::new(&device, backend);
        mock.argument_error = bad();
        assert_eq!(mock.run(port).err(), bad());
        mock.assert_untouched(1);
    }
}
