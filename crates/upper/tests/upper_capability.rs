//! 上の層の能力・上限・情報の問合せが、下の層の同名の操作だけを 1 回呼び、答えを変えずに返すことの統合テスト（TASK-2390）。
//!
//! 下の層の役は `Lower` で、device と adapter のどちらとしても渡せる。呼ばれた操作を全部記録するので、上の層が背後実装の種類や名前を見に行けば記録に出る。

use std::sync::Mutex;

use fandhe_silicon_core::adapter::{AdapterInfo, DeviceType};
use fandhe_silicon_core::allocator_report::{AllocatorReport, InternalCounters};
use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityEvidence, CapabilityLevel, CapabilityQuery, FeatureId,
    KeyList, LimitsTable,
};
use fandhe_silicon_core::device::{Device, DeviceDiagnostics, DeviceOwnership, DeviceRequest};
use fandhe_silicon_core::error::UnsupportedReason;
use fandhe_silicon_core::error_scope::ErrorRouter;
use fandhe_silicon_core::execution::CommandQueue;
use fandhe_silicon_core::instance::{Adapter, RequestDeviceCallback};
use fandhe_silicon_core::limit_value::{LimitValue, LimitValueQuery, XLIMIT_SIMD_WIDTH};
use fandhe_silicon_core::memory::MemoryOps;
use fandhe_silicon_core::texture_format::TextureFormat;
use fandhe_silicon_core::texture_format_features::{TextureFormatFeature, TextureFormatFeatures};
use fandhe_silicon_core::value_key::ValueKey;
use fandhe_silicon_upper::{UpperAdapter, UpperDevice};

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
    Info,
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
    info: AdapterInfo,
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
            info: AdapterInfo::new(BackendKind::Metal, DeviceType::Other),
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

impl<C: Capabilities + Send + Sync + 'static> Adapter for Lower<C> {
    fn info(&self) -> &AdapterInfo {
        self.record(Call::Info);
        &self.info
    }

    fn request_device_then(&self, _: DeviceRequest, _: RequestDeviceCallback) {
        unreachable!()
    }
}

/// 上の層の device と adapter が持つ同じ名前の問合せ。同じ照らしを両方に当てるための口。
trait Upper {
    fn query(&self, feature: FeatureId) -> CapabilityLevel;
    fn query_ex(&self, feature: FeatureId) -> CapabilityQuery;
    fn query_list(&self, list: KeyList) -> Vec<(FeatureId, CapabilityQuery)>;
    fn texture_format_features(&self, format: TextureFormat) -> TextureFormatFeatures;
    fn limits(&self) -> &LimitsTable;
    fn query_value(&self, key: ValueKey) -> LimitValueQuery;
}

macro_rules! impl_upper {
    ($upper:ident) => {
        // 型に付いた関数が trait の関数より先に選ばれるので、上の層の関数が呼ばれる。
        impl Upper for $upper<'_> {
            fn query(&self, feature: FeatureId) -> CapabilityLevel {
                $upper::query(self, feature)
            }

            fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
                $upper::query_ex(self, feature)
            }

            fn query_list(&self, list: KeyList) -> Vec<(FeatureId, CapabilityQuery)> {
                $upper::query_list(self, list)
            }

            fn texture_format_features(&self, format: TextureFormat) -> TextureFormatFeatures {
                $upper::texture_format_features(self, format)
            }

            fn limits(&self) -> &LimitsTable {
                $upper::limits(self)
            }

            fn query_value(&self, key: ValueKey) -> LimitValueQuery {
                $upper::query_value(self, key)
            }
        }
    };
}

impl_upper!(UpperDevice);
impl_upper!(UpperAdapter);

/// `lower` を device として包んだ値と adapter として包んだ値に、同じ照らしを当てる。
fn on_both<C>(lower: &Lower<C>, check: impl Fn(&str, &dyn Upper))
where
    C: Capabilities + Send + Sync + 'static,
{
    check("device", &UpperDevice::new(lower));
    check("adapter", &UpperAdapter::new(lower));
}

#[test]
fn each_query_calls_the_same_operation_once_and_returns_its_value() {
    let expected = Scripted::default();
    let lower = Lower::new(Scripted::default());
    on_both(&lower, |layer, upper| {
        assert_eq!(lower.taken(), [], "{layer}");

        assert_eq!(upper.query(KEY), expected.level, "{layer}");
        assert_eq!(lower.taken(), [Call::Query(KEY)], "{layer}");

        assert_eq!(upper.query_ex(KEY), expected.query, "{layer}");
        assert_eq!(lower.taken(), [Call::QueryEx(KEY)], "{layer}");

        let list = KeyList::Limits;
        assert_eq!(upper.query_list(list), expected.list, "{layer}");
        assert_eq!(lower.taken(), [Call::QueryList(list)], "{layer}");

        let format = TextureFormat::Rgba8Unorm;
        let features = upper.texture_format_features(format);
        assert_eq!(features, expected.format, "{layer}");
        assert_eq!(
            lower.taken(),
            [Call::TextureFormatFeatures(format)],
            "{layer}"
        );

        assert_eq!(*upper.limits(), expected.limits, "{layer}");
        assert_eq!(lower.taken(), [Call::Limits], "{layer}");

        let key = XLIMIT_SIMD_WIDTH;
        assert_eq!(upper.query_value(key), expected.value, "{layer}");
        assert_eq!(lower.taken(), [Call::QueryValue(key)], "{layer}");
    });
}

#[test]
fn limits_borrow_outlives_the_wrapper() {
    let lower = Lower::new(Scripted::default());
    let of_device = UpperDevice::new(&lower).limits();
    let of_adapter = UpperAdapter::new(&lower).limits();
    let direct = Capabilities::limits(&lower);
    assert!(std::ptr::eq(of_device, direct));
    assert!(std::ptr::eq(of_adapter, direct));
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
