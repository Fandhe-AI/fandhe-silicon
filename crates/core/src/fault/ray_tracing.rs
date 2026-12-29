//! 加速構造の作成と非対応の返しを模擬するスタブ（TASK-685 のポインタ）。
//!
//! 背後実装も `Device` も使わない。模擬する device の種類ごとに、能力の問合せの値と作成の成否を返す。
//! 模擬のロストは `inject` で起こす。実際の背後実装の振る舞いを示すものではない。

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

use super::FaultHooks;
use super::stub::FaultStub;
use crate::capability::{
    BackendKind, Capabilities, CapabilityEvidence, CapabilityLevel, CapabilityQuery, FeatureId,
    LimitsTable,
};
use crate::capability_table::UNLISTED_FEATURE_QUERY;
use crate::entry_gate::ProbeOutcome;
use crate::error::{ContractError, DeviceLostReason, UnsupportedReason};
use crate::ray_tracing::{BlasHandle, Tlas};

const BLAS_NEW: FeatureId = FeatureId("api:wgpu/src/api/blas.rs:new:82");
const BLAS_SET: FeatureId = FeatureId("api:wgpu/src/api/blas.rs:set_blas:95");
const CREATE_BLAS: FeatureId = FeatureId("api:wgpu/src/api/device.rs:create_blas:754");
const CREATE_TLAS: FeatureId = FeatureId("api:wgpu/src/api/device.rs:create_tlas:777");
const PREPARE_COMPACTION: FeatureId =
    FeatureId("api:wgpu/src/api/blas.rs:prepare_compaction_async:327");
const READY_FOR_COMPACTION: FeatureId =
    FeatureId("api:wgpu/src/api/blas.rs:ready_for_compaction:337");
const BLAS_ADDRESS: FeatureId = FeatureId("api:wgpu/src/api/blas.rs:handle:189");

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
}

/// 作った物の記録。
struct State {
    /// 次に払い出す識別子。BLAS と TLAS で共通で、使い回さない。
    next_id: u64,
    /// 解放していない BLAS の識別子と、圧縮を許すかの値。
    blases: HashMap<u64, bool>,
    tlas_count: usize,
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
                blases: HashMap::new(),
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
    /// - 識別子が尽きたら `BackendFailure`
    pub fn create_blas(
        &self,
        allow_compaction: bool,
        check_arguments: impl FnOnce() -> Result<(), ContractError>,
    ) -> Result<BlasHandle, ContractError> {
        let op = "create_blas";
        self.admit(op)?;
        check_arguments()?;
        let mut state = self.lock();
        let (id, next_id) = self.take_id(op, &state)?;
        state.next_id = next_id;
        state.blases.insert(id, allow_compaction);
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
        let mut state = self.lock();
        let (id, next_id) = self.take_id(op, &state)?;
        let tlas = Tlas::__backend_new(GENERATION, id, self.device_id, max_instances)?;
        state.next_id = next_id;
        state.tlas_count += 1;
        Ok(tlas)
    }

    /// BLAS を解放する。別の device・別の世代・知らない識別子の handle には何もしない。
    pub fn free_blas(&self, blas: BlasHandle) {
        if blas.__backend_device_id() == self.device_id && blas.__backend_generation() == GENERATION
        {
            self.lock().blases.remove(&blas.__backend_id());
        }
    }

    /// 解放していない BLAS の数と、作った TLAS の数の和。
    ///
    /// TLAS は呼び手が値で持つので、落としても減らない。
    #[must_use]
    pub fn created_count(&self) -> usize {
        let state = self.lock();
        state.blases.len() + state.tlas_count
    }

    /// 作成の入口。模擬のロスト、種類による不在の順に照らす。
    fn admit(&self, op: &'static str) -> Result<(), ContractError> {
        if self.faults.is_lost() {
            return Err(ContractError::DeviceLost {
                generation: GENERATION,
            });
        }
        match self.support {
            RayTracingSupport::Available | RayTracingSupport::WithoutCompaction => Ok(()),
            RayTracingSupport::NotSupported
            | RayTracingSupport::NotEnabled
            | RayTracingSupport::SameGpuVulkan => Err(ContractError::Unsupported {
                op,
                backend: self.backend,
            }),
        }
    }

    /// 払い出す識別子と、その次の値を返す。状態は変えない。
    fn take_id(&self, op: &'static str, state: &State) -> Result<(u64, u64), ContractError> {
        let next_id =
            state
                .next_id
                .checked_add(1)
                .ok_or_else(|| ContractError::BackendFailure {
                    op,
                    backend: self.backend,
                    detail: "identifiers are exhausted".to_string(),
                })?;
        Ok((state.next_id, next_id))
    }

    /// 毒化していても中身を取り出す。panic しない。
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 作成の鍵の値。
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
            BLAS_ADDRESS => unsupported(UnsupportedReason::NotSupported, None),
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
    use super::*;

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
        assert_eq!(state.blases.get(&allowed.__backend_id()), Some(&true));
        assert_eq!(state.blases.get(&refused.__backend_id()), Some(&false));
    }
}
