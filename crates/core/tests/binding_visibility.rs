//! 可視性の値（`ShaderStageSet`）と、能力・段ごとの束縛の使用の照らしの関数を、外の crate から
//! 公開のパスだけで固定する統合テスト（TASK-2000 のポインタ）。
//!
//! ビットの値・2 つの版の変換の表・拒否の値と要求の順・文字列の全文を確かめる。

use fandhe_silicon_core::backend_set::BackendSet;
use fandhe_silicon_core::binding::{
    BindGroupLayout, BindGroupLayoutDescriptor, BindingDeclaration, BindingType, BufferBindingType,
    PipelineLayout, PipelineLayoutDescriptor, ShaderStageSet, StageBindings, StageUse,
    check_visibility_capability, validate_stage_visibility, visibility_requirements,
};
use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, FeatureId, LimitsTable,
};
use fandhe_silicon_core::capability_requirement::Requirement;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::feature_key::{
    FEATURE_EXPERIMENTAL_MESH_SHADER, FEATURE_EXPERIMENTAL_RAY_TRACING_PIPELINES,
};

use CapabilityLevel::{S1, S2, S3, Unsupported};

const OP: &str = "create_bind_group_layout";

static LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: 0,
    max_dispatch_dims: [0, 0, 0],
    max_texture_size: 0,
};

/// 機能ごとに段階を返す能力。
struct Caps {
    mesh: CapabilityLevel,
    ray: CapabilityLevel,
}

impl Capabilities for Caps {
    fn query(&self, f: FeatureId) -> CapabilityLevel {
        if f == FEATURE_EXPERIMENTAL_MESH_SHADER {
            self.mesh
        } else {
            self.ray
        }
    }
    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }
}

/// 問い合わせると panic する能力。問い合わせないことを示す。
struct PanicCaps;

impl Capabilities for PanicCaps {
    fn query(&self, _: FeatureId) -> CapabilityLevel {
        panic!("capability must not be queried");
    }
    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }
}

fn backends() -> Vec<BackendKind> {
    (0..4)
        .map(|n| {
            BackendSet::from_bits(1 << n)
                .and_then(BackendSet::to_kind)
                .expect("kind")
        })
        .collect()
}

fn backend() -> BackendKind {
    backends()[0]
}

fn level1(_: FeatureId) -> CapabilityLevel {
    S1
}

fn decl(binding: u32, vis: ShaderStageSet) -> BindingDeclaration {
    BindingDeclaration::new(
        binding,
        vis,
        BindingType::buffer(BufferBindingType::Uniform),
    )
}

/// `None` のグループを含む配置を作る。
fn layout(groups: &[Option<&[BindingDeclaration]>]) -> PipelineLayout {
    let bgls: Vec<Option<BindGroupLayout>> = groups
        .iter()
        .map(|g| g.map(|e| BindGroupLayout::__backend_new(0, &BindGroupLayoutDescriptor::new(e))))
        .collect();
    let refs: Vec<Option<&BindGroupLayout>> = bgls.iter().map(Option::as_ref).collect();
    PipelineLayout::__backend_new(0, &PipelineLayoutDescriptor::new(&refs, 0))
}

fn msg(r: Result<(), ContractError>) -> String {
    match r {
        Err(ContractError::InvalidArgument(m)) => m,
        other => panic!("expected InvalidArgument, got {other:?}"),
    }
}

fn su(stage: ShaderStageSet, bindings: StageBindings<'_>) -> StageUse<'_> {
    StageUse { stage, bindings }
}

const SINGLES: [(&str, ShaderStageSet, u32); 9] = [
    ("VERTEX", ShaderStageSet::VERTEX, 1 << 0),
    ("FRAGMENT", ShaderStageSet::FRAGMENT, 1 << 1),
    ("COMPUTE", ShaderStageSet::COMPUTE, 1 << 2),
    ("TASK", ShaderStageSet::TASK, 1 << 3),
    ("MESH", ShaderStageSet::MESH, 1 << 4),
    ("RAY_GENERATION", ShaderStageSet::RAY_GENERATION, 1 << 5),
    ("ANY_HIT", ShaderStageSet::ANY_HIT, 1 << 6),
    ("CLOSEST_HIT", ShaderStageSet::CLOSEST_HIT, 1 << 7),
    ("MISS", ShaderStageSet::MISS, 1 << 8),
];

// BIND-96
#[test]
fn constant_bits_are_fixed() {
    assert_eq!(ShaderStageSet::NONE.bits(), 0);
    for (name, set, bits) in SINGLES {
        assert_eq!(set.bits(), bits, "{name}");
        assert_eq!(set.bits().count_ones(), 1, "{name}");
    }
    assert_eq!(ShaderStageSet::VERTEX_FRAGMENT.bits(), 0b11);
    assert_eq!(
        ShaderStageSet::VERTEX_FRAGMENT,
        ShaderStageSet::VERTEX | ShaderStageSet::FRAGMENT
    );
    for (i, a) in SINGLES.iter().enumerate() {
        for (j, b) in SINGLES.iter().enumerate() {
            if i != j {
                assert_eq!(a.1.bits() & b.1.bits(), 0, "{} {}", a.0, b.0);
            }
        }
    }
}

// BIND-95
#[test]
fn none_is_empty_and_union_is_bitwise_or() {
    assert_eq!(ShaderStageSet::empty(), ShaderStageSet::NONE);
    assert_eq!(ShaderStageSet::empty().bits(), 0);
    assert!(ShaderStageSet::empty().is_empty());
    assert!(ShaderStageSet::NONE.is_empty());
    for (name, set, _) in SINGLES {
        assert!(!set.is_empty(), "{name}");
    }
    for a in SINGLES {
        for b in SINGLES {
            let u = a.1 | b.1;
            assert_eq!(u.bits(), a.2 | b.2);
            assert!(u.contains(a.1) && u.contains(b.1));
        }
        assert!(a.1.contains(ShaderStageSet::NONE));
        assert!(!ShaderStageSet::NONE.contains(a.1));
    }
}

/// 契約の列。名前と期待のビット。
const CONTRACT: [(&str, u32); 11] = [
    ("NONE", 0),
    ("VERTEX", 1 << 0),
    ("FRAGMENT", 1 << 1),
    ("COMPUTE", 1 << 2),
    ("TASK", 1 << 3),
    ("MESH", 1 << 4),
    ("RAY_GENERATION", 1 << 5),
    ("ANY_HIT", 1 << 6),
    ("CLOSEST_HIT", 1 << 7),
    ("MISS", 1 << 8),
    ("VERTEX_FRAGMENT", 0b11),
];

/// 基準の版の列。名前とビット（語は 1 つ）。以下の変換の表の試験は試験内の定数だけを見ており、製品コードの退行は検出しない。
const BASE: [(&str, u32); 11] = [
    ("NONE", 0),
    ("VERTEX", 1 << 0),
    ("FRAGMENT", 1 << 1),
    ("COMPUTE", 1 << 2),
    ("TASK", 1 << 3),
    ("MESH", 1 << 4),
    ("RAY_GENERATION", 1 << 5),
    ("ANY_HIT", 1 << 6),
    ("CLOSEST_HIT", 1 << 7),
    ("MISS", 1 << 8),
    ("VERTEX_FRAGMENT", 0b11),
];

/// 新しい版の列。名前と（語, ビット）。
const NEWER: [(&str, (u32, u32)); 11] = [
    ("NONE", (0, 0)),
    ("VERTEX", (0, 1 << 0)),
    ("FRAGMENT", (0, 1 << 1)),
    ("COMPUTE", (0, 1 << 2)),
    ("VERTEX_FRAGMENT", (0, 0b11)),
    ("TASK", (1, 1 << 0)),
    ("MESH", (1, 1 << 1)),
    ("RAY_GENERATION", (1, 1 << 2)),
    ("ANY_HIT", (1, 1 << 3)),
    ("CLOSEST_HIT", (1, 1 << 4)),
    ("MISS", (1, 1 << 5)),
];

fn constant_by_name(name: &str) -> ShaderStageSet {
    if name == "NONE" {
        return ShaderStageSet::NONE;
    }
    if name == "VERTEX_FRAGMENT" {
        return ShaderStageSet::VERTEX_FRAGMENT;
    }
    SINGLES
        .iter()
        .find(|s| s.0 == name)
        .unwrap_or_else(|| panic!("unknown name {name}"))
        .1
}

fn sorted_names<'a>(names: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let mut v: Vec<&str> = names.collect();
    v.sort_unstable();
    v
}

/// 基準の版のビットから契約の値へ。単独の 9 つのビットで分解し、余りがあれば `None`。
fn from_base(bits: u32) -> Option<ShaderStageSet> {
    let mut out = ShaderStageSet::NONE;
    let mut rest = bits;
    for (_, set, b) in SINGLES {
        if rest & b != 0 {
            out |= set;
            rest &= !b;
        }
    }
    (rest == 0).then_some(out)
}

// BIND-96
#[test]
fn conversion_tables_cover_the_same_names() {
    let c = sorted_names(CONTRACT.iter().map(|r| r.0));
    let b = sorted_names(BASE.iter().map(|r| r.0));
    let n = sorted_names(NEWER.iter().map(|r| r.0));
    assert_eq!(c, b);
    assert_eq!(c, n);
    for names in [&c, &b, &n] {
        let mut d = names.clone();
        d.dedup();
        assert_eq!(d.len(), names.len(), "duplicate name");
    }
    for (name, bits) in CONTRACT {
        assert_eq!(constant_by_name(name).bits(), bits, "{name}");
    }
}

// BIND-96
#[test]
fn the_two_versions_differ_exactly_on_the_six_later_stages() {
    let mut differing: Vec<&str> = BASE
        .iter()
        .filter(|(name, bits)| {
            let newer = NEWER.iter().find(|r| r.0 == *name).expect("name").1;
            newer != (0, *bits)
        })
        .map(|r| r.0)
        .collect();
    differing.sort_unstable();
    assert_eq!(
        differing,
        [
            "ANY_HIT",
            "CLOSEST_HIT",
            "MESH",
            "MISS",
            "RAY_GENERATION",
            "TASK"
        ]
    );
}

// BIND-96
#[test]
fn contract_values_do_not_depend_on_the_column() {
    for (name, bits) in CONTRACT {
        let via_base = BASE.iter().find(|r| r.1 == bits).expect("base").0;
        let via_newer = NEWER
            .iter()
            .find(|r| r.0 == name)
            .map(|r| r.1)
            .expect("newer");
        let back = NEWER.iter().find(|r| r.1 == via_newer).expect("back").0;
        assert_eq!(constant_by_name(via_base), constant_by_name(name), "{name}");
        assert_eq!(constant_by_name(back), constant_by_name(name), "{name}");
    }
}

// BIND-96
#[test]
fn base_conversion_maps_every_row_and_rejects_unknown_bits() {
    for (name, bits) in BASE {
        assert_eq!(from_base(bits), Some(constant_by_name(name)), "{name}");
    }
    assert_eq!(
        from_base(0b101),
        Some(ShaderStageSet::VERTEX | ShaderStageSet::COMPUTE)
    );
    assert_eq!(
        from_base((1 << 9) - 1).map(ShaderStageSet::bits),
        Some((1 << 9) - 1)
    );
    for bad in [1u32 << 9, (1 << 9) | 1, u32::MAX] {
        assert_eq!(from_base(bad), None, "{bad:#x}");
    }
}

// BIND-97
#[test]
fn requirements_follow_mesh_then_ray_order() {
    let r = |v| visibility_requirements(v, level1);
    let mesh = Requirement {
        feature: FEATURE_EXPERIMENTAL_MESH_SHADER,
        required: S1,
    };
    let ray = Requirement {
        feature: FEATURE_EXPERIMENTAL_RAY_TRACING_PIPELINES,
        required: S1,
    };
    assert_eq!(r(ShaderStageSet::TASK | ShaderStageSet::MISS), [mesh, ray]);
    assert_eq!(r(ShaderStageSet::MISS | ShaderStageSet::TASK), [mesh, ray]);
    assert_eq!(r(ShaderStageSet::MESH), [mesh]);
    assert_eq!(r(ShaderStageSet::ANY_HIT), [ray]);
    for v in [
        ShaderStageSet::NONE,
        ShaderStageSet::VERTEX_FRAGMENT,
        ShaderStageSet::COMPUTE,
    ] {
        assert!(r(v).is_empty());
    }
}

// BIND-97
#[test]
fn without_graphics_only_none_and_compute_pass() {
    for b in backends() {
        for v in [ShaderStageSet::NONE, ShaderStageSet::COMPUTE] {
            assert_eq!(
                check_visibility_capability(v, false, OP, b, &PanicCaps, level1),
                Ok(())
            );
        }
        let full = Caps { mesh: S2, ray: S2 };
        let lacking = Caps {
            mesh: Unsupported,
            ray: Unsupported,
        };
        for v in [
            ShaderStageSet::VERTEX,
            ShaderStageSet::TASK,
            ShaderStageSet::RAY_GENERATION,
            ShaderStageSet::COMPUTE | ShaderStageSet::FRAGMENT,
        ] {
            for caps in [&full, &lacking] {
                assert_eq!(
                    check_visibility_capability(v, false, OP, b, caps, level1),
                    Err(ContractError::Unsupported { op: OP, backend: b })
                );
            }
        }
    }
}

// BIND-97
#[test]
fn with_graphics_missing_features_are_reported_with_their_levels() {
    let b = backend();
    let insufficient = |feature, required, actual| {
        Err(ContractError::CapabilityInsufficient {
            feature,
            required,
            actual,
        })
    };
    for v in [
        ShaderStageSet::NONE,
        ShaderStageSet::COMPUTE,
        ShaderStageSet::VERTEX_FRAGMENT,
    ] {
        assert_eq!(
            check_visibility_capability(v, true, OP, b, &PanicCaps, level1),
            Ok(())
        );
    }
    let no_mesh = Caps {
        mesh: Unsupported,
        ray: S2,
    };
    for v in [ShaderStageSet::TASK, ShaderStageSet::MESH] {
        assert_eq!(
            check_visibility_capability(v, true, OP, b, &no_mesh, level1),
            insufficient(FEATURE_EXPERIMENTAL_MESH_SHADER, S1, Unsupported)
        );
    }
    let no_ray = Caps {
        mesh: S2,
        ray: Unsupported,
    };
    for v in [
        ShaderStageSet::RAY_GENERATION,
        ShaderStageSet::ANY_HIT,
        ShaderStageSet::CLOSEST_HIT,
        ShaderStageSet::MISS,
    ] {
        assert_eq!(
            check_visibility_capability(v, true, OP, b, &no_ray, level1),
            insufficient(FEATURE_EXPERIMENTAL_RAY_TRACING_PIPELINES, S1, Unsupported)
        );
    }
    let neither = Caps {
        mesh: Unsupported,
        ray: Unsupported,
    };
    let both = ShaderStageSet::TASK | ShaderStageSet::MISS;
    assert_eq!(
        check_visibility_capability(both, true, OP, b, &neither, level1),
        insufficient(FEATURE_EXPERIMENTAL_MESH_SHADER, S1, Unsupported)
    );
    let full = Caps { mesh: S2, ray: S2 };
    assert_eq!(
        check_visibility_capability(both, true, OP, b, &full, level1),
        Ok(())
    );
}

// BIND-97
#[test]
fn required_levels_come_from_the_callback() {
    fn per_feature(f: FeatureId) -> CapabilityLevel {
        if f == FEATURE_EXPERIMENTAL_MESH_SHADER {
            S2
        } else {
            S3
        }
    }
    let both = ShaderStageSet::TASK | ShaderStageSet::MISS;
    let reqs = visibility_requirements(both, per_feature);
    assert_eq!(reqs.len(), 2);
    assert_eq!(
        (reqs[0].feature, reqs[0].required),
        (FEATURE_EXPERIMENTAL_MESH_SHADER, S2)
    );
    assert_eq!(
        (reqs[1].feature, reqs[1].required),
        (FEATURE_EXPERIMENTAL_RAY_TRACING_PIPELINES, S3)
    );
    let caps = Caps { mesh: S2, ray: S1 };
    assert_eq!(
        check_visibility_capability(both, true, OP, backend(), &caps, per_feature),
        Err(ContractError::CapabilityInsufficient {
            feature: FEATURE_EXPERIMENTAL_RAY_TRACING_PIPELINES,
            required: S3,
            actual: S1,
        })
    );
}

// BIND-86
#[test]
fn not_extracted_requires_every_entry_to_include_the_stage() {
    let all = ShaderStageSet::VERTEX | ShaderStageSet::COMPUTE;
    let ok = [decl(0, all), decl(1, all)];
    let l = layout(&[Some(&ok)]);
    let uses = [su(ShaderStageSet::VERTEX, StageBindings::NotExtracted)];
    assert_eq!(validate_stage_visibility(&l, &uses), Ok(()));

    let bad = [decl(0, all), decl(1, ShaderStageSet::COMPUTE)];
    let l = layout(&[Some(&bad)]);
    assert_eq!(
        msg(validate_stage_visibility(&l, &uses)),
        "C2: stage VERTEX binding use was not extracted, so every layout entry counts as used; group 0 binding 1 visibility does not include the stage"
    );
    let none = [decl(7, ShaderStageSet::NONE)];
    let l = layout(&[Some(&none)]);
    assert_eq!(
        msg(validate_stage_visibility(&l, &uses)),
        "C2: stage VERTEX binding use was not extracted, so every layout entry counts as used; group 0 binding 7 visibility does not include the stage"
    );
}

// BIND-86
#[test]
fn extracted_checks_presence_and_visibility() {
    let g0 = [
        decl(0, ShaderStageSet::VERTEX),
        decl(1, ShaderStageSet::COMPUTE),
    ];
    let l = layout(&[Some(&g0)]);
    let run = |pairs: &[(u32, u32)]| {
        validate_stage_visibility(
            &l,
            &[su(ShaderStageSet::VERTEX, StageBindings::Extracted(pairs))],
        )
    };
    assert_eq!(run(&[(0, 0)]), Ok(()));
    assert_eq!(run(&[]), Ok(()));
    assert_eq!(
        msg(run(&[(0, 1)])),
        "C2: stage VERTEX uses group 0 binding 1, whose visibility does not include the stage"
    );
    for pair in [(0, 9), (3, 0), (u32::MAX, 0)] {
        let (g, b) = pair;
        assert_eq!(
            msg(run(&[pair])),
            format!(
                "C2: stage VERTEX uses group {g} binding {b}, which is not in the pipeline layout"
            )
        );
    }
}

// BIND-86
#[test]
fn stage_must_be_a_single_stage_and_is_checked_first() {
    let g0 = [decl(0, ShaderStageSet::VERTEX)];
    let l = layout(&[Some(&g0)]);
    let bad_visibility = su(ShaderStageSet::MISS, StageBindings::NotExtracted);
    for (stage, text) in [
        (
            ShaderStageSet::NONE,
            "C2: stage use 0 must name exactly one stage (bits 0x0)",
        ),
        (
            ShaderStageSet::VERTEX_FRAGMENT,
            "C2: stage use 0 must name exactly one stage (bits 0x3)",
        ),
    ] {
        let uses = [su(stage, StageBindings::NotExtracted)];
        assert_eq!(msg(validate_stage_visibility(&l, &uses)), text);
    }
    let uses = [
        su(ShaderStageSet::VERTEX, StageBindings::NotExtracted),
        su(ShaderStageSet::NONE, StageBindings::NotExtracted),
    ];
    assert_eq!(
        msg(validate_stage_visibility(&l, &uses)),
        "C2: stage use 1 must name exactly one stage (bits 0x0)"
    );
    let uses = [
        bad_visibility,
        su(ShaderStageSet::NONE, StageBindings::NotExtracted),
    ];
    assert_eq!(
        msg(validate_stage_visibility(&l, &uses)),
        "C2: stage use 1 must name exactly one stage (bits 0x0)"
    );
}

// BIND-86
#[test]
fn violations_are_reported_in_stage_group_binding_order() {
    let g0 = [decl(3, ShaderStageSet::NONE), decl(1, ShaderStageSet::NONE)];
    let g1 = [decl(0, ShaderStageSet::NONE)];
    let l = layout(&[Some(&g0), Some(&g1)]);
    // 契約のビットの小さい段が先。渡した順によらない。
    let a = su(ShaderStageSet::MISS, StageBindings::NotExtracted);
    let b = su(ShaderStageSet::FRAGMENT, StageBindings::NotExtracted);
    for uses in [[a, b], [b, a]] {
        assert_eq!(
            msg(validate_stage_visibility(&l, &uses)),
            "C2: stage FRAGMENT binding use was not extracted, so every layout entry counts as used; group 0 binding 1 visibility does not include the stage"
        );
    }
    // Extracted は列を逆順に渡しても最小が出る。
    let fwd = [(0, 5), (0, 2), (1, 0)];
    let rev = [(1, 0), (0, 2), (0, 5)];
    for pairs in [&fwd[..], &rev[..]] {
        let uses = [su(ShaderStageSet::VERTEX, StageBindings::Extracted(pairs))];
        assert_eq!(
            msg(validate_stage_visibility(&l, &uses)),
            "C2: stage VERTEX uses group 0 binding 2, which is not in the pipeline layout"
        );
    }
    // 同じ段の使用が 2 つなら、渡された順の先が出る。
    let p1 = [(0, 5)];
    let p2 = [(0, 6)];
    let uses = [
        su(ShaderStageSet::VERTEX, StageBindings::Extracted(&p2)),
        su(ShaderStageSet::VERTEX, StageBindings::Extracted(&p1)),
    ];
    assert_eq!(
        msg(validate_stage_visibility(&l, &uses)),
        "C2: stage VERTEX uses group 0 binding 6, which is not in the pipeline layout"
    );
}

// BIND-86
#[test]
fn empty_group_slots_are_skipped_or_missing() {
    let g = [decl(4, ShaderStageSet::COMPUTE)];
    let l = layout(&[None, Some(&g)]);
    let not_extracted = [su(ShaderStageSet::VERTEX, StageBindings::NotExtracted)];
    assert_eq!(
        msg(validate_stage_visibility(&l, &not_extracted)),
        "C2: stage VERTEX binding use was not extracted, so every layout entry counts as used; group 1 binding 4 visibility does not include the stage"
    );
    let pairs = [(0, 4)];
    let uses = [su(
        ShaderStageSet::COMPUTE,
        StageBindings::Extracted(&pairs),
    )];
    assert_eq!(
        msg(validate_stage_visibility(&l, &uses)),
        "C2: stage COMPUTE uses group 0 binding 4, which is not in the pipeline layout"
    );
    let ok = [(1, 4)];
    let uses = [su(ShaderStageSet::COMPUTE, StageBindings::Extracted(&ok))];
    assert_eq!(validate_stage_visibility(&l, &uses), Ok(()));
}

// BIND-86
#[test]
fn validation_does_not_change_its_inputs() {
    let g = [
        decl(0, ShaderStageSet::COMPUTE),
        decl(2, ShaderStageSet::NONE),
    ];
    let l = layout(&[Some(&g)]);
    let before: Vec<BindingDeclaration> = l.bind_group_layouts()[0]
        .as_ref()
        .expect("group")
        .entries()
        .to_vec();
    let pairs = [(0, 0), (0, 2)];
    let uses = [su(ShaderStageSet::VERTEX, StageBindings::Extracted(&pairs))];
    let copy = uses;
    let _ = validate_stage_visibility(&l, &uses);
    assert_eq!(
        l.bind_group_layouts()[0].as_ref().expect("group").entries(),
        before.as_slice()
    );
    assert_eq!(uses, copy);
}
