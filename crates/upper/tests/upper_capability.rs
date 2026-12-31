//! 上の層の能力・上限・情報の問合せが、下の層の同名の操作だけを 1 回呼び、答えを変えずに返すことの統合テスト（TASK-2390）。
//!
//! 下の層の役は `Lower` で、device と adapter のどちらとしても渡せる。呼ばれた操作を全部記録するので、上の層が背後実装の種類や名前を見に行けば記録に出る。

use std::sync::Mutex;

use fandhe_silicon_core::adapter::{AdapterInfo, DeviceType, InfoValue};
use fandhe_silicon_core::allocator_report::{AllocatorReport, InternalCounters};
use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityEvidence, CapabilityLevel, CapabilityQuery, FeatureId,
    KeyList, LimitsTable,
};
use fandhe_silicon_core::capability_rule::CapabilityTable;
use fandhe_silicon_core::device::{Device, DeviceDiagnostics, DeviceOwnership, DeviceRequest};
use fandhe_silicon_core::error::UnsupportedReason;
use fandhe_silicon_core::error_scope::ErrorRouter;
use fandhe_silicon_core::execution::CommandQueue;
use fandhe_silicon_core::fault::decorator::{FaultInjecting, FaultScript};
use fandhe_silicon_core::instance::{Adapter, RequestDeviceCallback};
use fandhe_silicon_core::limit_value::{
    __BACKEND_ARRAY_LAYOUT_CONSTRAINTS, LimitValue, LimitValueQuery, UNLISTED_LIMIT_VALUE_QUERY,
    XLIMIT_SIMD_WIDTH, XLIMIT_VALUE_KEYS,
};
use fandhe_silicon_core::memory::MemoryOps;
use fandhe_silicon_core::texture_format::TextureFormat;
use fandhe_silicon_core::texture_format_features::{TextureFormatFeature, TextureFormatFeatures};
use fandhe_silicon_core::texture_format_key::TEXFORMAT_R8_UNORM;
use fandhe_silicon_core::value_key::{LIMIT_VALUE_KEYS, ValueKey};
use fandhe_silicon_upper::{UpperAdapter, UpperDevice};

const KEY: FeatureId = FeatureId("example:key");
const OTHER: FeatureId = FeatureId("example:other");

const BACKENDS: [BackendKind; 5] = [
    BackendKind::Metal,
    BackendKind::Vulkan,
    BackendKind::Cuda,
    BackendKind::Dx12Compute,
    BackendKind::Gl,
];

const LEVELS: [CapabilityLevel; 8] = [
    CapabilityLevel::S0,
    CapabilityLevel::S1,
    CapabilityLevel::S2,
    CapabilityLevel::S3,
    CapabilityLevel::S4,
    CapabilityLevel::S5,
    CapabilityLevel::S6,
    CapabilityLevel::Unsupported,
];

const KEY_LISTS: [KeyList; 4] = [
    KeyList::Features,
    KeyList::Downlevel,
    KeyList::Limits,
    KeyList::TextureFormats,
];

const EVIDENCES: [Option<CapabilityEvidence>; 7] = [
    None,
    Some(CapabilityEvidence::RuntimeApi),
    Some(CapabilityEvidence::StaticVendorTable),
    Some(CapabilityEvidence::ProbeCompile),
    Some(CapabilityEvidence::ImplementationLedger),
    Some(CapabilityEvidence::FieldRecord),
    Some(CapabilityEvidence::PerformanceComparison),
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

/// `table` がどの鍵にも返す値。
const OPEN: CapabilityQuery = answer(
    CapabilityLevel::S2,
    None,
    Some(CapabilityEvidence::RuntimeApi),
);

const TABLE_LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: 1000,
    max_dispatch_dims: [200, 300, 400],
    max_texture_size: 500,
};

/// どの鍵も使える能力の表。
fn table() -> CapabilityTable {
    CapabilityTable::new()
        .with_default(OPEN)
        .with_limits(TABLE_LIMITS)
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
                    OTHER,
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

#[test]
fn query_and_query_ex_keep_every_level() {
    for (i, &level) in LEVELS.iter().enumerate() {
        // 2 つの操作にはいつも違う段階を持たせる。
        let query = answer(LEVELS[(i + 1) % LEVELS.len()], None, None);
        let lower = Lower::new(Scripted {
            level,
            query,
            ..Scripted::default()
        });
        on_both(&lower, |layer, upper| {
            assert_eq!(upper.query(KEY), level, "{layer}");
            assert_eq!(upper.query_ex(KEY), query, "{layer}");
            assert_eq!(
                lower.taken(),
                [Call::Query(KEY), Call::QueryEx(KEY)],
                "{layer}"
            );
        });
    }
}

#[test]
fn query_list_passes_every_list() {
    let expected = Scripted::default().list;
    let lower = Lower::new(Scripted::default());
    on_both(&lower, |layer, upper| {
        for list in KEY_LISTS {
            assert_eq!(upper.query_list(list), expected, "{layer}");
            assert_eq!(lower.taken(), [Call::QueryList(list)], "{layer}");
        }
    });
}

#[test]
fn texture_format_features_passes_every_format() {
    let expected = Scripted::default().format;
    let lower = Lower::new(Scripted::default());
    on_both(&lower, |layer, upper| {
        for &format in TextureFormat::all() {
            assert_eq!(upper.texture_format_features(format), expected, "{layer}");
            assert_eq!(
                lower.taken(),
                [Call::TextureFormatFeatures(format)],
                "{layer}"
            );
        }
    });
}

/// 6 つの問合せの答え。
#[derive(Debug, PartialEq)]
struct Answers {
    level: CapabilityLevel,
    query: CapabilityQuery,
    lists: Vec<Vec<(FeatureId, CapabilityQuery)>>,
    format: TextureFormatFeatures,
    limits: LimitsTable,
    value: LimitValueQuery,
}

fn answers(upper: &dyn Upper) -> Answers {
    Answers {
        level: upper.query(KEY),
        query: upper.query_ex(KEY),
        lists: KEY_LISTS.map(|list| upper.query_list(list)).to_vec(),
        format: upper.texture_format_features(TextureFormat::R8Unorm),
        limits: *upper.limits(),
        value: upper.query_value(XLIMIT_SIMD_WIDTH),
    }
}

#[test]
fn same_table_gives_the_same_answers_for_every_backend_and_name() {
    let mut seen = Vec::new();
    for backend in BACKENDS {
        for (name, vendor) in [
            ("Example Adapter", 0x0001),
            ("NVIDIA GeForce RTX 4090", 0x10de),
            ("Apple M1", 0x106b),
            ("AMD Radeon RX 7900 XTX", 0x1002),
            ("", 0),
        ] {
            let mut lower = Lower::new(table());
            lower.backend = backend;
            lower.diagnostics.adapter_name = name.into();
            lower.info = AdapterInfo::new(backend, DeviceType::DiscreteGpu);
            lower.info.name = InfoValue::Known(name.into());
            lower.info.vendor = InfoValue::Known(vendor);
            for upper in [
                &UpperDevice::new(&lower) as &dyn Upper,
                &UpperAdapter::new(&lower),
            ] {
                seen.push(answers(upper));
                let calls = lower.taken();
                assert!(
                    !calls
                        .iter()
                        .any(|c| matches!(c, Call::Diagnostics | Call::Backend | Call::Info)),
                    "{calls:?}"
                );
            }
        }
    }
    assert_eq!(seen[0].query, OPEN);
    assert_eq!(seen[0].limits, TABLE_LIMITS);
    for other in &seen[1..] {
        assert_eq!(other, &seen[0]);
    }
}

#[test]
fn capture_failure_stays_s0_in_every_query() {
    const FAILED: CapabilityQuery = answer(CapabilityLevel::S0, None, None);
    let lower = Lower::new(FaultInjecting::new(
        table(),
        FaultScript::CapabilityQueryFails,
    ));
    on_both(&lower, |layer, upper| {
        assert_eq!(upper.query(KEY), CapabilityLevel::S0, "{layer}");
        assert_eq!(upper.query_ex(KEY), FAILED, "{layer}");
        for list in KEY_LISTS {
            let expected: Vec<_> = list.keys().iter().map(|&key| (key, FAILED)).collect();
            assert_eq!(upper.query_list(list), expected, "{layer}");
        }
        assert_eq!(
            upper.texture_format_features(TextureFormat::R8Unorm),
            TextureFormatFeatures::capture_failed(),
            "{layer}"
        );
        assert_eq!(
            upper.query_value(XLIMIT_SIMD_WIDTH),
            LimitValueQuery::capture_failed(),
            "{layer}"
        );
    });
}

/// `feature` だけが使えない下の層。
fn without(feature: FeatureId) -> Lower<FaultInjecting<CapabilityTable>> {
    Lower::new(FaultInjecting::new(
        table(),
        FaultScript::CapabilityInsufficient {
            feature,
            required: CapabilityLevel::S2,
        },
    ))
}

#[test]
fn insufficient_capability_stays_unsupported_in_every_query() {
    const REASON: UnsupportedReason = UnsupportedReason::NotSupported;
    const MISSING: CapabilityQuery = answer(CapabilityLevel::Unsupported, Some(REASON), None);

    on_both(&without(KEY), |layer, upper| {
        assert_eq!(upper.query(KEY), CapabilityLevel::Unsupported, "{layer}");
        assert_eq!(upper.query_ex(KEY), MISSING, "{layer}");
        assert_eq!(upper.query(OTHER), OPEN.level, "{layer}");
        assert_eq!(upper.query_ex(OTHER), OPEN, "{layer}");
    });

    for list in KEY_LISTS {
        let missing = list.keys()[0];
        let expected: Vec<_> = list
            .keys()
            .iter()
            .map(|&key| (key, if key == missing { MISSING } else { OPEN }))
            .collect();
        on_both(&without(missing), |layer, upper| {
            assert_eq!(upper.query_list(list), expected, "{layer}");
        });
    }

    on_both(&without(TEXFORMAT_R8_UNORM), |layer, upper| {
        let missing = upper.texture_format_features(TextureFormat::R8Unorm);
        assert_eq!(missing.format_query(), MISSING, "{layer}");
        let open = upper.texture_format_features(TextureFormat::R8Snorm);
        assert_eq!(open.format_query(), OPEN, "{layer}");
    });

    on_both(&without(FeatureId(XLIMIT_SIMD_WIDTH.0)), |layer, upper| {
        assert_eq!(
            upper.query_value(XLIMIT_SIMD_WIDTH),
            LimitValueQuery::unsupported(REASON, None),
            "{layer}"
        );
    });
}

/// `UnsupportedReason` の全部の値。背後実装を持つ値は種類ごとに並べる。
fn reasons() -> Vec<UnsupportedReason> {
    let mut reasons = vec![
        UnsupportedReason::NoApi,
        UnsupportedReason::NotSupported,
        UnsupportedReason::UnknownFeature,
        UnsupportedReason::Undocumented,
        UnsupportedReason::ProvidedByAlternative { feature: OTHER },
    ];
    for backend in BACKENDS {
        reasons.push(UnsupportedReason::ProvidedBySameGpu { backend });
        reasons.push(UnsupportedReason::RequiresBackend { backend });
    }
    reasons
}

#[test]
fn every_reason_and_evidence_stays_as_is() {
    let list = KeyList::Features;
    let key = list.keys()[0];
    let mut queries = Vec::new();
    for evidence in EVIDENCES {
        for reason in reasons() {
            let level = CapabilityLevel::Unsupported;
            queries.push(answer(level, Some(reason), evidence));
        }
        queries.push(answer(CapabilityLevel::S3, None, evidence));
    }
    for query in queries {
        let script = FaultScript::CapabilityOverride {
            feature: key,
            query,
        };
        let lower = Lower::new(FaultInjecting::new(table(), script));
        on_both(&lower, |layer, upper| {
            assert_eq!(upper.query_ex(key), query, "{layer}");
            assert_eq!(upper.query_list(list)[0], (key, query), "{layer}");
        });
    }
}

#[test]
fn limits_keep_every_value_and_the_same_reference() {
    for limits in [
        LimitsTable {
            max_buffer_bytes: 7,
            max_dispatch_dims: [6, 5, 4],
            max_texture_size: 3,
        },
        LimitsTable {
            max_buffer_bytes: u64::MAX,
            max_dispatch_dims: [u32::MAX, 0, 1],
            max_texture_size: 0,
        },
    ] {
        let caps = FaultInjecting::new(table(), FaultScript::PassThrough);
        let lower = Lower::new(caps.with_limits_override(limits));
        on_both(&lower, |layer, upper| {
            let direct = Capabilities::limits(&lower);
            assert_eq!(*upper.limits(), limits, "{layer}");
            assert!(std::ptr::eq(upper.limits(), direct), "{layer}");
        });
    }
}

#[test]
fn query_value_keeps_every_kind_of_answer() {
    let evidence = Some(CapabilityEvidence::StaticVendorTable);
    let mut answers = vec![
        LimitValueQuery::capture_failed(),
        UNLISTED_LIMIT_VALUE_QUERY,
        LimitValueQuery::unsupported(UnsupportedReason::NoApi, None),
        LimitValueQuery::unsupported(UnsupportedReason::NotSupported, evidence),
    ];
    for value in [
        LimitValue::Integer(0),
        LimitValue::Integer(u64::MAX),
        LimitValue::Extent {
            width: 3,
            height: 5,
        },
        LimitValue::Float(0.5),
        LimitValue::Unlimited,
        LimitValue::ArrayLayout(__BACKEND_ARRAY_LAYOUT_CONSTRAINTS[0].1),
    ] {
        for (level, evidence) in [(CapabilityLevel::S2, None), (CapabilityLevel::S3, evidence)] {
            answers.push(LimitValueQuery::with_value(level, evidence, value).expect("value"));
        }
    }
    for value in answers {
        let lower = Lower::new(Scripted {
            value,
            ..Scripted::default()
        });
        on_both(&lower, |layer, upper| {
            assert_eq!(upper.query_value(XLIMIT_SIMD_WIDTH), value, "{layer}");
        });
    }
}

#[test]
fn query_value_passes_every_key_and_is_not_filled_from_the_limits() {
    // 表は上限の 3 項目を持つが、値の鍵には答えない。
    let lower = Lower::new(table());
    on_both(&lower, |layer, upper| {
        for &key in LIMIT_VALUE_KEYS.iter().chain(XLIMIT_VALUE_KEYS) {
            assert_eq!(
                upper.query_value(key),
                UNLISTED_LIMIT_VALUE_QUERY,
                "{layer} {key:?}"
            );
            assert_eq!(lower.taken(), [Call::QueryValue(key)], "{layer}");
        }
    });
}

#[test]
fn diagnostics_are_not_trimmed_filled_or_matched_to_the_backend() {
    let mut lower = Lower::new(Scripted::default());
    for backend in BACKENDS {
        lower.backend = backend;
        for (adapter_name, backend_name) in
            [("", ""), (" Example (1.2.3) ", "Other"), ("example", "GL")]
        {
            lower.diagnostics = DeviceDiagnostics {
                adapter_name: adapter_name.into(),
                backend_name,
            };
            let diagnostics = UpperDevice::new(&lower).diagnostics();
            assert_eq!(diagnostics, lower.diagnostics);
        }
    }
}
