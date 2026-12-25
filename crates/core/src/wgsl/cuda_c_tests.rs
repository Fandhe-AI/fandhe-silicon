//! CUDA C への変換の試験（TASK-1629）。期待は手で書いた字句と照らす。

use super::cuda_c::{CudaCSource, translate, translate_with_limits};
use super::{ValidatedCompute, WgslBinding, validate_compute, validate_compute_for_slots};
use crate::capability::{
    BackendKind, Capabilities, CapabilityEvidence, CapabilityLevel, FeatureId, LimitsTable,
};
use crate::execution::{FunctionConstantValue, PipelineConstant, PipelineConstantKey};
use crate::limit_value::{LimitValue, LimitValueQuery, UNLISTED_LIMIT_VALUE_QUERY};
use crate::value_key::ValueKey;
use crate::wgsl::parser::MAX_NESTING_DEPTH;

/// 全部の機能を持ち、上限の鍵に 1024 を返す能力。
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

/// 検証を通した入口点。検証が拒む入力は試験を失敗させる。
fn validated(source: &str, entry: &str, constants: &[PipelineConstant<'_>]) -> ValidatedCompute {
    validate_compute_for_slots(
        source,
        entry,
        &[0, 1, 2, 3],
        constants,
        &Caps,
        BackendKind::Cuda,
    )
    .unwrap()
}

fn translated(source: &str, entry: &str) -> CudaCSource {
    translate(&validated(source, entry, &[])).unwrap()
}

/// 番号 0・1・2 の `f32`・`i32`・`u32` のバッファと、入口点 `e`。
fn module(body: &str) -> String {
    format!(
        "@group(0) @binding(0) var<storage, read_write> f: f32;\n\
        @group(0) @binding(1) var<storage, read_write> i: i32;\n\
        @group(0) @binding(2) var<storage, read_write> u: u32;\n\
        @compute @workgroup_size(1) fn e() {{ {body} }}"
    )
}

/// 宣言の行と閉じ括弧を除いた行（字下げなし）。
fn lines_of(out: &CudaCSource) -> Vec<String> {
    let mut lines: Vec<String> = out.source.lines().map(|l| l.trim().to_string()).collect();
    assert_eq!(lines.pop().as_deref(), Some("}"));
    lines.remove(0);
    lines
}

fn body(statements: &str) -> Vec<String> {
    lines_of(&translated(&module(statements), "e"))
}

/// 検証は通り、変換が `phrase` で断ることを照らす。
fn rejected(source: &str, phrase: &str) {
    let result = translate(&validated(source, "e", &[]));
    assert_eq!(result.err(), Some(phrase), "{source}");
}

fn rejected_body(statements: &str, phrase: &str) {
    rejected(&module(statements), phrase);
}

const STATEMENT: &str = "statement is not supported";
const EXPRESSION: &str = "expression is not supported";
const TARGET: &str = "assignment target is not supported";
const TYPE: &str = "type is not supported";
const VARIABLE: &str = "module variable is not supported";
const INPUT: &str = "entry point input is not supported";
const FUNCTION: &str = "user-defined function is not supported";
const STEPS: &str = "translation step limit exceeded";
const LARGE: &str = "translation output limit exceeded";

#[test]
fn parameters_follow_binding_numbers() {
    let source = "@group(0) @binding(3) var<storage, read_write> c: u32;\n\
        @group(0) @binding(0) var<storage, read> a: f32;\n\
        @group(0) @binding(1) var<storage, read> b: i32;\n\
        @compute @workgroup_size(1) fn add_one() { c = 1u; _ = a; _ = b; }";
    let out = translated(source, "add_one");
    assert_eq!(out.entry_point, "add_one");
    assert_eq!(
        out.source,
        "extern \"C\" __global__ void add_one(unsigned char* b0, unsigned char* b1, \
        unsigned char* b3, unsigned long long n0, unsigned long long n1, \
        unsigned long long n3) {\n\
        \x20 *(unsigned int*)(b3 + 0ull) = 1u;\n\
        \x20 const float t0 = *(const float*)(b0 + 0ull);\n\
        \x20 const int t1 = *(const int*)(b1 + 0ull);\n\
        }\n"
    );
}

#[test]
fn entry_names_are_kept_or_replaced() {
    for (name, expected) in [
        ("main", "wgsl_entry"),
        ("float", "wgsl_entry"),
        ("and", "wgsl_entry"),
        ("blockIdx", "wgsl_entry"),
        ("float3", "wgsl_entry"),
        ("sin", "wgsl_entry"),
        ("clock", "wgsl_entry"),
        ("a__b", "wgsl_entry"),
        ("_e", "wgsl_entry"),
        ("équipe", "wgsl_entry"),
        ("add_one", "add_one"),
        ("b0", "b0"),
        ("t1", "t1"),
    ] {
        let source = format!("@compute @workgroup_size(1) fn {name}() {{}}");
        let out = translated(&source, name);
        assert_eq!(out.entry_point, expected, "{name}");
        assert_eq!(
            out.source,
            format!("extern \"C\" __global__ void {expected}() {{\n}}\n")
        );
    }
    // 出力の中の名前と同じ綴りの入口は、仮引数と一時の変数に隠れる形で残る。
    for name in ["b0", "t1"] {
        let source = format!(
            "@group(0) @binding(0) var<storage, read_write> u: u32;\n\
            @compute @workgroup_size(1) fn {name}() {{ u = u + 1u; }}"
        );
        assert_eq!(
            translated(&source, name).source,
            format!(
                "extern \"C\" __global__ void {name}(unsigned char* b0, unsigned long long n0) {{\n\
                \x20 const unsigned int t0 = *(const unsigned int*)(b0 + 0ull);\n\
                \x20 const unsigned int t1 = t0 + 1u;\n\
                \x20 *(unsigned int*)(b0 + 0ull) = t1;\n\
                }}\n"
            )
        );
    }
}

#[test]
fn declarations_and_default_values() {
    assert_eq!(
        body("var a: f32; var b: i32; var c: u32; var d: bool; let x = c; var y = 7u;"),
        [
            "float v0 = __uint_as_float(0x00000000u);",
            "int v1 = (int)0u;",
            "unsigned int v2 = 0u;",
            "bool v3 = false;",
            "const unsigned int t0 = v2;",
            "const unsigned int v4 = t0;",
            "unsigned int v5 = 7u;",
        ]
    );
    assert!(body("const k = 1u; const_assert k == 1u;").is_empty());
    // 同じ名前のモジュールの宣言を隠す局所は、局所の型で出る。
    assert_eq!(
        body("let f = 1i; var u = f;"),
        ["const int v0 = (int)1u;", "int v1 = v0;"]
    );
}

#[test]
fn constants_take_the_destination_type() {
    let cases: &[(&str, &[&str])] = &[
        ("u = 5u;", &["*(unsigned int*)(b2 + 0ull) = 5u;"]),
        ("i = -1;", &["*(int*)(b1 + 0ull) = (int)4294967295u;"]),
        (
            "i = -2147483648;",
            &["*(int*)(b1 + 0ull) = (int)2147483648u;"],
        ),
        (
            "f = -0.0;",
            &["*(float*)(b0 + 0ull) = __uint_as_float(0x80000000u);"],
        ),
        (
            "f = 1;",
            &["*(float*)(b0 + 0ull) = __uint_as_float(0x3f800000u);"],
        ),
        ("u = 6 / 2;", &["*(unsigned int*)(b2 + 0ull) = 3u;"]),
        ("u = vec2(4, 2).y;", &["*(unsigned int*)(b2 + 0ull) = 2u;"]),
        ("let x = true;", &["const bool v0 = true;"]),
        (
            "const k = 3u; u = k;",
            &["*(unsigned int*)(b2 + 0ull) = 3u;"],
        ),
        (
            "u = u + 1;",
            &[
                "const unsigned int t0 = *(const unsigned int*)(b2 + 0ull);",
                "const unsigned int t1 = t0 + 1u;",
                "*(unsigned int*)(b2 + 0ull) = t1;",
            ],
        ),
        (
            "f = f * 2;",
            &[
                "const float t0 = *(const float*)(b0 + 0ull);",
                "const float t1 = t0 * __uint_as_float(0x40000000u);",
                "*(float*)(b0 + 0ull) = t1;",
            ],
        ),
        (
            "_ = 1 < u;",
            &[
                "const unsigned int t0 = *(const unsigned int*)(b2 + 0ull);",
                "const bool t1 = 1u < t0;",
            ],
        ),
        (
            "u = 1 + 2 + u;",
            &[
                "const unsigned int t0 = *(const unsigned int*)(b2 + 0ull);",
                "const unsigned int t1 = 3u + t0;",
                "*(unsigned int*)(b2 + 0ull) = t1;",
            ],
        ),
        (
            "f = 2147483647 + 1 + f;",
            &[
                "const float t0 = *(const float*)(b0 + 0ull);",
                "const float t1 = __uint_as_float(0x4f000000u) + t0;",
                "*(float*)(b0 + 0ull) = t1;",
            ],
        ),
    ];
    for (statements, expected) in cases {
        assert_eq!(body(statements), *expected, "{statements}");
    }
}

#[test]
fn module_constants_and_overrides_are_evaluated() {
    let source = "const k = 4u;\noverride n: u32 = 1;\n\
        @group(0) @binding(0) var<storage, read_write> u: u32;\n\
        @compute @workgroup_size(1) fn e() { u = k; u = n * 2u; }";
    let constants = [PipelineConstant {
        key: PipelineConstantKey::Name("n"),
        value: FunctionConstantValue::U32(9),
    }];
    let out = translate(&validated(source, "e", &constants)).unwrap();
    assert_eq!(
        lines_of(&out),
        [
            "*(unsigned int*)(b0 + 0ull) = 4u;",
            "*(unsigned int*)(b0 + 0ull) = 18u;",
        ]
    );
}

#[test]
fn integer_arithmetic_of_i32_goes_through_unsigned() {
    for (operator, symbol) in [("+", "+"), ("-", "-"), ("*", "*")] {
        assert_eq!(
            body(&format!("var a: i32; let x = a {operator} a;"))[3],
            format!("const int t2 = (int)((unsigned int)t0 {symbol} (unsigned int)t1);")
        );
    }
    assert_eq!(
        body("var a: i32; let x = -a;")[2],
        "const int t1 = (int)(0u - (unsigned int)t0);"
    );
}

#[test]
fn operators_per_type() {
    for (ty, c_type, operator, result) in [
        ("u32", "unsigned int", "+", "unsigned int"),
        ("u32", "unsigned int", "-", "unsigned int"),
        ("u32", "unsigned int", "*", "unsigned int"),
        ("u32", "unsigned int", "&", "unsigned int"),
        ("u32", "unsigned int", "|", "unsigned int"),
        ("u32", "unsigned int", "^", "unsigned int"),
        ("i32", "int", "&", "int"),
        ("i32", "int", "|", "int"),
        ("i32", "int", "^", "int"),
        ("bool", "bool", "&", "bool"),
        ("bool", "bool", "|", "bool"),
        ("f32", "float", "+", "float"),
        ("f32", "float", "-", "float"),
        ("f32", "float", "*", "float"),
        ("f32", "float", "==", "bool"),
        ("f32", "float", "!=", "bool"),
        ("i32", "int", "<", "bool"),
        ("i32", "int", "<=", "bool"),
        ("u32", "unsigned int", ">", "bool"),
        ("u32", "unsigned int", ">=", "bool"),
        ("bool", "bool", "==", "bool"),
    ] {
        let lines = body(&format!(
            "var a: {ty}; let x = a; let y = a; let z = x {operator} y;"
        ));
        assert_eq!(lines[1], format!("const {c_type} t0 = v0;"));
        assert_eq!(
            lines[5..],
            [
                format!("const {result} t2 = v1 {operator} v2;"),
                format!("const {result} v3 = t2;"),
            ]
        );
    }
    for (ty, operator, c_type) in [
        ("f32", "-", "float"),
        ("bool", "!", "bool"),
        ("u32", "~", "unsigned int"),
        ("i32", "~", "int"),
    ] {
        let lines = body(&format!("var a: {ty}; let x = a; let y = {operator}x;"));
        assert_eq!(lines[3], format!("const {c_type} t1 = {operator}v1;"));
    }
}

#[test]
fn compound_assignment_reads_the_target_first() {
    assert_eq!(
        body("var a: i32; (a) += i;"),
        [
            "int v0 = (int)0u;",
            "const int t0 = v0;",
            "const int t1 = *(const int*)(b1 + 0ull);",
            "const int t2 = (int)((unsigned int)t0 + (unsigned int)t1);",
            "v0 = t2;",
        ]
    );
    for (operator, symbol) in [
        ("-=", "-"),
        ("*=", "*"),
        ("&=", "&"),
        ("|=", "|"),
        ("^=", "^"),
    ] {
        assert_eq!(
            body(&format!("u {operator} 3;")),
            [
                "const unsigned int t0 = *(const unsigned int*)(b2 + 0ull);".to_string(),
                format!("const unsigned int t1 = t0 {symbol} 3u;"),
                "*(unsigned int*)(b2 + 0ull) = t1;".to_string(),
            ]
        );
    }
}

#[test]
fn a_read_keeps_its_value_across_a_later_write() {
    assert_eq!(
        body("var x = 1u; let y = x; x = 2u; u = y;"),
        [
            "unsigned int v0 = 1u;",
            "const unsigned int t0 = v0;",
            "const unsigned int v1 = t0;",
            "v0 = 2u;",
            "*(unsigned int*)(b2 + 0ull) = v1;",
        ]
    );
}

#[test]
fn short_circuit_reads_the_right_side_inside_the_branch() {
    for (operator, condition) in [("&&", "if (t1) {"), ("||", "if (!t1) {")] {
        let lines = body(&format!(
            "var a: bool; let x = a; let y = x {operator} (u == 1u);"
        ));
        assert_eq!(
            lines[3..],
            [
                "bool t1 = v1;",
                condition,
                "const unsigned int t2 = *(const unsigned int*)(b2 + 0ull);",
                "const bool t3 = t2 == 1u;",
                "t1 = t3;",
                "}",
                "const bool v2 = t1;",
            ]
        );
    }
}

#[test]
fn builtin_components() {
    let source = "@group(0) @binding(0) var<storage, read_write> u: u32;\n\
        @compute @workgroup_size(2) fn e(@builtin(global_invocation_id) g: vec3u,\n\
        @builtin(local_invocation_id) l: vec3<u32>, @builtin(workgroup_id) w: vec3u,\n\
        @builtin(num_workgroups) n: vec3u, @builtin(local_invocation_index) x: u32) {\n\
        u = g.x; u = (l).g; u = w.z; u = n.b; u = x; }";
    let values: Vec<String> = lines_of(&translated(source, "e"))
        .into_iter()
        .filter(|l| l.starts_with("const"))
        .collect();
    assert_eq!(
        values,
        [
            "const unsigned int t0 = blockIdx.x * blockDim.x + threadIdx.x;",
            "const unsigned int t1 = threadIdx.y;",
            "const unsigned int t2 = blockIdx.z;",
            "const unsigned int t3 = gridDim.z;",
            "const unsigned int t4 = threadIdx.x + blockDim.x * (threadIdx.y + blockDim.y * threadIdx.z);",
        ]
    );
}

#[test]
fn unsupported_inputs_are_rejected() {
    let head = "@compute @workgroup_size(1) fn e";
    for parameters in [
        "@builtin(subgroup_invocation_id) s: u32",
        "@builtin(subgroup_size) s: u32",
    ] {
        rejected(
            &format!("enable subgroups;\n{head}({parameters}) {{}}"),
            INPUT,
        );
    }
    rejected(
        &format!("struct S {{ @builtin(workgroup_id) w: vec3u }}\n{head}(s: S) {{}}"),
        INPUT,
    );
    for (statements, phrase) in [
        ("let a = id;", TYPE),
        ("let a = id.xy;", TYPE),
        ("let a = id[0];", EXPRESSION),
        ("_ = id.x + id[1];", EXPRESSION),
        ("let k = id.x; _ = id[k];", EXPRESSION),
    ] {
        let source = format!("{head}(@builtin(global_invocation_id) id: vec3u) {{ {statements} }}");
        rejected(&source, phrase);
    }
}

#[test]
fn unsupported_module_variables_are_rejected() {
    let head = "@compute @workgroup_size(1) fn e()";
    for (declaration, used) in [
        (
            "@group(0) @binding(0) var<storage, read_write> secret: array<u32>;",
            "secret[0]",
        ),
        (
            "@group(0) @binding(0) var<storage, read_write> secret: vec4f;",
            "secret",
        ),
        (
            "@group(0) @binding(0) var<storage, read_write> secret: mat2x2f;",
            "secret",
        ),
        (
            "struct S { a: u32 }\n@group(0) @binding(0) var<storage, read_write> secret: S;",
            "secret",
        ),
        ("var<workgroup> secret: u32;", "secret"),
        ("var<private> secret: u32;", "secret"),
    ] {
        rejected(
            &format!("{declaration}\n{head} {{ _ = {used}; }}"),
            VARIABLE,
        );
    }
    rejected(
        &format!(
            "@group(0) @binding(0) var<storage, read_write> secret: atomic<u32>;\n\
            {head} {{ atomicStore(&secret, 1u); }}"
        ),
        VARIABLE,
    );
}

/// 番号の並びを渡す口は検証で止めるので、組の集合を渡す口で変換まで届かせる。
#[test]
fn other_groups_and_uniforms_are_rejected() {
    for (declaration, group) in [
        (
            "@group(1) @binding(0) var<storage, read_write> secret: u32;",
            1,
        ),
        ("@group(0) @binding(0) var<uniform> secret: u32;", 0),
    ] {
        let source = format!("{declaration}\n@compute @workgroup_size(1) fn e() {{ _ = secret; }}");
        let v = validate_compute(
            &source,
            "e",
            &[WgslBinding::new(group, 0)],
            &[],
            &Caps,
            BackendKind::Cuda,
        )
        .unwrap();
        assert_eq!(translate(&v).err(), Some(VARIABLE), "{source}");
    }
}

#[test]
fn unsupported_statements_are_rejected() {
    for statements in [
        "{ }",
        "return;",
        "if true { }",
        "switch 1 { default: { } }",
        "loop { break; }",
        "for (;false;) { }",
        "while false { }",
        "workgroupBarrier();",
        "storageBarrier();",
        "var a = 1u; a++;",
        "var a = 1u; a--;",
        "u /= 2u;",
        "u %= 2u;",
        "u <<= 1u;",
        "u >>= 1u;",
    ] {
        rejected_body(statements, STATEMENT);
    }
}

#[test]
fn unsupported_expressions_and_types_are_rejected() {
    for (statements, phrase) in [
        ("u = u / 2u;", EXPRESSION),
        ("u = u % 2u;", EXPRESSION),
        ("u = u << 1u;", EXPRESSION),
        ("var a: i32; _ = a << 1u;", EXPRESSION),
        ("u = u >> 1u;", EXPRESSION),
        ("f = abs(f);", EXPRESSION),
        ("f = f32(u);", EXPRESSION),
        ("var p = 1u; let q = &p; u = *q;", TYPE),
        ("var p = 1u; u = *&p;", EXPRESSION),
    ] {
        rejected_body(statements, phrase);
    }
    for statements in [
        "let secret = vec2f();",
        "var secret: mat2x2f;",
        "var secret: array<u32, 2>;",
        "_ = vec3u(u);",
    ] {
        rejected_body(statements, TYPE);
    }
    rejected(
        "struct S { a: u32 }\n@compute @workgroup_size(1) fn e() { var secret: S; }",
        TYPE,
    );
    rejected(
        "enable f16;\n@compute @workgroup_size(1) fn e() { var secret: f16; }",
        TYPE,
    );
}

#[test]
fn unsupported_targets_are_rejected() {
    rejected_body("var a = 1u; *&a = 2u;", TARGET);
    rejected_body("var a = 1u; *&a += 2u;", TARGET);
}

#[test]
fn user_functions_are_rejected() {
    rejected(
        "fn secret() {}\n@compute @workgroup_size(1) fn e() { secret(); }",
        FUNCTION,
    );
}

#[test]
fn limits_stop_the_translation() {
    let v = validated(&module("u = 1u;"), "e", &[]);
    let full = translate(&v).unwrap().source;
    let steps = (0..100)
        .find(|&s| translate_with_limits(&v, s, full.len()).is_ok())
        .unwrap();
    // 届く `var`・文・式が 1 つずつ。
    assert_eq!(steps, 3);
    assert_eq!(translate_with_limits(&v, 2, full.len()).err(), Some(STEPS));
    assert_eq!(
        translate_with_limits(&v, 3, full.len() - 1).err(),
        Some(LARGE)
    );
    let long = validated(&module(&"u = 1u;\n".repeat(40_000)), "e", &[]);
    assert_eq!(translate(&long).err(), Some(LARGE));
}

#[test]
fn deep_expressions_do_not_overflow() {
    let depth = MAX_NESTING_DEPTH - 8;
    let sum = format!("u = {}u{};", "(".repeat(depth), " + 1u)".repeat(depth));
    assert_eq!(body(&sum).len(), depth + 2);
    let and = format!(
        "var a: bool; a = {}a{};",
        "a && (".repeat(depth),
        ")".repeat(depth)
    );
    let branches = body(&and).iter().filter(|l| l.starts_with("if (")).count();
    assert_eq!(branches, depth);
}

#[test]
fn the_same_input_gives_the_same_bytes() {
    let source = module("u = u + 1u; f = -f;");
    let v = validated(&source, "e", &[]);
    let first = translate(&v).unwrap().source;
    assert_eq!(translate(&v).unwrap().source, first);
    assert_eq!(translate(&v.clone()).unwrap().source, first);
    assert_eq!(translated(&source, "e").source, first);
}

#[test]
fn debug_output_has_no_source_or_name() {
    let v = validated(
        "@compute @workgroup_size(1) fn secret_name() {}",
        "secret_name",
        &[],
    );
    assert!(!format!("{v:?}").contains("secret"));
}
