//! 表を返す能力の問合せを、device と包む型越しに別の crate から確かめる公開テスト（TASK-2496）。

use std::cell::Cell;

use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityEvidence, CapabilityLevel, CapabilityQuery, FeatureId,
    LimitsTable,
};
use fandhe_silicon_core::capability_entries::{
    CapabilityElement, CapabilityEntries, CapabilityEntry, MatrixExtensionWork, MatrixOperation,
    NumericType, NumericUsage,
};
use fandhe_silicon_core::capability_extension_key::{
    CAPABILITY_ENTRY_KEYS, CAPABILITY_EXTENSION_KEYS, SUBGROUP_SET_KEYS,
};
use fandhe_silicon_core::capability_rule::CapabilityTable;
use fandhe_silicon_core::capability_table::UNLISTED_FEATURE_QUERY;
use fandhe_silicon_core::device::{DeviceOwnership, DeviceRequest, Profile};
use fandhe_silicon_core::error::UnsupportedReason;
use fandhe_silicon_core::fault::decorator::{FaultInjecting, FaultScript};
use fandhe_silicon_core::feature_key::FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX;
use fandhe_silicon_core::instance_flags::InstanceFlags;
use fandhe_silicon_core::strict_gate::StrictFeatureGate;
use fandhe_silicon_core::stub_device::StubDevice;

/// 試験用の上限の表。値に意味は無い。
static LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: 1,
    max_dispatch_dims: [1, 1, 1],
    max_texture_size: 1,
};

const fn q(level: CapabilityLevel) -> CapabilityQuery {
    CapabilityQuery {
        level,
        unsupported_reason: None,
        evidence: None,
    }
}

const fn with_evidence(level: CapabilityLevel) -> CapabilityQuery {
    CapabilityQuery {
        level,
        unsupported_reason: None,
        evidence: Some(CapabilityEvidence::RuntimeApi),
    }
}

const fn unsupported(reason: UnsupportedReason) -> CapabilityQuery {
    CapabilityQuery {
        level: CapabilityLevel::Unsupported,
        unsupported_reason: Some(reason),
        evidence: None,
    }
}

/// 規則を字面で書いた、旗で絞られた鍵の単位の値。
const GATED_VALUE: CapabilityQuery = unsupported(UnsupportedReason::NotSupported);

const NUMERIC: CapabilityElement = CapabilityElement::Numeric {
    numeric: NumericType::Float32,
    usage: Some(NumericUsage::Arithmetic),
};

fn matrix() -> CapabilityElement {
    let mut op = MatrixOperation::new(
        NumericType::Float16,
        NumericType::Float16,
        NumericType::Float32,
    );
    op.size = Some([16, 16, 16]);
    CapabilityElement::Matrix(op)
}

const EXTENSION: CapabilityElement = CapabilityElement::Extension(MatrixExtensionWork::Reduction);

fn rows_table() -> CapabilityEntries {
    let entries = vec![
        CapabilityEntry {
            element: NUMERIC,
            query: q(CapabilityLevel::S1),
        },
        CapabilityEntry {
            element: matrix(),
            query: with_evidence(CapabilityLevel::S4),
        },
        CapabilityEntry {
            element: EXTENSION,
            query: unsupported(UnsupportedReason::NoApi),
        },
    ];
    CapabilityEntries::new(q(CapabilityLevel::S2), entries).unwrap()
}

/// `query_entries` の呼ばれた回数を数え、要素のある表を返す内側。
struct Rows(Cell<u32>);

impl Rows {
    fn new() -> Self {
        Self(Cell::new(0))
    }

    fn calls(&self) -> u32 {
        self.0.get()
    }
}

impl Capabilities for Rows {
    fn query(&self, _: FeatureId) -> CapabilityLevel {
        CapabilityLevel::S2
    }

    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }

    fn query_ex(&self, _: FeatureId) -> CapabilityQuery {
        q(CapabilityLevel::S2)
    }

    fn query_entries(&self, _: FeatureId) -> CapabilityEntries {
        self.0.set(self.0.get() + 1);
        rows_table()
    }
}

fn backends() -> [BackendKind; 5] {
    [
        BackendKind::Metal,
        BackendKind::Vulkan,
        BackendKind::Cuda,
        BackendKind::Dx12Compute,
        BackendKind::Gl,
    ]
}

fn profiles() -> [Profile; 3] {
    [Profile::CpuOnly, Profile::ComputeOnly, Profile::Graphics]
}

fn stub(backend: BackendKind, profile: Profile) -> StubDevice {
    StubDevice::new(DeviceRequest {
        backend,
        profile,
        ownership: DeviceOwnership::Shared,
    })
}

fn all_keys() -> Vec<FeatureId> {
    SUBGROUP_SET_KEYS
        .iter()
        .chain(CAPABILITY_EXTENSION_KEYS.iter())
        .copied()
        .collect()
}

fn assert_key_only<D: Capabilities + ?Sized>(device: &D, key: FeatureId) {
    let entries = device.query_entries(key);
    assert_eq!(entries.key_query(), device.query_ex(key), "{key:?}");
    assert!(entries.entries().is_empty(), "{key:?}");
}

#[test]
fn default_entries_key_query_matches_query_ex() {
    let keys = all_keys();
    // 段階を鍵の位置で回し、同じ値ばかりにしない。
    let values = [
        q(CapabilityLevel::S1),
        q(CapabilityLevel::S2),
        with_evidence(CapabilityLevel::S3),
        with_evidence(CapabilityLevel::S4),
        with_evidence(CapabilityLevel::S5),
        with_evidence(CapabilityLevel::S6),
        unsupported(UnsupportedReason::NoApi),
        unsupported(UnsupportedReason::NotSupported),
    ];
    let mut table = CapabilityTable::new();
    for (i, key) in keys.iter().enumerate() {
        table = table.with(*key, values[i % values.len()]);
    }
    for key in &keys {
        assert_key_only(&table, *key);
    }
    for backend in backends() {
        for profile in profiles() {
            let device = stub(backend, profile);
            for key in &keys {
                assert_key_only(&device, *key);
            }
        }
    }
}

#[test]
fn overridden_entries_are_visible_through_dyn() {
    let rows = Rows::new();
    let dev: &dyn Capabilities = &rows;
    let entries = dev.query_entries(CAPABILITY_ENTRY_KEYS[0]);
    assert_eq!(rows.calls(), 1);
    assert_eq!(entries.key_query(), q(CapabilityLevel::S2));
    let got: Vec<_> = entries.entries().iter().map(|e| e.element).collect();
    assert_eq!(got, vec![NUMERIC, matrix(), EXTENSION]);
    assert_eq!(entries.element(NUMERIC), q(CapabilityLevel::S1));
    assert_eq!(
        entries.element(matrix()),
        with_evidence(CapabilityLevel::S4)
    );
    assert_eq!(
        entries.element(EXTENSION),
        unsupported(UnsupportedReason::NoApi)
    );
}

#[test]
fn strict_gate_entries_follow_flag() {
    let strict = StrictFeatureGate::new(Rows::new(), InstanceFlags::STRICT_WEBGPU_COMPLIANCE);
    let gated = strict.query_entries(FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX);
    assert_eq!(gated.key_query(), GATED_VALUE);
    assert!(gated.entries().is_empty());
    assert_eq!(strict.inner().calls(), 0);

    let open = StrictFeatureGate::new(Rows::new(), InstanceFlags::empty());
    let v = open.query_entries(FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX);
    assert_eq!(v, rows_table());
    assert_eq!(open.inner().calls(), 1);

    let gate = StrictFeatureGate::new(Rows::new(), InstanceFlags::STRICT_WEBGPU_COMPLIANCE);
    for key in CAPABILITY_ENTRY_KEYS {
        let v = gate.query_entries(*key);
        assert_eq!(v.key_query(), GATED_VALUE, "{key:?}");
        assert!(v.entries().is_empty(), "{key:?}");
    }
    assert_eq!(gate.inner().calls(), 0);

    let gate = StrictFeatureGate::new(Rows::new(), InstanceFlags::empty());
    for key in CAPABILITY_ENTRY_KEYS {
        assert_eq!(gate.query_entries(*key), rows_table(), "{key:?}");
    }
    assert_eq!(gate.inner().calls(), 14);
}

#[test]
fn fault_injecting_entries_follow_script() {
    let target = CAPABILITY_ENTRY_KEYS[0];
    let other = CAPABILITY_ENTRY_KEYS[1];

    let fails = FaultInjecting::new(Rows::new(), FaultScript::CapabilityQueryFails);
    for key in CAPABILITY_ENTRY_KEYS {
        let v = fails.query_entries(*key);
        assert_eq!(v.key_query(), q(CapabilityLevel::S0), "{key:?}");
        assert!(v.entries().is_empty());
    }
    assert_eq!(fails.inner().calls(), 0);

    let forced = with_evidence(CapabilityLevel::S3);
    let over = FaultInjecting::new(
        Rows::new(),
        FaultScript::CapabilityOverride {
            feature: target,
            query: forced,
        },
    );
    let v = over.query_entries(target);
    assert_eq!(v.key_query(), forced);
    assert_eq!(v.key_query(), over.query_ex(target));
    assert!(v.entries().is_empty());
    assert_eq!(over.inner().calls(), 0);
    assert_eq!(over.query_entries(other), rows_table());
    assert_eq!(over.inner().calls(), 1);

    let insufficient = FaultInjecting::new(
        Rows::new(),
        FaultScript::CapabilityInsufficient {
            feature: target,
            required: CapabilityLevel::S2,
        },
    );
    let v = insufficient.query_entries(target);
    assert_eq!(v.key_query(), insufficient.query_ex(target));
    assert_eq!(v.key_query().level, CapabilityLevel::Unsupported);
    assert!(v.entries().is_empty());
    assert_eq!(insufficient.inner().calls(), 0);
    assert_eq!(insufficient.query_entries(other), rows_table());
    assert_eq!(insufficient.inner().calls(), 1);
}

#[test]
fn fault_injecting_invalid_override_is_capture_failed() {
    let target = CAPABILITY_ENTRY_KEYS[0];
    let invalid = [
        // 理由の無い Unsupported。
        q(CapabilityLevel::Unsupported),
        // 根拠の無い S3。
        q(CapabilityLevel::S3),
        // 理由を持つ S0。
        CapabilityQuery {
            level: CapabilityLevel::S0,
            unsupported_reason: Some(UnsupportedReason::NoApi),
            evidence: None,
        },
        // 根拠を持つ S0。
        with_evidence(CapabilityLevel::S0),
        // 理由を持つ S2。
        CapabilityQuery {
            level: CapabilityLevel::S2,
            unsupported_reason: Some(UnsupportedReason::NotSupported),
            evidence: None,
        },
    ];
    for bad in invalid {
        let fi = FaultInjecting::new(
            Rows::new(),
            FaultScript::CapabilityOverride {
                feature: target,
                query: bad,
            },
        );
        let v = fi.query_entries(target);
        assert_eq!(v, CapabilityEntries::capture_failed(), "{bad:?}");
        assert_eq!(v.key_query().level, CapabilityLevel::S0);
        assert!(v.entries().is_empty());
        assert_eq!(fi.inner().calls(), 0);
    }
}

#[test]
fn element_query_is_not_pulled_by_key_query() {
    fn check(entries: &CapabilityEntries) {
        assert_eq!(entries.key_query(), q(CapabilityLevel::S2));
        assert_eq!(
            entries.element(NUMERIC),
            unsupported(UnsupportedReason::NoApi)
        );
        assert_eq!(
            entries.element(EXTENSION),
            with_evidence(CapabilityLevel::S5)
        );
        assert_eq!(entries.element(matrix()), UNLISTED_FEATURE_QUERY);
    }

    struct Mixed;
    impl Capabilities for Mixed {
        fn query(&self, _: FeatureId) -> CapabilityLevel {
            CapabilityLevel::S2
        }
        fn limits(&self) -> &LimitsTable {
            &LIMITS
        }
        fn query_entries(&self, _: FeatureId) -> CapabilityEntries {
            let entries = vec![
                CapabilityEntry {
                    element: NUMERIC,
                    query: unsupported(UnsupportedReason::NoApi),
                },
                CapabilityEntry {
                    element: EXTENSION,
                    query: with_evidence(CapabilityLevel::S5),
                },
            ];
            CapabilityEntries::new(q(CapabilityLevel::S2), entries).unwrap()
        }
    }

    let key = CAPABILITY_ENTRY_KEYS[0];
    check(&Mixed.query_entries(key));
    let gate = StrictFeatureGate::new(Mixed, InstanceFlags::empty());
    check(&gate.query_entries(key));
    let pass = FaultInjecting::new(Mixed, FaultScript::PassThrough);
    check(&pass.query_entries(key));
}
