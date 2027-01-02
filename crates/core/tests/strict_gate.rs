//! `STRICT_WEBGPU_COMPLIANCE` の有無で能力の問合せの答えが変わること・変わらないことを、
//! 別の crate から公開のパスだけで総当たりする（TASK-1390 の 5/6 のポインタ）。
//!
//! 段階を選べる `CapabilityTable` と、固定の答えを返す `StubDevice` の両方を `StrictFeatureGate` で包む。
//! 絞られた値の期待は試験の側に字面で書き、試験対象の定数から作らない。

use fandhe_silicon_core::binding::BINDING_CAPABILITY_KEYS;
use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityEvidence, CapabilityLevel, CapabilityQuery, FeatureId,
    KeyList, LimitsTable, WEBGPU_DEVICE_PORT, WEBGPU_HANDLE_PORT, WEBGPU_PORT_UNSUPPORTED,
};
use fandhe_silicon_core::capability_extension_key::{CAPABILITY_EXTENSION_KEYS, SUBGROUP_SET_KEYS};
use fandhe_silicon_core::capability_requirement::{Requirement, check_requirements};
use fandhe_silicon_core::capability_rule::CapabilityTable;
use fandhe_silicon_core::complex::COMPLEX_CAPABILITY_KEYS;
use fandhe_silicon_core::compute_extension::COMPUTE_EXTENSION_KEYS;
use fandhe_silicon_core::debug_capability_key::DEBUG_CAPABILITY_KEYS;
use fandhe_silicon_core::device::{DeviceOwnership, DeviceRequest, Profile};
use fandhe_silicon_core::error::{ContractError, UnsupportedReason};
use fandhe_silicon_core::external_sync_key::EXTERNAL_SYNC_KEYS;
use fandhe_silicon_core::feature_key::{
    FEATURE_QUERY_KEYS, FEATURE_SHADER_F16, FEATURE_SHADER_FLOAT32_ATOMIC, FEATURE_SURFACE,
};
use fandhe_silicon_core::instance_flags::InstanceFlags;
use fandhe_silicon_core::limit_value::LIMIT_CAPABILITY_KEYS;
use fandhe_silicon_core::memory::{
    MANAGED_MEMORY_KEYS, MEMORY_HEAP, MEMORY_PLACEMENT, RESIDENCY_CAPABILITY_KEYS, UNIFIED_MEMORY,
};
use fandhe_silicon_core::out_of_bounds_access::OUT_OF_BOUNDS_ACCESS_KEYS;
use fandhe_silicon_core::pipeline_cache::PIPELINE_CACHE_CAPABILITY_KEYS;
use fandhe_silicon_core::pipeline_compile_info::PIPELINE_COMPILE_INFO_KEYS;
use fandhe_silicon_core::sampler::SAMPLER_SEPARATE_MIN_MAG_FILTER;
use fandhe_silicon_core::strict_gate::{
    STRICT_ALLOWED_FEATURES, StrictFeatureGate, is_strictly_allowed,
};
use fandhe_silicon_core::stub_device::StubDevice;
use fandhe_silicon_core::surface_extension_key::SURFACE_EXTENSION_KEYS;
use fandhe_silicon_core::texture::{
    TEXTURE_MULTISAMPLE, TEXTURE_RENDER_ATTACHMENT, TEXTURE_TRANSIENT_ATTACHMENT,
    TextureDescriptor, TextureDimension, TextureExtent, TextureUsage,
    validate_texture_capabilities, validate_texture_descriptor,
};
use fandhe_silicon_core::texture_extension_key::{SAMPLER_EXTENSION_KEYS, TEXTURE_EXTENSION_KEYS};
use fandhe_silicon_core::texture_format::TextureFormat;
use fandhe_silicon_core::thread_dispatch_key::THREAD_DISPATCH_KEYS;

const STRICT: InstanceFlags = InstanceFlags::STRICT_WEBGPU_COMPLIANCE;

/// 絞られた答え。
const GATED: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::Unsupported,
    unsupported_reason: Some(UnsupportedReason::NotSupported),
    evidence: None,
};

/// 表の既定の答え。根拠を持たせ、絞りで落ちることが見えるようにする。
const OPEN: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::S3,
    unsupported_reason: None,
    evidence: Some(CapabilityEvidence::RuntimeApi),
};

const NO_API: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::Unsupported,
    unsupported_reason: Some(UnsupportedReason::NoApi),
    evidence: None,
};

const PORT_KEYS: [FeatureId; 2] = [WEBGPU_DEVICE_PORT, WEBGPU_HANDLE_PORT];

/// 旗の組の例。空・`STRICT` だけ・全部。
fn flag_sets() -> [InstanceFlags; 3] {
    [InstanceFlags::empty(), STRICT, InstanceFlags::all()]
}

fn stub() -> StubDevice {
    StubDevice::new(DeviceRequest {
        backend: BackendKind::Vulkan,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::Shared,
    })
}

fn open_table() -> CapabilityTable {
    CapabilityTable::new()
        .with_default(OPEN)
        .with_limits(LimitsTable {
            max_buffer_bytes: 1 << 30,
            max_dispatch_dims: [65535, 65535, 64],
            max_texture_size: 8192,
        })
}

/// 機能の鍵の一覧と、一覧の外の 2 つの口の鍵。
fn all_keys() -> Vec<FeatureId> {
    let mut keys = FEATURE_QUERY_KEYS.to_vec();
    keys.extend(PORT_KEYS);
    keys
}

fn req(feature: FeatureId, required: CapabilityLevel) -> Requirement {
    Requirement { feature, required }
}

fn insufficient(
    feature: FeatureId,
    required: CapabilityLevel,
    actual: CapabilityLevel,
) -> Result<(), ContractError> {
    Err(ContractError::CapabilityInsufficient {
        feature,
        required,
        actual,
    })
}

/// 包んだ値と同じ答えを、全欄で返すことを確かめる。
fn assert_same_as_inner<C: Capabilities>(gate: &StrictFeatureGate<C>, keys: &[FeatureId]) {
    for &key in keys {
        assert_eq!(gate.query_ex(key), gate.inner().query_ex(key), "{key:?}");
        assert_eq!(gate.query(key), gate.inner().query(key), "{key:?}");
    }
}

// DEV-234
#[test]
fn allowed_set_is_18_distinct_listed_keys() {
    assert_eq!(STRICT_ALLOWED_FEATURES.len(), 18);
    for (i, key) in STRICT_ALLOWED_FEATURES.iter().enumerate() {
        assert!(FEATURE_QUERY_KEYS.contains(key), "{key:?}");
        assert!(!STRICT_ALLOWED_FEATURES[..i].contains(key), "{key:?}");
        assert!(is_strictly_allowed(*key), "{key:?}");
    }
    assert_eq!(FEATURE_QUERY_KEYS.len(), 79);
    let outside = FEATURE_QUERY_KEYS
        .iter()
        .filter(|k| !is_strictly_allowed(**k))
        .count();
    assert_eq!(outside, 61);
}

// DEV-234
#[test]
fn without_flags_every_answer_is_the_inner_answer() {
    let keys = all_keys();
    assert_eq!(keys.len(), 81);
    assert_same_as_inner(
        &StrictFeatureGate::new(stub(), InstanceFlags::empty()),
        &keys,
    );
    assert_same_as_inner(
        &StrictFeatureGate::new(open_table(), InstanceFlags::empty()),
        &keys,
    );
}

// DEV-234
#[test]
fn strict_keeps_18_keys_and_gates_the_other_61() {
    let gate = StrictFeatureGate::new(open_table(), STRICT);
    let (mut kept, mut gated) = (0, 0);
    for &key in FEATURE_QUERY_KEYS {
        if is_strictly_allowed(key) {
            kept += 1;
            assert_eq!(gate.query_ex(key), OPEN, "{key:?}");
            assert_eq!(gate.query(key), CapabilityLevel::S3, "{key:?}");
        } else {
            gated += 1;
            assert_eq!(gate.query_ex(key), GATED, "{key:?}");
            assert_eq!(gate.query(key), CapabilityLevel::Unsupported, "{key:?}");
        }
    }
    assert_eq!((kept, gated), (18, 61));
    let listed = gate.query_list(KeyList::Features);
    assert_eq!(listed.len(), 79);
    for (key, answer) in listed {
        let want = if is_strictly_allowed(key) {
            OPEN
        } else {
            GATED
        };
        assert_eq!(answer, want, "{key:?}");
    }

    let stub_gate = StrictFeatureGate::new(stub(), STRICT);
    for &key in FEATURE_QUERY_KEYS {
        let want = if is_strictly_allowed(key) {
            stub_gate.inner().query_ex(key)
        } else {
            GATED
        };
        assert_eq!(stub_gate.query_ex(key), want, "{key:?}");
    }
}

// DEV-234
#[test]
fn strict_query_level_matches_query_ex_level() {
    let keys = all_keys();
    for flags in flag_sets() {
        let on_stub = StrictFeatureGate::new(stub(), flags);
        let on_table = StrictFeatureGate::new(open_table(), flags);
        for &key in &keys {
            assert_eq!(on_stub.query(key), on_stub.query_ex(key).level, "{key:?}");
            assert_eq!(on_table.query(key), on_table.query_ex(key).level, "{key:?}");
        }
    }
}

// DEV-234
#[test]
fn strict_leaves_port_keys_unchanged() {
    let gate = StrictFeatureGate::new(stub(), STRICT);
    for key in PORT_KEYS {
        assert_eq!(gate.query_ex(key), WEBGPU_PORT_UNSUPPORTED, "{key:?}");
        assert_eq!(gate.query(key), CapabilityLevel::Unsupported, "{key:?}");
    }
}

// DEV-234
#[test]
fn the_other_seven_flags_change_nothing() {
    let others = InstanceFlags::all().difference(STRICT);
    assert_eq!(others.bits().count_ones(), 7);
    let keys = all_keys();
    let plain_stub = StrictFeatureGate::new(stub(), InstanceFlags::empty());
    let plain_table = StrictFeatureGate::new(open_table(), InstanceFlags::empty());
    let flagged_stub = StrictFeatureGate::new(stub(), others);
    let flagged_table = StrictFeatureGate::new(open_table(), others);
    for &key in &keys {
        assert_eq!(
            flagged_stub.query_ex(key),
            plain_stub.query_ex(key),
            "{key:?}"
        );
        assert_eq!(
            flagged_table.query_ex(key),
            plain_table.query_ex(key),
            "{key:?}"
        );
        assert_eq!(flagged_table.query_ex(key), OPEN, "{key:?}");
    }
}

/// 上限・downlevel・形式の答えが包んだ値と同じことを確かめる。
fn assert_non_feature_answers_forwarded<C: Capabilities>(gate: &StrictFeatureGate<C>) {
    assert_eq!(gate.limits(), gate.inner().limits());
    for list in [KeyList::Limits, KeyList::Downlevel, KeyList::TextureFormats] {
        assert_eq!(
            gate.query_list(list),
            gate.inner().query_list(list),
            "{list:?}"
        );
        for &key in list.keys() {
            assert_eq!(gate.query_ex(key), gate.inner().query_ex(key), "{key:?}");
            assert_eq!(gate.query(key), gate.inner().query(key), "{key:?}");
        }
    }
    for &format in TextureFormat::all() {
        assert_eq!(
            gate.texture_format_features(format),
            gate.inner().texture_format_features(format),
            "{format:?}"
        );
    }
}

// DEV-234
#[test]
fn limits_downlevel_and_formats_do_not_depend_on_flags() {
    for flags in flag_sets() {
        assert_non_feature_answers_forwarded(&StrictFeatureGate::new(stub(), flags));
        let table = StrictFeatureGate::new(open_table(), flags);
        assert_non_feature_answers_forwarded(&table);
        assert_eq!(table.limits().max_texture_size, 8192);
        assert_eq!(table.query_list(KeyList::Limits)[0].1, OPEN);
        assert_eq!(
            table
                .texture_format_features(TextureFormat::all()[0])
                .format_query(),
            OPEN
        );
    }
}

// DEV-234
#[test]
fn strict_rejects_requirements_outside_the_set() {
    let plain = StrictFeatureGate::new(open_table(), InstanceFlags::empty());
    let strict = StrictFeatureGate::new(open_table(), STRICT);
    let (mut outside, mut inside) = (Vec::new(), Vec::new());
    for &key in FEATURE_QUERY_KEYS {
        if is_strictly_allowed(key) {
            inside.push(key);
        } else {
            outside.push(key);
        }
    }
    assert_eq!((inside.len(), outside.len()), (18, 61));

    for &key in &outside {
        let r = [req(key, CapabilityLevel::S1)];
        assert_eq!(check_requirements(&plain, &r), Ok(()), "{key:?}");
        assert_eq!(
            check_requirements(&strict, &r),
            insufficient(key, CapabilityLevel::S1, CapabilityLevel::Unsupported),
            "{key:?}"
        );
    }
    for &key in &inside {
        let r = [req(key, CapabilityLevel::S1)];
        assert_eq!(check_requirements(&strict, &r), Ok(()), "{key:?}");
    }

    let mixed = [
        req(inside[0], CapabilityLevel::S1),
        req(outside[3], CapabilityLevel::S1),
        req(outside[1], CapabilityLevel::S1),
    ];
    assert_eq!(check_requirements(&plain, &mixed), Ok(()));
    assert_eq!(
        check_requirements(&strict, &mixed),
        insufficient(
            outside[3],
            CapabilityLevel::S1,
            CapabilityLevel::Unsupported
        )
    );
}

// DEV-234
#[test]
fn already_unsupported_keys_become_not_supported() {
    let table = || {
        open_table()
            .with(FEATURE_SHADER_FLOAT32_ATOMIC, NO_API)
            .with(FEATURE_SHADER_F16, NO_API)
    };
    assert!(!is_strictly_allowed(FEATURE_SHADER_FLOAT32_ATOMIC));
    assert!(is_strictly_allowed(FEATURE_SHADER_F16));

    let plain = StrictFeatureGate::new(table(), InstanceFlags::empty());
    assert_eq!(plain.query_ex(FEATURE_SHADER_FLOAT32_ATOMIC), NO_API);
    assert_eq!(plain.query_ex(FEATURE_SHADER_F16), NO_API);

    let strict = StrictFeatureGate::new(table(), STRICT);
    assert_eq!(strict.query_ex(FEATURE_SHADER_FLOAT32_ATOMIC), GATED);
    assert_eq!(strict.query_ex(FEATURE_SHADER_F16), NO_API);
    assert_eq!(
        strict.query(FEATURE_SHADER_FLOAT32_ATOMIC),
        CapabilityLevel::Unsupported
    );
}

/// 公開の 17 の鍵の一覧と `UNIFIED_MEMORY`・`MEMORY_PLACEMENT`・`MEMORY_HEAP` を、重なりを除いてつなぐ。
fn extension_keys() -> Vec<FeatureId> {
    let lists = [
        CAPABILITY_EXTENSION_KEYS,
        SUBGROUP_SET_KEYS,
        COMPUTE_EXTENSION_KEYS,
        BINDING_CAPABILITY_KEYS,
        DEBUG_CAPABILITY_KEYS,
        LIMIT_CAPABILITY_KEYS,
        OUT_OF_BOUNDS_ACCESS_KEYS,
        PIPELINE_CACHE_CAPABILITY_KEYS,
        PIPELINE_COMPILE_INFO_KEYS,
        RESIDENCY_CAPABILITY_KEYS,
        MANAGED_MEMORY_KEYS,
        &[UNIFIED_MEMORY, MEMORY_PLACEMENT, MEMORY_HEAP],
        SAMPLER_EXTENSION_KEYS,
        TEXTURE_EXTENSION_KEYS,
        EXTERNAL_SYNC_KEYS,
        THREAD_DISPATCH_KEYS,
        COMPLEX_CAPABILITY_KEYS,
        SURFACE_EXTENSION_KEYS,
    ];
    let mut keys = Vec::new();
    for &key in lists.into_iter().flatten() {
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    keys
}

/// どの鍵も、3 つの口が絞られた答えを返すことを確かめる。
fn assert_all_gated<C: Capabilities>(gate: &StrictFeatureGate<C>, keys: &[FeatureId]) {
    for &key in keys {
        assert_eq!(gate.query_ex(key), GATED, "{key:?}");
        assert_eq!(gate.query(key), CapabilityLevel::Unsupported, "{key:?}");
        let entries = gate.query_entries(key);
        assert_eq!(entries.key_query(), GATED, "{key:?}");
        assert!(entries.entries().is_empty(), "{key:?}");
    }
}

/// どの鍵も、3 つの口が包んだ値と同じ答えを返すことを確かめる。
fn assert_entries_and_answers_as_inner<C: Capabilities>(
    gate: &StrictFeatureGate<C>,
    keys: &[FeatureId],
) {
    assert_same_as_inner(gate, keys);
    for &key in keys {
        assert_eq!(
            gate.query_entries(key),
            gate.inner().query_entries(key),
            "{key:?}"
        );
    }
}

// DEV-234
#[test]
fn strict_gates_every_extension_key() {
    let keys = extension_keys();
    assert_eq!(keys.len(), 218);
    let count = |prefix: &str| keys.iter().filter(|k| k.0.starts_with(prefix)).count();
    assert_eq!((count("cap:"), count("feature:SUBGROUP.")), (211, 7));
    assert_all_gated(&StrictFeatureGate::new(open_table(), STRICT), &keys);
    assert_all_gated(&StrictFeatureGate::new(stub(), STRICT), &keys);
}

// DEV-234
#[test]
fn extension_keys_follow_the_inner_without_strict() {
    let keys = extension_keys();
    for flags in [
        InstanceFlags::empty(),
        InstanceFlags::all().difference(STRICT),
    ] {
        assert_entries_and_answers_as_inner(&StrictFeatureGate::new(open_table(), flags), &keys);
        assert_entries_and_answers_as_inner(&StrictFeatureGate::new(stub(), flags), &keys);
    }
}

/// 旗があっても包んだ値のまま返る、許可の集合の外の鍵。
const KEPT_KEYS: [FeatureId; 5] = [
    FEATURE_SURFACE,
    TEXTURE_RENDER_ATTACHMENT,
    TEXTURE_TRANSIENT_ATTACHMENT,
    TEXTURE_MULTISAMPLE,
    SAMPLER_SEPARATE_MIN_MAG_FILTER,
];

// DEV-234
#[test]
fn strict_keeps_surface_and_texture_usage_keys() {
    for key in KEPT_KEYS {
        assert!(!is_strictly_allowed(key), "{key:?}");
    }
    let table = StrictFeatureGate::new(open_table(), STRICT);
    assert_entries_and_answers_as_inner(&table, &KEPT_KEYS);
    assert_entries_and_answers_as_inner(&StrictFeatureGate::new(stub(), STRICT), &KEPT_KEYS);
    for key in KEPT_KEYS {
        assert_eq!(table.query_ex(key), OPEN, "{key:?}");
    }
}

/// 2 次元・16x16・1 層・mip 1 の `Rgba8Unorm` の記述子。
fn target(usage: TextureUsage, sample_count: u32) -> TextureDescriptor<'static> {
    let size = TextureExtent {
        width: 16,
        height: 16,
        depth_or_array_layers: 1,
    };
    let mut desc =
        TextureDescriptor::new(TextureDimension::D2, size, TextureFormat::Rgba8Unorm, usage);
    desc.sample_count = sample_count;
    desc
}

// DEV-234
#[test]
fn strict_does_not_change_texture_creation_checks() {
    let descriptors = [
        target(TextureUsage::RENDER_ATTACHMENT, 1),
        target(
            TextureUsage::TRANSIENT_ATTACHMENT | TextureUsage::RENDER_ATTACHMENT,
            1,
        ),
        target(TextureUsage::RENDER_ATTACHMENT, 4),
    ];
    let tables = || {
        std::iter::once(open_table()).chain(
            [
                TEXTURE_RENDER_ATTACHMENT,
                TEXTURE_TRANSIENT_ATTACHMENT,
                TEXTURE_MULTISAMPLE,
            ]
            .map(|key| open_table().with(key, NO_API)),
        )
    };
    for d in &descriptors {
        assert_eq!(
            validate_texture_descriptor(d, 8192, 8192, 2048, 256),
            Ok(()),
            "{d:?}"
        );
        for (i, (plain, strict)) in tables().zip(tables()).enumerate() {
            let plain = StrictFeatureGate::new(plain, InstanceFlags::empty());
            let strict = StrictFeatureGate::new(strict, STRICT);
            assert_eq!(
                validate_texture_capabilities(d, &strict),
                validate_texture_capabilities(d, &plain),
                "table {i}: {d:?}"
            );
        }
    }
}

// DEV-234
#[test]
fn strict_rejects_requirements_on_extension_keys() {
    let plain = StrictFeatureGate::new(open_table(), InstanceFlags::empty());
    let strict = StrictFeatureGate::new(open_table(), STRICT);
    for key in extension_keys() {
        let r = [req(key, CapabilityLevel::S1)];
        assert_eq!(check_requirements(&plain, &r), Ok(()), "{key:?}");
        assert_eq!(
            check_requirements(&strict, &r),
            insufficient(key, CapabilityLevel::S1, CapabilityLevel::Unsupported),
            "{key:?}"
        );
    }
}
