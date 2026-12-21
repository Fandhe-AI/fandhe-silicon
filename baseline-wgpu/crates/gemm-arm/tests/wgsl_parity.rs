//! 同じ WGSL のソースを `wgpu::naga` の検証と基盤の `validate_compute` に流し、受理と拒否の組を照らす試験（TASK-1620）。
//!
//! 入力ごとに両方の結果を 1 行ずつ出力し、入力ごとに決めた組を確かめる。device は使わない。

use fandhe_silicon_core::capability::{
    BackendKind, Capabilities as CoreCapabilities, CapabilityEvidence, CapabilityLevel, FeatureId,
    LimitsTable,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::feature_key::FEATURE_SHADER_F16;
use fandhe_silicon_core::limit_value::{LimitValue, LimitValueQuery, UNLISTED_LIMIT_VALUE_QUERY};
use fandhe_silicon_core::value_key::{
    LIMIT_MAX_COMPUTE_INVOCATIONS_PER_WORKGROUP, LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_X,
    LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_Y, LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_Z, ValueKey,
};
use fandhe_silicon_core::wgsl::{WgslBinding, validate_compute};
use wgpu::naga::front::wgsl::parse_str;
use wgpu::naga::valid::{Capabilities, ValidationFlags, Validator};

static LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: u64::MAX,
    max_dispatch_dims: [u32::MAX; 3],
    max_texture_size: u32::MAX,
};

/// 上限の 4 つの鍵だけに値を返す基盤側の能力。`f16` が偽のとき `SHADER_F16` を非提供にする。
struct Stub {
    f16: bool,
}

impl CoreCapabilities for Stub {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        if !self.f16 && feature == FEATURE_SHADER_F16 {
            CapabilityLevel::Unsupported
        } else {
            CapabilityLevel::S2
        }
    }

    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }

    fn query_value(&self, key: ValueKey) -> LimitValueQuery {
        let v = if key == LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_X
            || key == LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_Y
        {
            256
        } else if key == LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_Z {
            64
        } else if key == LIMIT_MAX_COMPUTE_INVOCATIONS_PER_WORKGROUP {
            256
        } else {
            return UNLISTED_LIMIT_VALUE_QUERY;
        };
        LimitValueQuery::with_value(
            CapabilityLevel::S2,
            Some(CapabilityEvidence::RuntimeApi),
            LimitValue::Integer(v),
        )
        .expect("limit value query")
    }
}

/// 基準側の結果。解析の拒否・検証の拒否・受理の 3 値。
fn reference(source: &str, caps: Capabilities) -> &'static str {
    let Ok(module) = parse_str(source) else {
        return "parse-reject";
    };
    match Validator::new(ValidationFlags::all(), caps).validate(&module) {
        Ok(_) => "accept",
        Err(_) => "validate-reject",
    }
}

/// 基盤側の結果。3 つの背後実装で同じ文字列になることも確かめる。
fn ours(source: &str, entry: &str, bindings: &[WgslBinding], stub: &Stub) -> String {
    let outputs: Vec<String> = [BackendKind::Metal, BackendKind::Vulkan, BackendKind::Cuda]
        .into_iter()
        .map(
            |backend| match validate_compute(source, entry, bindings, &[], stub, backend) {
                Ok(_) => "accept".to_string(),
                Err(error) => match error.to_contract_error() {
                    ContractError::ArtifactRejected { reason, .. } => format!("reject:{reason}"),
                    _ => format!("reject:{error}"),
                },
            },
        )
        .collect();
    assert!(
        outputs.iter().all(|o| *o == outputs[0]),
        "backend outputs differ: {outputs:?}"
    );
    outputs[0].clone()
}

/// 1 入力ぶんの条件と期待。`reference` は基準側の期待（`None` は受理以外なら何でもよい）。
struct Case {
    name: &'static str,
    source: String,
    entry: &'static str,
    bindings: Vec<WgslBinding>,
    f16: bool,
    reference: Option<&'static str>,
    ours_accepts: bool,
}

const S: &str = "@group(0) @binding(0) var<storage, read_write> a: array<u32>;\n";

fn compute(body: &str) -> String {
    format!("{S}@compute @workgroup_size(1) fn main() {{ {body} }}")
}

fn case(
    name: &'static str,
    source: String,
    reference: Option<&'static str>,
    ours_accepts: bool,
) -> Case {
    Case {
        name,
        source,
        entry: "main",
        bindings: vec![WgslBinding::new(0, 0)],
        f16: true,
        reference,
        ours_accepts,
    }
}

fn cases() -> Vec<Case> {
    let f16_source = format!(
        "enable f16;\n{S}@compute @workgroup_size(1) fn main() {{ let h: f16 = 1.5h; a[0] = u32(h); }}"
    );
    let uniform = |decl: &str, extra: &str| {
        format!(
            "{S}{extra}@group(0) @binding(1) var<uniform> u: {decl};\n@compute @workgroup_size(1) fn main() {{ a[0] = 1u; }}"
        )
    };
    let b01 = vec![WgslBinding::new(0, 0), WgslBinding::new(0, 1)];
    let mut v = vec![
        case(
            "syntax-error",
            compute("a[0] = 1u"),
            Some("parse-reject"),
            false,
        ),
        case(
            "undefined-name",
            compute("a[0] = missing;"),
            Some("parse-reject"),
            false,
        ),
        case(
            "type-mismatch",
            compute("let x: u32 = 1.0f; a[0] = x;"),
            Some("parse-reject"),
            false,
        ),
        case(
            "infinite-loop",
            compute("loop { a[0] = a[0] + 1u; }"),
            Some("accept"),
            true,
        ),
        case(
            "index-out-of-bounds",
            "@group(0) @binding(0) var<storage, read_write> a: array<u32, 4>;\n@compute @workgroup_size(1) fn main() { let i = a[0]; a[i + 8u] = 1u; }".to_string(),
            Some("accept"),
            true,
        ),
        case(
            "recursion",
            format!("{S}fn f(x: u32) -> u32 {{ return g(x); }}\nfn g(x: u32) -> u32 {{ return f(x); }}\n@compute @workgroup_size(1) fn main() {{ a[0] = f(1u); }}"),
            Some("parse-reject"),
            false,
        ),
        case(
            "integer-division-by-zero",
            compute("a[0] = a[1] / a[2];"),
            Some("accept"),
            true,
        ),
        case(
            "missing-return",
            format!("{S}fn f(x: u32) -> u32 {{ if x > 0u {{ return 1u; }} }}\n@compute @workgroup_size(1) fn main() {{ a[0] = f(a[1]); }}"),
            None,
            false,
        ),
        case(
            "float-to-int-constant-out-of-range",
            compute("a[0] = u32(c);").replace(
                "@compute",
                "const c: i32 = i32(3e9f);\n@compute",
            ),
            Some("accept"),
            true,
        ),
        case("enable-with-capability", f16_source.clone(), Some("accept"), true),
    ];
    let mut unbound = case(
        "unbound-resource",
        compute("a[0] = 1u;"),
        Some("accept"),
        false,
    );
    unbound.bindings = vec![];
    v.push(unbound);
    let mut mismatch = case(
        "entry-point-mismatch",
        compute("a[0] = 1u;"),
        Some("accept"),
        false,
    );
    mismatch.entry = "other";
    v.push(mismatch);
    v.push(case(
        "workgroup-too-large",
        format!("{S}@compute @workgroup_size(1024) fn main() {{ a[0] = 1u; }}"),
        Some("accept"),
        false,
    ));
    let mut no_f16 = case(
        "enable-without-capability",
        f16_source,
        Some("validate-reject"),
        false,
    );
    no_f16.f16 = false;
    v.push(no_f16);
    let layouts = [
        (
            "host-layout-uniform-array-stride",
            uniform("array<f32, 4>", ""),
        ),
        (
            "host-layout-uniform-struct-member-align",
            uniform("In", "struct In { x: f32, y: array<f32, 4> }\n"),
        ),
        (
            "host-layout-uniform-nested-struct-align",
            uniform(
                "In",
                "struct Inner { v: f32 }\nstruct In { x: f32, i: Inner }\n",
            ),
        ),
    ];
    for (name, source) in layouts {
        let mut c = case(name, source, Some("validate-reject"), false);
        c.bindings = b01.clone();
        v.push(c);
    }
    v
}

// ART-178
#[test]
fn naga_and_core_validation_agree_on_each_input() {
    let mut mismatches = Vec::new();
    let mut rows = Vec::new();
    for c in cases() {
        let caps = if c.f16 {
            Capabilities::all()
        } else {
            Capabilities::empty()
        };
        let r = reference(&c.source, caps);
        let o = ours(&c.source, c.entry, &c.bindings, &Stub { f16: c.f16 });
        println!("wgsl-parity case={} reference={r} ours={o}", c.name);
        rows.push((c, r, o));
    }
    for (c, r, o) in &rows {
        let reference_ok = match c.reference {
            Some(expected) => *r == expected,
            None => *r != "accept",
        };
        let ours_ok = (o == "accept") == c.ours_accepts;
        if !reference_ok || !ours_ok {
            mismatches.push(c.name);
        }
    }
    assert!(mismatches.is_empty(), "unexpected pairs: {mismatches:?}");
}
