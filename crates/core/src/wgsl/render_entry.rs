//! 描画の入口点（頂点・フラグメント・mesh）の解決（TASK-1734）。
//!
//! 検査を通したモジュールから、段ごとに入口点を 1 つ選ぶ。
//! 当たらない場合はすべて `Err` で、渡された名前やソースの断片を失敗の句に載せない。

use super::ast::Declaration;
use super::check::CheckedModule;
use super::entry::REJECTION_KIND;
use super::resolve::SemanticError;
use super::validate::ValidationFailure;
use crate::error::ContractError;

const NOT_FOUND: &str = "entry point not found";
const NOT_AN_ENTRY: &str = "entry point not found: function has no stage attribute";
const NONE_VERTEX: &str = "no entry point was found for stage vertex";
const NONE_FRAGMENT: &str = "no entry point was found for stage fragment";
const NONE_MESH: &str = "no entry point was found for stage mesh";
const MANY_VERTEX: &str =
    "multiple entry points were found for stage vertex, but no entry point was specified";
const MANY_FRAGMENT: &str =
    "multiple entry points were found for stage fragment, but no entry point was specified";
const MANY_MESH: &str =
    "multiple entry points were found for stage mesh, but no entry point was specified";

/// 解決する描画の段。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum RenderStage {
    /// 頂点の段。
    Vertex,
    /// フラグメントの段。
    Fragment,
    /// mesh の段。
    Mesh,
}

/// 選んだ描画の入口点。
///
/// 外から構造体式では作れない。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::wgsl::{RenderEntry, RenderStage};
/// let _ = RenderEntry { name: String::new(), stage: RenderStage::Vertex, declaration: 0 };
/// ```
#[derive(Clone)]
#[non_exhaustive]
pub struct RenderEntry {
    name: String,
    stage: RenderStage,
    declaration: u32,
    module_id: u64,
}

impl RenderEntry {
    /// ソースの関数名。
    pub fn name(&self) -> &str {
        &self.name
    }

    /// 入口点の段。
    pub fn stage(&self) -> RenderStage {
        self.stage
    }

    /// モジュールの宣言の添字。
    pub(super) fn declaration(&self) -> u32 {
        self.declaration
    }

    /// 生成元のモジュールの識別子。
    pub(super) fn module_id(&self) -> u64 {
        self.module_id
    }
}

impl std::fmt::Debug for RenderEntry {
    /// 名前を出さない（段と宣言の添字だけ）。
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RenderEntry")
            .field("stage", &self.stage)
            .field("declaration", &self.declaration)
            .finish_non_exhaustive()
    }
}

/// 関数が宣言している段。
#[derive(Clone, Copy)]
enum Declared {
    Vertex,
    Fragment,
    Compute,
    Task,
    Mesh,
    RayGeneration,
    AnyHit,
    ClosestHit,
    Miss,
}

fn declared_of(name: &str) -> Option<Declared> {
    Some(match name {
        "vertex" => Declared::Vertex,
        "fragment" => Declared::Fragment,
        "compute" => Declared::Compute,
        "task" => Declared::Task,
        "mesh" => Declared::Mesh,
        "ray_generation" => Declared::RayGeneration,
        "any_hit" => Declared::AnyHit,
        "closest_hit" => Declared::ClosestHit,
        "miss" => Declared::Miss,
        _ => None?,
    })
}

/// 要る段と宣言の段が合えば `Ok`、違えば固定の句。
fn check_stage(stage: RenderStage, declared: Declared) -> Result<(), &'static str> {
    use Declared as D;
    use RenderStage as S;
    match (stage, declared) {
        (S::Vertex, D::Vertex) | (S::Fragment, D::Fragment) | (S::Mesh, D::Mesh) => Ok(()),
        (S::Vertex, D::Fragment) => Err("entry point is a fragment stage, not vertex"),
        (S::Vertex, D::Compute) => Err("entry point is a compute stage, not vertex"),
        (S::Vertex, D::Task) => Err("entry point is a task stage, not vertex"),
        (S::Vertex, D::Mesh) => Err("entry point is a mesh stage, not vertex"),
        (S::Vertex, D::RayGeneration) => Err("entry point is a ray_generation stage, not vertex"),
        (S::Vertex, D::AnyHit) => Err("entry point is an any_hit stage, not vertex"),
        (S::Vertex, D::ClosestHit) => Err("entry point is a closest_hit stage, not vertex"),
        (S::Vertex, D::Miss) => Err("entry point is a miss stage, not vertex"),
        (S::Fragment, D::Vertex) => Err("entry point is a vertex stage, not fragment"),
        (S::Fragment, D::Compute) => Err("entry point is a compute stage, not fragment"),
        (S::Fragment, D::Task) => Err("entry point is a task stage, not fragment"),
        (S::Fragment, D::Mesh) => Err("entry point is a mesh stage, not fragment"),
        (S::Fragment, D::RayGeneration) => {
            Err("entry point is a ray_generation stage, not fragment")
        }
        (S::Fragment, D::AnyHit) => Err("entry point is an any_hit stage, not fragment"),
        (S::Fragment, D::ClosestHit) => Err("entry point is a closest_hit stage, not fragment"),
        (S::Fragment, D::Miss) => Err("entry point is a miss stage, not fragment"),
        (S::Mesh, D::Vertex) => Err("entry point is a vertex stage, not mesh"),
        (S::Mesh, D::Fragment) => Err("entry point is a fragment stage, not mesh"),
        (S::Mesh, D::Compute) => Err("entry point is a compute stage, not mesh"),
        (S::Mesh, D::Task) => Err("entry point is a task stage, not mesh"),
        (S::Mesh, D::RayGeneration) => Err("entry point is a ray_generation stage, not mesh"),
        (S::Mesh, D::AnyHit) => Err("entry point is an any_hit stage, not mesh"),
        (S::Mesh, D::ClosestHit) => Err("entry point is a closest_hit stage, not mesh"),
        (S::Mesh, D::Miss) => Err("entry point is a miss stage, not mesh"),
    }
}

fn not_found() -> ContractError {
    ContractError::ArtifactRejected {
        kind: REJECTION_KIND,
        reason: NOT_FOUND.to_string(),
    }
}

fn unlocated(reason: &'static str) -> ContractError {
    ContractError::ArtifactRejected {
        kind: REJECTION_KIND,
        reason: reason.to_string(),
    }
}

/// 段ごとに描画の入口点を 1 つ選ぶ。
///
/// 照らす順は、名前の NUL、全部の入口点の `@workgroup_size` の定数、名前の引き当てか段ごとの数え上げ、段。
/// `entry_point` が `None` のときは、その段の入口点がちょうど 1 つのときだけ選ぶ。
/// 当たらない場合はすべて `Err` で、`reason` に渡した名前を載せない。
///
/// ```
/// use fandhe_silicon_core::wgsl::{RenderStage, check_source, resolve_render_entry};
/// let module = check_source(
///     "@vertex fn v() -> @builtin(position) vec4<f32> { return vec4<f32>(); }\n@fragment fn f() {}",
/// )
/// .unwrap();
/// let v = resolve_render_entry(&module, RenderStage::Vertex, None).unwrap();
/// assert_eq!((v.name(), v.stage()), ("v", RenderStage::Vertex));
/// let f = resolve_render_entry(&module, RenderStage::Fragment, Some("f")).unwrap();
/// assert_eq!(f.name(), "f");
/// assert!(resolve_render_entry(&module, RenderStage::Vertex, Some("zzz")).is_err());
/// ```
pub fn resolve_render_entry(
    module: &CheckedModule,
    stage: RenderStage,
    entry_point: Option<&str>,
) -> Result<RenderEntry, ContractError> {
    resolve_render_entry_located(module, stage, entry_point)
        .map_err(|failure| failure.to_contract_error())
}

/// [`resolve_render_entry`] の本体。段の合わない入口点の拒否は診断に関数の名前の位置を持つ。
///
/// 描画の検証（`validate_render_stage`）が、位置を落とさずに運ぶために呼ぶ。
pub(super) fn resolve_render_entry_located(
    module: &CheckedModule,
    stage: RenderStage,
    entry_point: Option<&str>,
) -> Result<RenderEntry, ValidationFailure> {
    let unlocated_failure = |error: ContractError| ValidationFailure::rejection(error, None);
    if let Some(name) = entry_point {
        super::entry_point::check_entry_point_name(name).map_err(unlocated_failure)?;
    }
    super::workgroup_size::check_constant_workgroup_sizes(module).map_err(unlocated_failure)?;
    let (unit, source, _) = module.parts();
    let functions = unit
        .declarations
        .iter()
        .enumerate()
        .filter_map(|(i, d)| match d {
            Declaration::Function(f) => Some((i, f)),
            _ => None,
        });
    let declared = |f: &super::ast::FunctionDecl| {
        f.attributes
            .iter()
            .find_map(|a| a.name.text(source).and_then(declared_of))
    };
    let make = |index: usize, f: &super::ast::FunctionDecl| {
        let name = f
            .name
            .text(source)
            .ok_or_else(|| unlocated_failure(not_found()))?;
        Ok(RenderEntry {
            name: name.to_string(),
            stage,
            declaration: u32::try_from(index).map_err(|_| unlocated_failure(not_found()))?,
            module_id: module.id(),
        })
    };
    if let Some(wanted) = entry_point {
        let mut found = None;
        for (index, function) in functions {
            if function.name.text(source) == Some(wanted) {
                found = Some((index, function));
                break;
            }
        }
        let Some((index, function)) = found else {
            return Err(unlocated_failure(not_found()));
        };
        let located = |message: &'static str| {
            ValidationFailure::semantic(SemanticError::new(message, function.name.span), source)
        };
        let Some(d) = declared(function) else {
            return Err(located(NOT_AN_ENTRY));
        };
        check_stage(stage, d).map_err(located)?;
        return make(index, function);
    }
    let (none, many) = match stage {
        RenderStage::Vertex => (NONE_VERTEX, MANY_VERTEX),
        RenderStage::Fragment => (NONE_FRAGMENT, MANY_FRAGMENT),
        RenderStage::Mesh => (NONE_MESH, MANY_MESH),
    };
    let mut selected = None;
    for (index, function) in functions {
        let Some(d) = declared(function) else {
            continue;
        };
        if check_stage(stage, d).is_err() {
            continue;
        }
        if selected.is_some() {
            return Err(unlocated_failure(unlocated(many)));
        }
        selected = Some((index, function));
    }
    match selected {
        Some((index, function)) => make(index, function),
        None => Err(unlocated_failure(unlocated(none))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wgsl::check_source;

    const V: &str = "@vertex fn {} () -> @builtin(position) vec4<f32> { return vec4<f32>(); }";

    fn vert(name: &str) -> String {
        V.replace("{} ", name)
    }

    fn module(source: &str) -> CheckedModule {
        check_source(source).unwrap_or_else(|e| panic!("{source}: {e}"))
    }

    fn reason(error: ContractError) -> String {
        match error {
            ContractError::ArtifactRejected { kind, reason } => {
                assert_eq!(kind, "wgsl");
                reason
            }
            other => panic!("{other:?}"),
        }
    }

    const STAGES: [RenderStage; 3] = [
        RenderStage::Vertex,
        RenderStage::Fragment,
        RenderStage::Mesh,
    ];

    // TASK-1734: 名前を指すとその段のその名前だけが選ばれる。
    #[test]
    fn selects_named_entry() {
        let source = format!(
            "{}\n{}\n@fragment fn f1() {{}}\n@fragment fn f2() {{}}\n@compute @workgroup_size(1) fn c() {{}}\n",
            vert("v1"),
            vert("v2")
        );
        let m = module(&source);
        let e = resolve_render_entry(&m, RenderStage::Vertex, Some("v2")).unwrap();
        assert_eq!(
            (e.name(), e.stage(), e.declaration()),
            ("v2", RenderStage::Vertex, 1)
        );
        assert_eq!(e.module_id(), m.id());
        let e = resolve_render_entry(&m, RenderStage::Fragment, Some("f2")).unwrap();
        assert_eq!(
            (e.name(), e.stage(), e.declaration()),
            ("f2", RenderStage::Fragment, 3)
        );
    }

    // TASK-1734: 名前が無い・空は位置なしで拒否する。
    #[test]
    fn not_found_has_no_location() {
        let m = module(&format!("{}\n@fragment fn f() {{}}", vert("v")));
        for stage in STAGES {
            for name in ["", "zzz", "V"] {
                let r = reason(resolve_render_entry(&m, stage, Some(name)).unwrap_err());
                assert_eq!(r, NOT_FOUND);
            }
        }
    }

    // TASK-1734: 段の無い関数は位置つきで拒否する。
    #[test]
    fn function_without_stage_is_located() {
        let m = module("\nfn helper() {}");
        for stage in STAGES {
            let r = reason(resolve_render_entry(&m, stage, Some("helper")).unwrap_err());
            assert_eq!(r, format!("2:4: {NOT_AN_ENTRY}"));
        }
    }

    // TASK-1734: 段が違う入口点は、宣言の段と要る段を載せて位置つきで拒否する。
    #[test]
    fn stage_mismatch_is_located() {
        let cases = [
            ("@fragment fn e() {}", "fragment", RenderStage::Vertex),
            (
                "@vertex fn e() -> @builtin(position) vec4<f32> { return vec4<f32>(); }",
                "vertex",
                RenderStage::Fragment,
            ),
            (
                "@compute @workgroup_size(1) fn e() {}",
                "compute",
                RenderStage::Vertex,
            ),
            (
                "@compute @workgroup_size(1) fn e() {}",
                "compute",
                RenderStage::Fragment,
            ),
            (
                "@task @workgroup_size(1) fn e() {}",
                "task",
                RenderStage::Vertex,
            ),
            (
                "@mesh(o) @workgroup_size(1) fn e() {}",
                "mesh",
                RenderStage::Fragment,
            ),
        ];
        for (body, declared, stage) in cases {
            let source = format!("enable wgpu_mesh_shader;\nvar<private> o: i32;\n{body}");
            let m = module(&source);
            let r = reason(resolve_render_entry(&m, stage, Some("e")).unwrap_err());
            let want = if stage == RenderStage::Vertex {
                "vertex"
            } else {
                "fragment"
            };
            assert!(r.ends_with(&format!("{declared} stage, not {want}")), "{r}");
            assert!(r.contains(": entry point is a"), "{r}");
        }
        for (attributes, declared, article) in [
            ("@ray_generation", "ray_generation", "a"),
            ("@any_hit @incoming_payload(p)", "any_hit", "an"),
            ("@closest_hit @incoming_payload(p)", "closest_hit", "a"),
            ("@miss @incoming_payload(p)", "miss", "a"),
        ] {
            let source = format!(
                "enable wgpu_ray_tracing_pipeline;\nvar<incoming_ray_payload> p: i32;\n{attributes} fn e() {{}}"
            );
            let m = module(&source);
            for (stage, want) in [
                (RenderStage::Vertex, "vertex"),
                (RenderStage::Fragment, "fragment"),
            ] {
                let r = reason(resolve_render_entry(&m, stage, Some("e")).unwrap_err());
                assert!(
                    r.ends_with(&format!(
                        "entry point is {article} {declared} stage, not {want}"
                    )),
                    "{r}"
                );
                assert!(r.starts_with("3:"), "{r}");
            }
        }
    }

    // TASK-1734: 指定なしは、その段の入口点がちょうど 1 つのときだけ選ぶ。
    #[test]
    fn unspecified_counts_only_requested_stage() {
        let m = module(&format!(
            "{}\n@fragment fn f1() {{}}\n@fragment fn f2() {{}}\n@compute @workgroup_size(1) fn c() {{}}",
            vert("v")
        ));
        let e = resolve_render_entry(&m, RenderStage::Vertex, None).unwrap();
        assert_eq!(e.name(), "v");
        let r = reason(resolve_render_entry(&m, RenderStage::Fragment, None).unwrap_err());
        assert_eq!(r, MANY_FRAGMENT);
        let many = module(&format!("{}\n{}", vert("a"), vert("b")));
        assert_eq!(
            reason(resolve_render_entry(&many, RenderStage::Vertex, None).unwrap_err()),
            MANY_VERTEX
        );
        for source in ["", "fn f() {}", "@compute @workgroup_size(1) fn c() {}"] {
            let m = module(source);
            assert_eq!(
                reason(resolve_render_entry(&m, RenderStage::Vertex, None).unwrap_err()),
                NONE_VERTEX
            );
            assert_eq!(
                reason(resolve_render_entry(&m, RenderStage::Fragment, None).unwrap_err()),
                NONE_FRAGMENT
            );
        }
        let frag_only = module("@fragment fn f() {}");
        assert_eq!(
            reason(resolve_render_entry(&frag_only, RenderStage::Vertex, None).unwrap_err()),
            NONE_VERTEX
        );
    }

    // TASK-1737: mesh の入口点は、ほかの段と同じ規則で選ばれ、拒否される。
    #[test]
    fn mesh_entries_follow_the_same_rules() {
        let mesh = |name: &str| format!("@mesh(o) @workgroup_size(1) fn {name}() {{}}\n");
        let head = "enable wgpu_mesh_shader;\nvar<private> o: i32;\n";
        let resolve = |source: &str, name: Option<&str>| {
            resolve_render_entry(&module(source), RenderStage::Mesh, name)
        };
        let one = format!("{head}{}@fragment fn f() {{}}\n{}", vert("v"), mesh("m1"));
        for name in [None, Some("m1")] {
            let e = resolve(&one, name).unwrap();
            assert_eq!((e.name(), e.stage()), ("m1", RenderStage::Mesh));
        }
        let two = format!("{one}{}", mesh("m2"));
        assert_eq!(resolve(&two, Some("m2")).unwrap().name(), "m2");
        assert_eq!(reason(resolve(&two, None).unwrap_err()), MANY_MESH);
        for source in ["", "@fragment fn f() {}", "fn f() {}"] {
            assert_eq!(reason(resolve(source, None).unwrap_err()), NONE_MESH);
        }
        for (attributes, declared) in [
            ("@fragment", "a fragment"),
            ("@compute @workgroup_size(1)", "a compute"),
            ("@task @workgroup_size(1)", "a task"),
            ("@ray_generation", "a ray_generation"),
            ("@any_hit @incoming_payload(p)", "an any_hit"),
            ("@closest_hit @incoming_payload(p)", "a closest_hit"),
            ("@miss @incoming_payload(p)", "a miss"),
        ] {
            let source = format!(
                "enable wgpu_mesh_shader, wgpu_ray_tracing_pipeline;\n\
                var<incoming_ray_payload> p: i32;\n{attributes}\nfn e() {{}}"
            );
            assert_eq!(
                reason(resolve(&source, Some("e")).unwrap_err()),
                format!("4:4: entry point is {declared} stage, not mesh")
            );
        }
        assert_eq!(
            reason(resolve(&vert("v"), Some("v")).unwrap_err()),
            "1:12: entry point is a vertex stage, not mesh"
        );
    }

    // TASK-1734: NUL と定数の `@workgroup_size` の誤りは、名前の引き当てより先に拒否する。
    #[test]
    fn earlier_checks_come_first() {
        let m = module("@compute @workgroup_size(0) fn c() {}\n@fragment fn f() {}");
        for stage in STAGES {
            assert!(matches!(
                resolve_render_entry(&m, stage, Some("a\0")),
                Err(ContractError::InvalidArgument(_))
            ));
        }
        let ok = module("@fragment fn f() {}");
        assert!(matches!(
            resolve_render_entry(&ok, RenderStage::Fragment, Some("f\0")),
            Err(ContractError::InvalidArgument(_))
        ));
    }

    // TASK-1734: 範囲の外の定数の `@workgroup_size` は、指定の有無にかかわらず compute の解決と同じ句で拒否する。
    #[test]
    fn workgroup_size_checked_like_compute() {
        use crate::capability::BackendKind;
        let m = module("@compute @workgroup_size(0) fn c() {}\n@fragment fn f() {}");
        let expected = format!(
            "{:?}",
            crate::wgsl::resolve_compute_entry(&m, "c", BackendKind::Metal).unwrap_err()
        );
        for entry in [Some("f"), None] {
            let e = resolve_render_entry(&m, RenderStage::Fragment, entry).unwrap_err();
            assert_eq!(format!("{e:?}"), expected);
        }
    }

    // TASK-1734: 句は短い ASCII で、渡した名前・識別子を載せない。
    #[test]
    fn messages_do_not_leak() {
        for message in [
            NOT_FOUND,
            NOT_AN_ENTRY,
            NONE_VERTEX,
            NONE_FRAGMENT,
            NONE_MESH,
            MANY_VERTEX,
            MANY_FRAGMENT,
            MANY_MESH,
        ] {
            assert!(message.is_ascii() && message.len() <= 128);
        }
        let m = module("@fragment fn secret_fn() {}\nfn other_fn() {}");
        let shown = format!(
            "{:?}",
            resolve_render_entry(&m, RenderStage::Fragment, Some("nope_name"))
        );
        assert!(!shown.contains("nope_name") && !shown.contains("secret_fn"));
        let e = resolve_render_entry(&m, RenderStage::Fragment, None).unwrap();
        assert_eq!(e.name(), "secret_fn");
        assert!(!format!("{e:?}").contains("secret_fn"));
        let r =
            reason(resolve_render_entry(&m, RenderStage::Fragment, Some("other_fn")).unwrap_err());
        assert!(!r.contains("other_fn"));
    }
}
