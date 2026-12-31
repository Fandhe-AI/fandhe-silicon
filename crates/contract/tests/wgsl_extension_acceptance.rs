//! `enable` と `requires` の受理と拒否を、compute の検証の公開の入口に通して確かめる（TASK-1639）。
//!
//! 能力は試験用の型で決める。device・背後実装・`create_pipeline` には触れない。

mod wgsl_extension_sources;

use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityEvidence, CapabilityLevel, CapabilityQuery, FeatureId,
    LimitsTable,
};
use fandhe_silicon_core::error::{ContractError, UnsupportedReason};
use fandhe_silicon_core::limit_value::{LimitValue, LimitValueQuery, UNLISTED_LIMIT_VALUE_QUERY};
use fandhe_silicon_core::texture_format::TextureFormat;
use fandhe_silicon_core::texture_format_features::{TextureFormatFeature, TextureFormatFeatures};
use fandhe_silicon_core::value_key::{
    LIMIT_MAX_COMPUTE_INVOCATIONS_PER_WORKGROUP, LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_X,
    LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_Y, LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_Z, ValueKey,
};
use fandhe_silicon_core::wgsl::{REQUIRES_NAMES, enable_features, validate_compute_for_slots};
use wgsl_extension_sources::{
    BINDING_ARRAY_SOURCES, ENABLE_SOURCES, ENTRY, REACHED_BINDING_ARRAY_SOURCES, REQUIRES_ACCEPTED,
    REQUIRES_REFUSED, binding_array_position, insufficient_reason, requires_source,
};

static LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: u64::MAX,
    max_dispatch_dims: [u32::MAX; 3],
    max_texture_size: u32::MAX,
};

const fn at(level: CapabilityLevel) -> CapabilityQuery {
    CapabilityQuery {
        level,
        unsupported_reason: None,
        evidence: None,
    }
}

const fn refused_for(reason: UnsupportedReason) -> CapabilityQuery {
    CapabilityQuery {
        level: CapabilityLevel::Unsupported,
        unsupported_reason: Some(reason),
        evidence: None,
    }
}

const S2: CapabilityQuery = at(CapabilityLevel::S2);
const NO_API: CapabilityQuery = refused_for(UnsupportedReason::NoApi);

/// 宣言を通す段階。
const ENOUGH: [CapabilityQuery; 3] = [S2, at(CapabilityLevel::S4), at(CapabilityLevel::S6)];

/// 宣言を拒否する段階と理由。
const SHORT: [CapabilityQuery; 10] = [
    at(CapabilityLevel::S0),
    at(CapabilityLevel::S1),
    at(CapabilityLevel::Unsupported),
    NO_API,
    refused_for(UnsupportedReason::NotSupported),
    refused_for(UnsupportedReason::UnknownFeature),
    refused_for(UnsupportedReason::ProvidedBySameGpu {
        backend: BackendKind::Vulkan,
    }),
    refused_for(UnsupportedReason::RequiresBackend {
        backend: BackendKind::Vulkan,
    }),
    refused_for(UnsupportedReason::ProvidedByAlternative {
        feature: FeatureId("feature:ALTERNATIVE"),
    }),
    refused_for(UnsupportedReason::Undocumented),
];

/// `rows` にある鍵はその値を、ほかの鍵は `default` を返す。上限は、入口点の検査が引く 4 つだけを持つ。
struct Caps {
    default: CapabilityQuery,
    rows: Vec<(FeatureId, CapabilityQuery)>,
}

impl Caps {
    /// `keys` だけが `value`、ほかの鍵は `default`。
    fn new(default: CapabilityQuery, keys: &[FeatureId], value: CapabilityQuery) -> Self {
        Self {
            default,
            rows: keys.iter().map(|&key| (key, value)).collect(),
        }
    }
}

impl Capabilities for Caps {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.query_ex(feature).level
    }

    fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
        self.rows
            .iter()
            .find(|(key, _)| *key == feature)
            .map_or(self.default, |(_, query)| *query)
    }

    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }

    fn query_value(&self, key: ValueKey) -> LimitValueQuery {
        let known = [
            LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_X,
            LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_Y,
            LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_Z,
            LIMIT_MAX_COMPUTE_INVOCATIONS_PER_WORKGROUP,
        ];
        if !known.contains(&key) {
            return UNLISTED_LIMIT_VALUE_QUERY;
        }
        LimitValueQuery::with_value(
            CapabilityLevel::S2,
            Some(CapabilityEvidence::RuntimeApi),
            LimitValue::Integer(256),
        )
        .unwrap()
    }

    fn texture_format_features(&self, _: TextureFormat) -> TextureFormatFeatures {
        TextureFormatFeatures::new(
            S2,
            &[
                (TextureFormatFeature::UsageStorageBinding, S2),
                (TextureFormatFeature::StorageWriteOnly, S2),
            ],
        )
        .unwrap()
    }
}

/// 検証の結果。`Err` は拒否の `reason` の全文。
fn check(source: &str, caps: &Caps) -> Result<(), String> {
    match validate_compute_for_slots(source, ENTRY, &[], &[], caps, BackendKind::Metal) {
        Ok(ok) => {
            assert_eq!(ok.entry_point(), ENTRY);
            Ok(())
        }
        Err(failure) => match failure.to_contract_error() {
            ContractError::ArtifactRejected { kind, reason } => {
                assert_eq!(kind, "wgsl");
                Err(reason)
            }
            other => panic!("expected ArtifactRejected: {other:?}\n{source}"),
        },
    }
}

fn features(name: &str) -> &'static [FeatureId] {
    enable_features(name).unwrap_or_else(|| panic!("{name} is not an enable name"))
}

/// `keys` の全部が `query` のときの拒否の全文。
fn refusal(name: &str, keys: &[FeatureId], query: CapabilityQuery) -> Result<(), String> {
    let seen: Vec<_> = keys.iter().map(|&key| (key, query)).collect();
    Err(insufficient_reason((1, 8), name, &seen))
}

// TASK-1639: 一覧の名前は 14 で重ならず、どれも機能の鍵を持つ。
#[test]
fn enable_list_has_fourteen_names() {
    let mut names: Vec<&str> = ENABLE_SOURCES.iter().map(|e| e.name).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), 14);
    for name in names {
        let count = if name == "wgpu_binding_array" { 6 } else { 1 };
        assert_eq!(features(name).len(), count, "{name}");
    }
}

// TASK-1639: 宣言だけのソースは、名前の機能の段階だけで受理と拒否が決まる。
#[test]
fn declarations_follow_the_level() {
    for entry in &ENABLE_SOURCES {
        let (source, keys) = (entry.declaration(), features(entry.name));
        for query in ENOUGH {
            let caps = Caps::new(NO_API, keys, query);
            assert_eq!(check(&source, &caps), Ok(()), "{} {query:?}", entry.name);
        }
        for query in SHORT {
            let caps = Caps::new(S2, keys, query);
            assert_eq!(check(&source, &caps), refusal(entry.name, keys, query));
        }
    }
}

// TASK-1639: 機能を使うソースは、宣言した名前の機能だけで通り、足りなければ宣言と同じ拒否になる。
#[test]
fn usages_follow_the_level() {
    for entry in &ENABLE_SOURCES {
        let (source, keys) = (entry.usage(), features(entry.name));
        let mut needed = keys.to_vec();
        needed.extend(entry.also.iter().flat_map(|name| features(name)));
        for query in ENOUGH {
            let caps = Caps::new(NO_API, &needed, query);
            assert_eq!(check(&source, &caps), Ok(()), "{} {query:?}", entry.name);
        }
        for query in SHORT {
            let caps = Caps::new(S2, keys, query);
            assert_eq!(check(&source, &caps), refusal(entry.name, keys, query));
        }
    }
}

// TASK-1639: `wgpu_binding_array` の宣言は、6 つの機能のどれか 1 つで通る。
#[test]
fn one_feature_is_enough_for_the_binding_array_declaration() {
    let name = "wgpu_binding_array";
    let entry = ENABLE_SOURCES.iter().find(|e| e.name == name).unwrap();
    for &key in features(name) {
        let caps = Caps::new(NO_API, &[key], S2);
        assert_eq!(check(&entry.declaration(), &caps), Ok(()), "{key:?}");
    }
}

// TASK-1639: 宣言が通っても、変数の種類が要る機能が足りなければ、その機能名で変数の位置の拒否になる。
#[test]
fn binding_array_variables_need_the_features_of_their_kind() {
    for (element, source) in BINDING_ARRAY_SOURCES {
        assert_eq!(
            check(source, &Caps::new(S2, &[], S2)),
            Ok(()),
            "{element:?}"
        );
        let (line, column) = binding_array_position(source);
        assert!(!element.required_features().is_empty(), "{element:?}");
        for &key in element.required_features() {
            let feature = key.0.strip_prefix("feature:").unwrap();
            let expected = format!(
                "{line}:{column}: enable extension not supported by device: wgpu_binding_array: {feature}=S1"
            );
            let caps = Caps::new(S2, &[key], at(CapabilityLevel::S1));
            assert_eq!(check(source, &caps), Err(expected), "{element:?}");
        }
    }
}

// TASK-1639: `requires` の受理と拒否は、能力の段階に依らない。
#[test]
fn requires_does_not_depend_on_the_level() {
    assert_eq!(REQUIRES_ACCEPTED, REQUIRES_NAMES);
    for query in ENOUGH.into_iter().chain(SHORT) {
        let caps = Caps::new(query, &[], query);
        for name in REQUIRES_ACCEPTED {
            assert_eq!(check(&requires_source(name), &caps), Ok(()), "{name}");
        }
        for name in REQUIRES_REFUSED {
            let expected = format!("1:10: requires name not in the supported set: {name}");
            assert_eq!(check(&requires_source(name), &caps), Err(expected));
        }
    }
}

// TASK-1639: 届く `binding_array` は、要素の機能が足りなければ機能名つきの拒否、足りれば `Unsupported`。
#[test]
fn reached_binding_arrays_follow_the_level() {
    for (element, source) in REACHED_BINDING_ARRAY_SOURCES {
        let run = |caps: &Caps| {
            validate_compute_for_slots(source, ENTRY, &[], &[], caps, BackendKind::Metal)
                .map(drop)
                .map_err(|failure| failure.to_contract_error())
        };
        let key = element.required_features()[0];
        let short = at(CapabilityLevel::S1);
        let reason = insufficient_reason(
            binding_array_position(source),
            "wgpu_binding_array",
            &[(key, short)],
        );
        assert_eq!(
            run(&Caps::new(S2, &[key], short)),
            Err(ContractError::ArtifactRejected {
                kind: "wgsl",
                reason
            }),
            "{element:?}"
        );
        assert_eq!(
            run(&Caps::new(S2, &[], S2)),
            Err(ContractError::Unsupported {
                op: "create_pipeline",
                backend: BackendKind::Metal
            }),
            "{element:?}"
        );
    }
}
