//! 描画の入口点の解決を外の crate から公開の入口だけで確かめる統合テスト（TASK-1734）。
//!
//! 名前で選ぶ場合・名前を指定しない場合・拒否の各場合・照らす順・`reason` の不変条件を、
//! 頂点とフラグメントの両方の段で照らす。feature `wgsl` が要る。device は使わない。

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::wgsl::{
    CheckedModule, RenderStage, check_source, resolve_compute_entry, resolve_render_entry,
};

/// 両方の段と、`reason` に出る段の綴り。
const STAGES: [(RenderStage, &str); 2] = [
    (RenderStage::Vertex, "vertex"),
    (RenderStage::Fragment, "fragment"),
];

/// 検査を通るソースから検査済みのモジュールを作る。
fn module(source: &str) -> CheckedModule {
    check_source(source).unwrap_or_else(|e| panic!("{source}: {e}"))
}

/// `ArtifactRejected` の共通の不変条件（種別・ASCII・128 バイト以下）を照らして `reason` を返す。
fn rejected(error: ContractError) -> String {
    match error {
        ContractError::ArtifactRejected { kind, reason } => {
            assert_eq!(kind, "wgsl");
            assert!(reason.is_ascii() && reason.len() <= 128, "{reason}");
            reason
        }
        other => panic!("expected ArtifactRejected: {other:?}"),
    }
}

/// `marker` の最初の出現の行・列から作る `"<行>:<列>: "` の接頭辞。
fn located_at(source: &str, marker: &str) -> String {
    let offset = source.find(marker).expect("marker");
    let before = &source[..offset];
    let line = before.matches('\n').count() + 1;
    let column = offset - before.rfind('\n').map_or(0, |i| i + 1) + 1;
    format!("{line}:{column}: ")
}

/// 頂点の入口点の宣言。
fn vertex(name: &str) -> String {
    format!("@vertex fn {name}() -> @builtin(position) vec4<f32> {{ return vec4<f32>(); }}\n")
}

/// フラグメントの入口点の宣言。
fn fragment(name: &str) -> String {
    format!("@fragment fn {name}() {{}}\n")
}

/// 段ごとの入口点の宣言。
fn declare(stage: RenderStage, name: &str) -> String {
    match stage {
        RenderStage::Vertex => vertex(name),
        _ => fragment(name),
    }
}

const COMPUTE: &str = "@compute @workgroup_size(1) fn zq_compute() {}\n";

/// 描画の解決を呼んで `reason` を取る。
fn render_reason(m: &CheckedModule, stage: RenderStage, name: Option<&str>) -> String {
    rejected(resolve_render_entry(m, stage, name).unwrap_err())
}

// ART-208
#[test]
fn a_given_name_selects_only_that_entry_point() {
    let source = format!(
        "{}{}{}{}{COMPUTE}",
        vertex("zq_vert_a"),
        vertex("zq_vert_b"),
        fragment("zq_frag_a"),
        fragment("zq_frag_b"),
    );
    let m = module(&source);
    let mut bad = Vec::new();
    for (stage, wanted, same_stage, other_stage) in [
        (
            RenderStage::Vertex,
            "zq_vert_b",
            ["zq_vert_a"],
            ["zq_frag_a", "zq_frag_b", "zq_compute"],
        ),
        (
            RenderStage::Fragment,
            "zq_frag_a",
            ["zq_frag_b"],
            ["zq_vert_a", "zq_vert_b", "zq_compute"],
        ),
    ] {
        let entry = resolve_render_entry(&m, stage, Some(wanted)).unwrap();
        if entry.name() != wanted || entry.stage() != stage {
            bad.push(format!("{wanted}: {:?}", entry.stage()));
        }
        // 同じ段の別の入口点は成功し、名前と段が一致する。
        for other in same_stage {
            match resolve_render_entry(&m, stage, Some(other)) {
                Ok(e) if e.name() == other && e.stage() == stage => {}
                Ok(e) => bad.push(format!("{other} selected {} ({:?})", e.name(), e.stage())),
                Err(e) => bad.push(format!("{other} failed: {e:?}")),
            }
        }
        // 別の段・計算の入口点は拒否される。
        for other in other_stage {
            if let Ok(e) = resolve_render_entry(&m, stage, Some(other)) {
                bad.push(format!("{other} accepted as {}", e.name()));
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

// ART-208
#[test]
fn missing_and_empty_names_are_not_found_without_a_position() {
    let sources = [
        format!("{}{}", vertex("zq_vert_a"), fragment("zq_frag_a")),
        "fn zq_plain() {}\n".to_string(),
    ];
    for source in &sources {
        let m = module(source);
        for (stage, _) in STAGES {
            for name in ["", "zq_missing_name", "ZQ_VERT_A", "Zq_Frag_A"] {
                let reason = render_reason(&m, stage, Some(name));
                assert_eq!(reason, "entry point not found", "{name:?}");
            }
        }
    }
}

// ART-208
#[test]
fn a_different_stage_is_rejected_with_both_stages_and_a_position() {
    let mesh_prefix = "enable wgpu_mesh_shader;\nvar<private> o: i32;\n";
    let ray_prefix = "enable wgpu_ray_tracing_pipeline;\nvar<incoming_ray_payload> p: i32;\n";
    // (前置き, 属性, 宣言の段の句)
    let cases = [
        ("", "@compute @workgroup_size(1)", "a compute"),
        (mesh_prefix, "@task @workgroup_size(1)", "a task"),
        (mesh_prefix, "@mesh(o) @workgroup_size(1)", "a mesh"),
        (ray_prefix, "@ray_generation", "a ray_generation"),
        (ray_prefix, "@any_hit @incoming_payload(p)", "an any_hit"),
        (
            ray_prefix,
            "@closest_hit @incoming_payload(p)",
            "a closest_hit",
        ),
        (ray_prefix, "@miss @incoming_payload(p)", "a miss"),
    ];
    let mut bad = Vec::new();
    for (stage, wanted) in STAGES {
        // 頂点の入力に `@fragment`、フラグメントの入力に `@vertex`。
        let (attribute, article) = match stage {
            RenderStage::Vertex => ("@fragment", "a fragment"),
            _ => ("@vertex", "a vertex"),
        };
        let body = if attribute == "@vertex" {
            "-> @builtin(position) vec4<f32> { return vec4<f32>(); }"
        } else {
            "{}"
        };
        let source = format!("{attribute} fn zq_other_stage() {body}\n");
        let m = module(&source);
        let reason = render_reason(&m, stage, Some("zq_other_stage"));
        let expected = format!(
            "{}entry point is {article} stage, not {wanted}",
            located_at(&source, "zq_other_stage(")
        );
        if reason != expected {
            bad.push(format!("{wanted}: {reason}"));
        }
        for (prefix, attributes, article) in cases {
            let source = format!("{prefix}{attributes} fn zq_other_stage() {{}}\n");
            let m = module(&source);
            let reason = render_reason(&m, stage, Some("zq_other_stage"));
            let declared = article.split(' ').nth(1).unwrap();
            let expected = format!(
                "{}entry point is {article} stage, not {wanted}",
                located_at(&source, "zq_other_stage(")
            );
            if reason != expected || !reason.contains(declared) {
                bad.push(format!("{attributes} {wanted}: {reason}"));
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

// ART-208
#[test]
fn a_function_without_a_stage_attribute_is_not_an_entry_point() {
    for (stage, _) in STAGES {
        let source = format!("\nfn zq_helper_fn() {{}}\n{}", fragment("zq_frag_a"));
        let m = module(&source);
        let reason = render_reason(&m, stage, Some("zq_helper_fn"));
        assert_eq!(
            reason,
            format!(
                "{}entry point not found: function has no stage attribute",
                located_at(&source, "zq_helper_fn")
            )
        );
    }
}

// ART-208
#[test]
fn no_name_and_no_entry_point_of_the_stage_is_rejected_without_a_position() {
    let sources = [
        (String::new(), [false, false]),
        ("fn zq_plain() {}\n".to_string(), [false, false]),
        (COMPUTE.to_string(), [false, false]),
        (fragment("zq_frag_a"), [false, true]),
        (vertex("zq_vert_a"), [true, false]),
    ];
    let mut bad = Vec::new();
    for (source, present) in &sources {
        let m = module(source);
        for ((stage, label), present) in STAGES.into_iter().zip(present) {
            let result = resolve_render_entry(&m, stage, None);
            if *present {
                if result.is_err() {
                    bad.push(format!("{source:?} {label}: unexpected Err"));
                }
                continue;
            }
            let reason = rejected(result.unwrap_err());
            if reason != format!("no entry point was found for stage {label}") {
                bad.push(format!("{source:?} {label}: {reason}"));
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

// ART-208
#[test]
fn no_name_and_several_entry_points_of_the_stage_is_rejected_without_a_position() {
    for (stage, label) in STAGES {
        let source = format!(
            "{}{}{COMPUTE}",
            declare(stage, "zq_many_a"),
            declare(stage, "zq_many_b")
        );
        let m = module(&source);
        assert_eq!(
            render_reason(&m, stage, None),
            format!(
                "multiple entry points were found for stage {label}, but no entry point was specified"
            )
        );
        // 名前を指定すれば選べる。
        let entry = resolve_render_entry(&m, stage, Some("zq_many_b")).unwrap();
        assert_eq!(entry.name(), "zq_many_b");
    }
}

// ART-208
#[test]
fn no_name_counts_only_the_requested_stage() {
    let cases = [
        (
            format!(
                "{}{}{}{COMPUTE}",
                fragment("zq_frag_a"),
                fragment("zq_frag_b"),
                vertex("zq_vert_only")
            ),
            RenderStage::Vertex,
            "zq_vert_only",
            RenderStage::Fragment,
            "fragment",
        ),
        (
            format!(
                "{}{}{}{COMPUTE}",
                vertex("zq_vert_a"),
                vertex("zq_vert_b"),
                fragment("zq_frag_only")
            ),
            RenderStage::Fragment,
            "zq_frag_only",
            RenderStage::Vertex,
            "vertex",
        ),
    ];
    for (source, single, single_name, many, many_label) in cases {
        let m = module(&source);
        let entry = resolve_render_entry(&m, single, None).unwrap();
        assert_eq!((entry.name(), entry.stage()), (single_name, single));
        assert_eq!(
            render_reason(&m, many, None),
            format!(
                "multiple entry points were found for stage {many_label}, but no entry point was specified"
            )
        );
    }
}

// ART-208
#[test]
fn a_nul_in_the_name_is_an_invalid_argument_before_anything_else() {
    let source = format!(
        "@compute @workgroup_size(0) fn zq_bad_size() {{}}\n{}",
        fragment("zq_frag_a")
    );
    let m = module(&source);
    for (stage, _) in STAGES {
        assert!(matches!(
            resolve_render_entry(&m, stage, Some("zq\0name")),
            Err(ContractError::InvalidArgument(_))
        ));
    }
}

// ART-208
#[test]
fn constant_workgroup_size_errors_precede_name_resolution() {
    let mut bad = Vec::new();
    for arguments in ["(0)", "(16385)", "(-1)", "(1.5)", "(v)"] {
        let source = format!(
            "var<private> v: u32;\n@compute @workgroup_size{arguments} fn zq_bad_size() {{}}\n{}{}",
            vertex("zq_vert_a"),
            fragment("zq_frag_a"),
        );
        let m = module(&source);
        let expected =
            rejected(resolve_compute_entry(&m, "zq_bad_size", BackendKind::Metal).unwrap_err());
        for (stage, label) in STAGES {
            let good = if label == "vertex" {
                "zq_vert_a"
            } else {
                "zq_frag_a"
            };
            for name in [Some(good), None, Some("zq_missing_name")] {
                let reason = render_reason(&m, stage, name);
                if reason != expected {
                    bad.push(format!("{arguments} {label} {name:?}: {reason}"));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

// ART-208
#[test]
fn rejections_never_carry_the_given_or_source_names() {
    let source = format!(
        "@compute @workgroup_size(1) fn zq_compute_fn() {{}}\nfn zq_helper_fn() {{}}\n{}{}",
        vertex("zq_vert_a"),
        fragment("zq_frag_a"),
    );
    let m = module(&source);
    let bad_size =
        module("@compute @workgroup_size(0) fn zq_bad_size() {}\n@fragment fn zq_frag_b() {}\n");
    let names = [
        "zq_compute_fn",
        "zq_helper_fn",
        "zq_vert_a",
        "zq_frag_a",
        "zq_missing_name",
        "zq_bad_size",
        "zq_frag_b",
    ];
    for (stage, _) in STAGES {
        let reasons = [
            render_reason(&m, stage, Some("zq_missing_name")),
            render_reason(&m, stage, Some("zq_compute_fn")),
            render_reason(&m, stage, Some("zq_helper_fn")),
            render_reason(
                &m,
                stage,
                Some(if stage == RenderStage::Vertex {
                    "zq_frag_a"
                } else {
                    "zq_vert_a"
                }),
            ),
            render_reason(&bad_size, stage, Some("zq_frag_b")),
            render_reason(&bad_size, stage, Some("zq_missing_name")),
        ];
        for reason in reasons {
            for name in names {
                assert!(!reason.contains(name), "{name}: {reason}");
            }
        }
    }
    let entry = resolve_render_entry(&m, RenderStage::Vertex, Some("zq_vert_a")).unwrap();
    assert!(!format!("{entry:?}").contains("zq_vert_a"));
}

// TASK-1737
#[test]
fn mesh_entry_points_are_selected_by_the_same_rules() {
    let head = "enable wgpu_mesh_shader;\nvar<private> o: i32;\n";
    let mesh = |name: &str| format!("@mesh(o) @workgroup_size(1) fn {name}() {{}}\n");
    let source = format!(
        "{head}{}{}{}{COMPUTE}",
        vertex("zq_vert_a"),
        fragment("zq_frag_a"),
        mesh("zq_mesh_a")
    );
    let one = module(&source);
    for name in [None, Some("zq_mesh_a")] {
        let entry = resolve_render_entry(&one, RenderStage::Mesh, name).unwrap();
        assert_eq!(
            (entry.name(), entry.stage()),
            ("zq_mesh_a", RenderStage::Mesh)
        );
    }
    for (name, declared) in [
        ("zq_vert_a", "vertex"),
        ("zq_frag_a", "fragment"),
        ("zq_compute", "compute"),
    ] {
        assert_eq!(
            render_reason(&one, RenderStage::Mesh, Some(name)),
            format!(
                "{}entry point is a {declared} stage, not mesh",
                located_at(&source, name)
            )
        );
    }
    assert_eq!(
        render_reason(&one, RenderStage::Mesh, Some("zq_missing_name")),
        "entry point not found"
    );
    let two = module(&format!("{source}{}", mesh("zq_mesh_b")));
    let entry = resolve_render_entry(&two, RenderStage::Mesh, Some("zq_mesh_b")).unwrap();
    assert_eq!(entry.name(), "zq_mesh_b");
    assert_eq!(
        render_reason(&two, RenderStage::Mesh, None),
        "multiple entry points were found for stage mesh, but no entry point was specified"
    );
    assert_eq!(
        render_reason(&module(&fragment("zq_frag_a")), RenderStage::Mesh, None),
        "no entry point was found for stage mesh"
    );
}
