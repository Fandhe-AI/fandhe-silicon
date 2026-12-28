//! 模擬が受けた GL・EGL・WGL の呼び出しを照らす道具。試験のビルドにだけ在る。
//!
//! 呼び出しの列は、名前・引数・失敗したかの 3 つを 1 行にした表と、行の数と順番も含めて照らす。
//! 照らした結果は、feature `test-support` のビルドで共通の試験の枠の `Verdict` に変えられる。
//! 契約の側が拒む操作は、`rejected_before_gl` で、拒否の間に呼び出しが 1 回も無いことを照らす。

#![forbid(unsafe_code)]

use std::fmt;

use fandhe_silicon_core::error::ContractError;

use super::simulation::{Call, Logged, Simulation};

/// 期待の表の 1 行。呼び出し 1 回に当たる。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Row<'a> {
    call: Call,
    args: &'a str,
    failed: bool,
}

impl<'a> Row<'a> {
    /// 失敗を差し込んでいない呼び出しの行。
    pub(super) const fn passes(call: Call, args: &'a str) -> Self {
        Self {
            call,
            args,
            failed: false,
        }
    }

    /// 差し込んだ失敗が当たった呼び出しの行。
    pub(super) const fn fails(call: Call, args: &'a str) -> Self {
        Self {
            call,
            args,
            failed: true,
        }
    }
}

impl<'a> From<&'a Logged> for Row<'a> {
    fn from(logged: &'a Logged) -> Self {
        Self {
            call: logged.call,
            args: &logged.args,
            failed: logged.failed,
        }
    }
}

/// `関数の名前(引数)` と書き、失敗の行には ` (failed)` を足す。
impl fmt::Display for Row<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let suffix = if self.failed { " (failed)" } else { "" };
        write!(f, "{}({}){suffix}", self.call.function(), self.args)
    }
}

/// 呼び出しの列を表と照らした結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct CallComparison {
    /// 最初に食い違った行の説明。一致したときは `None`。
    mismatch: Option<String>,
}

impl CallComparison {
    /// 行の数・順番・中身が全部同じか。
    pub(super) fn is_match(&self) -> bool {
        self.mismatch.is_none()
    }
}

#[cfg(feature = "test-support")]
impl From<&CallComparison> for fandhe_silicon_core::test_frame::Verdict {
    fn from(comparison: &CallComparison) -> Self {
        Self::from_match(comparison.is_match())
    }
}

/// 受けた呼び出しの列を、期待の表と照らす。
pub(super) fn compare_calls(actual: &[Logged], expected: &[Row<'_>]) -> CallComparison {
    let show = |row: Option<Row<'_>>| row.map_or("nothing".to_string(), |row| row.to_string());
    let mismatch = (0..actual.len().max(expected.len())).find_map(|index| {
        let got = actual.get(index).map(Row::from);
        let want = expected.get(index).copied();
        (got != want).then(|| {
            let (want, got) = (show(want), show(got));
            format!("call {index}: expected {want}, got {got}")
        })
    });
    CallComparison { mismatch }
}

/// 受けた呼び出しの列が期待の表と違えば、最初に食い違った行を示して panic する。
#[track_caller]
pub(super) fn assert_calls(actual: &[Logged], expected: &[Row<'_>]) {
    if let Some(mismatch) = compare_calls(actual, expected).mismatch {
        panic!("{mismatch}");
    }
}

/// `op` が失敗を返し、その間に `simulation` が呼び出しを 1 回も受けないことを照らし、失敗の値を返す。
///
/// 次のどれかなら panic する。
///
/// - `op` の前に `simulation` が呼び出しを 1 回も受けていない（`op` の先につながっていない模擬と見分けられない）
/// - `op` が成功した
/// - `op` の間に呼び出しがあった
#[track_caller]
pub(super) fn rejected_before_gl<T>(
    simulation: &Simulation,
    op: impl FnOnce() -> Result<T, ContractError>,
) -> ContractError {
    assert!(
        !simulation.log().is_empty(),
        "the simulation has recorded no call before the operation"
    );
    let (result, calls) = simulation.during(op);
    let Err(error) = result else {
        panic!("the operation succeeded");
    };
    assert_calls(&calls, &[]);
    error
}

#[cfg(test)]
mod tests {
    use super::super::gl::{Current, IntegerName, StringName};
    use super::super::simulation::{EglCall, GlCall, NoContext, Simulation, When};
    use super::super::values::SAMPLE;
    use super::*;

    const STRING: Call = Call::Gl(GlCall::GetString);
    const INTEGER: Call = Call::Gl(GlCall::GetIntegerv);

    const EXPECTED: [Row<'static>; 3] = [
        Row::passes(STRING, "Version"),
        Row::fails(INTEGER, "0x0D33"),
        Row::passes(STRING, "Vendor"),
    ];

    /// `EXPECTED` のとおりに `gl` の関数を呼び、受けた呼び出しを返す。
    fn recorded() -> Vec<Logged> {
        let simulation = Simulation::new().failing(INTEGER, When::Always, 0x0500);
        let gl = Current::simulated(&simulation, &SAMPLE.gl, Box::new(NoContext));
        let _ = gl.string(StringName::Version);
        let _ = gl.integer(IntegerName::MAX_TEXTURE_SIZE);
        let _ = gl.string(StringName::Vendor);
        simulation.log()
    }

    #[test]
    fn the_calls_of_the_gl_functions_match_the_table() {
        assert_calls(&recorded(), &EXPECTED);
        assert!(compare_calls(&recorded(), &EXPECTED).is_match());
        assert!(compare_calls(&[], &[]).is_match());
    }

    #[test]
    fn every_kind_of_difference_is_shown() {
        let [version, integer, vendor] = EXPECTED;
        let create = Row::passes(Call::Egl(EglCall::CreateContext), "Version");
        for (expected, message) in [
            // 名前・引数・失敗の有無。
            (
                vec![create, integer, vendor],
                "call 0: expected eglCreateContext(Version), got glGetString(Version)",
            ),
            (
                vec![version, integer, Row::passes(STRING, "Renderer")],
                "call 2: expected glGetString(Renderer), got glGetString(Vendor)",
            ),
            (
                vec![version, Row::passes(INTEGER, "0x0D33"), vendor],
                "call 1: expected glGetIntegerv(0x0D33), got glGetIntegerv(0x0D33) (failed)",
            ),
            // 順番と数。
            (
                vec![version, vendor, integer],
                "call 1: expected glGetString(Vendor), got glGetIntegerv(0x0D33) (failed)",
            ),
            (
                vec![version, integer],
                "call 2: expected nothing, got glGetString(Vendor)",
            ),
            (
                vec![version, integer, vendor, vendor],
                "call 3: expected glGetString(Vendor), got nothing",
            ),
        ] {
            let comparison = compare_calls(&recorded(), &expected);
            assert!(!comparison.is_match());
            assert_eq!(comparison.mismatch.as_deref(), Some(message));
        }
    }

    #[test]
    #[should_panic(expected = "call 0: expected nothing, got glGetString(Version)")]
    fn an_unexpected_call_panics() {
        assert_calls(&recorded(), &[]);
    }

    #[cfg(feature = "test-support")]
    #[test]
    fn the_result_becomes_a_verdict_of_the_test_frame() {
        use fandhe_silicon_core::test_frame::Verdict;

        for (expected, verdict) in [
            (&EXPECTED[..], Verdict::Match),
            (&EXPECTED[1..], Verdict::Mismatch),
        ] {
            assert_eq!(
                Verdict::from(&compare_calls(&recorded(), expected)),
                verdict
            );
        }
    }

    /// `reach` が真なら `gl` の関数を 1 回呼んでから、`result` を返す操作を照らす。
    fn check_rejection(
        simulation: &Simulation,
        reach: bool,
        result: Result<(), ContractError>,
    ) -> ContractError {
        let gl = Current::simulated(simulation, &SAMPLE.gl, Box::new(NoContext));
        rejected_before_gl(simulation, || {
            if reach {
                let _ = gl.string(StringName::Version);
            }
            result
        })
    }

    /// 呼び出しを 1 回受けた模擬。
    fn connected() -> Simulation {
        let simulation = Simulation::new();
        let gl = Current::simulated(&simulation, &SAMPLE.gl, Box::new(NoContext));
        let _ = gl.string(StringName::Version);
        drop(gl);
        simulation
    }

    #[test]
    fn a_rejection_without_calls_returns_its_error() {
        let error = check_rejection(&connected(), false, Err(ContractError::Timeout));
        assert_eq!(error, ContractError::Timeout);
    }

    #[test]
    #[should_panic(expected = "call 0: expected nothing, got glGetString(Version)")]
    fn a_rejection_after_a_call_panics() {
        check_rejection(&connected(), true, Err(ContractError::Timeout));
    }

    #[test]
    #[should_panic(expected = "the operation succeeded")]
    fn a_success_is_not_a_rejection() {
        check_rejection(&connected(), false, Ok(()));
    }

    #[test]
    #[should_panic(expected = "the simulation has recorded no call before the operation")]
    fn a_simulation_without_calls_shows_nothing() {
        check_rejection(&Simulation::new(), false, Err(ContractError::Timeout));
    }

    #[test]
    fn only_the_calls_of_the_operation_are_returned() {
        let simulation = Simulation::new();
        let gl = Current::simulated(&simulation, &SAMPLE.gl, Box::new(NoContext));
        let _ = gl.string(StringName::Version);
        let (vendor, calls) = simulation.during(|| gl.string(StringName::Vendor));
        assert_eq!(vendor.as_deref(), Some("Simulated"));
        assert_calls(&calls, &[Row::passes(STRING, "Vendor")]);
        assert_eq!(simulation.during(|| ()), ((), vec![]));
    }
}

/// 検証の層（`ValidationLayer`）が拒んだ操作が、中の device の `gl` の関数に届かないことの試験。
#[cfg(all(test, feature = "api-validation"))]
mod layer_tests {
    use std::rc::Rc;

    use fandhe_silicon_core::capability::{
        BackendKind, Capabilities, CapabilityLevel, FeatureId, LimitsTable,
    };
    use fandhe_silicon_core::device::{Device, DeviceDiagnostics, DeviceOwnership};
    use fandhe_silicon_core::error_scope::ErrorRouter;
    use fandhe_silicon_core::execution::{CommandEncoder, CommandQueue};
    use fandhe_silicon_core::memory::{
        BufferHandle, BufferUsage, MapMode, MappedRange, MappedRangeMut, MemoryOps,
    };
    use fandhe_silicon_core::validation_layer::ValidationLayer;

    use super::super::gl::{Current, StringName};
    use super::super::simulation::{GlCall, NoContext};
    use super::super::values::SAMPLE;
    use super::*;

    /// `allocate` と `upload` で `gl` の関数を 1 回ずつ呼ぶ試験用の device。ほかの操作は持たない。
    struct Probe {
        simulation: Rc<Simulation>,
        errors: ErrorRouter,
    }

    impl Probe {
        fn read(&self, name: StringName) {
            let _ =
                Current::simulated(&self.simulation, &SAMPLE.gl, Box::new(NoContext)).string(name);
        }
    }

    impl Capabilities for Probe {
        fn query(&self, _: FeatureId) -> CapabilityLevel {
            CapabilityLevel::Unsupported
        }
        fn limits(&self) -> &LimitsTable {
            unreachable!()
        }
    }

    impl Device for Probe {
        fn backend(&self) -> BackendKind {
            BackendKind::Gl
        }
        fn ownership(&self) -> &DeviceOwnership {
            &DeviceOwnership::ProductIndependent
        }
        fn generation(&self) -> u64 {
            1
        }
        fn memory(&self) -> &dyn MemoryOps {
            self
        }
        fn queue(&self) -> &dyn CommandQueue {
            unreachable!()
        }
        fn diagnostics(&self) -> DeviceDiagnostics {
            unreachable!()
        }
        fn errors(&self) -> &ErrorRouter {
            &self.errors
        }

        fn internal_counters(&self) -> fandhe_silicon_core::allocator_report::InternalCounters {
            unreachable!()
        }

        fn allocator_report(&self) -> fandhe_silicon_core::allocator_report::AllocatorReport {
            unreachable!()
        }
    }

    /// 対応付けを持たない試験用の型が返す `Unsupported`。
    fn map_unsupported(op: &'static str) -> ContractError {
        ContractError::Unsupported {
            op,
            backend: BackendKind::Metal,
        }
    }

    impl MemoryOps for Probe {
        fn allocate(&self, len: u64, usage: BufferUsage) -> Result<BufferHandle, ContractError> {
            self.read(StringName::Vendor);
            Ok(BufferHandle::__backend_new(1, 1, 1, len, usage))
        }

        fn allocate_transient(
            &self,
            byte_len: u64,
            usage: BufferUsage,
        ) -> Result<BufferHandle, ContractError> {
            self.allocate(byte_len, usage)
        }
        fn upload(&self, _: &BufferHandle, _: u64, _: &[u8]) -> Result<(), ContractError> {
            self.read(StringName::Version);
            Ok(())
        }
        #[cfg(feature = "native-blocking-wait")]
        fn download_blocking(
            &self,
            _: &BufferHandle,
            _: u64,
            _: u64,
        ) -> Result<Vec<u8>, ContractError> {
            unreachable!()
        }
        fn download_async(
            &self,
            _: &BufferHandle,
            _: u64,
            _: u64,
            _: Box<dyn FnOnce(Result<Vec<u8>, ContractError>) + Send>,
        ) {
            unreachable!()
        }
        fn free(&self, _: BufferHandle) {
            unreachable!()
        }
        fn destroy(&self, _: BufferHandle) {
            unreachable!()
        }
        fn copy_buffer_to_buffer(
            &self,
            _: &mut CommandEncoder,
            _: &BufferHandle,
            _: u64,
            _: &BufferHandle,
            _: u64,
            _: u64,
        ) -> Result<(), ContractError> {
            unreachable!()
        }
        fn clear_buffer(
            &self,
            _: &mut CommandEncoder,
            _: &BufferHandle,
            _: u64,
            _: u64,
        ) -> Result<(), ContractError> {
            unreachable!()
        }

        placement_ops_stub!();
        fn create_residency_set(
            &self,
        ) -> Result<fandhe_silicon_core::memory::ResidencySetHandle, ContractError> {
            unreachable!()
        }
        fn residency_set_add(
            &self,
            _: &fandhe_silicon_core::memory::ResidencySetHandle,
            _: &BufferHandle,
        ) -> Result<(), ContractError> {
            unreachable!()
        }
        fn residency_set_remove(
            &self,
            _: &fandhe_silicon_core::memory::ResidencySetHandle,
            _: &BufferHandle,
        ) -> Result<(), ContractError> {
            unreachable!()
        }
        fn residency_set_commit(
            &self,
            _: &fandhe_silicon_core::memory::ResidencySetHandle,
        ) -> Result<(), ContractError> {
            unreachable!()
        }
        fn release_residency_set(&self, _: fandhe_silicon_core::memory::ResidencySetHandle) {
            unreachable!()
        }
        fn set_residency_priority(
            &self,
            _: &BufferHandle,
            _: fandhe_silicon_core::memory::ResidencyPriority,
        ) -> Result<(), ContractError> {
            unreachable!()
        }
        fn set_residency_limit(&self, _: Option<u64>) -> Result<(), ContractError> {
            unreachable!()
        }

        memory_report_ops_stub!();

        fn map_async(
            &self,
            _: &BufferHandle,
            _: MapMode,
            _: u64,
            _: u64,
            callback: Box<dyn FnOnce(Result<(), ContractError>) + Send>,
        ) {
            callback(Err(map_unsupported("map_async")));
        }

        fn unmap(&self, _: &mut BufferHandle) -> Result<(), ContractError> {
            Err(map_unsupported("unmap"))
        }

        fn mapped_range<'a>(
            &'a self,
            _: &'a BufferHandle,
            _: u64,
            _: u64,
        ) -> Result<MappedRange<'a>, ContractError> {
            Err(map_unsupported("mapped_range"))
        }

        fn mapped_range_mut<'a>(
            &'a self,
            _: &'a mut BufferHandle,
            _: u64,
            _: u64,
        ) -> Result<MappedRangeMut<'a>, ContractError> {
            Err(map_unsupported("mapped_range_mut"))
        }
    }

    /// 模擬と、それにつながる device を包んだ検証の層を作る。
    fn layered() -> (Rc<Simulation>, ValidationLayer) {
        let simulation = Rc::new(Simulation::new());
        let probe = Probe {
            simulation: Rc::clone(&simulation),
            errors: ErrorRouter::new(),
        };
        (simulation, ValidationLayer::new(Box::new(probe)))
    }

    #[test]
    fn a_layer_rejection_does_not_reach_gl() {
        let (simulation, layer) = layered();
        let buffer = layer.allocate(4, BufferUsage::DOWNLOAD).unwrap();
        let error = rejected_before_gl(&simulation, || layer.upload(&buffer, 0, &[0; 4]));
        assert!(matches!(error, ContractError::ValidationFailed(_)));
    }

    #[test]
    fn an_accepted_operation_reaches_gl_through_the_layer() {
        let (simulation, layer) = layered();
        let buffer = layer.allocate(4, BufferUsage::UPLOAD).unwrap();
        let (result, calls) = simulation.during(|| layer.upload(&buffer, 0, &[0; 4]));
        assert_eq!(result, Ok(()));
        let get_string = Call::Gl(GlCall::GetString);
        assert_calls(&calls, &[Row::passes(get_string, "Version")]);
    }
}
