//! 描画の入口点の段ごとの拒否を、公開の入口だけで確かめる統合試験（TASK-1735）。feature `wgsl` が要る。
//!
//! 同じモジュールの compute の入口点を選んで検証し、描画の入口点の誤りが拒否と診断になることを照らす。
//! 能力の値は試験の中のスタブで、device・背後実装・GPU は使わない。

use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityEvidence, CapabilityLevel, FeatureId, LimitsTable,
};
use fandhe_silicon_core::compile_diagnostic::{CompileDiagnostic, DiagnosticSeverity};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::limit_value::{LimitValue, LimitValueQuery, UNLISTED_LIMIT_VALUE_QUERY};
use fandhe_silicon_core::value_key::ValueKey;
use fandhe_silicon_core::wgsl::{artifact_rejected, compile_diagnostics, validate_compute};

const BACKENDS: [BackendKind; 3] = [BackendKind::Metal, BackendKind::Vulkan, BackendKind::Cuda];
const COMPUTE: &str = "@compute @workgroup_size(1) fn zqxmain() {}\n";
const NO_POSITION: &str = "vertex entry point needs a @builtin(position) output";
const EARLY_DEPTH: &str = "@early_depth_test is only allowed on fragment entry points";

/// 全部の機能を提供し、上限の値を 1024 と答えるスタブ。
struct Caps;

static LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: u64::MAX,
    max_dispatch_dims: [u32::MAX; 3],
    max_texture_size: u32::MAX,
};

impl Capabilities for Caps {
    fn query(&self, _: FeatureId) -> CapabilityLevel {
        CapabilityLevel::S2
    }

    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }

    fn query_value(&self, _: ValueKey) -> LimitValueQuery {
        LimitValueQuery::with_value(
            CapabilityLevel::S2,
            Some(CapabilityEvidence::RuntimeApi),
            LimitValue::Integer(1024),
        )
        .unwrap_or(UNLISTED_LIMIT_VALUE_QUERY)
    }
}

/// 診断の一覧。検証の失敗が持つ一覧と拒否の値に一致することも照らす。
fn diagnostics(source: &str, backend: BackendKind) -> Vec<CompileDiagnostic> {
    let list = compile_diagnostics(source, "zqxmain", &[], &[], &Caps, backend)
        .unwrap_or_else(|e| panic!("{source}: {e}"));
    match validate_compute(source, "zqxmain", &[], &[], &Caps, backend) {
        Ok(_) => assert!(list.is_empty(), "{source}"),
        Err(failure) => {
            assert_eq!(list, failure.diagnostics(), "{source}");
            assert_eq!(artifact_rejected(&list[0]), failure.to_contract_error());
        }
    }
    list
}

/// どの背後実装でも同じ 1 件の診断になり、位置が `marker` の最初の出現を指すことを照らす。
fn rejected_at(render: &str, message: &str, marker: &str) {
    let source = format!("{COMPUTE}{render}");
    let offset = source.find(marker).expect("marker");
    let before = &source[..offset];
    let line = u32::try_from(before.matches('\n').count() + 1).unwrap();
    let column = u32::try_from(offset - before.rfind('\n').map_or(0, |i| i + 1) + 1).unwrap();
    for backend in BACKENDS {
        let list = diagnostics(&source, backend);
        assert_eq!(list.len(), 1, "{source}");
        assert_eq!(list[0].severity, DiagnosticSeverity::Error);
        assert_eq!(list[0].message, message, "{source}");
        let location = list[0].location.expect("location");
        assert_eq!((location.line, location.column), (line, column), "{source}");
        let ContractError::ArtifactRejected { kind, reason } = artifact_rejected(&list[0]) else {
            panic!("{source}");
        };
        assert_eq!(kind, "wgsl");
        assert_eq!(reason, format!("{line}:{column}: {message}"));
        assert!(!reason.contains("zqx"), "{reason}");
    }
}

fn accepted(render: &str) {
    let source = format!("{COMPUTE}{render}");
    for backend in BACKENDS {
        assert_eq!(diagnostics(&source, backend), vec![], "{source}");
    }
}

// ART-209
#[test]
fn a_vertex_entry_point_without_a_position_output_is_rejected() {
    rejected_at("@vertex fn zqxv() {}", NO_POSITION, "zqxv");
    rejected_at(
        "@vertex fn zqxv() -> @location(0) vec4f { return vec4f(); }",
        NO_POSITION,
        "@location",
    );
    rejected_at(
        "struct zqxo { @location(0) zqxa: vec4f }\n@vertex fn zqxv() -> zqxo { return zqxo(); }",
        NO_POSITION,
        "zqxo { return",
    );
    accepted("@vertex fn zqxv() -> @builtin(position) vec4f { return vec4f(); }");
    accepted(
        "struct zqxo { @location(0) zqxa: vec4f, @builtin(position) zqxp: vec4f }\n\
        @vertex fn zqxv() -> zqxo { return zqxo(); }",
    );
}

// ART-209
#[test]
fn early_depth_test_outside_a_fragment_entry_point_is_rejected() {
    rejected_at(
        "@vertex @early_depth_test(force) fn zqxv() -> @builtin(position) vec4f { return vec4f(); }",
        EARLY_DEPTH,
        "@early_depth_test",
    );
    rejected_at(
        "@compute @workgroup_size(1) @early_depth_test(less_equal) fn zqxc() {}",
        EARLY_DEPTH,
        "@early_depth_test",
    );
    // 2 つの誤りがあるときは、付け先の拒否だけを返す。
    rejected_at(
        "@vertex @early_depth_test(force) fn zqxv() {}",
        EARLY_DEPTH,
        "@early_depth_test",
    );
    for value in ["force", "greater_equal", "less_equal", "unchanged"] {
        accepted(&format!(
            "@fragment @early_depth_test({value}) fn zqxf() {{}}"
        ));
    }
    // 入口点でない関数の指定は照らさない。
    accepted("@early_depth_test(force) fn zqxh() {}");
}

// ART-209
#[test]
fn broken_render_entry_points_give_one_located_diagnostic() {
    for (render, marker) in [
        // 構文・型・入出力の束縛・属性の引数・置けない属性。
        ("@vertex fn zqxv( {}", None),
        (
            "@fragment fn zqxf() -> @location(0) vec4f { return 1u; }",
            None,
        ),
        ("@fragment fn zqxf(zqxa: vec4f) {}", Some("zqxa")),
        (
            "@fragment @early_depth_test(zqxw) fn zqxf() {}",
            Some("@early_depth_test"),
        ),
        (
            "@vertex fn zqxv() -> @location(0) @invariant vec4f { return vec4f(); }",
            Some("@invariant"),
        ),
    ] {
        let source = format!("{COMPUTE}{render}");
        for backend in BACKENDS {
            let list = diagnostics(&source, backend);
            assert_eq!(list.len(), 1, "{source}");
            assert_eq!(list[0].severity, DiagnosticSeverity::Error);
            assert!(!list[0].message.contains("zqx"), "{}", list[0].message);
            let location = list[0].location.expect("location");
            assert_eq!(location.line, 2, "{source}");
            if let Some(marker) = marker {
                let column = render.find(marker).expect("marker") + 1;
                assert_eq!(location.column, u32::try_from(column).unwrap(), "{source}");
            }
        }
    }
}
