//! 値の問合せを、既定の実装と包む型越しに別の crate から確かめる公開テスト（TASK-2543）。

use std::cell::Cell;

use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityEvidence, CapabilityLevel, CapabilityQuery, FeatureId,
    LimitsTable,
};
use fandhe_silicon_core::device::{DeviceOwnership, DeviceRequest, Profile};
use fandhe_silicon_core::error::UnsupportedReason;
use fandhe_silicon_core::fault::decorator::{FaultInjecting, FaultScript};
use fandhe_silicon_core::instance_flags::InstanceFlags;
use fandhe_silicon_core::limit_value::{
    __BACKEND_ARRAY_LAYOUT_CONSTRAINTS, LimitValue, LimitValueQuery, UNLISTED_LIMIT_VALUE_QUERY,
    XLIMIT_VALUE_KEYS,
};
use fandhe_silicon_core::strict_gate::StrictFeatureGate;
use fandhe_silicon_core::stub_device::StubDevice;
use fandhe_silicon_core::value_key::{LIMIT_VALUE_KEYS, ValueKey};

/// 試験用の上限の表。値に意味は無い。
static LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: 1,
    max_dispatch_dims: [1, 1, 1],
    max_texture_size: 1,
};

/// `query_value` を上書きしない型。
struct Plain;

impl Capabilities for Plain {
    fn query(&self, _: FeatureId) -> CapabilityLevel {
        CapabilityLevel::S2
    }
    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }
}

/// `query_value` を上書きし、呼ばれた回数を数えて決まった値を返す型。
struct Valued {
    value: LimitValueQuery,
    calls: Cell<u32>,
}

impl Valued {
    fn new(value: LimitValueQuery) -> Self {
        Self {
            value,
            calls: Cell::new(0),
        }
    }

    fn calls(&self) -> u32 {
        self.calls.get()
    }
}

impl Capabilities for Valued {
    fn query(&self, _: FeatureId) -> CapabilityLevel {
        CapabilityLevel::S2
    }
    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }
    fn query_value(&self, _: ValueKey) -> LimitValueQuery {
        self.calls.set(self.calls.get() + 1);
        self.value
    }
}

/// 値を持つ 5 つの形（整数・幅と高さ・浮動小数・上限なし・配列の配置の制約）。
fn forms() -> [LimitValueQuery; 5] {
    [
        LimitValueQuery::with_value(CapabilityLevel::S1, None, LimitValue::Integer(64)).unwrap(),
        LimitValueQuery::with_value(
            CapabilityLevel::S2,
            None,
            LimitValue::Extent {
                width: 8,
                height: 4,
            },
        )
        .unwrap(),
        LimitValueQuery::with_value(
            CapabilityLevel::S3,
            Some(CapabilityEvidence::RuntimeApi),
            LimitValue::Float(0.5),
        )
        .unwrap(),
        LimitValueQuery::with_value(
            CapabilityLevel::S6,
            Some(CapabilityEvidence::StaticVendorTable),
            LimitValue::Unlimited,
        )
        .unwrap(),
        LimitValueQuery::with_value(
            CapabilityLevel::S2,
            None,
            LimitValue::ArrayLayout(__BACKEND_ARRAY_LAYOUT_CONSTRAINTS[0].1),
        )
        .unwrap(),
    ]
}

#[test]
fn default_query_value_is_unlisted() {
    assert_eq!(LIMIT_VALUE_KEYS.len(), 57);
    assert_eq!(XLIMIT_VALUE_KEYS.len(), 65);
    for key in LIMIT_VALUE_KEYS.iter().chain(XLIMIT_VALUE_KEYS) {
        assert_eq!(
            Plain.query_value(*key),
            UNLISTED_LIMIT_VALUE_QUERY,
            "{key:?}"
        );
    }
    let unknown = ValueKey("xlimit:not_in_list");
    assert_eq!(Plain.query_value(unknown), UNLISTED_LIMIT_VALUE_QUERY);
    let dev: &dyn Capabilities = &Plain;
    assert_eq!(dev.query_value(unknown), UNLISTED_LIMIT_VALUE_QUERY);
    assert_eq!(
        dev.query_value(LIMIT_VALUE_KEYS[0]),
        UNLISTED_LIMIT_VALUE_QUERY
    );
}

#[test]
fn overridden_query_value_is_visible_through_dyn() {
    for form in forms() {
        let valued = Valued::new(form);
        let dev: &dyn Capabilities = &valued;
        let got = dev.query_value(LIMIT_VALUE_KEYS[0]);
        assert_eq!(got, form);
        assert!(got.value().is_some());
        assert_eq!(got.value(), form.value());
        assert_eq!(valued.calls(), 1);
    }
}

#[test]
fn wrappers_forward_query_value() {
    for form in forms() {
        for key in [LIMIT_VALUE_KEYS[0], XLIMIT_VALUE_KEYS[0]] {
            let gate = StrictFeatureGate::new(Valued::new(form), InstanceFlags::empty());
            assert_eq!(gate.query_value(key), form);
            assert_eq!(gate.inner().calls(), 1);

            let fault = FaultInjecting::new(Valued::new(form), FaultScript::PassThrough);
            assert_eq!(fault.query_value(key), form);
            assert_eq!(fault.inner().calls(), 1);
        }
    }
}

fn fault(script: &FaultScript) -> FaultInjecting<Valued> {
    FaultInjecting::new(Valued::new(forms()[0]), script.clone())
}

#[test]
fn fault_injecting_query_value_follows_script() {
    let target = XLIMIT_VALUE_KEYS[0];
    let other = LIMIT_VALUE_KEYS[0];
    let feature = FeatureId(target.0);
    let inner_value = forms()[0];

    // 取得の失敗: どの鍵も取得失敗で、内側を呼ばない。
    let script = FaultScript::CapabilityQueryFails;
    for key in [target, other] {
        let dev = fault(&script);
        assert_eq!(
            dev.query_value(key),
            LimitValueQuery::capture_failed(),
            "{script:?}"
        );
        assert_eq!(dev.inner().calls(), 0, "{script:?}");
    }

    // 同じ綴りの能力不足: その鍵だけ非対応、ほかは内側へ。
    let script = FaultScript::CapabilityInsufficient {
        feature,
        required: CapabilityLevel::S2,
    };
    let dev = fault(&script);
    assert_eq!(
        dev.query_value(target),
        LimitValueQuery::unsupported(UnsupportedReason::NotSupported, None),
        "{script:?}"
    );
    assert_eq!(dev.inner().calls(), 0, "{script:?}");
    let dev = fault(&script);
    assert_eq!(dev.query_value(other), inner_value, "{script:?}");
    assert_eq!(dev.inner().calls(), 1, "{script:?}");

    // 同じ綴りの非対応の上書き: 理由と根拠をそのまま返す。
    let over = CapabilityQuery {
        level: CapabilityLevel::Unsupported,
        unsupported_reason: Some(UnsupportedReason::NoApi),
        evidence: Some(CapabilityEvidence::RuntimeApi),
    };
    let script = FaultScript::CapabilityOverride {
        feature,
        query: over,
    };
    let dev = fault(&script);
    let got = dev.query_value(target);
    assert_eq!(
        got,
        LimitValueQuery::unsupported(
            UnsupportedReason::NoApi,
            Some(CapabilityEvidence::RuntimeApi)
        ),
        "{script:?}"
    );
    assert_eq!(got.query(), over, "{script:?}");
    assert_eq!(got.query(), dev.query_ex(feature), "{script:?}");
    assert_eq!(dev.inner().calls(), 0, "{script:?}");
    let dev = fault(&script);
    assert_eq!(dev.query_value(other), inner_value, "{script:?}");
    assert_eq!(dev.inner().calls(), 1, "{script:?}");

    // 同じ綴りのそれ以外の上書き: 取得失敗で、内側を呼ばない。
    let others = [
        CapabilityQuery {
            level: CapabilityLevel::S0,
            unsupported_reason: None,
            evidence: None,
        },
        CapabilityQuery {
            level: CapabilityLevel::S2,
            unsupported_reason: None,
            evidence: None,
        },
        CapabilityQuery {
            level: CapabilityLevel::S3,
            unsupported_reason: None,
            evidence: Some(CapabilityEvidence::RuntimeApi),
        },
        CapabilityQuery {
            level: CapabilityLevel::Unsupported,
            unsupported_reason: None,
            evidence: None,
        },
    ];
    for query in others {
        let script = FaultScript::CapabilityOverride { feature, query };
        let dev = fault(&script);
        let got = dev.query_value(target);
        assert_eq!(got, LimitValueQuery::capture_failed(), "{script:?}");
        assert_eq!(got.value(), None, "{script:?}");
        assert_eq!(dev.inner().calls(), 0, "{script:?}");
    }
    let script = FaultScript::CapabilityOverride {
        feature,
        query: others[0],
    };
    assert_eq!(fault(&script).query_value(target).query(), others[0]);

    // それ以外の台本: 内側へ 1 回転送する。
    let passes = [
        FaultScript::PassThrough,
        FaultScript::CompletionUnknown,
        FaultScript::AllocationFails,
        FaultScript::RuntimeError {
            backend: BackendKind::Metal,
            detail: String::new(),
        },
    ];
    for script in passes {
        let dev = fault(&script);
        assert_eq!(dev.query_value(target), inner_value, "{script:?}");
        assert_eq!(dev.inner().calls(), 1, "{script:?}");
    }
}

/// `LIMIT_VALUE_KEYS` のうち、`query_value(k).query()` と同じ綴りの `query_ex` が食い違う鍵を返す。
fn disagreements<D: Capabilities + ?Sized>(dev: &D) -> Vec<ValueKey> {
    LIMIT_VALUE_KEYS
        .iter()
        .copied()
        .filter(|k| dev.query_value(*k).query() != dev.query_ex(FeatureId(k.0)))
        .collect()
}

/// 段階・理由・根拠の組が異なる 9 つの行。
fn rows() -> [LimitValueQuery; 9] {
    let [s1, s2, s3, s6, _] = forms();
    [
        s1,
        s2,
        s3,
        s6,
        LimitValueQuery::with_value(
            CapabilityLevel::S4,
            Some(CapabilityEvidence::ProbeCompile),
            LimitValue::Integer(7),
        )
        .unwrap(),
        LimitValueQuery::with_value(
            CapabilityLevel::S5,
            Some(CapabilityEvidence::ImplementationLedger),
            LimitValue::Integer(9),
        )
        .unwrap(),
        LimitValueQuery::unsupported(UnsupportedReason::NoApi, None),
        LimitValueQuery::unsupported(UnsupportedReason::NotSupported, None),
        LimitValueQuery::capture_failed(),
    ]
}

/// 鍵の位置で行を割り当て、能力の問合せと値の問合せの両方を 1 つの表から答える型。
struct Table;

impl Table {
    fn row(spelling: &str) -> LimitValueQuery {
        LIMIT_VALUE_KEYS
            .iter()
            .position(|k| k.0 == spelling)
            .map_or(UNLISTED_LIMIT_VALUE_QUERY, |i| rows()[i % 9])
    }
}

impl Capabilities for Table {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.query_ex(feature).level
    }
    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }
    fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
        Self::row(feature.0).query()
    }
    fn query_value(&self, key: ValueKey) -> LimitValueQuery {
        Self::row(key.0)
    }
}

#[test]
fn limit_rows_agree_on_a_table_device() {
    assert_eq!(disagreements(&Table), Vec::<ValueKey>::new());
    let dynamic: &dyn Capabilities = &Table;
    assert_eq!(disagreements(dynamic), Vec::<ValueKey>::new());
    let used: Vec<CapabilityQuery> = LIMIT_VALUE_KEYS
        .iter()
        .map(|k| Table.query_value(*k).query())
        .collect();
    for row in rows() {
        assert!(used.contains(&row.query()), "{row:?}");
    }
}

#[test]
fn limit_rows_agree_on_the_stub_device() {
    for backend in [
        BackendKind::Metal,
        BackendKind::Vulkan,
        BackendKind::Cuda,
        BackendKind::Dx12Compute,
        BackendKind::Gl,
    ] {
        for profile in [Profile::CpuOnly, Profile::ComputeOnly, Profile::Graphics] {
            let dev = StubDevice::new(DeviceRequest {
                backend,
                profile,
                ownership: DeviceOwnership::Shared,
            });
            assert_eq!(
                disagreements(&dev),
                Vec::<ValueKey>::new(),
                "{backend:?} {profile:?}"
            );
            for key in LIMIT_VALUE_KEYS {
                assert_eq!(
                    dev.query_value(*key),
                    UNLISTED_LIMIT_VALUE_QUERY,
                    "{backend:?} {profile:?} {key:?}"
                );
            }
        }
    }
}

#[test]
fn limit_rows_agree_through_wrappers() {
    for flags in [
        InstanceFlags::empty(),
        InstanceFlags::STRICT_WEBGPU_COMPLIANCE,
    ] {
        let gate = StrictFeatureGate::new(Table, flags);
        assert_eq!(disagreements(&gate), Vec::<ValueKey>::new(), "{flags:?}");
    }

    let feature = FeatureId(LIMIT_VALUE_KEYS[0].0);
    let override_query = LimitValueQuery::unsupported(
        UnsupportedReason::NoApi,
        Some(CapabilityEvidence::RuntimeApi),
    )
    .query();
    let scripts = [
        FaultScript::PassThrough,
        FaultScript::CapabilityQueryFails,
        FaultScript::CapabilityInsufficient {
            feature,
            required: CapabilityLevel::S2,
        },
        FaultScript::CapabilityOverride {
            feature,
            query: override_query,
        },
    ];
    for script in scripts {
        let dev = FaultInjecting::new(Table, script.clone());
        assert_eq!(disagreements(&dev), Vec::<ValueKey>::new(), "{script:?}");
    }
}

#[test]
fn a_disagreeing_device_is_detected() {
    let dev = Plain;
    let found = disagreements(&dev);
    assert_eq!(found.len(), 57);
    assert_eq!(found, LIMIT_VALUE_KEYS.to_vec());
}
