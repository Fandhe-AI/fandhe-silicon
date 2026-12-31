//! 加速構造の作成と非対応の返しを模擬するスタブ（TASK-685 のポインタ）。
//!
//! 背後実装も `Device` も使わない。模擬する device の種類ごとに、能力の問合せの値と作成の成否を返す。
//! BLAS の圧縮の準備は、構築の投入と終わりを呼ぶ側が起こして模擬する。
//! スタブを手放すとき（`destroy`・`Drop`）は、待っている callback を呼び切る。
//! 模擬のロストは `inject` で起こす。実際の背後実装の振る舞いを示すものではない。

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard};

use super::FaultHooks;
use super::stub::FaultStub;
use crate::capability::{
    BackendKind, Capabilities, CapabilityEvidence, CapabilityLevel, CapabilityQuery, FeatureId,
    LimitsTable,
};
use crate::capability_requirement::satisfies;
use crate::capability_table::UNLISTED_FEATURE_QUERY;
use crate::entry_gate::ProbeOutcome;
use crate::error::{ContractError, DeviceLostReason, UnsupportedReason};
use crate::ray_tracing::{BlasCompaction, BlasHandle, Tlas};

const BLAS_NEW: FeatureId = FeatureId("api:wgpu/src/api/blas.rs:new:82");
const BLAS_SET: FeatureId = FeatureId("api:wgpu/src/api/blas.rs:set_blas:95");
const CREATE_BLAS: FeatureId = FeatureId("api:wgpu/src/api/device.rs:create_blas:754");
const CREATE_TLAS: FeatureId = FeatureId("api:wgpu/src/api/device.rs:create_tlas:777");
const PREPARE_COMPACTION: FeatureId =
    FeatureId("api:wgpu/src/api/blas.rs:prepare_compaction_async:327");
const READY_FOR_COMPACTION: FeatureId =
    FeatureId("api:wgpu/src/api/blas.rs:ready_for_compaction:337");
const BLAS_ADDRESS: FeatureId = FeatureId("api:wgpu/src/api/blas.rs:handle:189");

const ERR_HANDLE: &str = "unknown BLAS handle";
const ERR_NO_PENDING_BUILD: &str = "BLAS has no build in progress";
const ERR_CANCELED: &str = "BLAS compaction preparation was canceled";
const ERR_NOT_READY: &str = "BLAS compaction is not ready";

/// [`StubRayTracing::prepare_compaction`] に渡す、準備の成否を受ける関数。native は `Send` を要求する。
#[cfg(not(target_arch = "wasm32"))]
pub type PrepareCallback = Box<dyn FnOnce(Result<(), ContractError>) + Send>;

/// `PrepareCallback` の wasm32 版。`Send` を要求しない。
#[cfg(target_arch = "wasm32")]
pub type PrepareCallback = Box<dyn FnOnce(Result<(), ContractError>)>;

/// 呼ぶ callback と渡す値の組。錠を放してから呼ぶ。
type Answer = (PrepareCallback, Result<(), ContractError>);

/// handle と `DeviceLost` に使う世代。
const GENERATION: u64 = 1;

const LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: 0,
    max_dispatch_dims: [0, 0, 0],
    max_texture_size: 0,
};

/// 模擬する device の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum RayTracingSupport {
    /// 作成と圧縮の鍵が使える模擬。
    Available,
    /// 作成はできるが、圧縮の鍵だけが非対応の模擬。
    WithoutCompaction,
    /// 作成と圧縮の鍵が非対応で、作成を断る模擬。
    NotSupported,
    /// 問合せは使えると返すが、作成を断る模擬。
    NotEnabled,
    /// 同じ GPU の Vulkan が受け持つと返し、作成を断る模擬。
    SameGpuVulkan,
    /// 能力の取得に失敗し、問合せが `S0` を返す模擬。
    /// 作成と圧縮の準備・問合せは `CapabilityInsufficient` で断る。
    QueryFailed,
}

/// 作った物の記録。
struct State {
    /// 次に払い出す識別子。BLAS と TLAS で共通で、使い回さない。
    next_id: u64,
    /// 解放していない BLAS の識別子ごとの記録。
    blases: BTreeMap<u64, BlasRecord>,
    tlas_count: usize,
}

/// BLAS 1 つの記録。
struct BlasRecord {
    allow_compaction: bool,
    /// 最後に投入した構築の番号。
    build: Option<u64>,
    /// その構築の結果。圧縮後の大きさかエラー。GPU の終わりの前は `None`。
    result: Option<Result<u64, ContractError>>,
    compaction: BlasCompaction<PrepareCallback>,
}

impl BlasRecord {
    fn new(allow_compaction: bool, compaction: BlasCompaction<PrepareCallback>) -> Self {
        Self {
            allow_compaction,
            build: None,
            result: None,
            compaction,
        }
    }

    /// 構築の結果が在り、準備中なら、準備を終えて呼ぶ callback を返す。
    fn settle(&mut self) -> Option<Answer> {
        let build = self.build?;
        let result = self.result.as_ref()?;
        let (callback, _) = self
            .compaction
            .finish(build, result.as_ref().ok().copied())?;
        Some((callback, result.as_ref().map(|_| ()).map_err(Clone::clone)))
    }

    /// 準備中なら取り消し、呼ぶ callback と `error` を返す。
    fn cancel_with(&mut self, error: ContractError) -> Option<Answer> {
        self.compaction
            .cancel()
            .map(|callback| (callback, Err(error)))
    }
}

/// 呼ぶ物があれば呼ぶ。錠を持たずに呼ぶこと。
fn deliver(answer: Option<Answer>) {
    if let Some((callback, result)) = answer {
        callback(result);
    }
}

fn canceled() -> ContractError {
    ContractError::InvalidArgument(ERR_CANCELED.to_string())
}

/// 加速構造の作成と非対応の返しを模擬するスタブ。
pub struct StubRayTracing {
    backend: BackendKind,
    support: RayTracingSupport,
    device_id: u64,
    faults: FaultStub,
    state: Mutex<State>,
}

impl StubRayTracing {
    /// `backend`・種類・device の識別子を指定して作る。
    #[must_use]
    pub fn new(backend: BackendKind, support: RayTracingSupport, device_id: u64) -> Self {
        Self {
            backend,
            support,
            device_id,
            faults: FaultStub::new(),
            state: Mutex::new(State {
                next_id: 1,
                blases: BTreeMap::new(),
                tlas_count: 0,
            }),
        }
    }

    /// BLAS を作る。`check_arguments` は引数の照らしの代わりで、多くて 1 回、錠の外で呼ぶ。
    ///
    /// # Errors
    ///
    /// 上から順に照らし、失敗のときは何も残さない。
    /// - 模擬のロストの後は `DeviceLost`
    /// - 作れない種類は `Unsupported`
    /// - `check_arguments` の `Err` はそのまま
    /// - 能力の取得に失敗した種類は `CapabilityInsufficient`
    /// - 識別子が尽きたら `BackendFailure`
    pub fn create_blas(
        &self,
        allow_compaction: bool,
        check_arguments: impl FnOnce() -> Result<(), ContractError>,
    ) -> Result<BlasHandle, ContractError> {
        let op = "create_blas";
        self.admit(op)?;
        check_arguments()?;
        self.check_level(CREATE_BLAS)?;
        let mut state = self.lock();
        let (id, next_id) = self.take_id(op, &state)?;
        state.next_id = next_id;
        state
            .blases
            .insert(id, BlasRecord::new(allow_compaction, BlasCompaction::new()));
        Ok(BlasHandle::__backend_new(GENERATION, id, self.device_id))
    }

    /// 空の槽を `max_instances` 個持つ TLAS を作る。
    ///
    /// `max_instances` の上限は照らさないので、要るときは `check_arguments` で照らす。
    ///
    /// # Errors
    ///
    /// [`Self::create_blas`] と同じ順で返し、槽を確保できなければ `AllocationFailed`。
    pub fn create_tlas(
        &self,
        max_instances: u32,
        check_arguments: impl FnOnce() -> Result<(), ContractError>,
    ) -> Result<Tlas, ContractError> {
        let op = "create_tlas";
        self.admit(op)?;
        check_arguments()?;
        self.check_level(CREATE_TLAS)?;
        let mut state = self.lock();
        let (id, next_id) = self.take_id(op, &state)?;
        let tlas = Tlas::__backend_new(GENERATION, id, self.device_id, max_instances)?;
        state.next_id = next_id;
        state.tlas_count += 1;
        Ok(tlas)
    }

    /// BLAS を解放する。別の device・別の世代・知らない識別子の handle には何もしない。
    ///
    /// 圧縮の準備を待っている BLAS なら、その callback に `InvalidArgument` を渡してから戻る。
    /// 模擬のロストの後も、ほかの呼び出しが `DeviceLost` を渡すより先に解放すれば同じ値を渡す。
    pub fn free_blas(&self, blas: BlasHandle) {
        deliver(self.remove_blas(&blas));
    }

    /// 解放していない BLAS の数と、作った TLAS の数の和。
    ///
    /// TLAS は呼び手が値で持つので、落としても減らない。
    #[must_use]
    pub fn created_count(&self) -> usize {
        let state = self.lock();
        state.blases.len() + state.tlas_count
    }

    /// 引数の照らしの無い [`Self::submit_build_with`]。
    ///
    /// # Errors
    ///
    /// [`Self::submit_build_with`] と同じ。
    pub fn submit_build(&self, blas: &BlasHandle) -> Result<(), ContractError> {
        self.submit_build_with(blas, || Ok(()))
    }

    /// BLAS の構築を含む投入が立ったことを模擬する。
    ///
    /// `check_arguments` は引数の照らしの代わりで、多くて 1 回、錠の外で呼ぶ。呼んで通った後は、
    /// 模擬のロストと handle を照らし直す。
    ///
    /// 通ると、前の構築の結果と準備は消える。この BLAS の準備を待っていた callback には、この呼び出しの中で
    /// `InvalidArgument` を渡す。続けて [`Self::poll`] と同じ駆動をし、`Err` を返すときも同じ。
    ///
    /// # Errors
    ///
    /// 上から順に照らす。失敗のときは構築を記録せず、前の結果と準備を消さない。
    /// - 模擬のロストの後は `DeviceLost`
    /// - `NotSupported`・`NotEnabled`・`SameGpuVulkan` は `Unsupported`
    /// - 別の device の handle は `DeviceMismatch`、知らない handle は `InvalidArgument`
    /// - `check_arguments` の `Err` はそのまま
    /// - `check_arguments` の間に起きた模擬のロストは `DeviceLost`
    /// - 構築の番号が尽きたら `BackendFailure`
    pub fn submit_build_with(
        &self,
        blas: &BlasHandle,
        check_arguments: impl FnOnce() -> Result<(), ContractError>,
    ) -> Result<(), ContractError> {
        let result = self.record_build(blas, check_arguments).map(deliver);
        self.drive();
        result
    }

    /// 最後の構築の GPU の終わりを模擬する。`size` は圧縮後の大きさかエラー。
    ///
    /// callback は呼ばない（呼ぶ口は [`Self::prepare_compaction`] を参照）。大きさ 0 は
    /// `BackendFailure` として覚える。
    ///
    /// # Errors
    ///
    /// 照らしの順は [`Self::submit_build`] と同じ。終わっていない構築が無ければ `InvalidArgument`。
    pub fn end_build(
        &self,
        blas: &BlasHandle,
        size: Result<u64, ContractError>,
    ) -> Result<(), ContractError> {
        self.admit("end_build")?;
        let size = match size {
            Ok(0) => Err(self.backend_failure("prepare_compaction", "compacted size is zero")),
            other => other,
        };
        let mut state = self.lock();
        let record = self.record(&mut state, blas)?;
        if record.build.is_none() || record.result.is_some() {
            return Err(ContractError::InvalidArgument(
                ERR_NO_PENDING_BUILD.to_string(),
            ));
        }
        record.result = Some(size);
        Ok(())
    }

    /// BLAS の圧縮の準備を始め、成否を `callback` に渡す。
    ///
    /// 断るときと構築が終わっているときは、この呼び出しの中で呼ぶ。ほかは、駆動する口
    /// （[`Self::poll`]・[`Self::poll_ex`]・[`Self::submit`]・[`Self::allocate`]・`wait_blocking`・
    /// [`Self::submit_build`]・[`Self::submit_build_with`]）、[`Self::free_blas`]、[`Self::destroy`]、
    /// `Drop` の中で呼ぶ。
    /// どの口でも、錠を放して 1 度呼ぶ。
    ///
    /// 渡す値は、成功が `Ok(())`、構築の失敗がそのエラー。断りと取り消しは `DeviceLost`・
    /// `Unsupported`・`DeviceMismatch`・`InvalidArgument`・`CapabilityInsufficient`。
    pub fn prepare_compaction(&self, blas: &BlasHandle, callback: PrepareCallback) {
        deliver(self.begin_preparation(blas, callback));
    }

    /// 圧縮の準備が完了しているかを返す。状態を変えず、callback も呼ばない。
    ///
    /// # Errors
    ///
    /// 模擬のロストの後は `DeviceLost`、圧縮できない種類は `Unsupported`、別の device の handle は
    /// `DeviceMismatch`、知らない handle は `InvalidArgument`。handle の照らしの後、能力の取得に
    /// 失敗した種類は `CapabilityInsufficient`。
    pub fn ready_for_compaction(&self, blas: &BlasHandle) -> Result<bool, ContractError> {
        self.admit_compaction("ready_for_compaction")?;
        let mut state = self.lock();
        let record = self.record(&mut state, blas)?;
        self.check_level(READY_FOR_COMPACTION)?;
        Ok(record.compaction.is_ready())
    }

    /// 駆動を模擬し、構築が終わった準備の callback を呼んだスレッドで呼ぶ。
    ///
    /// 模擬のロストの後は、待っている callback の全部に `DeviceLost` を渡す。
    pub fn poll(&self) {
        self.drive();
    }

    /// [`Self::poll`] と同じ駆動をする。
    pub fn poll_ex(&self) {
        self.drive();
    }

    /// 加速構造の構築を含まない投入を模擬し、[`Self::poll`] と同じ駆動をする。
    pub fn submit(&self) {
        self.drive();
    }

    /// 確保の呼び出しを模擬し、[`Self::poll`] と同じ駆動をする。何も確保しない。
    pub fn allocate(&self) {
        self.drive();
    }

    /// 待ちの呼び出しを模擬し、[`Self::poll`] と同じ駆動をする。構築の終わりは待たない。
    #[cfg(feature = "native-blocking-wait")]
    pub fn wait_blocking(&self) {
        self.drive();
    }

    /// スタブを破棄する。
    ///
    /// 待っている callback の全部に、この呼び出しの中で `DeviceLost` を渡す。構築が終わって
    /// いるものも同じ。
    pub fn destroy(self) {
        self.answer_waiting(true);
    }

    /// 準備が完了した BLAS から、圧縮後の新しい BLAS を作る。元の BLAS は変えない。
    ///
    /// # Errors
    ///
    /// handle の照らしまでは [`Self::ready_for_compaction`] と同じ。準備が完了していなければ
    /// `InvalidArgument`、識別子が尽きたら `BackendFailure`。
    pub fn compact(&self, blas: &BlasHandle) -> Result<BlasHandle, ContractError> {
        let op = "compact";
        self.admit_compaction(op)?;
        let mut state = self.lock();
        if !self.record(&mut state, blas)?.compaction.is_ready() {
            return Err(ContractError::InvalidArgument(ERR_NOT_READY.to_string()));
        }
        let (id, next_id) = self.take_id(op, &state)?;
        state.next_id = next_id;
        state.blases.insert(
            id,
            BlasRecord::new(false, BlasCompaction::from_compaction()),
        );
        Ok(BlasHandle::__backend_new(GENERATION, id, self.device_id))
    }

    /// 記録を消し、待っていた callback があれば返す。
    fn remove_blas(&self, blas: &BlasHandle) -> Option<Answer> {
        let mut state = self.lock();
        self.record(&mut state, blas).ok()?;
        let mut record = state.blases.remove(&blas.__backend_id())?;
        record.cancel_with(canceled())
    }

    /// 構築の投入を記録し、取り消された callback があれば返す。
    fn record_build(
        &self,
        blas: &BlasHandle,
        check_arguments: impl FnOnce() -> Result<(), ContractError>,
    ) -> Result<Option<Answer>, ContractError> {
        let op = "submit_build";
        self.admit(op)?;
        self.record(&mut self.lock(), blas)?;
        check_arguments()?;
        // 照らしの中でロストが起き得るので、状態を変える前に入口を通し直す。
        self.admit(op)?;
        let mut state = self.lock();
        let record = self.record(&mut state, blas)?;
        let build = record
            .build
            .unwrap_or(0)
            .checked_add(1)
            .ok_or_else(|| self.backend_failure(op, "build numbers are exhausted"))?;
        record.build = Some(build);
        record.result = None;
        Ok(record.cancel_with(canceled()))
    }

    /// 準備を始め、この呼び出しの中で呼ぶ callback があれば返す。
    fn begin_preparation(&self, blas: &BlasHandle, callback: PrepareCallback) -> Option<Answer> {
        if let Err(error) = self.admit_compaction("prepare_compaction") {
            return Some((callback, Err(error)));
        }
        let mut state = self.lock();
        let record = match self.record(&mut state, blas) {
            Ok(record) => record,
            Err(error) => return Some((callback, Err(error))),
        };
        if let Err(error) = self.check_level(PREPARE_COMPACTION) {
            return Some((callback, Err(error)));
        }
        match record
            .compaction
            .begin(record.build, record.allow_compaction, callback)
        {
            Ok(()) => record.settle(),
            Err((error, callback)) => Some((callback, Err(error))),
        }
    }

    /// 駆動を模擬する。
    fn drive(&self) {
        self.answer_waiting(self.faults.is_lost());
    }

    /// 渡せる値がある callback を、錠を放してから呼ぶ。
    fn answer_waiting(&self, lost: bool) {
        for answer in self.collect_answers(lost) {
            deliver(Some(answer));
        }
    }

    /// 呼ぶ callback を集める。`lost` なら、待っている全部に `DeviceLost` を組む。
    fn collect_answers(&self, lost: bool) -> Vec<Answer> {
        let mut state = self.lock();
        state
            .blases
            .values_mut()
            .filter_map(|record| {
                if lost {
                    record.cancel_with(ContractError::DeviceLost {
                        generation: GENERATION,
                    })
                } else {
                    record.settle()
                }
            })
            .collect()
    }

    /// handle を照らし、その BLAS の記録を返す。
    fn record<'a>(
        &self,
        state: &'a mut State,
        blas: &BlasHandle,
    ) -> Result<&'a mut BlasRecord, ContractError> {
        if blas.__backend_device_id() != self.device_id {
            return Err(ContractError::DeviceMismatch);
        }
        let unknown = || ContractError::InvalidArgument(ERR_HANDLE.to_string());
        if blas.__backend_generation() != GENERATION {
            return Err(unknown());
        }
        state
            .blases
            .get_mut(&blas.__backend_id())
            .ok_or_else(unknown)
    }

    /// 圧縮の口の入口。[`Self::admit`] の後、圧縮できない種類を断る。
    fn admit_compaction(&self, op: &'static str) -> Result<(), ContractError> {
        self.admit(op)?;
        if self.support == RayTracingSupport::WithoutCompaction {
            return Err(ContractError::Unsupported {
                op,
                backend: self.backend,
            });
        }
        Ok(())
    }

    fn backend_failure(&self, op: &'static str, detail: &str) -> ContractError {
        ContractError::BackendFailure {
            op,
            backend: self.backend,
            detail: detail.to_string(),
        }
    }

    /// 作成の入口。模擬のロスト、種類による不在の順に照らす。
    fn admit(&self, op: &'static str) -> Result<(), ContractError> {
        if self.faults.is_lost() {
            return Err(ContractError::DeviceLost {
                generation: GENERATION,
            });
        }
        match self.support {
            RayTracingSupport::Available
            | RayTracingSupport::WithoutCompaction
            | RayTracingSupport::QueryFailed => Ok(()),
            RayTracingSupport::NotSupported
            | RayTracingSupport::NotEnabled
            | RayTracingSupport::SameGpuVulkan => Err(ContractError::Unsupported {
                op,
                backend: self.backend,
            }),
        }
    }

    /// 操作の入口の鍵が使える段階かを照らす。引数と handle の照らしの後に呼ぶ。
    fn check_level(&self, feature: FeatureId) -> Result<(), ContractError> {
        let required = CapabilityLevel::S2;
        let actual = self.query(feature);
        if satisfies(actual, required) {
            return Ok(());
        }
        Err(ContractError::CapabilityInsufficient {
            feature,
            required,
            actual,
        })
    }

    /// 払い出す識別子と、その次の値を返す。状態は変えない。
    fn take_id(&self, op: &'static str, state: &State) -> Result<(u64, u64), ContractError> {
        let next_id = state
            .next_id
            .checked_add(1)
            .ok_or_else(|| self.backend_failure(op, "identifiers are exhausted"))?;
        Ok((state.next_id, next_id))
    }

    /// 毒化していても中身を取り出す。panic しない。
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 種類ごとの共通の問合せの値。
    fn creation_query(&self) -> CapabilityQuery {
        match self.support {
            RayTracingSupport::Available
            | RayTracingSupport::WithoutCompaction
            | RayTracingSupport::NotEnabled => ProbeOutcome::Available.to_query(),
            RayTracingSupport::NotSupported => unsupported(
                UnsupportedReason::NotSupported,
                Some(CapabilityEvidence::RuntimeApi),
            ),
            RayTracingSupport::SameGpuVulkan => unsupported(
                UnsupportedReason::ProvidedBySameGpu {
                    backend: BackendKind::Vulkan,
                },
                None,
            ),
            RayTracingSupport::QueryFailed => ProbeOutcome::Failed.to_query(),
        }
    }
}

/// 待っている callback を呼び切る。
///
/// 模擬のロストの後は `DeviceLost`、ほかは終わった構築の結果を渡す。終わりを起こしていない
/// 構築は、この模擬では成功で終わったとして `Ok(())` を渡す。
impl Drop for StubRayTracing {
    fn drop(&mut self) {
        self.drive();
        let unfinished: Vec<PrepareCallback> = self
            .lock()
            .blases
            .values_mut()
            .filter_map(|record| record.compaction.cancel())
            .collect();
        for callback in unfinished {
            callback(Ok(()));
        }
    }
}

/// 非対応の値を組む。
fn unsupported(reason: UnsupportedReason, evidence: Option<CapabilityEvidence>) -> CapabilityQuery {
    CapabilityQuery {
        level: CapabilityLevel::Unsupported,
        unsupported_reason: Some(reason),
        evidence,
    }
}

/// 加速構造の 7 つの鍵に答える。ほかの鍵は `UNLISTED_FEATURE_QUERY`。上限の 3 項目は 0。
impl Capabilities for StubRayTracing {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.query_ex(feature).level
    }

    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }

    fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
        match feature {
            BLAS_NEW | BLAS_SET | CREATE_BLAS | CREATE_TLAS => self.creation_query(),
            PREPARE_COMPACTION | READY_FOR_COMPACTION => match self.support {
                RayTracingSupport::WithoutCompaction => {
                    unsupported(UnsupportedReason::NotSupported, None)
                }
                _ => self.creation_query(),
            },
            BLAS_ADDRESS => match self.support {
                RayTracingSupport::QueryFailed => self.creation_query(),
                _ => unsupported(UnsupportedReason::NotSupported, None),
            },
            _ => UNLISTED_FEATURE_QUERY,
        }
    }
}

/// 模擬のロストだけを受ける。ほかの口は既定の実装のまま。
impl FaultHooks for StubRayTracing {
    fn simulate_device_lost(&self, reason: DeviceLostReason) -> Result<(), ContractError> {
        self.faults.simulate_device_lost(reason)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[test]
    fn a_loss_during_the_argument_check_keeps_the_record() {
        for result in [None, Some(Ok(64))] {
            let stub = StubRayTracing::new(BackendKind::Metal, RayTracingSupport::Available, 7);
            let blas = stub.create_blas(false, || Ok(())).unwrap();
            stub.submit_build(&blas).unwrap();
            if let Some(size) = result.clone() {
                stub.end_build(&blas, size).unwrap();
            }
            let refused = stub.submit_build_with(&blas, || {
                stub.simulate_device_lost(DeviceLostReason::Unknown)
            });
            assert_eq!(
                refused,
                Err(ContractError::DeviceLost {
                    generation: GENERATION
                })
            );
            let state = stub.lock();
            let record = &state.blases[&blas.__backend_id()];
            assert_eq!(record.build, Some(1));
            assert_eq!(record.result, result);
        }
    }

    fn stub() -> StubRayTracing {
        StubRayTracing::new(BackendKind::Metal, RayTracingSupport::Available, 7)
    }

    #[test]
    fn exhausted_identifiers_are_an_error_without_side_effects() {
        let stub = stub();
        stub.lock().next_id = u64::MAX;
        assert!(matches!(
            stub.create_blas(false, || Ok(())),
            Err(ContractError::BackendFailure {
                op: "create_blas",
                backend: BackendKind::Metal,
                ..
            })
        ));
        assert!(matches!(
            stub.create_tlas(1, || Ok(())),
            Err(ContractError::BackendFailure {
                op: "create_tlas",
                backend: BackendKind::Metal,
                ..
            })
        ));
        assert_eq!(stub.created_count(), 0);
    }

    #[test]
    fn the_compaction_flag_is_kept_per_blas() {
        let stub = stub();
        let allowed = stub.create_blas(true, || Ok(())).unwrap();
        let refused = stub.create_blas(false, || Ok(())).unwrap();
        let state = stub.lock();
        let flag = |blas: &BlasHandle| {
            state
                .blases
                .get(&blas.__backend_id())
                .map(|record| record.allow_compaction)
        };
        assert_eq!(flag(&allowed), Some(true));
        assert_eq!(flag(&refused), Some(false));
    }

    fn query_failed() -> StubRayTracing {
        StubRayTracing::new(BackendKind::Metal, RayTracingSupport::QueryFailed, 7)
    }

    fn insufficient(feature: FeatureId) -> ContractError {
        ContractError::CapabilityInsufficient {
            feature,
            required: CapabilityLevel::S2,
            actual: CapabilityLevel::S0,
        }
    }

    #[test]
    fn a_failed_capability_query_refuses_compaction_of_a_known_blas() {
        let stub = Arc::new(query_failed());
        // この種類は BLAS を払い出さないので、構築が終わった記録を直に入れる。
        let mut record = BlasRecord::new(true, BlasCompaction::new());
        record.build = Some(1);
        record.result = Some(Ok(64));
        stub.lock().blases.insert(1, record);
        let blas = BlasHandle::__backend_new(GENERATION, 1, 7);
        let seen = Arc::new(Mutex::new(Vec::new()));
        let callback = || -> PrepareCallback {
            let stub = Arc::clone(&stub);
            let seen = Arc::clone(&seen);
            Box::new(move |result| {
                // 錠を持ったまま呼ばれると、ここから戻らない。
                let _count = stub.created_count();
                seen.lock().unwrap().push(result);
            })
        };
        let prepared = Err(insufficient(PREPARE_COMPACTION));
        for calls in 1..=2 {
            stub.prepare_compaction(&blas, callback());
            assert_eq!(*seen.lock().unwrap(), vec![prepared.clone(); calls]);
            assert_eq!(
                stub.ready_for_compaction(&blas),
                Err(insufficient(READY_FOR_COMPACTION))
            );
        }
        stub.poll();
        assert_eq!(seen.lock().unwrap().len(), 2);
        let mut state = stub.lock();
        let record = stub.record(&mut state, &blas).unwrap();
        assert!(!record.compaction.is_ready());
        assert!(record.compaction.cancel().is_none());
    }

    #[test]
    fn a_failed_capability_query_keeps_the_identifiers() {
        let stub = query_failed();
        assert_eq!(
            stub.create_blas(true, || Ok(())).unwrap_err(),
            insufficient(CREATE_BLAS)
        );
        assert_eq!(
            stub.create_tlas(1, || Ok(())).unwrap_err(),
            insufficient(CREATE_TLAS)
        );
        assert_eq!(stub.lock().next_id, 1);
        assert_eq!(stub.created_count(), 0);
    }

    #[test]
    fn exhausted_identifiers_refuse_compaction_without_side_effects() {
        let stub = stub();
        let blas = stub.create_blas(true, || Ok(())).unwrap();
        stub.submit_build(&blas).unwrap();
        stub.end_build(&blas, Ok(64)).unwrap();
        stub.prepare_compaction(&blas, Box::new(|_| {}));
        stub.lock().next_id = u64::MAX;
        assert!(matches!(
            stub.compact(&blas),
            Err(ContractError::BackendFailure { op: "compact", .. })
        ));
        assert_eq!(stub.created_count(), 1);
        assert_eq!(stub.ready_for_compaction(&blas), Ok(true));
    }

    #[test]
    fn exhausted_build_numbers_are_an_error_without_side_effects() {
        let stub = stub();
        let blas = stub.create_blas(true, || Ok(())).unwrap();
        stub.submit_build(&blas).unwrap();
        stub.end_build(&blas, Ok(64)).unwrap();
        stub.prepare_compaction(&blas, Box::new(|_| {}));
        stub.lock()
            .blases
            .get_mut(&blas.__backend_id())
            .unwrap()
            .build = Some(u64::MAX);
        assert!(matches!(
            stub.submit_build(&blas),
            Err(ContractError::BackendFailure {
                op: "submit_build",
                ..
            })
        ));
        assert_eq!(stub.ready_for_compaction(&blas), Ok(true));
    }
}
