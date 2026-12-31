//! 表示の拡張の能力の鍵と、問合せの答えを決める関数を公開のパスだけで固定する（TASK-2356）。
//!
//! 期待は試験の側に字面で書き、試験対象の一覧と関数から作らない。

use fandhe_silicon_core::binding::BINDING_CAPABILITY_KEYS;
use fandhe_silicon_core::capability::{
    BackendKind, CapabilityEvidence, CapabilityLevel, CapabilityQuery, FeatureId,
};
use fandhe_silicon_core::capability_extension_key::{
    CAPABILITY_ENTRY_KEYS, CAPABILITY_EXTENSION_KEYS, SUBGROUP_SET_KEYS,
};
use fandhe_silicon_core::capability_table::UNLISTED_FEATURE_QUERY;
use fandhe_silicon_core::compute_extension::COMPUTE_EXTENSION_KEYS;
use fandhe_silicon_core::debug_capability_key::DEBUG_CAPABILITY_KEYS;
use fandhe_silicon_core::downlevel_key::DOWNLEVEL_QUERY_KEYS;
use fandhe_silicon_core::error::UnsupportedReason;
use fandhe_silicon_core::external_sync_key::EXTERNAL_SYNC_KEYS;
use fandhe_silicon_core::feature_key::{FEATURE_QUERY_KEYS, FEATURE_SURFACE};
use fandhe_silicon_core::limit_key::LIMIT_QUERY_KEYS;
use fandhe_silicon_core::limit_value::{LIMIT_CAPABILITY_KEYS, SHADER_MODEL_KEYS};
use fandhe_silicon_core::memory::{
    MANAGED_MEMORY_KEYS, MEMORY_HEAP, MEMORY_PLACEMENT, RESIDENCY_CAPABILITY_KEYS, UNIFIED_MEMORY,
};
use fandhe_silicon_core::out_of_bounds_access::OUT_OF_BOUNDS_ACCESS_KEYS;
use fandhe_silicon_core::pipeline_cache::PIPELINE_CACHE_CAPABILITY_KEYS;
use fandhe_silicon_core::pipeline_compile_info::PIPELINE_COMPILE_INFO_KEYS;
use fandhe_silicon_core::surface_extension_key::{
    SURFACE_EXTENSION_KEYS, SurfaceExtensionState, surface_extension_query,
};
use fandhe_silicon_core::texture_extension_key::{SAMPLER_EXTENSION_KEYS, TEXTURE_EXTENSION_KEYS};
use fandhe_silicon_core::texture_format_key::TEXTURE_FORMAT_QUERY_KEYS;
use fandhe_silicon_core::thread_dispatch_key::THREAD_DISPATCH_KEYS;

const EXPECTED: [&str; 20] = [
    "cap:SURFACE_PRESENT_FENCE",
    "cap:SURFACE_PRESENT_MODE_SWITCH",
    "cap:SURFACE_PRESENT_NUMBER_WAIT",
    "cap:SURFACE_LATEST_READY_PRESENT",
    "cap:SURFACE_DAMAGE_RECTS",
    "cap:SURFACE_SHARED_IMAGE",
    "cap:SURFACE_PRESENT_TIMING",
    "cap:SURFACE_FRAME_START_PACING",
    "cap:SURFACE_LOW_LATENCY",
    "cap:SURFACE_PRESENT_INTERVAL_CONTROL",
    "cap:SURFACE_PRESENT_SYNC",
    "cap:SURFACE_EXCLUSIVE_FULLSCREEN",
    "cap:SURFACE_HEADLESS",
    "cap:SURFACE_DIRECT_DISPLAY",
    "cap:SURFACE_PROTECTED_CONTENT",
    "cap:SURFACE_STEREO",
    "cap:SURFACE_MULTISAMPLED",
    "cap:SURFACE_SUSPEND_RETENTION",
    "cap:SURFACE_COLOR_SPACE_DISPLAY_P3_LINEAR",
    "cap:SURFACE_COLOR_SPACE_REC2020_LINEAR",
];

/// Vulkan での鍵ごとの答え方。
#[derive(Clone, Copy)]
enum Vulkan {
    ByState,
    Unlisted,
    Undocumented,
}

const VULKAN: [(&str, Vulkan); 20] = [
    ("cap:SURFACE_PRESENT_FENCE", Vulkan::ByState),
    ("cap:SURFACE_PRESENT_MODE_SWITCH", Vulkan::ByState),
    ("cap:SURFACE_PRESENT_NUMBER_WAIT", Vulkan::ByState),
    ("cap:SURFACE_LATEST_READY_PRESENT", Vulkan::Unlisted),
    ("cap:SURFACE_DAMAGE_RECTS", Vulkan::ByState),
    ("cap:SURFACE_SHARED_IMAGE", Vulkan::Unlisted),
    ("cap:SURFACE_PRESENT_TIMING", Vulkan::Unlisted),
    ("cap:SURFACE_FRAME_START_PACING", Vulkan::Unlisted),
    ("cap:SURFACE_LOW_LATENCY", Vulkan::ByState),
    ("cap:SURFACE_PRESENT_INTERVAL_CONTROL", Vulkan::Unlisted),
    ("cap:SURFACE_PRESENT_SYNC", Vulkan::ByState),
    ("cap:SURFACE_EXCLUSIVE_FULLSCREEN", Vulkan::ByState),
    ("cap:SURFACE_HEADLESS", Vulkan::ByState),
    ("cap:SURFACE_DIRECT_DISPLAY", Vulkan::ByState),
    ("cap:SURFACE_PROTECTED_CONTENT", Vulkan::Undocumented),
    ("cap:SURFACE_STEREO", Vulkan::Undocumented),
    ("cap:SURFACE_MULTISAMPLED", Vulkan::Undocumented),
    ("cap:SURFACE_SUSPEND_RETENTION", Vulkan::Undocumented),
    (
        "cap:SURFACE_COLOR_SPACE_DISPLAY_P3_LINEAR",
        Vulkan::Undocumented,
    ),
    (
        "cap:SURFACE_COLOR_SPACE_REC2020_LINEAR",
        Vulkan::Undocumented,
    ),
];

const BACKENDS: [BackendKind; 5] = [
    BackendKind::Metal,
    BackendKind::Vulkan,
    BackendKind::Cuda,
    BackendKind::Dx12Compute,
    BackendKind::Gl,
];

const STATES: [SurfaceExtensionState; 3] = [
    SurfaceExtensionState::Enabled,
    SurfaceExtensionState::NotEnabled,
    SurfaceExtensionState::Unavailable,
];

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

const UNDOCUMENTED: CapabilityQuery = answer(
    CapabilityLevel::Unsupported,
    Some(UnsupportedReason::Undocumented),
    None,
);

const CAPTURE_FAILED: CapabilityQuery = answer(CapabilityLevel::S0, None, None);

/// そのまま返らない表示先の答え。
const USABLE_SURFACE: CapabilityQuery = answer(
    CapabilityLevel::S2,
    None,
    Some(CapabilityEvidence::RuntimeApi),
);

/// そのまま返らない表示先の段階の全部。
const OPEN_LEVELS: [CapabilityLevel; 6] = [
    CapabilityLevel::S1,
    CapabilityLevel::S2,
    CapabilityLevel::S3,
    CapabilityLevel::S4,
    CapabilityLevel::S5,
    CapabilityLevel::S6,
];

/// そのまま返る表示先の答え。
fn closed_surfaces() -> Vec<CapabilityQuery> {
    let reasons = [
        UnsupportedReason::NotSupported,
        UnsupportedReason::ProvidedBySameGpu {
            backend: BackendKind::Vulkan,
        },
        UnsupportedReason::NoApi,
    ];
    let mut surfaces = vec![CAPTURE_FAILED];
    for reason in reasons {
        for evidence in [None, Some(CapabilityEvidence::RuntimeApi)] {
            surfaces.push(answer(CapabilityLevel::Unsupported, Some(reason), evidence));
        }
    }
    surfaces
}

/// 表示先の段階が `OPEN_LEVELS` のどれかのときの期待の答え。
fn expected(backend: BackendKind, state: SurfaceExtensionState, rule: Vulkan) -> CapabilityQuery {
    if backend == BackendKind::Metal {
        return UNDOCUMENTED;
    }
    if backend != BackendKind::Vulkan {
        return UNLISTED_FEATURE_QUERY;
    }
    match rule {
        Vulkan::Unlisted => UNLISTED_FEATURE_QUERY,
        Vulkan::Undocumented => UNDOCUMENTED,
        Vulkan::ByState if state == SurfaceExtensionState::Enabled => answer(
            CapabilityLevel::S2,
            None,
            Some(CapabilityEvidence::RuntimeApi),
        ),
        Vulkan::ByState if state == SurfaceExtensionState::NotEnabled => answer(
            CapabilityLevel::Unsupported,
            Some(UnsupportedReason::NotSupported),
            Some(CapabilityEvidence::RuntimeApi),
        ),
        Vulkan::ByState => CAPTURE_FAILED,
    }
}

/// 鍵・背後実装・状態の全部の組を回し、回った組の数を返す。
fn each_combination(
    mut f: impl FnMut(BackendKind, SurfaceExtensionState, FeatureId, Vulkan),
) -> usize {
    let mut count = 0;
    for (name, rule) in VULKAN {
        let key = FeatureId(name);
        for backend in BACKENDS {
            for state in STATES {
                f(backend, state, key, rule);
                count += 1;
            }
        }
    }
    count
}

#[test]
fn surface_extension_keys_are_fixed_and_unique() {
    let keys: Vec<&str> = SURFACE_EXTENSION_KEYS.iter().map(|k| k.0).collect();
    assert_eq!(keys, EXPECTED);
    for (i, key) in keys.iter().enumerate() {
        assert!(!keys[..i].contains(key), "{key}");
    }
    assert_eq!(VULKAN.map(|(name, _)| name), EXPECTED);
}

#[test]
fn the_keys_do_not_appear_in_the_other_lists() {
    let others: [&[FeatureId]; 22] = [
        BINDING_CAPABILITY_KEYS,
        CAPABILITY_ENTRY_KEYS,
        CAPABILITY_EXTENSION_KEYS,
        COMPUTE_EXTENSION_KEYS,
        DEBUG_CAPABILITY_KEYS,
        DOWNLEVEL_QUERY_KEYS,
        EXTERNAL_SYNC_KEYS,
        FEATURE_QUERY_KEYS,
        LIMIT_CAPABILITY_KEYS,
        LIMIT_QUERY_KEYS,
        MANAGED_MEMORY_KEYS,
        OUT_OF_BOUNDS_ACCESS_KEYS,
        PIPELINE_CACHE_CAPABILITY_KEYS,
        PIPELINE_COMPILE_INFO_KEYS,
        RESIDENCY_CAPABILITY_KEYS,
        SAMPLER_EXTENSION_KEYS,
        SHADER_MODEL_KEYS,
        SUBGROUP_SET_KEYS,
        TEXTURE_EXTENSION_KEYS,
        TEXTURE_FORMAT_QUERY_KEYS,
        THREAD_DISPATCH_KEYS,
        &[UNIFIED_MEMORY, MEMORY_PLACEMENT, MEMORY_HEAP],
    ];
    for list in others {
        for key in SURFACE_EXTENSION_KEYS {
            assert!(!list.contains(key), "{key:?}");
        }
    }
}

#[test]
fn every_combination_matches_the_written_table() {
    for level in OPEN_LEVELS {
        let surface = answer(level, None, Some(CapabilityEvidence::RuntimeApi));
        let count = each_combination(|backend, state, key, rule| {
            assert_eq!(
                surface_extension_query(backend, surface, state, key),
                expected(backend, state, rule),
                "{level:?} {backend:?} {state:?} {key:?}"
            );
        });
        assert_eq!(count, 300);
    }
}

#[test]
fn a_closed_surface_answer_is_returned_as_is() {
    let surfaces = closed_surfaces();
    assert_eq!(surfaces.len(), 7);
    for surface in surfaces {
        let count = each_combination(|backend, state, key, _| {
            assert_eq!(
                surface_extension_query(backend, surface, state, key),
                surface,
                "{backend:?} {state:?} {key:?}"
            );
        });
        assert_eq!(count, 300);
    }
}

const UNLISTED_KEYS: [FeatureId; 5] = [
    FEATURE_SURFACE,
    FeatureId("cap:SURFACE"),
    FeatureId("cap:SURFACE_PRESENT"),
    FeatureId("cap:surface_present_fence"),
    FeatureId("cap:SURFACE_PRESENT_FENCE "),
];

#[test]
fn a_key_outside_the_list_is_unlisted() {
    let mut surfaces = closed_surfaces();
    surfaces.push(USABLE_SURFACE);
    for surface in surfaces {
        for key in UNLISTED_KEYS {
            for backend in BACKENDS {
                for state in STATES {
                    assert_eq!(
                        surface_extension_query(backend, surface, state, key),
                        UNLISTED_FEATURE_QUERY,
                        "{backend:?} {state:?} {key:?}"
                    );
                }
            }
        }
    }
}

#[cfg(feature = "test-support")]
mod with_test_support {
    use super::*;
    use fandhe_silicon_core::capability_requirement::{Requirement, check_requirements};
    use fandhe_silicon_core::capability_rule::{CapabilityTable, check_query};
    use fandhe_silicon_core::error::ContractError;

    #[test]
    fn every_answer_passes_the_common_rule() {
        let mut surfaces = closed_surfaces();
        surfaces.push(USABLE_SURFACE);
        for surface in surfaces {
            for key in SURFACE_EXTENSION_KEYS.iter().copied().chain(UNLISTED_KEYS) {
                for backend in BACKENDS {
                    for state in STATES {
                        let query = surface_extension_query(backend, surface, state, key);
                        assert_eq!(check_query(key, query), Ok(()));
                    }
                }
            }
        }
    }

    #[test]
    fn requiring_an_undocumented_key_is_rejected() {
        let keys = [
            "cap:SURFACE_PROTECTED_CONTENT",
            "cap:SURFACE_STEREO",
            "cap:SURFACE_MULTISAMPLED",
            "cap:SURFACE_SUSPEND_RETENTION",
            "cap:SURFACE_COLOR_SPACE_DISPLAY_P3_LINEAR",
            "cap:SURFACE_COLOR_SPACE_REC2020_LINEAR",
        ];
        for name in keys {
            let key = FeatureId(name);
            for backend in [BackendKind::Metal, BackendKind::Vulkan] {
                let query = surface_extension_query(
                    backend,
                    USABLE_SURFACE,
                    SurfaceExtensionState::Enabled,
                    key,
                );
                let table = CapabilityTable::new().with(key, query);
                let requirement = Requirement {
                    feature: key,
                    required: CapabilityLevel::S2,
                };
                assert_eq!(
                    check_requirements(&table, &[requirement]),
                    Err(ContractError::CapabilityInsufficient {
                        feature: key,
                        required: CapabilityLevel::S2,
                        actual: CapabilityLevel::Unsupported,
                    }),
                    "{backend:?} {key:?}"
                );
            }
        }
    }
}
