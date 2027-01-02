//! exec の統合テストが `mod common;` で取り込む試験用の device。
//!
//! 能力の問合せの値を差し込み、`query_ex`・`memory`・`queue` の呼び出し回数を数える。
//! 公開 API ではなく、試験の中だけで使う。
// 各テストバイナリは全項目を使わないので、未使用の警告を抑える。
#![allow(dead_code)]

#[cfg(feature = "native-blocking-wait")]
pub mod memory_probe;

use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, CapabilityQuery, FeatureId, LimitsTable,
};
use fandhe_silicon_core::device::{
    Device, DeviceDiagnostics, DeviceOwnership, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::CompletionStateEx;
use fandhe_silicon_core::execution::CommandQueue;
use fandhe_silicon_core::fault::decorator::{FaultInjecting, FaultScript};
use fandhe_silicon_core::memory::MemoryOps;
use fandhe_silicon_core::stub_device::StubDevice;
use std::cell::Cell;

/// 能力の問合せを差し込み、呼び出しを数える試験用の device。
pub struct Scripted {
    dev: FaultInjecting<StubDevice>,
    query_ex_calls: Cell<u32>,
    memory_calls: Cell<u32>,
    queue_calls: Cell<u32>,
    poll_device_calls: Cell<u32>,
    /// `Some` のとき、この世代でロストへ移った device を装う。
    lost: Cell<Option<u64>>,
    /// `poll_device` が返す値。
    polled: Cell<CompletionStateEx>,
    /// `Some` のとき、どの鍵の問合せにもこの値を返す。
    answer: Option<CapabilityQuery>,
}

impl Scripted {
    fn with(script: FaultScript) -> Self {
        let inner = StubDevice::new(DeviceRequest {
            backend: BackendKind::Metal,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::Shared,
        });
        Self {
            dev: FaultInjecting::new(inner, script),
            query_ex_calls: Cell::new(0),
            memory_calls: Cell::new(0),
            queue_calls: Cell::new(0),
            poll_device_calls: Cell::new(0),
            lost: Cell::new(None),
            polled: Cell::new(CompletionStateEx::Unknown),
            answer: None,
        }
    }

    /// どの鍵にも `query` の値を返す device。
    pub fn answering(query: CapabilityQuery) -> Self {
        let mut dev = Self::with(FaultScript::PassThrough);
        dev.answer = Some(query);
        dev
    }

    /// `feature` の問合せだけ `query` の値に差し替える device（`FaultScript::CapabilityOverride`）。
    ///
    /// ほかの鍵は内側の `StubDevice` の値のまま返る。
    pub fn overriding(feature: FeatureId, query: CapabilityQuery) -> Self {
        Self::with(FaultScript::CapabilityOverride { feature, query })
    }

    /// 何も差し込まない device。
    pub fn bare() -> Self {
        Self::with(FaultScript::PassThrough)
    }

    /// `feature` だけを能力不足にする device。
    pub fn insufficient(feature: FeatureId) -> Self {
        Self::with(FaultScript::CapabilityInsufficient {
            feature,
            required: CapabilityLevel::S2,
        })
    }

    /// 能力の取得が失敗する device。
    pub fn query_fails() -> Self {
        Self::with(FaultScript::CapabilityQueryFails)
    }

    /// 上限の表の `max_buffer_bytes` だけを差し替えた device にする
    /// （core の `FaultInjecting::with_limits_override`）。
    ///
    /// ほかの上限は内側の `StubDevice` の値のまま。`answering`・`bare` などの後に続けて使う。
    pub fn with_max_buffer_bytes(mut self, max_buffer_bytes: u64) -> Self {
        let base = *self.dev.limits();
        self.dev = self.dev.with_limits_override(LimitsTable {
            max_buffer_bytes,
            ..base
        });
        self
    }

    /// `query_ex` が呼ばれた回数。
    pub fn query_ex_calls(&self) -> u32 {
        self.query_ex_calls.get()
    }

    /// `memory` が呼ばれた回数。
    pub fn memory_calls(&self) -> u32 {
        self.memory_calls.get()
    }

    /// `queue` が呼ばれた回数。
    pub fn queue_calls(&self) -> u32 {
        self.queue_calls.get()
    }

    /// `poll_device` が呼ばれた回数。
    pub fn poll_device_calls(&self) -> u32 {
        self.poll_device_calls.get()
    }

    /// `generation` の世代でロストへ移った device にする。能力の値とほかの口は変えない。
    pub fn lose(&self, generation: u64) {
        self.lost.set(Some(generation));
    }

    /// ロストへ移さずに、`poll_device` の返す値だけを変える。
    pub fn set_polled(&self, state: CompletionStateEx) {
        self.polled.set(state);
    }
}

impl Capabilities for Scripted {
    fn limits(&self) -> &LimitsTable {
        self.dev.limits()
    }

    fn query(&self, f: FeatureId) -> CapabilityLevel {
        if let Some(q) = self.answer {
            return q.level;
        }
        self.dev.query(f)
    }

    // 既定の実装では理由が落ちるので、数えたうえで内側の値をそのまま返す。
    fn query_ex(&self, f: FeatureId) -> CapabilityQuery {
        self.query_ex_calls.set(self.query_ex_calls.get() + 1);
        if let Some(q) = self.answer {
            return q;
        }
        self.dev.query_ex(f)
    }
}

impl Device for Scripted {
    fn errors(&self) -> &fandhe_silicon_core::error_scope::ErrorRouter {
        self.dev.inner().errors()
    }

    fn internal_counters(&self) -> fandhe_silicon_core::allocator_report::InternalCounters {
        self.dev.inner().internal_counters()
    }

    fn allocator_report(&self) -> fandhe_silicon_core::allocator_report::AllocatorReport {
        self.dev.inner().allocator_report()
    }

    fn backend(&self) -> BackendKind {
        self.dev.inner().backend()
    }

    fn ownership(&self) -> &DeviceOwnership {
        self.dev.inner().ownership()
    }

    fn generation(&self) -> u64 {
        self.lost
            .get()
            .unwrap_or_else(|| self.dev.inner().generation())
    }

    fn lost_generation(&self) -> Option<u64> {
        self.lost.get()
    }

    fn poll_device(&self) -> CompletionStateEx {
        self.poll_device_calls.set(self.poll_device_calls.get() + 1);
        self.polled.get()
    }

    fn memory(&self) -> &dyn MemoryOps {
        self.memory_calls.set(self.memory_calls.get() + 1);
        self.dev.inner().memory()
    }

    fn queue(&self) -> &dyn CommandQueue {
        self.queue_calls.set(self.queue_calls.get() + 1);
        self.dev.inner().queue()
    }

    fn diagnostics(&self) -> DeviceDiagnostics {
        self.dev.inner().diagnostics()
    }
}
