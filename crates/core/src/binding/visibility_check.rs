//! 可視性の能力の照らしと、段ごとの束縛の使用の照らし。
//!
//! どちらも状態を持たない純粋関数で、入力を変えない。対応づけ: TASK-2000（ポインタのみ）。

use super::{PipelineLayout, ShaderStageSet};
use crate::capability::{BackendKind, Capabilities, CapabilityLevel, FeatureId};
use crate::capability_requirement::{Requirement, check_requirements};
use crate::error::ContractError;
use crate::feature_key::{
    FEATURE_EXPERIMENTAL_MESH_SHADER, FEATURE_EXPERIMENTAL_RAY_TRACING_PIPELINES,
};

/// mesh 系の段（`TASK`・`MESH`）のマスク。
const MESH_MASK: u32 = ShaderStageSet::TASK.bits() | ShaderStageSet::MESH.bits();

/// ray tracing 系の段のマスク。
const RAY_MASK: u32 = ShaderStageSet::RAY_GENERATION.bits()
    | ShaderStageSet::ANY_HIT.bits()
    | ShaderStageSet::CLOSEST_HIT.bits()
    | ShaderStageSet::MISS.bits();

/// 可視性が要る機能の要求の列を返す。
///
/// `TASK`・`MESH` を含むと mesh shader の機能、`RAY_GENERATION`・`ANY_HIT`・`CLOSEST_HIT`・`MISS`
/// を含むと ray tracing pipeline の機能を要求する。両方なら mesh の要求が先。
/// 要求の段階は `required_level` が返す値。
///
/// ```
/// use fandhe_silicon_core::binding::{ShaderStageSet, visibility_requirements};
/// use fandhe_silicon_core::capability::CapabilityLevel;
/// let r = visibility_requirements(ShaderStageSet::TASK | ShaderStageSet::MISS, |_| CapabilityLevel::S2);
/// assert_eq!(r.len(), 2);
/// assert!(visibility_requirements(ShaderStageSet::VERTEX_FRAGMENT, |_| CapabilityLevel::S2).is_empty());
/// ```
#[must_use]
pub fn visibility_requirements(
    visibility: ShaderStageSet,
    required_level: fn(FeatureId) -> CapabilityLevel,
) -> Vec<Requirement> {
    let mut out = Vec::new();
    let mut push = |feature: FeatureId| {
        out.push(Requirement {
            feature,
            required: required_level(feature),
        });
    };
    if visibility.bits() & MESH_MASK != 0 {
        push(FEATURE_EXPERIMENTAL_MESH_SHADER);
    }
    if visibility.bits() & RAY_MASK != 0 {
        push(FEATURE_EXPERIMENTAL_RAY_TRACING_PIPELINES);
    }
    out
}

/// 可視性が device の能力で足りるかを照らす。
///
/// `has_graphics` が偽のとき、`COMPUTE` 以外の段を含む可視性は拒む。
/// それ以外は [`visibility_requirements`] を能力の問合せに当てる。
/// `NONE`・`COMPUTE` だけのときは要求が空で、`caps` を問い合わせずに `Ok(())`。
///
/// ```
/// use fandhe_silicon_core::backend_set::BackendSet;
/// use fandhe_silicon_core::binding::{ShaderStageSet, check_visibility_capability};
/// use fandhe_silicon_core::capability::{Capabilities, CapabilityLevel, FeatureId, LimitsTable};
/// use fandhe_silicon_core::error::ContractError;
/// static LIMITS: LimitsTable = LimitsTable {
///     max_buffer_bytes: 0,
///     max_dispatch_dims: [0, 0, 0],
///     max_texture_size: 0,
/// };
/// struct Dev;
/// impl Capabilities for Dev {
///     fn query(&self, _: FeatureId) -> CapabilityLevel {
///         CapabilityLevel::S2
///     }
///     fn limits(&self) -> &LimitsTable {
///         &LIMITS
///     }
/// }
/// let backend = BackendSet::from_bits(1).and_then(BackendSet::to_kind).unwrap();
/// let r = check_visibility_capability(
///     ShaderStageSet::VERTEX, false, "create_bind_group_layout", backend, &Dev, |_| CapabilityLevel::S1,
/// );
/// assert_eq!(r, Err(ContractError::Unsupported { op: "create_bind_group_layout", backend }));
/// ```
///
/// # Errors
///
/// - 描画の口が無く `COMPUTE` 以外の段を含むとき `ContractError::Unsupported { op, backend }`。
/// - 機能の段階が足りないとき、最初の不足の `ContractError::CapabilityInsufficient`。
pub fn check_visibility_capability<C: Capabilities + ?Sized>(
    visibility: ShaderStageSet,
    has_graphics: bool,
    op: &'static str,
    backend: BackendKind,
    caps: &C,
    required_level: fn(FeatureId) -> CapabilityLevel,
) -> Result<(), ContractError> {
    if !has_graphics && visibility.bits() & !ShaderStageSet::COMPUTE.bits() != 0 {
        return Err(ContractError::Unsupported { op, backend });
    }
    check_requirements(caps, &visibility_requirements(visibility, required_level))
}

/// 段が使う束縛の取り出し結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StageBindings<'a> {
    /// 取り出した使用の列。要素は（グループ番号, 束縛の番号）。
    Extracted(&'a [(u32, u32)]),
    /// 取り出していない。配置のすべての項目を使うものとして照らす。
    NotExtracted,
}

/// 1 つの段とその束縛の使用。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StageUse<'a> {
    /// 段。単独の段の定数 1 つでなければならない。
    pub stage: ShaderStageSet,
    /// その段が使う束縛。
    pub bindings: StageBindings<'a>,
}

/// 段の表。契約のビットの小さい順。
pub(super) const STAGES: [(ShaderStageSet, &str); 9] = [
    (ShaderStageSet::VERTEX, "VERTEX"),
    (ShaderStageSet::FRAGMENT, "FRAGMENT"),
    (ShaderStageSet::COMPUTE, "COMPUTE"),
    (ShaderStageSet::TASK, "TASK"),
    (ShaderStageSet::MESH, "MESH"),
    (ShaderStageSet::RAY_GENERATION, "RAY_GENERATION"),
    (ShaderStageSet::ANY_HIT, "ANY_HIT"),
    (ShaderStageSet::CLOSEST_HIT, "CLOSEST_HIT"),
    (ShaderStageSet::MISS, "MISS"),
];

/// 配置に対する段ごとの束縛の使用を照らす。
///
/// 段は契約のビットの小さい順（同じ段は渡された順）に見る。1 つの段の中では
/// グループ番号・束縛の番号が最小の外れを返す。
/// `NotExtracted` の段は、配置のすべての項目を使うものとして可視性が段を含むかを見る。
/// `Extracted` の段は、使う束縛ごとに配置から項目を引く。同じ番号の項目が複数あれば
/// すべてが段を含むときだけ通す。
///
/// ```
/// use fandhe_silicon_core::binding::{
///     BindGroupLayout, BindGroupLayoutDescriptor, BindingDeclaration, BindingType,
///     BufferBindingType, PipelineLayout, PipelineLayoutDescriptor, ShaderStageSet, StageBindings,
///     StageUse, validate_stage_visibility,
/// };
/// use fandhe_silicon_core::error::ContractError;
/// let entries = [BindingDeclaration::new(
///     0,
///     ShaderStageSet::COMPUTE,
///     BindingType::buffer(BufferBindingType::Uniform),
/// )];
/// let bgl = BindGroupLayout::__backend_new(0, &BindGroupLayoutDescriptor::new(&entries));
/// let layout = PipelineLayout::__backend_new(0, &PipelineLayoutDescriptor::new(&[Some(&bgl)], 0));
/// let uses = [StageUse { stage: ShaderStageSet::VERTEX, bindings: StageBindings::NotExtracted }];
/// match validate_stage_visibility(&layout, &uses) {
///     Err(ContractError::InvalidArgument(m)) => assert!(m.starts_with("C2:")),
///     other => panic!("{other:?}"),
/// }
/// ```
///
/// # Errors
///
/// すべて `ContractError::InvalidArgument`（文字列の頭は `C2:`）。
/// - `stages` に、単独の段でない `stage` があるとき（最初の 1 件）。
/// - 段が使う束縛が配置に無いとき、または項目の可視性がその段を含まないとき。
pub fn validate_stage_visibility(
    layout: &PipelineLayout,
    stages: &[StageUse<'_>],
) -> Result<(), ContractError> {
    for (i, u) in stages.iter().enumerate() {
        let bits = u.stage.bits();
        if !STAGES.iter().any(|(s, _)| *s == u.stage) {
            return Err(ContractError::InvalidArgument(format!(
                "C2: stage use {i} must name exactly one stage (bits {bits:#x})"
            )));
        }
    }
    let groups = layout.bind_group_layouts();
    for (stage, name) in &STAGES {
        for u in stages.iter().filter(|u| u.stage == *stage) {
            if let Some(msg) = first_violation(groups, *stage, name, u.bindings) {
                return Err(ContractError::InvalidArgument(msg));
            }
        }
    }
    Ok(())
}

/// 1 つの段の最小の外れの文字列。外れが無ければ `None`。
fn first_violation(
    groups: &[Option<super::BindGroupLayout>],
    stage: ShaderStageSet,
    name: &str,
    bindings: StageBindings<'_>,
) -> Option<String> {
    match bindings {
        StageBindings::NotExtracted => {
            let mut worst: Option<(usize, u32)> = None;
            for (g, group) in groups.iter().enumerate() {
                let Some(group) = group else { continue };
                for e in group.entries() {
                    if !e.visibility.contains(stage) {
                        let key = (g, e.binding);
                        if worst.is_none_or(|w| key < w) {
                            worst = Some(key);
                        }
                    }
                }
            }
            worst.map(|(g, b)| {
                format!(
                    "C2: stage {name} binding use was not extracted, so every layout entry counts as used; group {g} binding {b} visibility does not include the stage"
                )
            })
        }
        StageBindings::Extracted(pairs) => {
            // (グループ番号, 束縛の番号, 配置に無いか)
            let mut worst: Option<(u32, u32, bool)> = None;
            for &(g, b) in pairs {
                let entries = usize::try_from(g)
                    .ok()
                    .and_then(|i| groups.get(i))
                    .and_then(|x| x.as_ref())
                    .map(|x| x.entries());
                let mut found = false;
                let mut all_ok = true;
                if let Some(entries) = entries {
                    for e in entries.iter().filter(|e| e.binding == b) {
                        found = true;
                        all_ok &= e.visibility.contains(stage);
                    }
                }
                let missing = !found;
                if (missing || !all_ok) && worst.is_none_or(|w| (g, b) < (w.0, w.1)) {
                    worst = Some((g, b, missing));
                }
            }
            worst.map(|(g, b, missing)| {
                if missing {
                    format!(
                        "C2: stage {name} uses group {g} binding {b}, which is not in the pipeline layout"
                    )
                } else {
                    format!(
                        "C2: stage {name} uses group {g} binding {b}, whose visibility does not include the stage"
                    )
                }
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        BindGroupLayout, BindGroupLayoutDescriptor, BindingDeclaration, BindingType,
        BufferBindingType, PipelineLayoutDescriptor,
    };
    use super::*;
    use crate::backend_set::BackendSet;
    use crate::capability::LimitsTable;

    static LIMITS: LimitsTable = LimitsTable {
        max_buffer_bytes: 0,
        max_dispatch_dims: [0, 0, 0],
        max_texture_size: 0,
    };

    /// 機能ごとに段階を返す能力の模擬。
    struct Dev {
        mesh: CapabilityLevel,
        ray: CapabilityLevel,
    }

    impl Capabilities for Dev {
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

    fn backend() -> BackendKind {
        BackendSet::from_bits(1)
            .and_then(BackendSet::to_kind)
            .expect("backend")
    }

    fn decl(binding: u32, vis: ShaderStageSet) -> BindingDeclaration {
        BindingDeclaration::new(
            binding,
            vis,
            BindingType::buffer(BufferBindingType::Uniform),
        )
    }

    fn layout(groups: &[&[BindingDeclaration]]) -> PipelineLayout {
        let bgls: Vec<BindGroupLayout> = groups
            .iter()
            .map(|e| BindGroupLayout::__backend_new(0, &BindGroupLayoutDescriptor::new(e)))
            .collect();
        let refs: Vec<Option<&BindGroupLayout>> = bgls.iter().map(Some).collect();
        PipelineLayout::__backend_new(0, &PipelineLayoutDescriptor::new(&refs, 0))
    }

    fn msg(r: Result<(), ContractError>) -> String {
        match r {
            Err(ContractError::InvalidArgument(m)) => m,
            other => panic!("expected InvalidArgument, got {other:?}"),
        }
    }

    #[test]
    fn requirements_order_mesh_before_ray() {
        let all = ShaderStageSet::MISS | ShaderStageSet::TASK;
        let r = visibility_requirements(all, |_| CapabilityLevel::S1);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].feature, FEATURE_EXPERIMENTAL_MESH_SHADER);
        assert_eq!(r[1].feature, FEATURE_EXPERIMENTAL_RAY_TRACING_PIPELINES);
    }

    #[test]
    fn capability_insufficient_returns_first_shortfall() {
        let dev = Dev {
            mesh: CapabilityLevel::Unsupported,
            ray: CapabilityLevel::Unsupported,
        };
        let vis = ShaderStageSet::MESH | ShaderStageSet::MISS;
        let r =
            check_visibility_capability(vis, true, "op", backend(), &dev, |_| CapabilityLevel::S1);
        assert!(matches!(
            r,
            Err(ContractError::CapabilityInsufficient { feature, .. })
                if feature == FEATURE_EXPERIMENTAL_MESH_SHADER
        ));
        let dev = Dev {
            mesh: CapabilityLevel::S2,
            ray: CapabilityLevel::Unsupported,
        };
        let r =
            check_visibility_capability(vis, true, "op", backend(), &dev, |_| CapabilityLevel::S1);
        assert!(matches!(
            r,
            Err(ContractError::CapabilityInsufficient { feature, .. })
                if feature == FEATURE_EXPERIMENTAL_RAY_TRACING_PIPELINES
        ));
        let dev = Dev {
            mesh: CapabilityLevel::S2,
            ray: CapabilityLevel::S2,
        };
        assert_eq!(
            check_visibility_capability(vis, true, "op", backend(), &dev, |_| CapabilityLevel::S1),
            Ok(())
        );
    }

    #[test]
    fn non_single_stage_is_rejected() {
        let l = layout(&[&[decl(0, ShaderStageSet::VERTEX)]]);
        for stage in [ShaderStageSet::NONE, ShaderStageSet::VERTEX_FRAGMENT] {
            let uses = [StageUse {
                stage,
                bindings: StageBindings::NotExtracted,
            }];
            assert!(msg(validate_stage_visibility(&l, &uses)).starts_with("C2:"));
        }
    }

    #[test]
    fn not_extracted_reports_minimum_group_and_binding() {
        let g0 = [
            decl(3, ShaderStageSet::COMPUTE),
            decl(1, ShaderStageSet::VERTEX),
        ];
        let g1 = [decl(0, ShaderStageSet::COMPUTE)];
        let l = layout(&[&g0, &g1]);
        let uses = [StageUse {
            stage: ShaderStageSet::VERTEX,
            bindings: StageBindings::NotExtracted,
        }];
        let m = msg(validate_stage_visibility(&l, &uses));
        assert!(m.contains("group 0 binding 3"), "{m}");
    }

    #[test]
    fn extracted_missing_and_minimum_and_duplicates() {
        let g0 = [
            decl(0, ShaderStageSet::VERTEX),
            decl(1, ShaderStageSet::VERTEX),
            decl(1, ShaderStageSet::COMPUTE),
            decl(2, ShaderStageSet::COMPUTE),
        ];
        let l = layout(&[&g0]);
        let run = |pairs: &[(u32, u32)]| {
            let uses = [StageUse {
                stage: ShaderStageSet::VERTEX,
                bindings: StageBindings::Extracted(pairs),
            }];
            validate_stage_visibility(&l, &uses)
        };
        assert_eq!(run(&[(0, 0)]), Ok(()));
        assert_eq!(run(&[]), Ok(()));
        // 配置に無い（グループ外・束縛外）。
        assert!(msg(run(&[(5, 0)])).contains("not in the pipeline layout"));
        assert!(msg(run(&[(0, 9)])).contains("not in the pipeline layout"));
        // 同じ番号の項目の 1 つでも段を含まなければ拒む。
        assert!(msg(run(&[(0, 1)])).contains("does not include the stage"));
        // 最小の外れ（0,2 は可視性の外れ、0,9 は無い）。
        assert!(msg(run(&[(0, 9), (0, 2)])).contains("group 0 binding 2"));
    }

    #[test]
    fn stages_are_checked_in_contract_bit_order() {
        let l = layout(&[&[decl(0, ShaderStageSet::NONE)]]);
        let uses = [
            StageUse {
                stage: ShaderStageSet::MISS,
                bindings: StageBindings::NotExtracted,
            },
            StageUse {
                stage: ShaderStageSet::FRAGMENT,
                bindings: StageBindings::NotExtracted,
            },
            StageUse {
                stage: ShaderStageSet::VERTEX,
                bindings: StageBindings::NotExtracted,
            },
        ];
        assert!(msg(validate_stage_visibility(&l, &uses)).contains("stage VERTEX"));
        assert!(msg(validate_stage_visibility(&l, &uses[..2])).contains("stage FRAGMENT"));
    }

    #[test]
    fn capability_without_graphics_boundaries() {
        let dev = Dev {
            mesh: CapabilityLevel::S2,
            ray: CapabilityLevel::S2,
        };
        let check = |vis| {
            check_visibility_capability(vis, false, "op", backend(), &dev, |_| CapabilityLevel::S1)
        };
        assert_eq!(check(ShaderStageSet::NONE), Ok(()));
        assert_eq!(check(ShaderStageSet::COMPUTE), Ok(()));
        // 描画の口が無ければ、能力が足りていても COMPUTE 以外を含むと拒む。
        for vis in [
            ShaderStageSet::VERTEX,
            ShaderStageSet::COMPUTE | ShaderStageSet::FRAGMENT,
            ShaderStageSet::MESH,
        ] {
            assert!(matches!(
                check(vis),
                Err(ContractError::Unsupported { op: "op", .. })
            ));
        }
        // Unsupported は能力の不足より先に返る。
        let none = Dev {
            mesh: CapabilityLevel::Unsupported,
            ray: CapabilityLevel::Unsupported,
        };
        let r = check_visibility_capability(
            ShaderStageSet::MESH,
            false,
            "op",
            backend(),
            &none,
            |_| CapabilityLevel::S1,
        );
        assert!(matches!(r, Err(ContractError::Unsupported { .. })));
    }

    #[test]
    fn empty_layout_slots_are_skipped() {
        let bgl = BindGroupLayout::__backend_new(
            0,
            &BindGroupLayoutDescriptor::new(&[decl(4, ShaderStageSet::COMPUTE)]),
        );
        let l = PipelineLayout::__backend_new(
            0,
            &PipelineLayoutDescriptor::new(&[None, Some(&bgl)], 0),
        );
        let not_extracted = [StageUse {
            stage: ShaderStageSet::VERTEX,
            bindings: StageBindings::NotExtracted,
        }];
        let m = msg(validate_stage_visibility(&l, &not_extracted));
        assert!(m.contains("group 1 binding 4"), "{m}");
        let ok = [StageUse {
            stage: ShaderStageSet::COMPUTE,
            bindings: StageBindings::NotExtracted,
        }];
        assert_eq!(validate_stage_visibility(&l, &ok), Ok(()));
        let run = |pairs: &[(u32, u32)]| {
            let uses = [StageUse {
                stage: ShaderStageSet::COMPUTE,
                bindings: StageBindings::Extracted(pairs),
            }];
            validate_stage_visibility(&l, &uses)
        };
        assert_eq!(run(&[(1, 4)]), Ok(()));
        // 空きスロットの束縛は配置に無い。
        assert!(msg(run(&[(0, 4)])).contains("not in the pipeline layout"));
    }
}
