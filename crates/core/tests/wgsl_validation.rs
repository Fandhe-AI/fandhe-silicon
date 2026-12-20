//! 公開の入口 `check_source` だけを使う試験（TASK-1619）。`f32` から整数への変換と、検査を通る入力の範囲を見る。
//!
//! 定数式の範囲外の変換は検査の段で位置つきに拒否され、実行時の値の変換は拒否されない。
//! feature `wgsl` が要る。GPU も device も要らない。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::wgsl::check_source;

/// 拒否の `reason` を返す。受理なら panic する。
fn reason_of(source: &str) -> String {
    match check_source(source) {
        Err(e) => match e.to_contract_error() {
            ContractError::ArtifactRejected { kind, reason } => {
                assert_eq!(kind, "wgsl");
                assert!(reason.len() <= 128, "{reason}");
                reason
            }
            other => panic!("unexpected {other:?}"),
        },
        Ok(_) => panic!("accepted: {source}"),
    }
}

// TASK-1619: 範囲外の定数の変換は、置き場が違っても位置つきの固定の句で拒否される。
#[test]
fn constant_conversions_out_of_range_are_rejected() {
    for source in [
        "const big = i32(3e9f);",
        "const neg = u32(-1.0f);",
        "fn f() { const c = i32(1e10f); }",
        "fn f() -> u32 { return u32(-5.5f); }\nconst unused = u32(-5.5f);",
        "const n = u32(1e12f);\nvar<private> a: array<u32, 4>;",
        "const v = vec2<i32>(1e10f, 0f);",
        "fn f(x: u32) { switch x { case u32(-1.0f): {} default: {} } }",
    ] {
        let reason = reason_of(source);
        let mut parts = reason.splitn(3, ':');
        assert!(parts.next().unwrap().parse::<u32>().is_ok(), "{reason}");
        assert!(parts.next().unwrap().parse::<u32>().is_ok(), "{reason}");
        assert!(!parts.next().unwrap().trim().is_empty(), "{reason}");
    }
}

// TASK-1619: 拒否の `reason` に入力の綴りを載せない。
#[test]
fn rejection_reason_has_no_spelling() {
    let reason = reason_of("const secret_name = i32(3e9f);");
    assert!(!reason.contains("secret_name"), "{reason}");
}

// TASK-1619: 同じ変換でも実行時の値に当てた入力は拒否されない。
#[test]
fn runtime_conversions_are_accepted() {
    for source in [
        "fn f() { let f = 3e9f; let i = i32(f); }",
        "fn f(p: f32) -> u32 { return u32(p); }",
        "fn f(p: f32) -> i32 { var v = p * 1e10; return i32(v); }",
        "var<private> g: f32;\nfn f() -> u32 { return u32(g); }",
        "fn f(p: vec2f) -> vec2<i32> { return vec2<i32>(p); }",
        "const ok = i32(3.5f);\nconst m = u32(255.9f);",
    ] {
        assert!(check_source(source).is_ok(), "{source}");
    }
}

// TASK-1619: `check_source` は、規則の違反になる入力のうち検査を通るものを拒否しない。
#[test]
fn rule_violating_inputs_pass_check_source() {
    for source in [
        "var<private> v: f16;",
        "var<private> a: atomic<u32>;",
        "fn h() -> f32 { return dpdx(1.0); }\n@compute @workgroup_size(1) fn c() { _ = h(); }",
        "@group(0) @binding(0) var<uniform> a: vec4f;\n@group(0) @binding(0) var<storage, read> b: array<u32>;\n@compute @workgroup_size(1) fn e() { _ = a; _ = b[0]; }",
        "fn h() { discard; }\n@compute @workgroup_size(1) fn c() { h(); }",
        "@fragment fn f(secret_name: vec4f) {}",
        "@compute @workgroup_size(1) fn c(@location(0) a: f32) {}",
        "enable wgpu_mesh_shader;\n@task @workgroup_size(1) fn t() -> @builtin(mesh_task_size) vec3u { return vec3u(); }",
        "enable wgpu_ray_tracing_pipeline;\nvar<private> g: f32;\n@miss @incoming_payload(g) fn r() {}",
    ] {
        assert!(check_source(source).is_ok(), "{source}");
    }
}
