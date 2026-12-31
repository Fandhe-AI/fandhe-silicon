//! `enable` の名前 13 個を段階と理由に当てた受理と拒否を、公開のパスだけで確かめる（TASK-1623）。
//!
//! `wgpu_binding_array` の宣言と `binding_array` の変数の受理と拒否も同じ形で確かめる。
//!
//! `requires` の名前の受理と拒否、拒否の順・位置・文言の見分けも確かめる。
//!
//! 要る feature は `wgsl` と `test-support`。

use std::sync::Arc;

use fandhe_silicon_core::capability::{BackendKind, CapabilityLevel, CapabilityQuery, FeatureId};
use fandhe_silicon_core::capability_rule::{CapabilityTable, Step, StepLog};
use fandhe_silicon_core::capability_table::UNLISTED_FEATURE_QUERY;
use fandhe_silicon_core::error::{ContractError, UnsupportedReason};
use fandhe_silicon_core::feature_key::{
    FEATURE_ACCELERATION_STRUCTURE_BINDING_ARRAY, FEATURE_BUFFER_BINDING_ARRAY,
    FEATURE_SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING,
    FEATURE_STORAGE_RESOURCE_BINDING_ARRAY, FEATURE_STORAGE_TEXTURE_ARRAY_NON_UNIFORM_INDEXING,
    FEATURE_TEXTURE_BINDING_ARRAY, FEATURE_UNIFORM_BUFFER_BINDING_ARRAYS,
};
use fandhe_silicon_core::feature_key::{
    FEATURE_SHADER_F16, FEATURE_SUBGROUP, FEATURE_SUBGROUP_BARRIER, FEATURE_SUBGROUP_VERTEX,
};
use fandhe_silicon_core::wgsl::REQUIRES_NAMES;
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
    let refused: [(CapabilityLevel, Option<UnsupportedReason>, &str); 9] = [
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
        (
            CapabilityLevel::Unsupported,
            Some(UnsupportedReason::RequiresBackend {
                backend: BackendKind::Gl,
            }),
            "Unsupported(RequiresBackend)",
        ),
        (
            CapabilityLevel::Unsupported,
            Some(UnsupportedReason::ProvidedByAlternative {
                feature: FeatureId("cap:ALTERNATIVE"),
            }),
            "Unsupported(ProvidedByAlternative)",
        ),
        (
            CapabilityLevel::Unsupported,
            Some(UnsupportedReason::Undocumented),
            "Unsupported(Undocumented)",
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
        BackendKind::Gl,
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

/// 既定の値と `rows` の行で答える表と、その問合せの記録。`rows` は既定より先に当たる。
fn table_with(
    default: CapabilityQuery,
    rows: &[(FeatureId, CapabilityQuery)],
) -> (CapabilityTable, Arc<StepLog>) {
    let log = Arc::new(StepLog::new());
    let table = rows.iter().fold(
        CapabilityTable::new()
            .with_default(default)
            .with_log(Arc::clone(&log)),
        |table, &(key, value)| table.with(key, value),
    );
    (table, log)
}

/// 宣言の段で引く 6 つの機能を、引く順に並べたもの。
const DECLARATION_KEYS: [FeatureId; 6] = [
    FEATURE_TEXTURE_BINDING_ARRAY,
    FEATURE_BUFFER_BINDING_ARRAY,
    FEATURE_SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING,
    FEATURE_UNIFORM_BUFFER_BINDING_ARRAYS,
    FEATURE_STORAGE_TEXTURE_ARRAY_NON_UNIFORM_INDEXING,
    FEATURE_ACCELERATION_STRUCTURE_BINDING_ARRAY,
];

/// 6 つとも `S1` のときの `reason` の全文。
const DECLARATION_ALL_S1: &str = "1:8: enable extension not supported by device: wgpu_binding_array: \
    TEXTURE_BINDING_ARRAY=S1, BUFFER_BINDING_ARRAY=S1, \
    SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING=S1, \
    UNIFORM_BUFFER_BINDING_ARRAYS=S1, \
    STORAGE_TEXTURE_ARRAY_NON_UNIFORM_INDEXING=S1, \
    ACCELERATION_STRUCTURE_BINDING_ARRAY=S1";

fn read_steps(keys: &[FeatureId]) -> Vec<Step> {
    keys.iter().map(|&key| Step::ReadFeature(key)).collect()
}

// TASK-1623（ART-106）: 宣言の段は 6 つの機能のどれか 1 つで受理し、満たした所で問合せを止める。
#[test]
fn binding_array_declaration_accepts_any_one_feature() {
    for (index, &key) in DECLARATION_KEYS.iter().enumerate() {
        let (table, log) = table_with(
            query(CapabilityLevel::Unsupported, None),
            &[(key, query(CapabilityLevel::S2, None))],
        );
        assert_eq!(
            check("enable wgpu_binding_array;", &table),
            Ok(()),
            "{key:?}"
        );
        assert_eq!(
            log.steps(),
            read_steps(&DECLARATION_KEYS[..=index]),
            "{key:?}"
        );
    }
}

// TASK-1623（ART-106）: 6 つとも足りないときは、6 つの機能と段階が引いた順で載る。
#[test]
fn binding_array_declaration_lists_all_six_features() {
    let cases = [
        (query(CapabilityLevel::S1, None), DECLARATION_ALL_S1),
        (
            query(CapabilityLevel::S0, None),
            "1:8: enable extension not supported by device: wgpu_binding_array: \
            TEXTURE_BINDING_ARRAY=S0, BUFFER_BINDING_ARRAY=S0, \
            SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING=S0, \
            UNIFORM_BUFFER_BINDING_ARRAYS=S0, \
            STORAGE_TEXTURE_ARRAY_NON_UNIFORM_INDEXING=S0, \
            ACCELERATION_STRUCTURE_BINDING_ARRAY=S0",
        ),
        (
            query(CapabilityLevel::Unsupported, None),
            "1:8: enable extension not supported by device: wgpu_binding_array: \
            TEXTURE_BINDING_ARRAY=Unsupported, BUFFER_BINDING_ARRAY=Unsupported, \
            SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING=Unsupported, \
            UNIFORM_BUFFER_BINDING_ARRAYS=Unsupported, \
            STORAGE_TEXTURE_ARRAY_NON_UNIFORM_INDEXING=Unsupported, \
            ACCELERATION_STRUCTURE_BINDING_ARRAY=Unsupported",
        ),
        (
            query(
                CapabilityLevel::Unsupported,
                Some(UnsupportedReason::NotSupported),
            ),
            "1:8: enable extension not supported by device: wgpu_binding_array: \
            TEXTURE_BINDING_ARRAY=Unsupported(NotSupported), \
            BUFFER_BINDING_ARRAY=Unsupported(NotSupported), \
            SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING=Unsupported(NotSupported), \
            UNIFORM_BUFFER_BINDING_ARRAYS=Unsupported(NotSupported), \
            STORAGE_TEXTURE_ARRAY_NON_UNIFORM_INDEXING=Unsupported(NotSupported), \
            ACCELERATION_STRUCTURE_BINDING_ARRAY=Unsupported(NotSupported)",
        ),
    ];
    for (default, expected) in cases {
        let (table, log) = table_with(default, &[]);
        assert_eq!(reason_of("enable wgpu_binding_array;", &table), expected);
        assert_eq!(log.steps(), read_steps(&DECLARATION_KEYS));
    }
}

// TASK-1623（ART-106）: 宣言の段は `STORAGE_RESOURCE_BINDING_ARRAY` を見ない。
#[test]
fn binding_array_declaration_ignores_storage_resource_feature() {
    let (table, log) = table_with(
        query(CapabilityLevel::S1, None),
        &[(
            FEATURE_STORAGE_RESOURCE_BINDING_ARRAY,
            query(CapabilityLevel::S2, None),
        )],
    );
    assert_eq!(
        reason_of("enable wgpu_binding_array;", &table),
        DECLARATION_ALL_S1
    );
    assert_eq!(log.steps(), read_steps(&DECLARATION_KEYS));
}

/// 要素の種類 1 つ分の入力と、変数の名前の位置、要る機能（鍵と文言の名前）。
struct VariableCase {
    declarations: &'static str,
    position: &'static str,
    features: &'static [(FeatureId, &'static str)],
}

const VARIABLE_CASES: [VariableCase; 8] = [
    VariableCase {
        declarations: "var v: binding_array<texture_2d<f32>, 4>;",
        position: "2:5",
        features: &[(FEATURE_TEXTURE_BINDING_ARRAY, "TEXTURE_BINDING_ARRAY")],
    },
    VariableCase {
        declarations: "var v: binding_array<texture_storage_2d<rgba8unorm, write>, 4>;",
        position: "2:5",
        features: &[
            (FEATURE_TEXTURE_BINDING_ARRAY, "TEXTURE_BINDING_ARRAY"),
            (
                FEATURE_STORAGE_RESOURCE_BINDING_ARRAY,
                "STORAGE_RESOURCE_BINDING_ARRAY",
            ),
        ],
    },
    VariableCase {
        declarations: "var<uniform> v: binding_array<vec4<f32>, 4>;",
        position: "2:14",
        features: &[(FEATURE_BUFFER_BINDING_ARRAY, "BUFFER_BINDING_ARRAY")],
    },
    VariableCase {
        declarations: "var<storage, read_write> v: binding_array<array<u32>, 4>;",
        position: "2:26",
        features: &[
            (FEATURE_BUFFER_BINDING_ARRAY, "BUFFER_BINDING_ARRAY"),
            (
                FEATURE_STORAGE_RESOURCE_BINDING_ARRAY,
                "STORAGE_RESOURCE_BINDING_ARRAY",
            ),
        ],
    },
    VariableCase {
        declarations: "var v: binding_array<acceleration_structure, 4>;",
        position: "2:5",
        features: &[(
            FEATURE_ACCELERATION_STRUCTURE_BINDING_ARRAY,
            "ACCELERATION_STRUCTURE_BINDING_ARRAY",
        )],
    },
    // 要素と変数の型を `alias` 越しに書いたもの。
    VariableCase {
        declarations: "alias E = texture_storage_2d<rgba8unorm, write>;\n\
                        alias A = binding_array<E, 4>;\nvar v: A;",
        position: "4:5",
        features: &[
            (FEATURE_TEXTURE_BINDING_ARRAY, "TEXTURE_BINDING_ARRAY"),
            (
                FEATURE_STORAGE_RESOURCE_BINDING_ARRAY,
                "STORAGE_RESOURCE_BINDING_ARRAY",
            ),
        ],
    },
    VariableCase {
        declarations: "alias E = acceleration_structure;\nvar v: binding_array<E, 4>;",
        position: "3:5",
        features: &[(
            FEATURE_ACCELERATION_STRUCTURE_BINDING_ARRAY,
            "ACCELERATION_STRUCTURE_BINDING_ARRAY",
        )],
    },
    // `var<storage>` の要素が `struct` のもの。
    VariableCase {
        declarations: "struct S { a: f32 }\nvar<storage> v: binding_array<S, 4>;",
        position: "3:14",
        features: &[
            (FEATURE_BUFFER_BINDING_ARRAY, "BUFFER_BINDING_ARRAY"),
            (
                FEATURE_STORAGE_RESOURCE_BINDING_ARRAY,
                "STORAGE_RESOURCE_BINDING_ARRAY",
            ),
        ],
    },
];

// TASK-1623（ART-106）: 変数の段は、要る機能を 1 つずつ欠くとその機能だけを載せて拒む。
#[test]
fn binding_array_variable_requires_each_feature() {
    for case in &VARIABLE_CASES {
        let source = format!("enable wgpu_binding_array;\n{}", case.declarations);
        let (table, _) = table_with(query(CapabilityLevel::S2, None), &[]);
        assert_eq!(check(&source, &table), Ok(()), "{source}");
        for &(key, feature) in case.features {
            let (table, _) = table_with(
                query(CapabilityLevel::S2, None),
                &[(key, query(CapabilityLevel::S1, None))],
            );
            let expected = format!(
                "{}: enable extension not supported by device: wgpu_binding_array: {feature}=S1",
                case.position
            );
            assert_eq!(reason_of(&source, &table), expected, "{source}");
        }
    }
}

// TASK-1623（ART-106）: 種類が要る機能だけがそろえば、ほかが足りなくても受理する。
#[test]
fn binding_array_variable_needs_only_its_features() {
    for case in &VARIABLE_CASES {
        let source = format!("enable wgpu_binding_array;\n{}", case.declarations);
        let rows: Vec<_> = case
            .features
            .iter()
            .map(|&(key, _)| (key, query(CapabilityLevel::S2, None)))
            .collect();
        let (table, _) = table_with(query(CapabilityLevel::Unsupported, None), &rows);
        assert_eq!(check(&source, &table), Ok(()), "{source}");
    }
}

// TASK-1623（ART-106）: 2 つとも足りない storage のバッファは、先に見る機能だけを載せる。
#[test]
fn binding_array_variable_reports_first_missing_feature() {
    let (table, log) = table_with(
        query(CapabilityLevel::S2, None),
        &[
            (
                FEATURE_BUFFER_BINDING_ARRAY,
                query(CapabilityLevel::S0, None),
            ),
            (
                FEATURE_STORAGE_RESOURCE_BINDING_ARRAY,
                query(CapabilityLevel::S0, None),
            ),
        ],
    );
    assert_eq!(
        reason_of(
            "enable wgpu_binding_array;\nvar<storage> v: binding_array<array<u32>, 4>;",
            &table
        ),
        "2:14: enable extension not supported by device: wgpu_binding_array: BUFFER_BINDING_ARRAY=S0"
    );
    assert_eq!(
        log.steps(),
        read_steps(&[FEATURE_TEXTURE_BINDING_ARRAY, FEATURE_BUFFER_BINDING_ARRAY])
    );
}

// TASK-1623（ART-106）: 足りない変数が 2 つあるときは、ソースの順で先の変数の位置を返す。
#[test]
fn binding_array_variables_are_checked_in_source_order() {
    let uniform = "var<uniform> u: binding_array<vec4<f32>, 4>;";
    let acceleration = "var a: binding_array<acceleration_structure, 4>;";
    let cases = [
        (
            format!("enable wgpu_binding_array;\n{uniform}\n{acceleration}"),
            "2:14: enable extension not supported by device: wgpu_binding_array: BUFFER_BINDING_ARRAY=S1",
        ),
        (
            format!("enable wgpu_binding_array;\n{acceleration}\n{uniform}"),
            "2:5: enable extension not supported by device: wgpu_binding_array: ACCELERATION_STRUCTURE_BINDING_ARRAY=S1",
        ),
    ];
    for (source, expected) in cases {
        let (table, _) = table_with(
            query(CapabilityLevel::S1, None),
            &[(
                FEATURE_TEXTURE_BINDING_ARRAY,
                query(CapabilityLevel::S2, None),
            )],
        );
        assert_eq!(reason_of(&source, &table), expected, "{source}");
    }
}

// TASK-1623（ART-106）: 種類を決められない要素は、能力がそろっていても別の文言で拒む。
#[test]
fn binding_array_unrecognized_elements_are_rejected() {
    let cases = [
        (
            "enable wgpu_binding_array;\nstruct S { a: f32 }\nvar v: binding_array<S, 4>;",
            "3:5: binding_array element kind not recognized",
        ),
        (
            "enable wgpu_binding_array;\nvar v: binding_array<texture_external, 4>;",
            "2:5: binding_array element kind not recognized",
        ),
    ];
    for (source, expected) in cases {
        let (table, _) = table_with(query(CapabilityLevel::S6, None), &[]);
        let reason = reason_of(source, &table);
        assert_eq!(reason, expected, "{source}");
        assert!(!reason.contains("not supported by device"), "{source}");
    }
}

// TASK-1623（ART-106）: `enable` の無い `binding_array` の変数は受理され、問い合わせない。
#[test]
fn binding_array_without_declaration_is_accepted() {
    for case in &VARIABLE_CASES {
        let (table, log) = table_with(query(CapabilityLevel::Unsupported, None), &[]);
        assert_eq!(
            check(case.declarations, &table),
            Ok(()),
            "{}",
            case.declarations
        );
        assert!(log.steps().is_empty(), "{}", case.declarations);
    }
}

/// `requires` のソースが、どの機能も足りない表でも受理され、問い合わせないことを確かめる。
fn check_requires_accepted(source: &str) {
    for level in [CapabilityLevel::Unsupported, CapabilityLevel::S0] {
        let (table, log) = table_with(query(level, None), &[]);
        assert_eq!(check(source, &table), Ok(()), "{level:?} {source}");
        assert!(log.steps().is_empty(), "{level:?} {source}");
    }
}

// TASK-1623（ART-109）: `readonly_and_readwrite_storage_textures` は能力に依らず受理する。
#[test]
fn requires_readonly_and_readwrite_storage_textures_is_accepted() {
    check_requires_accepted("requires readonly_and_readwrite_storage_textures;");
}

// TASK-1623（ART-110）: `packed_4x8_integer_dot_product` は能力に依らず受理する。
#[test]
fn requires_packed_4x8_integer_dot_product_is_accepted() {
    check_requires_accepted("requires packed_4x8_integer_dot_product;");
}

// TASK-1623（ART-111）: `pointer_composite_access` は能力に依らず受理する。
#[test]
fn requires_pointer_composite_access_is_accepted() {
    check_requires_accepted("requires pointer_composite_access;");
}

// TASK-1623（ART-112）: `unrestricted_pointer_parameters` は、能力がそろっていても問い合わせずに拒む。
#[test]
fn requires_unrestricted_pointer_parameters_is_rejected() {
    let (table, log) = table_with(query(CapabilityLevel::S6, None), &[]);
    assert_eq!(
        reason_of("requires unrestricted_pointer_parameters;", &table),
        "1:10: requires name not in the supported set: unrestricted_pointer_parameters"
    );
    assert!(log.steps().is_empty());
}

// TASK-1623（ART-113）: 集合は 3 つの名前で、1 つの指示に並べても受理する。
#[test]
fn requires_set_is_three_names() {
    assert_eq!(
        REQUIRES_NAMES,
        [
            "readonly_and_readwrite_storage_textures",
            "packed_4x8_integer_dot_product",
            "pointer_composite_access",
        ]
    );
    check_requires_accepted(concat!(
        "requires readonly_and_readwrite_storage_textures, ",
        "packed_4x8_integer_dot_product, pointer_composite_access;"
    ));
}

// TASK-1623（ART-113）: 集合に無い `requires` の名前は、能力がそろっていても問い合わせずに拒む。
#[test]
fn requires_names_outside_the_set_are_rejected_without_queries() {
    let name64 = "a".repeat(64);
    let name65 = "a".repeat(65);
    let cases = [
        (
            "requires immediate_address_space;".to_string(),
            "1:10: requires name not in the supported set: immediate_address_space".to_string(),
        ),
        (
            "requires no_such;".to_string(),
            "1:10: requires name not in the supported set: no_such".to_string(),
        ),
        (
            "requires f16;".to_string(),
            "1:10: requires name not in the supported set: f16".to_string(),
        ),
        (
            format!("requires {name64};"),
            format!("1:10: requires name not in the supported set: {name64}"),
        ),
        (
            format!("requires {name65};"),
            "1:10: requires name not in the supported set: 65 bytes".to_string(),
        ),
        (
            "requires 変数;".to_string(),
            "1:10: requires name not in the supported set: 6 bytes".to_string(),
        ),
    ];
    for (source, expected) in cases {
        let (table, log) = table_with(query(CapabilityLevel::S6, None), &[]);
        assert_eq!(reason_of(&source, &table), expected, "{source}");
        assert!(log.steps().is_empty(), "{source}");
    }
}

// TASK-1623: `requires` の名前を `enable` に書くと、未知の `enable` として拒む。
#[test]
fn requires_name_in_enable_is_unknown() {
    let (table, log) = table_with(query(CapabilityLevel::S6, None), &[]);
    assert_eq!(
        reason_of("enable pointer_composite_access;", &table),
        "1:8: unknown enable extension: pointer_composite_access"
    );
    assert!(log.steps().is_empty());
}

// TASK-1623: 拒否の原因 5 つは、位置の後の句で見分けられる。
#[test]
fn rejection_phrases_are_distinguishable() {
    let (lacking, _) = table_with(query(CapabilityLevel::S1, None), &[]);
    let (full, _) = table_with(query(CapabilityLevel::S6, None), &[]);
    let syntax = match parse_source("enable f16")
        .expect_err("missing semicolon")
        .to_contract_error()
    {
        ContractError::ArtifactRejected { kind, reason } => {
            assert_eq!(kind, "wgsl");
            reason
        }
        other => panic!("expected ArtifactRejected, got {other:?}"),
    };
    let reasons = [
        reason_of("enable f16;", &lacking),
        reason_of("enable no_such;", &full),
        reason_of("requires no_such;", &full),
        reason_of(
            "enable wgpu_binding_array;\nvar v: binding_array<texture_external, 4>;",
            &full,
        ),
        syntax,
    ];
    let phrases = [
        "enable extension not supported by device",
        "unknown enable extension",
        "requires name not in the supported set",
        "binding_array element kind not recognized",
        "expected ';'",
    ];
    for (i, reason) in reasons.iter().enumerate() {
        for (j, phrase) in phrases.iter().enumerate() {
            assert_eq!(reason.contains(phrase), i == j, "{reason} / {phrase}");
        }
    }
}

// TASK-1623: 拒否の原因が 2 つあるときは、ソースの順で先の 1 件だけを返す。
#[test]
fn first_rejection_in_source_order_is_returned() {
    let cases = [
        (
            "enable f16, subgroups;",
            "1:8: enable extension not supported by device: f16: SHADER_F16=S1",
        ),
        (
            "enable subgroups, f16;",
            "1:8: enable extension not supported by device: subgroups: SUBGROUP=S1",
        ),
        (
            "enable f16;\nenable subgroups;",
            "1:8: enable extension not supported by device: f16: SHADER_F16=S1",
        ),
        (
            "enable subgroups;\nenable f16;",
            "1:8: enable extension not supported by device: subgroups: SUBGROUP=S1",
        ),
        (
            "requires no_such;\nenable f16;",
            "1:10: requires name not in the supported set: no_such",
        ),
        (
            "enable f16;\nrequires no_such;",
            "1:8: enable extension not supported by device: f16: SHADER_F16=S1",
        ),
        (
            "requires pointer_composite_access, no_such;\nenable f16;",
            "1:36: requires name not in the supported set: no_such",
        ),
    ];
    for (source, expected) in cases {
        let (table, _) = table_with(query(CapabilityLevel::S1, None), &[]);
        assert_eq!(reason_of(source, &table), expected, "{source}");
    }
}

// TASK-1623: 後ろの指示の拒否は、`binding_array` の変数の拒否より先に返る。
#[test]
fn directive_rejection_precedes_variable_rejection() {
    let variable = "var v: binding_array<acceleration_structure, 4>;";
    let cases = [
        (
            format!("enable wgpu_binding_array;\nenable f16;\n{variable}"),
            "2:8: enable extension not supported by device: f16: SHADER_F16=S1",
            vec![FEATURE_TEXTURE_BINDING_ARRAY, FEATURE_SHADER_F16],
        ),
        (
            format!("enable wgpu_binding_array;\nrequires no_such;\n{variable}"),
            "2:10: requires name not in the supported set: no_such",
            vec![FEATURE_TEXTURE_BINDING_ARRAY],
        ),
        (
            format!("enable wgpu_binding_array;\nrequires pointer_composite_access;\n{variable}"),
            "3:5: enable extension not supported by device: wgpu_binding_array: ACCELERATION_STRUCTURE_BINDING_ARRAY=S1",
            vec![
                FEATURE_TEXTURE_BINDING_ARRAY,
                FEATURE_ACCELERATION_STRUCTURE_BINDING_ARRAY,
            ],
        ),
    ];
    for (source, expected, asked) in cases {
        let (table, log) = table_with(
            query(CapabilityLevel::S1, None),
            &[(
                FEATURE_TEXTURE_BINDING_ARRAY,
                query(CapabilityLevel::S2, None),
            )],
        );
        assert_eq!(reason_of(&source, &table), expected, "{source}");
        assert_eq!(log.steps(), read_steps(&asked), "{source}");
    }
}

// TASK-1623: 同じ入力を 2 度照らすと同じ結果で、構文木は変わらない。
#[test]
fn repeated_checks_return_the_same_result() {
    let binding_array = concat!(
        "enable wgpu_binding_array;\nrequires pointer_composite_access;\n",
        "var v: binding_array<texture_2d<f32>, 4>;"
    );
    let cases = [
        (binding_array, CapabilityLevel::S2, true),
        (binding_array, CapabilityLevel::S1, false),
        ("requires no_such;", CapabilityLevel::S2, false),
    ];
    for (source, level, accepted) in cases {
        let (table, log) = table_with(query(level, None), &[]);
        let unit = parse_source(source).expect("source parses");
        let before = unit.clone();
        let first = check_language_extensions(&unit, source, &table);
        let first_steps = log.steps();
        let second = check_language_extensions(&unit, source, &table);
        assert_eq!(first.is_ok(), accepted, "{level:?} {source}");
        assert_eq!(first, second, "{level:?} {source}");
        assert_eq!(
            log.steps(),
            [first_steps.clone(), first_steps].concat(),
            "{level:?} {source}"
        );
        assert_eq!(unit, before, "{level:?} {source}");
    }
}

// TASK-1623: 位置は名前の先頭の行と列で、列は UTF-8 のバイトで数える。
#[test]
fn positions_point_at_the_name() {
    let cases = [
        (
            "enable subgroups;\nenable f16;",
            "2:8: enable extension not supported by device: f16: SHADER_F16=S1",
        ),
        (
            "requires pointer_composite_access;\nrequires no_such;",
            "2:10: requires name not in the supported set: no_such",
        ),
        (
            "/* 変数🙂 */ enable f16;",
            "1:25: enable extension not supported by device: f16: SHADER_F16=S1",
        ),
        (
            "// 変数🙂\nrequires /* 変数 */ no_such;",
            "2:23: requires name not in the supported set: no_such",
        ),
    ];
    for (source, expected) in cases {
        let (table, _) = table_with(
            query(CapabilityLevel::S1, None),
            &[(FEATURE_SUBGROUP, query(CapabilityLevel::S2, None))],
        );
        assert_eq!(reason_of(source, &table), expected, "{source}");
    }
}
