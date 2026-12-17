//! `enable` の名前 13 個を段階と理由に当てた受理と拒否を、公開のパスだけで確かめる（TASK-1623）。
//!
//! 要る feature は `wgsl` と `test-support`。

use std::sync::Arc;

use fandhe_silicon_core::capability::{BackendKind, CapabilityLevel, CapabilityQuery, FeatureId};
use fandhe_silicon_core::capability_rule::{CapabilityTable, Step, StepLog};
use fandhe_silicon_core::capability_table::UNLISTED_FEATURE_QUERY;
use fandhe_silicon_core::error::{ContractError, UnsupportedReason};
use fandhe_silicon_core::feature_key::{
    FEATURE_SHADER_F16, FEATURE_SUBGROUP, FEATURE_SUBGROUP_BARRIER, FEATURE_SUBGROUP_VERTEX,
};
use fandhe_silicon_core::wgsl::{check_language_extensions, parse_source};

fn query(level: CapabilityLevel, reason: Option<UnsupportedReason>) -> CapabilityQuery {
    CapabilityQuery {
        level,
        unsupported_reason: reason,
        evidence: None,
    }
}

fn check(source: &str, table: &CapabilityTable) -> Result<(), ContractError> {
    let unit = parse_source(source).expect("source parses");
    check_language_extensions(&unit, source, table)
}

/// 拒否のときの `reason`。`kind` が `"wgsl"` でない・受理のときは panic する。
fn reason_of(source: &str, table: &CapabilityTable) -> String {
    match check(source, table) {
        Err(ContractError::ArtifactRejected { kind, reason }) => {
            assert_eq!(kind, "wgsl");
            reason
        }
        other => panic!("expected ArtifactRejected, got {other:?}"),
    }
}

/// 1 つの名前を、段階の表の全行に流す。見る鍵だけに段階を入れ、既定は逆の結果にする。
fn check_single(name: &str, key: FeatureId, feature: &str) {
    let source = format!("enable {name};");
    let run =
        |level: CapabilityLevel, reason: Option<UnsupportedReason>, default: CapabilityLevel| {
            let log = Arc::new(StepLog::new());
            let table = CapabilityTable::new()
                .with_default(query(default, None))
                .with(key, query(level, reason))
                .with_log(Arc::clone(&log));
            let result = check(&source, &table);
            assert_eq!(log.steps(), vec![Step::ReadFeature(key)], "{name}");
            result.map_err(|e| match e {
                ContractError::ArtifactRejected { kind, reason } => {
                    assert_eq!(kind, "wgsl");
                    reason
                }
                other => panic!("{other:?}"),
            })
        };
    for level in [
        CapabilityLevel::S2,
        CapabilityLevel::S3,
        CapabilityLevel::S4,
        CapabilityLevel::S5,
        CapabilityLevel::S6,
    ] {
        assert_eq!(
            run(level, None, CapabilityLevel::Unsupported),
            Ok(()),
            "{name} {level:?}"
        );
    }
    let refused: [(CapabilityLevel, Option<UnsupportedReason>, &str); 6] = [
        (CapabilityLevel::S0, None, "S0"),
        (CapabilityLevel::S1, None, "S1"),
        (
            CapabilityLevel::Unsupported,
            Some(UnsupportedReason::NoApi),
            "Unsupported(NoApi)",
        ),
        (
            CapabilityLevel::Unsupported,
            Some(UnsupportedReason::NotSupported),
            "Unsupported(NotSupported)",
        ),
        (
            CapabilityLevel::Unsupported,
            Some(UnsupportedReason::UnknownFeature),
            "Unsupported(UnknownFeature)",
        ),
        (
            CapabilityLevel::Unsupported,
            Some(UnsupportedReason::ProvidedBySameGpu {
                backend: BackendKind::Vulkan,
            }),
            "Unsupported(ProvidedBySameGpu)",
        ),
    ];
    for (level, reason, text) in refused {
        let expected =
            format!("1:8: enable extension not supported by device: {name}: {feature}={text}");
        assert_eq!(
            run(level, reason, CapabilityLevel::S6),
            Err(expected),
            "{name} {text}"
        );
    }
}

// TASK-1623（ART-95）: `f16` の段階と理由ごとの受理と拒否。
#[test]
fn enable_f16_levels() {
    check_single(
        "f16",
        fandhe_silicon_core::feature_key::FEATURE_SHADER_F16,
        "SHADER_F16",
    );
}

// TASK-1623（ART-96）: `clip_distances` の段階と理由ごとの受理と拒否。
#[test]
fn enable_clip_distances_levels() {
    check_single(
        "clip_distances",
        fandhe_silicon_core::feature_key::FEATURE_CLIP_DISTANCES,
        "CLIP_DISTANCES",
    );
}

// TASK-1623（ART-97）: `dual_source_blending` の段階と理由ごとの受理と拒否。
#[test]
fn enable_dual_source_blending_levels() {
    check_single(
        "dual_source_blending",
        fandhe_silicon_core::feature_key::FEATURE_DUAL_SOURCE_BLENDING,
        "DUAL_SOURCE_BLENDING",
    );
}

// TASK-1623（ART-98）: `wgpu_mesh_shader` の段階と理由ごとの受理と拒否。
#[test]
fn enable_wgpu_mesh_shader_levels() {
    check_single(
        "wgpu_mesh_shader",
        fandhe_silicon_core::feature_key::FEATURE_EXPERIMENTAL_MESH_SHADER,
        "EXPERIMENTAL_MESH_SHADER",
    );
}

// TASK-1623（ART-99）: `wgpu_ray_query` の段階と理由ごとの受理と拒否。
#[test]
fn enable_wgpu_ray_query_levels() {
    check_single(
        "wgpu_ray_query",
        fandhe_silicon_core::feature_key::FEATURE_EXPERIMENTAL_RAY_QUERY,
        "EXPERIMENTAL_RAY_QUERY",
    );
}

// TASK-1623（ART-100）: `wgpu_ray_query_vertex_return` の段階と理由ごとの受理と拒否。
#[test]
fn enable_wgpu_ray_query_vertex_return_levels() {
    check_single(
        "wgpu_ray_query_vertex_return",
        fandhe_silicon_core::feature_key::FEATURE_EXPERIMENTAL_RAY_HIT_VERTEX_RETURN,
        "EXPERIMENTAL_RAY_HIT_VERTEX_RETURN",
    );
}

// TASK-1623（ART-101）: `wgpu_ray_tracing_pipeline` の段階と理由ごとの受理と拒否。
#[test]
fn enable_wgpu_ray_tracing_pipeline_levels() {
    check_single(
        "wgpu_ray_tracing_pipeline",
        fandhe_silicon_core::feature_key::FEATURE_EXPERIMENTAL_RAY_TRACING_PIPELINES,
        "EXPERIMENTAL_RAY_TRACING_PIPELINES",
    );
}

// TASK-1623（ART-102）: `wgpu_cooperative_matrix` の段階と理由ごとの受理と拒否。
#[test]
fn enable_wgpu_cooperative_matrix_levels() {
    check_single(
        "wgpu_cooperative_matrix",
        fandhe_silicon_core::feature_key::FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX,
        "EXPERIMENTAL_COOPERATIVE_MATRIX",
    );
}

// TASK-1623（ART-103）: `draw_index` の段階と理由ごとの受理と拒否。
#[test]
fn enable_draw_index_levels() {
    check_single(
        "draw_index",
        fandhe_silicon_core::feature_key::FEATURE_SHADER_DRAW_INDEX,
        "SHADER_DRAW_INDEX",
    );
}

// TASK-1623（ART-104）: `primitive_index` の段階と理由ごとの受理と拒否。
#[test]
fn enable_primitive_index_levels() {
    check_single(
        "primitive_index",
        fandhe_silicon_core::feature_key::FEATURE_PRIMITIVE_INDEX,
        "PRIMITIVE_INDEX",
    );
}

// TASK-1623（ART-105）: `wgpu_per_vertex` の段階と理由ごとの受理と拒否。
#[test]
fn enable_wgpu_per_vertex_levels() {
    check_single(
        "wgpu_per_vertex",
        fandhe_silicon_core::feature_key::FEATURE_SHADER_PER_VERTEX,
        "SHADER_PER_VERTEX",
    );
}

// TASK-1623（ART-107）: `wgpu_int16` の段階と理由ごとの受理と拒否。
#[test]
fn enable_wgpu_int16_levels() {
    check_single(
        "wgpu_int16",
        fandhe_silicon_core::feature_key::FEATURE_SHADER_I16,
        "SHADER_I16",
    );
}

// TASK-1623（ART-108）: `subgroups` の段階と理由ごとの受理と拒否。
#[test]
fn enable_subgroups_levels() {
    check_single(
        "subgroups",
        fandhe_silicon_core::feature_key::FEATURE_SUBGROUP,
        "SUBGROUP",
    );
}

// TASK-1623: 理由の違いは文言に出る。同じ GPU の別の背後実装の値は文言に出ない。
#[test]
fn reasons_are_distinguished() {
    let with = |reason: UnsupportedReason| {
        let table = CapabilityTable::new()
            .with_default(query(CapabilityLevel::S6, None))
            .with(
                FEATURE_SHADER_F16,
                query(CapabilityLevel::Unsupported, Some(reason)),
            );
        reason_of("enable f16;", &table)
    };
    assert_ne!(
        with(UnsupportedReason::NoApi),
        with(UnsupportedReason::NotSupported)
    );
    let expected = "1:8: enable extension not supported by device: f16: SHADER_F16=Unsupported(ProvidedBySameGpu)";
    for backend in [
        BackendKind::Metal,
        BackendKind::Vulkan,
        BackendKind::Cuda,
        BackendKind::Dx12Compute,
    ] {
        let reason = with(UnsupportedReason::ProvidedBySameGpu { backend });
        assert_eq!(reason, expected);
        assert!(!reason.contains(&format!("{backend:?}")));
    }
}

// TASK-1623: 表に無い機能は拒否される。
#[test]
fn unlisted_feature_is_rejected() {
    let table = CapabilityTable::new().with_default(UNLISTED_FEATURE_QUERY);
    assert_eq!(
        reason_of("enable f16;", &table),
        "1:8: enable extension not supported by device: f16: SHADER_F16=Unsupported(UnknownFeature)"
    );
}

// TASK-1623（ART-108）: subgroup は `FEATURE_SUBGROUP` だけで受理され、組み込みの使用は見ない。
#[test]
fn subgroups_are_gated_by_subgroup_only() {
    let log = Arc::new(StepLog::new());
    let table = CapabilityTable::new()
        .with_default(query(CapabilityLevel::Unsupported, None))
        .with(FEATURE_SUBGROUP, query(CapabilityLevel::S2, None))
        .with(
            FEATURE_SUBGROUP_BARRIER,
            query(CapabilityLevel::Unsupported, None),
        )
        .with(
            FEATURE_SUBGROUP_VERTEX,
            query(CapabilityLevel::Unsupported, None),
        )
        .with_log(Arc::clone(&log));
    assert_eq!(check("enable subgroups;", &table), Ok(()));
    assert_eq!(log.steps(), vec![Step::ReadFeature(FEATURE_SUBGROUP)]);

    let log = Arc::new(StepLog::new());
    let table = CapabilityTable::new()
        .with_default(query(CapabilityLevel::Unsupported, None))
        .with_log(Arc::clone(&log));
    assert_eq!(check("fn f() { let x = subgroupAdd(1u); }", &table), Ok(()));
    assert!(log.steps().is_empty());
}

// TASK-1623: 未知の名前は能力を問い合わせずに拒否され、長い名前と非 ASCII の綴りは載らない。
#[test]
fn unknown_names_are_rejected_without_queries() {
    let name64 = "a".repeat(64);
    let name65 = "a".repeat(65);
    let cases = [
        (
            "enable no_such;".to_string(),
            "1:8: unknown enable extension: no_such".to_string(),
        ),
        (
            format!("enable {name64};"),
            format!("1:8: unknown enable extension: {name64}"),
        ),
        (
            format!("enable {name65};"),
            "1:8: unknown enable extension of 65 bytes".to_string(),
        ),
        (
            "enable 変数;".to_string(),
            "1:8: unknown enable extension of 6 bytes".to_string(),
        ),
    ];
    for (source, expected) in cases {
        let log = Arc::new(StepLog::new());
        let table = CapabilityTable::new()
            .with_default(query(CapabilityLevel::S6, None))
            .with_log(Arc::clone(&log));
        assert_eq!(reason_of(&source, &table), expected, "{source}");
        assert!(log.steps().is_empty(), "{source}");
    }
}

// TASK-1623: 指示が無いソースは受理され、問い合わせない。
#[test]
fn sources_without_directives_are_accepted() {
    for source in ["", "const a = 1;"] {
        let log = Arc::new(StepLog::new());
        let table = CapabilityTable::new()
            .with_default(query(CapabilityLevel::Unsupported, None))
            .with_log(Arc::clone(&log));
        assert_eq!(check(source, &table), Ok(()), "{source:?}");
        assert!(log.steps().is_empty(), "{source:?}");
    }
}

// TASK-1623: 問い合わせは名前の機能の鍵 1 件だけ。
#[test]
fn query_is_limited_to_the_feature_key() {
    let log = Arc::new(StepLog::new());
    let table = CapabilityTable::new()
        .with_default(query(CapabilityLevel::S2, None))
        .with_log(Arc::clone(&log));
    assert_eq!(check("enable f16;", &table), Ok(()));
    assert_eq!(log.steps(), vec![Step::ReadFeature(FEATURE_SHADER_F16)]);
}
