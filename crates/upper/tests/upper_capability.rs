//! 上の層の能力・上限・情報の問合せが、下の層の同名の操作だけを 1 回呼び、答えを変えずに返すことの統合テスト（TASK-2390）。
//!
//! 下の層の役は `Lower`。呼ばれた操作を全部記録するので、上の層が背後実装の種類や名前を見に行けば記録に出る。

use std::sync::Mutex;

use fandhe_silicon_core::allocator_report::{AllocatorReport, InternalCounters};
use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityEvidence, CapabilityLevel, CapabilityQuery, FeatureId,
    KeyList, LimitsTable,
};
use fandhe_silicon_core::device::{Device, DeviceDiagnostics, DeviceOwnership};
use fandhe_silicon_core::error::UnsupportedReason;
use fandhe_silicon_core::error_scope::ErrorRouter;
use fandhe_silicon_core::execution::CommandQueue;
use fandhe_silicon_core::limit_value::{LimitValue, LimitValueQuery, XLIMIT_SIMD_WIDTH};
use fandhe_silicon_core::memory::MemoryOps;
use fandhe_silicon_core::texture_format::TextureFormat;
use fandhe_silicon_core::texture_format_features::{TextureFormatFeature, TextureFormatFeatures};
use fandhe_silicon_core::value_key::ValueKey;
use fandhe_silicon_upper::UpperDevice;

const KEY: FeatureId = FeatureId("example:key");

const BACKENDS: [BackendKind; 5] = [
    BackendKind::Metal,
    BackendKind::Vulkan,
    BackendKind::Cuda,
    BackendKind::Dx12Compute,
    BackendKind::Gl,
];

/// 下の層が呼ばれた操作と、受けた引数。
#[derive(Debug, Clone, Copy, PartialEq)]
enum Call {
    Query(FeatureId),
    QueryEx(FeatureId),
    QueryList(KeyList),
    TextureFormatFeatures(TextureFormat),
    Limits,
    QueryValue(ValueKey),
    Diagnostics,
    Backend,
}

const fn answer(
    level: CapabilityLevel,
    unsupported_reason: Option<UnsupportedReason>,
    evidence: Option<CapabilityEvidence>,
) -> CapabilityQuery {
    CapabilityQuery {
        level,
        unsupported_reason,
        evidence,
    }
}

/// 操作ごとに食い違う値を返す能力。別の操作の答えを使えば値がずれる。
struct Scripted {
    level: CapabilityLevel,
    query: CapabilityQuery,
    list: Vec<(FeatureId, CapabilityQuery)>,
    format: TextureFormatFeatures,
    limits: LimitsTable,
    value: LimitValueQuery,
}

impl Default for Scripted {
    fn default() -> Self {
        let field = Some(CapabilityEvidence::FieldRecord);
        let probe = Some(CapabilityEvidence::ProbeCompile);
        Self {
            level: CapabilityLevel::S1,
            query: answer(CapabilityLevel::S5, None, field),
            list: vec![
                (KEY, answer(CapabilityLevel::S0, None, None)),
                (
                    FeatureId("example:other"),
                    answer(
                        CapabilityLevel::Unsupported,
                        Some(UnsupportedReason::Undocumented),
                        probe,
                    ),
                ),
            ],
            format: TextureFormatFeatures::new(
                answer(CapabilityLevel::S3, None, probe),
                &[(
                    TextureFormatFeature::Filterable,
                    answer(CapabilityLevel::S4, None, field),
                )],
            )
            .expect("format"),
            limits: LimitsTable {
                max_buffer_bytes: 11,
                max_dispatch_dims: [22, 33, 44],
                max_texture_size: 55,
            },
            value: LimitValueQuery::with_value(CapabilityLevel::S6, field, LimitValue::Integer(66))
                .expect("value"),
        }
    }
}

impl Capabilities for Scripted {
    fn query(&self, _: FeatureId) -> CapabilityLevel {
        self.level
    }

    fn query_ex(&self, _: FeatureId) -> CapabilityQuery {
        self.query
    }

    fn query_list(&self, _: KeyList) -> Vec<(FeatureId, CapabilityQuery)> {
        self.list.clone()
    }

    fn texture_format_features(&self, _: TextureFormat) -> TextureFormatFeatures {
        self.format
    }

    fn limits(&self) -> &LimitsTable {
        &self.limits
    }

    fn query_value(&self, _: ValueKey) -> LimitValueQuery {
        self.value
    }
}

/// 下の層の役。能力の問合せは `caps` へ渡し、呼ばれた操作を記録する。
struct Lower<C> {
    caps: C,
    backend: BackendKind,
    diagnostics: DeviceDiagnostics,
    calls: Mutex<Vec<Call>>,
}

impl<C> Lower<C> {
    fn new(caps: C) -> Self {
        Self {
            caps,
            backend: BackendKind::Metal,
            diagnostics: DeviceDiagnostics {
                adapter_name: "Example Adapter".into(),
                backend_name: "example",
            },
            calls: Mutex::default(),
        }
    }

    fn record(&self, call: Call) {
        self.calls.lock().unwrap().push(call);
    }

    /// 前に取り出した後の記録。
    fn taken(&self) -> Vec<Call> {
        std::mem::take(&mut *self.calls.lock().unwrap())
    }
}

impl<C: Capabilities> Capabilities for Lower<C> {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.record(Call::Query(feature));
        self.caps.query(feature)
    }

    fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
        self.record(Call::QueryEx(feature));
        self.caps.query_ex(feature)
    }

    fn query_list(&self, list: KeyList) -> Vec<(FeatureId, CapabilityQuery)> {
        self.record(Call::QueryList(list));
        self.caps.query_list(list)
    }

    fn texture_format_features(&self, format: TextureFormat) -> TextureFormatFeatures {
        self.record(Call::TextureFormatFeatures(format));
        self.caps.texture_format_features(format)
    }

    fn limits(&self) -> &LimitsTable {
        self.record(Call::Limits);
        self.caps.limits()
    }

    fn query_value(&self, key: ValueKey) -> LimitValueQuery {
        self.record(Call::QueryValue(key));
        self.caps.query_value(key)
    }
}

impl<C: Capabilities + 'static> Device for Lower<C> {
    fn backend(&self) -> BackendKind {
        self.record(Call::Backend);
        self.backend
    }

    fn diagnostics(&self) -> DeviceDiagnostics {
        self.record(Call::Diagnostics);
        self.diagnostics.clone()
    }

    fn ownership(&self) -> &DeviceOwnership {
        unreachable!()
    }

    fn generation(&self) -> u64 {
        unreachable!()
    }

    fn memory(&self) -> &dyn MemoryOps {
        unreachable!()
    }

    fn queue(&self) -> &dyn CommandQueue {
        unreachable!()
    }

    fn errors(&self) -> &ErrorRouter {
        unreachable!()
    }

    fn internal_counters(&self) -> InternalCounters {
        unreachable!()
    }

    fn allocator_report(&self) -> AllocatorReport {
        unreachable!()
    }
}

#[test]
fn each_query_calls_the_same_operation_once_and_returns_its_value() {
    let expected = Scripted::default();
    let lower = Lower::new(Scripted::default());
    let upper = UpperDevice::new(&lower);
    assert_eq!(lower.taken(), []);

    assert_eq!(upper.query(KEY), expected.level);
    assert_eq!(lower.taken(), [Call::Query(KEY)]);

    assert_eq!(upper.query_ex(KEY), expected.query);
    assert_eq!(lower.taken(), [Call::QueryEx(KEY)]);

    assert_eq!(upper.query_list(KeyList::Limits), expected.list);
    assert_eq!(lower.taken(), [Call::QueryList(KeyList::Limits)]);

    let format = TextureFormat::Rgba8Unorm;
    assert_eq!(upper.texture_format_features(format), expected.format);
    assert_eq!(lower.taken(), [Call::TextureFormatFeatures(format)]);

    assert_eq!(*upper.limits(), expected.limits);
    assert_eq!(lower.taken(), [Call::Limits]);

    assert_eq!(upper.query_value(XLIMIT_SIMD_WIDTH), expected.value);
    assert_eq!(lower.taken(), [Call::QueryValue(XLIMIT_SIMD_WIDTH)]);
}

#[test]
fn limits_borrow_outlives_the_wrapper() {
    let lower = Lower::new(Scripted::default());
    let limits = UpperDevice::new(&lower).limits();
    assert!(std::ptr::eq(limits, Capabilities::limits(&lower)));
}

#[test]
fn diagnostics_calls_the_device_once_and_returns_both_fields() {
    let lower = Lower::new(Scripted::default());
    let diagnostics = UpperDevice::new(&lower).diagnostics();
    assert_eq!(lower.taken(), [Call::Diagnostics]);
    assert_eq!(diagnostics.adapter_name, "Example Adapter");
    assert_eq!(diagnostics.backend_name, "example");
}

#[test]
fn backend_calls_the_device_once_and_returns_every_kind() {
    let mut lower = Lower::new(Scripted::default());
    for backend in BACKENDS {
        lower.backend = backend;
        assert_eq!(UpperDevice::new(&lower).backend(), backend);
        assert_eq!(lower.taken(), [Call::Backend]);
    }
}
