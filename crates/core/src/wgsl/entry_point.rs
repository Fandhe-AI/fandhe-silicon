//! compute の入口点の解決（TASK-1622）。
//!
//! 検査を通したモジュールから、名前で指した compute の入口点を 1 つ選ぶ。
//! 当たらない場合はすべて `Err` で、渡された名前やソースの断片を失敗の句に載せない。

use super::ast::Declaration;
use super::check::{CheckedModule, OverrideIndex};
use super::entry::REJECTION_KIND;
use super::reachable::{overrides_in, reachable_declarations};
use super::resolve::SemanticError;
use super::validate::ValidationFailure;
use crate::capability::BackendKind;
use crate::error::ContractError;

const NOT_FOUND: &str = "entry point not found";
const NOT_AN_ENTRY: &str = "entry point not found: function has no stage attribute";
const RENDER_STAGE_VERTEX: &str = "entry point is a vertex stage, not compute";
const RENDER_STAGE_FRAGMENT: &str = "entry point is a fragment stage, not compute";
const RENDER_STAGE_TASK: &str = "entry point is a task stage, not compute";
const RENDER_STAGE_MESH: &str = "entry point is a mesh stage, not compute";
const RAY_STAGE_GENERATION: &str = "entry point is a ray_generation stage, not compute";
const RAY_STAGE_ANY_HIT: &str = "entry point is an any_hit stage, not compute";
const RAY_STAGE_CLOSEST_HIT: &str = "entry point is a closest_hit stage, not compute";
const RAY_STAGE_MISS: &str = "entry point is a miss stage, not compute";

/// 選んだ compute の入口点。
///
/// 外から構造体式では作れない。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::wgsl::ComputeEntry;
/// let _ = ComputeEntry { name: String::new(), declaration: 0, overrides: vec![] };
/// ```
#[derive(Clone)]
#[non_exhaustive]
pub struct ComputeEntry {
    name: String,
    declaration: u32,
    overrides: Vec<OverrideIndex>,
    module_id: u64,
}

impl ComputeEntry {
    /// 渡された名前そのまま。
    pub fn name(&self) -> &str {
        &self.name
    }

    /// 入口点から届く `override` の番号。昇順で重複なし。`resolve_overrides` の集合に渡せる。
    ///
    /// ```
    /// use fandhe_silicon_core::capability::BackendKind;
    /// use fandhe_silicon_core::wgsl::{check_source, resolve_compute_entry, resolve_overrides};
    /// let module = check_source(
    ///     "override a: u32 = 1;\noverride b: u32 = 2;\n@compute @workgroup_size(b) fn e() {}",
    /// )
    /// .unwrap();
    /// let entry = resolve_compute_entry(&module, "e", BackendKind::Metal).unwrap();
    /// assert_eq!(entry.overrides(), &module.overrides()[1..2].iter().map(|o| o.index()).collect::<Vec<_>>());
    /// assert!(resolve_overrides(&module, entry.overrides(), &[]).is_ok());
    /// ```
    pub fn overrides(&self) -> &[OverrideIndex] {
        &self.overrides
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

impl std::fmt::Debug for ComputeEntry {
    /// 名前を出さない（宣言の添字だけ）。
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ComputeEntry")
            .field("declaration", &self.declaration)
            .finish_non_exhaustive()
    }
}

/// 関数が持つ段。
enum Stage {
    Compute,
    Render(&'static str),
    Ray(&'static str),
    None,
}

fn stage_of(name: &str) -> Stage {
    match name {
        "compute" => Stage::Compute,
        "vertex" => Stage::Render(RENDER_STAGE_VERTEX),
        "fragment" => Stage::Render(RENDER_STAGE_FRAGMENT),
        "task" => Stage::Render(RENDER_STAGE_TASK),
        "mesh" => Stage::Render(RENDER_STAGE_MESH),
        "ray_generation" => Stage::Ray(RAY_STAGE_GENERATION),
        "any_hit" => Stage::Ray(RAY_STAGE_ANY_HIT),
        "closest_hit" => Stage::Ray(RAY_STAGE_CLOSEST_HIT),
        "miss" => Stage::Ray(RAY_STAGE_MISS),
        _ => Stage::None,
    }
}

fn not_found() -> ContractError {
    ContractError::ArtifactRejected {
        kind: REJECTION_KIND,
        reason: NOT_FOUND.to_string(),
    }
}

/// `entry_point` に NUL があれば `InvalidArgument`。ほかは通す（空文字列を含む）。
///
/// ```
/// use fandhe_silicon_core::wgsl::check_entry_point_name;
/// assert!(check_entry_point_name("main").is_ok());
/// assert!(check_entry_point_name("ma\0in").is_err());
/// ```
pub fn check_entry_point_name(entry_point: &str) -> Result<(), ContractError> {
    if entry_point.contains('\0') {
        return Err(ContractError::InvalidArgument(
            "entry point name contains NUL".to_string(),
        ));
    }
    Ok(())
}

/// 名前で指した compute の入口点を選ぶ。
///
/// 名前が無い・空・関数でない・段の無い関数・compute でない段はすべて `Err`。
/// 描画の段の入口点は、`backend` が描画の段を扱わない背後実装のときだけ `Unsupported` になる。
/// 名前を引く前に、モジュールの全部の入口点の `@workgroup_size` の定数の引数を照らす。
///
/// ```
/// use fandhe_silicon_core::capability::BackendKind;
/// use fandhe_silicon_core::wgsl::{check_source, resolve_compute_entry};
/// let module = check_source("@compute @workgroup_size(1) fn a() {}\n@compute @workgroup_size(1) fn b() {}").unwrap();
/// let entry = resolve_compute_entry(&module, "b", BackendKind::Metal).unwrap();
/// assert_eq!(entry.name(), "b");
/// assert!(resolve_compute_entry(&module, "", BackendKind::Metal).is_err());
/// assert!(resolve_compute_entry(&module, "c", BackendKind::Metal).is_err());
/// ```
pub fn resolve_compute_entry(
    module: &CheckedModule,
    entry_point: &str,
    backend: BackendKind,
) -> Result<ComputeEntry, ContractError> {
    resolve_compute_entry_located(module, entry_point, backend)
        .map_err(|failure| failure.to_contract_error())
}

/// [`resolve_compute_entry`] の本体。段の合わない入口点の拒否は診断に関数の名前の位置を持つ。
///
/// compute の検証（`validate_compute`）が、位置を落とさずに運ぶために呼ぶ。
/// `@workgroup_size` の定数の引数の拒否は診断に位置を持たない。
pub(super) fn resolve_compute_entry_located(
    module: &CheckedModule,
    entry_point: &str,
    backend: BackendKind,
) -> Result<ComputeEntry, ValidationFailure> {
    let unlocated = |error: ContractError| ValidationFailure::rejection(error, None);
    check_entry_point_name(entry_point).map_err(unlocated)?;
    super::workgroup_size::check_constant_workgroup_sizes(module).map_err(unlocated)?;
    let (unit, source, _) = module.parts();
    let found = unit
        .declarations
        .iter()
        .enumerate()
        .find_map(|(i, d)| match d {
            Declaration::Function(f) if f.name.text(source) == Some(entry_point) => Some((i, f)),
            _ => None,
        });
    let Some((index, function)) = found else {
        return Err(unlocated(not_found()));
    };
    let located = |message: &'static str| {
        ValidationFailure::semantic(SemanticError::new(message, function.name.span), source)
    };
    let stage = function
        .attributes
        .iter()
        .map(|a| a.name.text(source).map_or(Stage::None, stage_of))
        .find(|s| !matches!(s, Stage::None))
        .unwrap_or(Stage::None);
    match stage {
        Stage::Compute => {
            let declaration = u32::try_from(index).map_err(|_| unlocated(not_found()))?;
            let reached = reachable_declarations(module, declaration);
            Ok(ComputeEntry {
                name: entry_point.to_string(),
                declaration,
                overrides: overrides_in(module, &reached),
                module_id: module.id(),
            })
        }
        Stage::None => Err(located(NOT_AN_ENTRY)),
        Stage::Render(_) if backend == BackendKind::Cuda => {
            Err(unlocated(ContractError::Unsupported {
                op: "create_pipeline",
                backend,
            }))
        }
        Stage::Render(message) | Stage::Ray(message) => Err(located(message)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wgsl::check_source;

    const ALL: [BackendKind; 5] = [
        BackendKind::Metal,
        BackendKind::Vulkan,
        BackendKind::Cuda,
        BackendKind::Dx12Compute,
        BackendKind::Gl,
    ];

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

    /// 位置が関数の名前（`e`）の行・列であること。
    fn assert_located(reason: &str, source: &str) {
        let offset = source.find("fn e(").unwrap() + 3;
        let line = source[..offset].matches('\n').count() + 1;
        let column = offset - source[..offset].rfind('\n').map_or(0, |i| i + 1) + 1;
        assert!(
            reason.starts_with(&format!("{line}:{column}: ")),
            "{reason}"
        );
    }

    // TASK-1622: 指した名前の compute だけが選ばれる。
    #[test]
    fn selects_only_named_compute() {
        let source = "const k = 1;\n@compute @workgroup_size(1) fn a() {}\n@compute @workgroup_size(2) fn b() {}\n";
        let m = module(source);
        for backend in ALL {
            let entry = resolve_compute_entry(&m, "b", backend).unwrap();
            assert_eq!(entry.name(), "b");
            assert_eq!(entry.declaration, 2);
            let entry = resolve_compute_entry(&m, "a", backend).unwrap();
            assert_eq!(entry.declaration, 1);
        }
    }

    // TASK-1622: 見つからない場合は位置なしで拒否する（空文字列は自動で選ばない）。
    #[test]
    fn not_found_has_no_location() {
        let single = module("@compute @workgroup_size(1) fn a() {}");
        let none = module("fn f() {}");
        let konst = module("const a = 1;\n@compute @workgroup_size(1) fn m() {}");
        for backend in ALL {
            for (m, name) in [
                (&single, ""),
                (&single, "zzz"),
                (&none, "f_"),
                (&none, ""),
                (&konst, "a"),
            ] {
                let reason = reason(resolve_compute_entry(m, name, backend).unwrap_err());
                assert_eq!(reason, NOT_FOUND);
            }
        }
    }

    // TASK-1622: 段の無い関数は別の句で、関数の名前の位置を持つ。
    #[test]
    fn function_without_stage_is_located() {
        let m = module("\nfn helper() {}");
        for backend in ALL {
            let reason = reason(resolve_compute_entry(&m, "helper", backend).unwrap_err());
            assert_eq!(reason, format!("2:4: {NOT_AN_ENTRY}"));
        }
    }

    const RENDER: [(&str, &str); 4] = [
        (
            "@vertex fn e() -> @builtin(position) vec4<f32> { return vec4<f32>(); }",
            "vertex",
        ),
        ("@fragment fn e() {}", "fragment"),
        ("@task @workgroup_size(1) fn e() {}", "task"),
        ("@mesh(o) @workgroup_size(1) fn e() {}", "mesh"),
    ];

    // TASK-1622: 描画の段は `Unsupported` になる背後実装が 1 つだけで、ほかは段の名前と位置つきの拒否。
    #[test]
    fn render_stages() {
        for (source, stage) in RENDER {
            let source = format!("enable wgpu_mesh_shader;\nvar<private> o: i32;\n{source}");
            let m = module(&source);
            match resolve_compute_entry(&m, "e", BackendKind::Cuda).unwrap_err() {
                ContractError::Unsupported { op, backend } => {
                    assert_eq!(op, "create_pipeline");
                    assert_eq!(backend, BackendKind::Cuda);
                }
                other => panic!("{other:?}"),
            }
            for backend in [
                BackendKind::Metal,
                BackendKind::Vulkan,
                BackendKind::Dx12Compute,
                BackendKind::Gl,
            ] {
                let reason = reason(resolve_compute_entry(&m, "e", backend).unwrap_err());
                assert_located(&reason, &source);
                assert!(reason.contains(stage), "{reason}");
            }
        }
    }

    // TASK-1622: レイの段はどの背後実装でも拒否する。
    #[test]
    fn ray_stages() {
        for (attributes, stage) in [
            ("@ray_generation", "ray_generation"),
            ("@any_hit @incoming_payload(p)", "any_hit"),
            ("@closest_hit @incoming_payload(p)", "closest_hit"),
            ("@miss @incoming_payload(p)", "miss"),
        ] {
            let source = format!(
                "enable wgpu_ray_tracing_pipeline;\nvar<incoming_ray_payload> p: i32;\n{attributes} fn e() {{}}"
            );
            let m = module(&source);
            for backend in ALL {
                let reason = reason(resolve_compute_entry(&m, "e", backend).unwrap_err());
                assert_located(&reason, &source);
                assert!(reason.contains(stage), "{reason}");
            }
        }
    }

    // TASK-1622: NUL は名前の有無や段の判定より先に拒否する。
    #[test]
    fn nul_is_invalid_argument() {
        let m = module("@compute @workgroup_size(1) fn a() {}");
        assert!(matches!(
            check_entry_point_name("a\0"),
            Err(ContractError::InvalidArgument(_))
        ));
        assert!(check_entry_point_name("").is_ok());
        for backend in ALL {
            assert!(matches!(
                resolve_compute_entry(&m, "a\0", backend),
                Err(ContractError::InvalidArgument(_))
            ));
        }
    }

    // TASK-1622: 句は短い ASCII で、渡した名前・識別子を載せない。
    #[test]
    fn messages_do_not_leak() {
        for message in [
            NOT_FOUND,
            NOT_AN_ENTRY,
            RENDER_STAGE_VERTEX,
            RENDER_STAGE_FRAGMENT,
            RENDER_STAGE_TASK,
            RENDER_STAGE_MESH,
            RAY_STAGE_GENERATION,
            RAY_STAGE_ANY_HIT,
            RAY_STAGE_CLOSEST_HIT,
            RAY_STAGE_MISS,
        ] {
            assert!(message.is_ascii() && message.len() <= 128);
        }
        let m = module("@compute @workgroup_size(1) fn secret_fn() {}\nfn other_fn() {}");
        let shown = format!(
            "{:?}",
            resolve_compute_entry(&m, "nope_name", BackendKind::Metal)
        );
        assert!(!shown.contains("nope_name") && !shown.contains("secret_fn"));
        let entry = resolve_compute_entry(&m, "secret_fn", BackendKind::Metal).unwrap();
        assert!(!format!("{entry:?}").contains("secret_fn"));
        let reason = reason(resolve_compute_entry(&m, "other_fn", BackendKind::Metal).unwrap_err());
        assert!(!reason.contains("other_fn"));
    }

    // TASK-1622: 選んだ入口点から届く override だけが返り、解決に渡せる。
    #[test]
    fn entry_overrides_follow_selection() {
        let m = module(
            "override a: u32;\noverride b: u32;\n@compute @workgroup_size(a) fn x() {}\n@compute @workgroup_size(b) fn y() {}\n@compute @workgroup_size(1) fn z() {}",
        );
        let get = |n: &str| resolve_compute_entry(&m, n, BackendKind::Metal).unwrap();
        let idx: Vec<_> = m.overrides().iter().map(|o| o.index()).collect();
        assert_eq!(get("x").overrides(), &idx[0..1]);
        assert_eq!(get("y").overrides(), &idx[1..2]);
        assert!(get("z").overrides().is_empty());
        let none = crate::wgsl::resolve_overrides(&m, get("z").overrides(), &[]).unwrap();
        assert!(none.is_empty());
        let e = crate::wgsl::resolve_overrides(&m, get("x").overrides(), &[]).unwrap_err();
        assert!(matches!(e, ContractError::ArtifactRejected { .. }));
    }
}
