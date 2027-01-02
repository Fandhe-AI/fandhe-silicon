//! パイプラインの中身の差し替えを試すための、試験用の代役の device（TASK-1771 のポインタ）。
//!
//! `StubDevice` を包み、パイプラインの登録と、dispatch と投入の控えを足す。実物の device は使わない。
//! 成果物は「入力と配置から決まる値」を持ち、投入は [`Control::complete`] を呼ぶまで `Pending` のまま残る。
//! 完了させたときに、記録した番号の成果物の値を台帳から引いて控える。引けなければ `None` が残る。
//!
//! 控えと台帳は 1 つの錠の中に置く。台帳から取り出した成果物は、その錠を持ったまま破棄する。

use std::collections::BTreeMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError, Weak};

use fandhe_silicon_core::capability::{
    BackendKind, CUSTOM_PORT_AVAILABLE, Capabilities, CapabilityLevel, CapabilityQuery, FeatureId,
    LimitsTable,
};
use fandhe_silicon_core::capability_requirement::Requirement;
use fandhe_silicon_core::compile_diagnostic::{CompileDiagnostic, DiagnosticSeverity};
use fandhe_silicon_core::compute_extension::{ComputeExtensionValues, PipelineExtensionValues};
use fandhe_silicon_core::device::{
    __backend_next_device_id, Device, DeviceDiagnostics, DeviceOwnership, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{CompletionState, CompletionStateEx, ContractError};
use fandhe_silicon_core::error_scope::ErrorRouter;
use fandhe_silicon_core::execution::{
    __BackendSharedEncoderCloser, ArtifactNumber, Binding, BindingLayout, CommandEncoder,
    CommandQueue, ComputeOps, ConstantBinding, ImportedSemaphoreHandle, OperandSpec,
    PipelineArtifactLedger, PipelineHandle, PipelineInput, SubmitToken, ThreadgroupMemory,
    validate_declared_operands,
};
use fandhe_silicon_core::memory::{MemoryOps, ResidencySetHandle};
use fandhe_silicon_core::pipeline_replace_key::PIPELINE_REPLACE;
use fandhe_silicon_core::stub_device::StubDevice;

/// この語を含むソースは、作成でも差し替えでも拒む。
pub const BROKEN: &str = "@broken";

const BACKEND: BackendKind = BackendKind::Vulkan;

/// 1 件の破棄の控え。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dropped {
    /// 破棄した成果物の値。
    pub value: u64,
    /// 破棄のときに、台帳を守る錠が握られていたか。
    pub locked: bool,
}

/// 1 つの成果物。作ったときの配置も持つ。
struct Artifact {
    value: u64,
    layout: BindingLayout,
    /// 破棄のときに錠の状態を見るための、台帳への弱い参照。
    tables: Weak<Mutex<Tables>>,
    drops: Arc<Mutex<Vec<Dropped>>>,
}

impl Drop for Artifact {
    fn drop(&mut self) {
        let locked = self
            .tables
            .upgrade()
            .is_some_and(|tables| matches!(tables.try_lock(), Err(TryLockError::WouldBlock)));
        self.drops.lock().unwrap().push(Dropped {
            value: self.value,
            locked,
        });
    }
}

/// 1 つの投入。
struct Submission {
    records: Vec<ArtifactNumber>,
    state: CompletionStateEx,
    ran: Vec<Option<u64>>,
}

/// 台帳と、代役の控え。まとめて 1 つの錠の中に置く。
#[derive(Default)]
struct Tables {
    ledger: PipelineArtifactLedger<Artifact>,
    records: BTreeMap<u64, Vec<ArtifactNumber>>,
    submissions: BTreeMap<u64, Submission>,
    last_pipeline: u64,
    last_encoder: u64,
    last_sequence: u64,
    lost: bool,
    /// 次の生成の間に device を失わせる。
    lose_while_building: bool,
    /// 次の投入を、台帳の `submit` の後で失敗させる。
    fail_while_submitting: bool,
}

impl Tables {
    fn check_not_lost(&self, generation: u64) -> Result<(), ContractError> {
        if self.lost {
            Err(ContractError::DeviceLost { generation })
        } else {
            Ok(())
        }
    }

    /// 台帳が返した成果物を、錠を持ったまま破棄する。
    fn collect(&mut self) {
        drop(self.ledger.take_released());
    }
}

fn lock(tables: &Mutex<Tables>) -> MutexGuard<'_, Tables> {
    tables.lock().unwrap()
}

/// 投入せずに捨てた記録先を片付ける hook。投入した記録先には何もしない。
struct Closer(Arc<Mutex<Tables>>);

impl __BackendSharedEncoderCloser for Closer {
    fn close(&self, id: u64) {
        let mut tables = lock(&self.0);
        tables.records.remove(&id);
        tables.ledger.close(id);
    }
}

/// 代役の外から完了・失敗・ロストを起こし、結果を読む口。
#[derive(Clone)]
pub struct Control {
    tables: Arc<Mutex<Tables>>,
    drops: Arc<Mutex<Vec<Dropped>>>,
}

impl Control {
    /// 投入を完了させ、記録した番号の成果物の値を控える。古い成果物はここでは回収しない。
    pub fn complete(&self, token: SubmitToken) {
        let mut tables = lock(&self.tables);
        let Tables {
            ledger,
            submissions,
            ..
        } = &mut *tables;
        let submission = submissions.get_mut(&token.sequence).expect("submission");
        assert_eq!(submission.state, CompletionStateEx::Pending);
        submission.ran = submission
            .records
            .iter()
            .map(|number| ledger.get(*number).map(|artifact| artifact.value))
            .collect();
        submission.state = CompletionStateEx::Complete;
    }

    /// 投入を、完了でない終わりの状態にする。
    pub fn fail(&self, token: SubmitToken, state: CompletionStateEx) {
        let mut tables = lock(&self.tables);
        let submission = tables
            .submissions
            .get_mut(&token.sequence)
            .expect("submission");
        submission.state = state;
    }

    /// device を失わせ、`Pending` の投入を `Lost` にする。
    pub fn lose(&self) {
        let mut tables = lock(&self.tables);
        tables.lost = true;
        for submission in tables.submissions.values_mut() {
            if submission.state == CompletionStateEx::Pending {
                submission.state = CompletionStateEx::Lost;
            }
        }
    }

    /// 次に成果物を作る間に、device を失わせる。
    pub fn lose_while_building(&self) {
        lock(&self.tables).lose_while_building = true;
    }

    /// 次の投入を途中で失敗させる。先に渡した命令が走り続けている状態に当たる。
    pub fn fail_while_submitting(&self) {
        lock(&self.tables).fail_while_submitting = true;
    }

    /// 完了した投入が走らせた成果物の値。記録の順。
    pub fn ran(&self, token: SubmitToken) -> Vec<Option<u64>> {
        lock(&self.tables).submissions[&token.sequence].ran.clone()
    }

    /// 破棄した成果物の控え。破棄の順。
    pub fn drops(&self) -> Vec<Dropped> {
        self.drops.lock().unwrap().clone()
    }
}

/// 差し替えを持つ代役の device。
pub struct ReplaceDevice {
    stub: StubDevice,
    queue: Queue,
    compute: Compute,
}

struct Queue {
    id: u64,
    tables: Arc<Mutex<Tables>>,
    closer: Arc<Closer>,
}

struct Compute {
    id: u64,
    stub: StubDevice,
    control: Control,
}

fn stub() -> StubDevice {
    StubDevice::new(DeviceRequest {
        backend: BACKEND,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    })
}

impl ReplaceDevice {
    /// 代役と、外から動かす口を作る。
    pub fn new() -> (Self, Control) {
        let id = __backend_next_device_id().expect("device id");
        let tables = Arc::new(Mutex::new(Tables::default()));
        let control = Control {
            tables: Arc::clone(&tables),
            drops: Arc::default(),
        };
        let device = Self {
            stub: stub(),
            queue: Queue {
                id,
                closer: Arc::new(Closer(Arc::clone(&tables))),
                tables,
            },
            compute: Compute {
                id,
                stub: stub(),
                control: control.clone(),
            },
        };
        (device, control)
    }
}

impl Drop for ReplaceDevice {
    /// 残った成果物の全部を、錠を持ったまま破棄する。代役は裏で何も走らせないので、終わりを待つ仕事は無い。
    fn drop(&mut self) {
        let mut tables = lock(&self.queue.tables);
        drop(tables.ledger.drain());
    }
}

/// ソースと入口の名前。ソースを文字列で持たない入力は空。
fn source<'a>(input: &PipelineInput<'a>) -> (&'a str, &'a str) {
    match *input {
        PipelineInput::Wgsl {
            source,
            entry_point,
        }
        | PipelineInput::WgslWithOptions {
            source,
            entry_point,
            ..
        }
        | PipelineInput::Msl {
            source,
            entry_point,
        } => (source, entry_point),
        _ => ("", ""),
    }
}

impl Compute {
    /// 作成と差し替えが分け合う、検査と生成。錠を持たずに呼ぶ。
    ///
    /// 入力と要求の照らしは `StubDevice` の作成に任せ、まとめた要求の列を返す。
    fn build(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
        requirements: &[Requirement],
    ) -> Result<(Artifact, Vec<Requirement>), ContractError> {
        let mut hasher = DefaultHasher::new();
        (source(&input), &layout.slots).hash(&mut hasher);
        let broken = source(&input).0.contains(BROKEN);
        let checked = self
            .stub
            .compute()
            .expect("compute")
            .create_pipeline_with_requirements(input, layout, requirements)?;
        if broken {
            return Err(ContractError::ArtifactRejected {
                kind: "source",
                reason: "the source has a broken mark".into(),
            });
        }
        let mut tables = lock(&self.control.tables);
        if std::mem::take(&mut tables.lose_while_building) {
            tables.lost = true;
        }
        let artifact = Artifact {
            value: hasher.finish(),
            layout: BindingLayout::new(layout.slots.clone()),
            tables: Arc::downgrade(&self.control.tables),
            drops: Arc::clone(&self.control.drops),
        };
        Ok((artifact, checked.__backend_requirements().to_vec()))
    }

    fn create(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
        requirements: &[Requirement],
    ) -> Result<PipelineHandle, ContractError> {
        lock(&self.control.tables).check_not_lost(self.id)?;
        let (artifact, requirements) = self.build(input, layout, requirements)?;
        let mut tables = lock(&self.control.tables);
        tables.check_not_lost(self.id)?;
        tables.last_pipeline += 1;
        let pipeline = tables.last_pipeline;
        if tables.ledger.insert(pipeline, artifact).is_err() {
            return Err(exhausted("create_pipeline"));
        }
        Ok(PipelineHandle::__backend_new_with_requirements(
            pipeline,
            self.id,
            requirements,
        ))
    }

    /// 照らしと生成の全部が通ってから、表を入れ替える。それまでの失敗では、表も handle も変わらない。
    fn replace(
        &self,
        op: &'static str,
        pipeline: &PipelineHandle,
        input: PipelineInput<'_>,
        declared: Option<&[OperandSpec<'_>]>,
    ) -> Result<(), ContractError> {
        let layout = {
            let tables = lock(&self.control.tables);
            tables.check_not_lost(self.id)?;
            if pipeline.__backend_device_id() != self.id {
                return Err(ContractError::DeviceMismatch);
            }
            let artifact = tables
                .ledger
                .current(pipeline.__backend_id())
                .and_then(|number| tables.ledger.get(number))
                .ok_or_else(unknown_pipeline)?;
            BindingLayout::new(artifact.layout.slots.clone())
        };
        if let Some(declared) = declared {
            validate_declared_operands(declared, &layout)?;
        }
        let (artifact, _) = self.build(input, &layout, pipeline.__backend_requirements())?;
        let mut tables = lock(&self.control.tables);
        tables.check_not_lost(self.id)?;
        if tables
            .ledger
            .replace(pipeline.__backend_id(), artifact)
            .is_err()
        {
            return Err(exhausted(op));
        }
        tables.collect();
        Ok(())
    }
}

fn unknown_pipeline() -> ContractError {
    ContractError::InvalidArgument("pipeline handle is not known to this device".into())
}

fn exhausted(op: &'static str) -> ContractError {
    ContractError::BackendFailure {
        op,
        backend: BACKEND,
        detail: "artifact numbers are exhausted".into(),
    }
}

impl ComputeOps for Compute {
    fn create_pipeline(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
    ) -> Result<PipelineHandle, ContractError> {
        self.create(input, layout, &[])
    }

    fn create_pipeline_with_requirements(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
        requirements: &[Requirement],
    ) -> Result<PipelineHandle, ContractError> {
        self.create(input, layout, requirements)
    }

    fn replace_pipeline(
        &self,
        pipeline: &mut PipelineHandle,
        input: PipelineInput<'_>,
    ) -> Result<(), ContractError> {
        self.replace("replace_pipeline", pipeline, input, None)
    }

    fn replace_pipeline_checked(
        &self,
        pipeline: &mut PipelineHandle,
        input: PipelineInput<'_>,
        declared: &[OperandSpec<'_>],
    ) -> Result<(), ContractError> {
        self.replace("replace_pipeline_checked", pipeline, input, Some(declared))
    }

    fn pending_pipeline_release_count(&self) -> Option<u64> {
        Some(lock(&self.control.tables).ledger.pending())
    }

    /// 拒むソースには `Error` の診断を 1 件返す。ほかは空。
    fn compile_diagnostics(
        &self,
        input: PipelineInput<'_>,
        _layout: &BindingLayout,
    ) -> Result<Vec<CompileDiagnostic>, ContractError> {
        let broken = source(&input).0.contains(BROKEN);
        Ok(broken
            .then(|| CompileDiagnostic::new(DiagnosticSeverity::Error, "broken mark"))
            .into_iter()
            .collect())
    }

    fn compute_extension_values(&self) -> ComputeExtensionValues {
        ComputeExtensionValues::new()
    }

    fn compute_pipeline_extension_values(
        &self,
        _: &PipelineHandle,
        _: [u32; 3],
        _: &[ThreadgroupMemory],
    ) -> Result<PipelineExtensionValues, ContractError> {
        Err(unsupported("compute_pipeline_extension_values"))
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
        Err(unsupported("pipeline_max_threads"))
    }
}

fn unsupported(op: &'static str) -> ContractError {
    ContractError::Unsupported {
        op,
        backend: BACKEND,
    }
}

impl CommandQueue for Queue {
    fn create_encoder(&self) -> CommandEncoder {
        let mut tables = lock(&self.tables);
        tables.last_encoder += 1;
        let id = tables.last_encoder;
        tables.records.insert(id, Vec::new());
        CommandEncoder::__backend_new_shared(id, Arc::clone(&self.closer) as _)
    }

    fn submit(
        &self,
        commands: CommandEncoder,
        wait: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        self.submit_many(vec![commands], &[], wait)
    }

    /// 番号を振り、控えを移し、台帳の `submit` を呼ぶまで錠を放さない。記録先の `Drop` は、錠を放した後に走る。
    fn submit_many(
        &self,
        commands: Vec<CommandEncoder>,
        _: &[SubmitToken],
        _: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        let mut tables = lock(&self.tables);
        tables.check_not_lost(self.id)?;
        tables.last_sequence += 1;
        let sequence = tables.last_sequence;
        let encoders: Vec<u64> = commands.iter().map(CommandEncoder::__backend_id).collect();
        let records = encoders
            .iter()
            .filter_map(|id| tables.records.remove(id))
            .flatten()
            .collect();
        tables.ledger.submit(&encoders, sequence);
        // 番号は進んだまま。`finish` は呼ばず、印も返さない。
        if std::mem::take(&mut tables.fail_while_submitting) {
            return Err(ContractError::BackendFailure {
                op: "submit",
                backend: BACKEND,
                detail: "the submission failed midway".into(),
            });
        }
        tables.submissions.insert(
            sequence,
            Submission {
                records,
                state: CompletionStateEx::Pending,
                ran: Vec::new(),
            },
        );
        tables.collect();
        Ok(SubmitToken::__backend_new(self.id, sequence, self.id))
    }

    fn submit_with_residency_sets(
        &self,
        _: Vec<CommandEncoder>,
        _: &[SubmitToken],
        _: &[ImportedSemaphoreHandle],
        _: &[&ResidencySetHandle],
    ) -> Result<SubmitToken, ContractError> {
        Err(unsupported("submit_with_residency_sets"))
    }

    fn poll(&self, token: SubmitToken) -> CompletionState {
        match self.poll_ex(token) {
            CompletionStateEx::Pending => CompletionState::Pending,
            CompletionStateEx::Complete => CompletionState::Complete,
            _ => CompletionState::Lost,
        }
    }

    /// 投入の状態を返す。`Complete` のときだけ `finish` を呼び、どの状態でも `take_released` を呼ぶ。
    fn poll_ex(&self, token: SubmitToken) -> CompletionStateEx {
        let mut tables = lock(&self.tables);
        if token.__backend_device_id() != self.id {
            return CompletionStateEx::Lost;
        }
        let state = tables.submissions[&token.sequence].state;
        if state == CompletionStateEx::Complete {
            tables.ledger.finish(token.sequence);
        }
        tables.collect();
        state
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn on_complete(&self, token: SubmitToken, callback: Box<dyn FnOnce(CompletionState) + Send>) {
        callback(self.poll(token));
    }

    #[cfg(target_arch = "wasm32")]
    fn on_complete(&self, token: SubmitToken, callback: Box<dyn FnOnce(CompletionState)>) {
        callback(self.poll(token));
    }

    #[cfg(feature = "native-blocking-wait")]
    fn wait_blocking(
        &self,
        _: SubmitToken,
        _: Option<std::time::Duration>,
    ) -> Result<(), ContractError> {
        Err(unsupported("wait_blocking"))
    }

    /// `record` が返した番号を、記録先の控えの末尾に足す。
    fn dispatch_ex(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        _: &[Binding<'_>],
        _: &[ConstantBinding<'_>],
        _: [u32; 3],
        _: [u32; 3],
        _: &[ThreadgroupMemory],
    ) -> Result<(), ContractError> {
        let mut tables = lock(&self.tables);
        tables.check_not_lost(self.id)?;
        if pipeline.__backend_device_id() != self.id {
            return Err(ContractError::DeviceMismatch);
        }
        let id = encoder.__backend_id();
        let number = tables
            .ledger
            .record(id, pipeline.__backend_id())
            .ok_or_else(unknown_pipeline)?;
        tables.records.entry(id).or_default().push(number);
        encoder.__backend_record();
        Ok(())
    }

    fn max_buffer_bytes(&self) -> u64 {
        u64::MAX
    }
}

impl Capabilities for ReplaceDevice {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.query_ex(feature).level
    }

    fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
        if feature == PIPELINE_REPLACE {
            CUSTOM_PORT_AVAILABLE
        } else {
            self.stub.query_ex(feature)
        }
    }

    fn limits(&self) -> &LimitsTable {
        self.stub.limits()
    }
}

impl Device for ReplaceDevice {
    fn backend(&self) -> BackendKind {
        BACKEND
    }

    fn ownership(&self) -> &DeviceOwnership {
        self.stub.ownership()
    }

    fn generation(&self) -> u64 {
        self.queue.id
    }

    fn memory(&self) -> &dyn MemoryOps {
        self.stub.memory()
    }

    fn queue(&self) -> &dyn CommandQueue {
        &self.queue
    }

    fn diagnostics(&self) -> DeviceDiagnostics {
        self.stub.diagnostics()
    }

    fn errors(&self) -> &ErrorRouter {
        self.stub.errors()
    }

    fn internal_counters(&self) -> fandhe_silicon_core::allocator_report::InternalCounters {
        self.stub.internal_counters()
    }

    fn allocator_report(&self) -> fandhe_silicon_core::allocator_report::AllocatorReport {
        self.stub.allocator_report()
    }

    fn compute(&self) -> Option<&dyn ComputeOps> {
        Some(&self.compute)
    }
}
