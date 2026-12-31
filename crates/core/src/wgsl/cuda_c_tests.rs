//! CUDA C への変換の試験（TASK-1629）。期待は手で書いた字句と照らす。

use super::cuda_c::{translate_limited, translate_with_limits};
use super::dialect::Dialect;
use super::msl_tests::{
    FUNCTION_POINTER_PAIR, POINTER_PAIRS, module as pointer_module, module_with_function,
};
use super::{
    __BackendThreadBoundedCudaC, __backend_translate_cuda_c_with_thread_bounds,
    __backend_translate_glsl, __backend_translate_msl, ValidatedCompute, WgslBinding,
    validate_compute, validate_compute_for_slots,
};
use crate::capability::{
    BackendKind, Capabilities, CapabilityEvidence, CapabilityLevel, FeatureId, LimitsTable,
};
use crate::execution::{FunctionConstantValue, PipelineConstant, PipelineConstantKey};
use crate::limit_value::{LimitValue, LimitValueQuery, UNLISTED_LIMIT_VALUE_QUERY};
use crate::value_key::ValueKey;
use crate::wgsl::parser::MAX_NESTING_DEPTH;

/// 全部の機能を持ち、上限の鍵に 1024 を返す能力。
pub(super) struct Caps;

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

/// 変換の出力から、総数の仮引数と、総数の外のスレッドが戻る行を除いた物。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct CudaCSource {
    pub(super) source: String,
    pub(super) entry_point: String,
}

/// 背後実装の使う口で変換する。総数の仮引数が入口の宣言の末尾に、戻る行が入口の最初に、1 回ずつだけあることを
/// 確かめてから、その 2 つを除いて返す。
pub(super) fn translate(
    v: &ValidatedCompute,
    bounds_checks: bool,
) -> Result<CudaCSource, &'static str> {
    let out = __backend_translate_cuda_c_with_thread_bounds(v, bounds_checks)?;
    assert!(out.skips_threads_outside);
    for once in [TOTALS, RETURN_OUTSIDE, "extern \"C\" __global__ void "] {
        assert_eq!(out.source.matches(once).count(), 1, "{once}");
    }
    let start = format!("{TOTALS}) {{\n{RETURN_OUTSIDE}");
    let (declaration, rest) = out.source.split_once(&start).expect("the entry point");
    let declaration = declaration.strip_suffix(", ").unwrap_or(declaration);
    assert!(
        declaration
            .lines()
            .last()
            .is_some_and(|l| l.starts_with("extern \"C\" __global__ void "))
    );
    Ok(CudaCSource {
        source: format!("{declaration}) {{\n{rest}"),
        entry_point: out.entry_point,
    })
}

/// 変換の出力の全文。
fn full_source(v: &ValidatedCompute) -> String {
    __backend_translate_cuda_c_with_thread_bounds(v, true)
        .unwrap()
        .source
}

fn translated(source: &str, entry: &str) -> CudaCSource {
    translated_with(source, entry, true)
}

fn translated_with(source: &str, entry: &str, bounds_checks: bool) -> CudaCSource {
    translate(&validated(source, entry, &[]), bounds_checks).unwrap()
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

/// 入口の本体の行（字下げなし）。型の宣言・利用者の関数・入口の宣言の行・閉じ括弧を除く。
fn lines_of(out: &CudaCSource) -> Vec<String> {
    let mut lines: Vec<String> = out.source.lines().map(|l| l.trim().to_string()).collect();
    assert_eq!(lines.pop().as_deref(), Some("}"));
    let entry = lines
        .iter()
        .position(|l| l.starts_with("extern \"C\" __global__ void "))
        .unwrap();
    lines.split_off(entry + 1)
}

fn body(statements: &str) -> Vec<String> {
    lines_of(&translated(&module(statements), "e"))
}

/// 検証は通り、変換が `phrase` で断ることを照らす。
fn rejected(source: &str, phrase: &str) {
    let result = translate(&validated(source, "e", &[]), true);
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
    let out = translate(&validated(source, "e", &constants), true).unwrap();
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
}

#[test]
fn unsupported_module_variables_are_rejected() {
    let head = "@compute @workgroup_size(1) fn e()";
    rejected(
        &format!("var<workgroup> secret: u32;\n{head} {{ _ = secret; }}"),
        VARIABLE,
    );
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
        assert_eq!(translate(&v, true).err(), Some(VARIABLE), "{source}");
    }
}

/// 束縛の配列の宣言と、その値を読む式。
const BINDING_ARRAYS: [(&str, &str); 6] = [
    ("var<uniform> secret: binding_array<S, 4>;", "secret[0].v"),
    ("var<storage> secret: binding_array<S, 4>;", "secret[0].v"),
    (
        "var<storage, read_write> secret: binding_array<S>;",
        "secret[0].v",
    ),
    (
        "var<storage> secret: binding_array<R, 4>;",
        "secret[0].items[1]",
    ),
    (
        "var<storage, read_write> secret: binding_array<R>;",
        "secret[0].items[1]",
    ),
    (
        "var secret: binding_array<texture_2d<f32>, 4>;",
        "textureLoad(secret[0], vec2u(0), 0)",
    ),
];

/// CUDA C・MSL・GLSL への変換の出力。
fn all_dialects(v: &ValidatedCompute) -> [Result<String, &'static str>; 3] {
    [
        __backend_translate_cuda_c_with_thread_bounds(v, true).map(|out| out.source),
        __backend_translate_msl(v, true).map(|out| out.0),
        __backend_translate_glsl(v, 430, false, &[(0, 0), (5, 5)]).map(|out| out.0),
    ]
}

/// 届かない束縛の配列は、同じ構造体が届くバッファにあっても、出力を 1 バイトも変えない。
#[test]
fn unreached_binding_arrays_do_not_change_the_output() {
    let source = "enable wgpu_binding_array;\n\
        struct S { v: vec4f }\n\
        struct R { n: vec4f, items: array<vec4f> }\n\
        @group(0) @binding(0) var<storage, read_write> kept: array<S>;\n\
        @compute @workgroup_size(1) fn e() { kept[0].v = vec4f(1.0); }";
    let plain = all_dialects(&validated(source, "e", &[]));
    assert!(plain.iter().all(Result::is_ok), "{plain:?}");
    for (declaration, value) in BINDING_ARRAYS {
        let with = format!(
            "{source}\n@group(0) @binding(5) {declaration}\nfn unused() -> vec4f {{ return {value}; }}"
        );
        assert_eq!(all_dialects(&validated(&with, "e", &[])), plain, "{with}");
    }
}

/// 使わない `binding_array` の型の宣言と、属性の引数の 16 ビットの式は、出力を 1 バイトも変えない。
#[test]
fn unused_types_and_attribute_expressions_do_not_change_the_output() {
    let source = |size: &str, group: &str, stride: &str, extra: &str| {
        format!(
            "enable wgpu_binding_array;\nenable f16;\nenable wgpu_int16;\n\
            struct S {{ @size({stride}) v: vec4f, w: vec4f }}\n\
            @group({group}) @binding(0) var<storage, read_write> kept: array<S>;\n\
            @compute @workgroup_size({size}) fn e() {{ kept[0].v = kept[1].w; }}\n{extra}"
        )
    };
    let plain = all_dialects(&validated(&source("4", "0", "32", ""), "e", &[]));
    assert!(plain.iter().all(Result::is_ok), "{plain:?}");
    let extra =
        "alias A = binding_array<S, 4>;\nalias B = binding_array<binding_array<sampler>, 2>;";
    for with in [
        source("4", "0", "32", extra),
        source("u32(4h)", "u32(0h)", "u32(32h)", ""),
        source("u32(u16(4))", "u32(i16(0))", "u32(u16(32))", extra),
    ] {
        assert_eq!(all_dialects(&validated(&with, "e", &[])), plain, "{with}");
    }
}

/// 組の集合を渡す口で届かせた束縛の配列は、どの言語への変換も断る。
#[test]
fn reached_binding_arrays_are_rejected() {
    for (declaration, value) in BINDING_ARRAYS {
        let source = format!(
            "enable wgpu_binding_array;\n\
            struct S {{ v: vec4f }}\n\
            struct R {{ n: vec4f, items: array<vec4f> }}\n\
            @group(0) @binding(5) {declaration}\n\
            @compute @workgroup_size(1) fn e() {{ _ = {value}; }}"
        );
        let bindings = [WgslBinding::new(0, 5)];
        let v = validate_compute(&source, "e", &bindings, &[], &Caps, BackendKind::Vulkan).unwrap();
        // GLSL は、レイアウトの決まらない storage の束縛を、変数を見る前に断る。
        let glsl = if declaration.starts_with("var<storage") {
            "translation failed"
        } else {
            VARIABLE
        };
        let expected = [Err(VARIABLE), Err(VARIABLE), Err(glsl)];
        assert_eq!(all_dialects(&v), expected, "{source}");
    }
}

#[test]
fn unsupported_statements_are_rejected() {
    for statements in ["{ }", "workgroupBarrier();", "storageBarrier();"] {
        rejected_body(statements, STATEMENT);
    }
}

#[test]
fn unsupported_expressions_and_types_are_rejected() {
    for (statements, phrase) in [
        ("f = f % f;", EXPRESSION),
        ("f %= 2.0;", EXPRESSION),
        ("f = asin(f);", EXPRESSION),
        ("var p = 1u; u = *&p;", EXPRESSION),
        ("var p = 1u; let q = &p; let r = q;", EXPRESSION),
        ("var p = 1u; let q = &p; let r = &*q;", EXPRESSION),
        ("var p = 1u; let q = &p; _ = q;", TYPE),
        (
            "var p = 1u; loop { let q = &p; continuing { break if true; } }",
            TYPE,
        ),
    ] {
        rejected_body(statements, phrase);
    }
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
fn a_refused_index_expression_keeps_its_phrase_on_both_sides() {
    for statements in [
        "var a = array(1u, 2u); var k = 0i; _ = a[countOneBits(k)];",
        "var a = array(1u, 2u); var k = 0i; a[countOneBits(k)] = 1u;",
        "var a = array(1u, 2u); var k = 0i; a[countOneBits(k)] += 1u;",
        "var a = array(1u, 2u); var k = 0i; a[countOneBits(k)]++;",
    ] {
        rejected_body(statements, EXPRESSION);
    }
}

#[test]
fn limits_stop_the_translation() {
    let v = validated(&module("u = 1u;"), "e", &[]);
    let full = full_source(&v);
    let steps = (0..100)
        .find(|&s| translate_with_limits(&v, true, s, full.len()).is_ok())
        .unwrap();
    // 届く `var`・入口が使う資源・文・代入の左辺・式が 1 つずつ。
    assert_eq!(steps, 5);
    assert_eq!(
        translate_with_limits(&v, true, 4, full.len()).err(),
        Some(STEPS)
    );
    assert_eq!(
        translate_with_limits(&v, true, 5, full.len() - 1).err(),
        Some(LARGE)
    );
    let long = validated(&module(&"u = 1u;\n".repeat(40_000)), "e", &[]);
    assert_eq!(translate(&long, true).err(), Some(LARGE));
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
    let first = translate(&v, true).unwrap().source;
    assert_eq!(translate(&v, true).unwrap().source, first);
    assert_eq!(translate(&v.clone(), true).unwrap().source, first);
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

/// 番号 0 から順の `read_write` のバッファと、入口点 `e`。`head` は前に置く宣言。
fn with_buffers(head: &str, types: &[&str], body: &str) -> String {
    let buffers: String = types
        .iter()
        .enumerate()
        .map(|(n, ty)| format!("@group(0) @binding({n}) var<storage, read_write> b{n}x: {ty};\n"))
        .collect();
    format!("{head}\n{buffers}@compute @workgroup_size(1) fn e() {{ {body} }}")
}

/// 入口の本体のうち、バッファへ書く行の位置。
fn written(source: &str) -> Vec<String> {
    lines_of(&translated(source, "e"))
        .iter()
        .filter(|l| l.starts_with("*("))
        .map(|l| {
            let at = l.split(" + ").nth(1).unwrap();
            at.split("ull").next().unwrap().to_string()
        })
        .collect()
}

const LAYOUT: &str = "struct In { x: vec2f, y: i32 }\n\
    struct S { a: vec3f, b: u32, @align(32) c: f32, @size(16) d: u32, m: mat3x3f, n: In, \
    r: array<vec3f, 2> }";

#[test]
fn builtin_values_as_a_whole_or_in_part() {
    let source = "@compute @workgroup_size(1) fn e(@builtin(global_invocation_id) id: vec3u) {\n\
        let a = id; let b = id.xy; let c = id[0]; let d = id.x + id[1]; }";
    let x = "blockIdx.x * blockDim.x + threadIdx.x";
    let y = "blockIdx.y * blockDim.y + threadIdx.y";
    let z = "blockIdx.z * blockDim.z + threadIdx.z";
    assert_eq!(
        lines_of(&translated(source, "e")),
        [
            format!("const T0 t0 = {{{x}, {y}, {z}}};"),
            "const T0 v1 = t0;".to_string(),
            format!("const T1 t1 = {{{x}, {y}}};"),
            "const T1 v2 = t1;".to_string(),
            format!("const unsigned int t2 = {x};"),
            "const unsigned int v3 = t2;".to_string(),
            format!("const unsigned int t3 = {x};"),
            format!("const unsigned int t4 = {y};"),
            "const unsigned int t5 = t3 + t4;".to_string(),
            "const unsigned int v4 = t5;".to_string(),
        ]
    );
}

#[test]
fn member_offsets_follow_the_host_layout() {
    let body = "b0x.a = vec3f(1.0); b0x.b = 2u; b0x.c = 3.0; b0x.d = 4u; b0x.m[0].x = 1.0; \
        b0x.m[1].x = 1.0; b0x.m[2].x = 1.0; b0x.n.x.y = 6.0; b0x.n.y = 7; b0x.r[0].x = 1.0; \
        b0x.r[1].x = 1.0;";
    assert_eq!(
        written(&with_buffers(LAYOUT, &["S"], body)),
        [
            "0", "4", "8", "12", "32", "36", "64", "80", "96", "116", "120", "128", "144"
        ]
    );
}

#[test]
fn matrix_columns_use_the_column_stride() {
    let source = with_buffers(
        "",
        &["mat2x3f", "mat4x2f"],
        "b0x[1].z = 1.0; b1x[3].y = 2.0;",
    );
    assert_eq!(written(&source), ["24", "28"]);
}

#[test]
fn whole_stores_skip_padding() {
    let zero = "b0x = array<vec3f, 2>();";
    assert_eq!(
        written(&with_buffers("", &["array<vec3f, 2>"], zero)),
        ["0", "4", "8", "16", "20", "24"]
    );
    let copy = "var s: S; b0x = s;";
    assert_eq!(
        written(&with_buffers(LAYOUT, &["S"], copy)),
        [
            "0", "4", "8", "12", "32", "36", "64", "68", "72", "80", "84", "88", "96", "100",
            "104", "112", "116", "120", "128", "132", "136", "144", "148", "152"
        ]
    );
}

#[test]
fn a_buffer_copy_reads_everything_before_writing() {
    let source = with_buffers(
        "struct P { a: f32, b: array<u32, 2> }",
        &["P", "P"],
        "b0x = b1x;",
    );
    assert_eq!(
        translated(&source, "e").source,
        "struct T0 { unsigned int e[2]; };\n\
        struct T1 { float m0; T0 m1; };\n\
        extern \"C\" __global__ void e(unsigned char* b0, unsigned char* b1, \
        unsigned long long n0, unsigned long long n1) {\n\
        \x20 T1 t0;\n\
        \x20 t0.m0 = *(const float*)(b1 + 0ull);\n\
        \x20 t0.m1.e[0] = *(const unsigned int*)(b1 + 4ull);\n\
        \x20 t0.m1.e[1] = *(const unsigned int*)(b1 + 8ull);\n\
        \x20 *(float*)(b0 + 0ull) = t0.m0;\n\
        \x20 *(unsigned int*)(b0 + 4ull) = t0.m1.e[0];\n\
        \x20 *(unsigned int*)(b0 + 8ull) = t0.m1.e[1];\n\
        }\n"
    );
}

#[test]
fn local_composites_and_constants() {
    assert_eq!(
        body("var a: array<vec2u, 2>; var b = array(vec2u(1u), vec2u(2u)); a = b;"),
        [
            "T1 v0 = {};",
            "const T1 t0 = {{{1u, 1u}, {2u, 2u}}};",
            "T1 v1 = t0;",
            "const T1 t1 = v1;",
            "v0 = t1;",
        ]
    );
    let source = "struct S { a: i32, m: mat2x2f, b: bool }\n\
        @compute @workgroup_size(1) fn e() {\n\
        const k = S(1, mat2x2f(1.0, 2.0, 3.0, 4.0), true); var s = k; let x = s.m[1]; }";
    assert_eq!(
        lines_of(&translated(source, "e")),
        [
            "const T2 t0 = {(int)1u, {{__uint_as_float(0x3f800000u), \
            __uint_as_float(0x40000000u)}, {__uint_as_float(0x40400000u), \
            __uint_as_float(0x40800000u)}}, true};",
            "T2 v1 = t0;",
            "const T0 t1 = v1.m1.m1;",
            "const T0 v2 = t1;",
        ]
    );
}

#[test]
fn vector_operators_work_on_each_component() {
    let head = "var a = vec2f(); let x = a;";
    for (expression, expected) in [
        ("x + x", "{v1.m0 + v1.m0, v1.m1 + v1.m1}"),
        ("x - x", "{v1.m0 - v1.m0, v1.m1 - v1.m1}"),
        ("x * x", "{v1.m0 * v1.m0, v1.m1 * v1.m1}"),
        (
            "x * 2.0",
            "{v1.m0 * __uint_as_float(0x40000000u), v1.m1 * __uint_as_float(0x40000000u)}",
        ),
        (
            "2 - x",
            "{__uint_as_float(0x40000000u) - v1.m0, __uint_as_float(0x40000000u) - v1.m1}",
        ),
        ("x < x", "{v1.m0 < v1.m0, v1.m1 < v1.m1}"),
        ("x == x", "{v1.m0 == v1.m0, v1.m1 == v1.m1}"),
        ("-x", "{-v1.m0, -v1.m1}"),
    ] {
        let lines = body(&format!("{head} let y = {expression};"));
        let line = &lines[lines.len() - 2];
        assert!(line.ends_with(&format!(" = {expected};")), "{line}");
    }
    let head = "var a = vec2i(); let x = a;";
    for (expression, expected) in [
        (
            "x + x",
            "{(int)((unsigned int)v1.m0 + (unsigned int)v1.m0), \
            (int)((unsigned int)v1.m1 + (unsigned int)v1.m1)}",
        ),
        (
            "-x",
            "{(int)(0u - (unsigned int)v1.m0), (int)(0u - (unsigned int)v1.m1)}",
        ),
        ("~x", "{~v1.m0, ~v1.m1}"),
        ("x ^ x", "{v1.m0 ^ v1.m0, v1.m1 ^ v1.m1}"),
    ] {
        let lines = body(&format!("{head} let y = {expression};"));
        let line = &lines[lines.len() - 2];
        assert!(line.ends_with(&format!(" = {expected};")), "{line}");
    }
    let head = "var a = vec2<bool>(); let x = a;";
    for (expression, expected) in [
        ("x & x", "{(bool)(v1.m0 & v1.m0), (bool)(v1.m1 & v1.m1)}"),
        ("x | x", "{(bool)(v1.m0 | v1.m0), (bool)(v1.m1 | v1.m1)}"),
        ("!x", "{!v1.m0, !v1.m1}"),
    ] {
        let lines = body(&format!("{head} let y = {expression};"));
        let line = &lines[lines.len() - 2];
        assert!(line.ends_with(&format!(" = {expected};")), "{line}");
    }
}

#[test]
fn swizzles_and_component_assignment() {
    assert_eq!(
        body("var v = vec3f(); let a = v.xy; let b = v.bgr; let c = v.xx;"),
        [
            "const T0 t0 = {__uint_as_float(0x00000000u), __uint_as_float(0x00000000u), \
            __uint_as_float(0x00000000u)};",
            "T0 v0 = t0;",
            "const T0 t1 = v0;",
            "const T1 t2 = {t1.m0, t1.m1};",
            "const T1 v1 = t2;",
            "const T0 t3 = v0;",
            "const T0 t4 = {t3.m2, t3.m1, t3.m0};",
            "const T0 v2 = t4;",
            "const T0 t5 = v0;",
            "const T1 t6 = {t5.m0, t5.m0};",
            "const T1 v3 = t6;",
        ]
    );
    assert_eq!(
        body("var v: vec2u; v.y = 1u; v.x += 2u;"),
        [
            "T0 v0 = {};",
            "v0.m1 = 1u;",
            "const unsigned int t0 = v0.m0;",
            "const unsigned int t1 = t0 + 2u;",
            "v0.m0 = t1;",
        ]
    );
    let source = "struct I { y: u32 }\nstruct S { a: u32, n: I }\n\
        @compute @workgroup_size(1) fn e() { var s: S; s.n.y = 3u; }";
    assert_eq!(
        lines_of(&translated(source, "e")),
        ["T1 v0 = {};", "v0.m1.m0 = 3u;"]
    );
}

#[test]
fn matrix_products_are_column_major() {
    let head = "var a: mat3x2f; var b: mat2x3f; var c = vec3f(); var d = vec2f(); \
        let m = a; let n = b; let v = c; let w = d;";
    for (expression, expected) in [
        (
            "m * v",
            "{v4.m0.m0 * v6.m0 + v4.m1.m0 * v6.m1 + v4.m2.m0 * v6.m2, \
            v4.m0.m1 * v6.m0 + v4.m1.m1 * v6.m1 + v4.m2.m1 * v6.m2}",
        ),
        (
            "w * m",
            "{v7.m0 * v4.m0.m0 + v7.m1 * v4.m0.m1, v7.m0 * v4.m1.m0 + v7.m1 * v4.m1.m1, \
            v7.m0 * v4.m2.m0 + v7.m1 * v4.m2.m1}",
        ),
        (
            "m * n",
            "{{v4.m0.m0 * v5.m0.m0 + v4.m1.m0 * v5.m0.m1 + v4.m2.m0 * v5.m0.m2, \
            v4.m0.m1 * v5.m0.m0 + v4.m1.m1 * v5.m0.m1 + v4.m2.m1 * v5.m0.m2}, \
            {v4.m0.m0 * v5.m1.m0 + v4.m1.m0 * v5.m1.m1 + v4.m2.m0 * v5.m1.m2, \
            v4.m0.m1 * v5.m1.m0 + v4.m1.m1 * v5.m1.m1 + v4.m2.m1 * v5.m1.m2}}",
        ),
    ] {
        let lines = body(&format!("{head} let y = {expression};"));
        let line = &lines[lines.len() - 2];
        assert!(line.ends_with(&format!(" = {expected};")), "{line}");
    }
    let lines = body("var a: mat2x2f; let x = a[1][0];");
    assert_eq!(lines[1], "const float t0 = v0.m1.m0;");
}

#[test]
fn functions_come_after_the_ones_they_call() {
    let source = "struct P { a: u32, b: array<u32, 2> }\n\
        @group(0) @binding(0) var<storage, read_write> u: u32;\n\
        @compute @workgroup_size(1) fn e() {\n\
        var p: P; let r = outer(p, u, u + 1u); note(); inner(3u); u = r.b[1]; }\n\
        fn outer(p: P, x: u32, y: u32) -> P { var q = p; q.a = inner(x) + y; return q; }\n\
        fn note() { u = 7u; }\n\
        fn inner(x: u32) -> u32 { return x; }";
    let out = translated(source, "e").source;
    let heads: Vec<&str> = out
        .lines()
        .filter(|l| l.starts_with("static") || l.starts_with("extern"))
        .collect();
    assert_eq!(heads.len(), 4);
    let at = |needle: &str| out.find(needle).unwrap();
    assert!(at("static __device__ unsigned int f5(") < at("static __device__ T1 f3("));
    assert!(at("static __device__ T1 f3(") < at("extern \"C\""));
    assert!(at("static __device__ void f4(") < at("extern \"C\""));
    assert!(out.contains(
        "static __device__ T1 f3(const T1 v2, \
        const unsigned int v3, const unsigned int v4) {\n"
    ));
    assert!(out.contains("  return t"));
    assert_eq!(
        lines_of(&translated(source, "e")),
        [
            "T1 v0 = {};",
            "const T1 t4 = v0;",
            "const T1 t5 = t4;",
            "const unsigned int t6 = *(const unsigned int*)(b0 + 0ull);",
            "const unsigned int t7 = t6;",
            "const unsigned int t8 = *(const unsigned int*)(b0 + 0ull);",
            "const unsigned int t9 = t8 + 1u;",
            "const unsigned int t10 = t9;",
            "const T1 t11 = f3(t5, t7, t10);",
            "const T1 v1 = t11;",
            "f4(b0, n0);",
            "const unsigned int t12 = 3u;",
            "const unsigned int t13 = f5(t12);",
            "*(unsigned int*)(b0 + 0ull) = v1.m1.e[1];",
        ][..]
    );
}

#[test]
fn resources_pass_through_functions_in_between() {
    let source = "var<private> g: u32;\n\
        @group(0) @binding(1) var<storage, read> a: u32;\n\
        @group(0) @binding(0) var<storage, read_write> z: u32;\n\
        fn deep() -> u32 { g = g + a; return g; }\n\
        fn middle() -> u32 { return deep(); }\n\
        @compute @workgroup_size(1) fn e() { z = middle(); }";
    let out = translated(source, "e").source;
    assert!(out.contains(
        "static __device__ unsigned int f4(unsigned char* b1, unsigned long long n1, \
        unsigned int& p0) {\n\
        \x20 const unsigned int t4 = f3(b1, n1, p0);\n"
    ));
    assert!(out.contains("const unsigned int t5 = f4(b1, n1, p0);\n"));
}

#[test]
fn private_variables_start_with_their_value() {
    let source = "override n: u32 = 2u;\n\
        var<private> a: u32 = 3u;\n\
        var<private> b: vec2u;\n\
        var<private> c: u32 = n * 4u;\n\
        @group(0) @binding(0) var<storage, read_write> u: u32;\n\
        fn bump() -> u32 { a = a + 1u; return 0u; }\n\
        @compute @workgroup_size(1) fn e() { u = a + bump() + b.x + c; }";
    let lines = lines_of(&translated(source, "e"));
    assert_eq!(
        lines[..5],
        [
            "unsigned int p1 = 3u;",
            "T0 p2 = {};",
            "unsigned int p3 = 8u;",
            "const unsigned int t2 = p1;",
            "const unsigned int t3 = f5(p1);",
        ]
    );
    assert_eq!(lines[5], "const unsigned int t4 = t2 + t3;");
}

#[test]
fn numbered_entry_names_are_replaced() {
    for (name, expected) in [
        ("f0", "wgsl_entry"),
        ("T12", "wgsl_entry"),
        ("f", "f"),
        ("T", "T"),
        ("f1a", "f1a"),
        ("p0", "p0"),
    ] {
        let source = format!("@compute @workgroup_size(1) fn {name}() {{}}");
        assert_eq!(translated(&source, name).entry_point, expected, "{name}");
    }
}

#[test]
fn other_forms_are_rejected() {
    rejected(
        "enable f16;\nstruct S { secret: f16 }\n\
        @compute @workgroup_size(1) fn e() { var s: S; }",
        TYPE,
    );
    rejected(
        "fn g(p: ptr<function, u32>) {}\n\
        @compute @workgroup_size(1) fn e() { var x: u32; g(&x); }",
        TYPE,
    );
}

#[test]
fn a_huge_array_copy_stops_at_a_limit() {
    let types = ["array<u32, 1000000>", "array<u32, 1000000>"];
    rejected(&with_buffers("", &types, "b0x = b1x;"), LARGE);
    let v = validated(&with_buffers("", &types, "b0x = b1x;"), "e", &[]);
    assert_eq!(
        translate_with_limits(&v, true, 100, 1 << 20).err(),
        Some(STEPS)
    );
}

#[test]
fn deep_calls_and_types_do_not_overflow() {
    let depth = MAX_NESTING_DEPTH - 8;
    let calls = format!(
        "fn g(x: u32) -> u32 {{ return x; }}\n\
        @compute @workgroup_size(1) fn e() {{ let x = {}1u{}; }}",
        "g(".repeat(depth),
        ")".repeat(depth)
    );
    let lines = lines_of(&translated(&calls, "e"));
    assert_eq!(lines.iter().filter(|l| l.contains(" = f0(")).count(), depth);

    let count = 100;
    let mut structs = String::from("struct S0 { a: u32 }\n");
    for n in 1..count {
        structs.push_str(&format!("struct S{n} {{ a: S{} }}\n", n - 1));
    }
    let last = format!("S{}", count - 1);
    let types = [last.as_str(), last.as_str()];
    let source = with_buffers(&structs, &types, "b0x = b1x;");
    assert_eq!(written(&source), ["0"]);

    let mut array = String::from("u32");
    for _ in 0..depth {
        array = format!("array<{array}, 1>");
    }
    let types = [array.as_str(), array.as_str()];
    assert_eq!(written(&with_buffers("", &types, "b0x = b1x;")), ["0"]);
}

#[test]
fn composite_outputs_are_the_same_bytes() {
    let source = "struct S { a: vec2f, m: mat2x2f }\n\
        var<private> p: S; var<private> q: array<vec3u, 2>;\n\
        fn g(s: S) -> S { p = s; return p; }\n\
        fn h() -> u32 { return q[1].y; }\n\
        @compute @workgroup_size(1) fn e() { var s: S; s = g(s); _ = h(); }";
    let first = translated(source, "e").source;
    for _ in 0..3 {
        assert_eq!(translated(source, "e").source, first);
    }
}

/// 定数の返り値は、式の型ではなく関数の返り値の型で出す。
#[test]
fn constant_return_values_take_the_return_type() {
    let source = "fn a() -> vec2f { return vec2(1, 2); }\n\
        fn b() -> u32 { return 4000000000; }\n\
        fn c() -> f32 { return 1; }\n\
        @compute @workgroup_size(1) fn e() { let x = a(); let y = b(); let z = c(); }";
    let out = translated(source, "e").source;
    assert!(out.contains(
        "static __device__ T0 f0() {\n\
        \x20 const T0 t0 = {__uint_as_float(0x3f800000u), __uint_as_float(0x40000000u)};\n\
        \x20 return t0;\n\
        }\n"
    ));
    assert!(out.contains("static __device__ unsigned int f1() {\n  return 4000000000u;\n}\n"));
    assert!(
        out.contains("static __device__ float f2() {\n  return __uint_as_float(0x3f800000u);\n}\n")
    );
}

#[test]
fn a_struct_with_a_runtime_tail_gives_its_fixed_members() {
    let head = "struct S { a: u32, r: array<u32> }";
    let source = with_buffers(head, &["S"], "let x = b0x.a;");
    assert_eq!(
        lines_of(&translated(&source, "e"))[0],
        "const unsigned int t0 = *(const unsigned int*)(b0 + 0ull);"
    );
}

#[test]
fn integer_division_and_shifts_have_no_undefined_form() {
    let min = "(int)2147483648u";
    let minus_one = "(int)4294967295u";
    let undivided = format!("t1 == (int)0u || (t0 == {min} && t1 == {minus_one})");
    for (ty, operator, expected) in [
        ("u32", "/", "t1 == 0u ? t0 : t0 / t1".to_string()),
        ("u32", "%", "t1 == 0u ? 0u : t0 % t1".to_string()),
        ("i32", "/", format!("{undivided} ? t0 : t0 / t1")),
        ("i32", "%", format!("{undivided} ? (int)0u : t0 % t1")),
        ("f32", "/", "t0 / t1".to_string()),
    ] {
        let lines = body(&format!(
            "var a: {ty}; var b: {ty}; let x = a {operator} b;"
        ));
        let line = &lines[lines.len() - 2];
        assert!(line.ends_with(&format!(" t2 = {expected};")), "{line}");
    }
    for (ty, operator, expected) in [
        ("u32", "<<", "t0 << (t1 & 31u)"),
        ("u32", ">>", "t0 >> (t1 & 31u)"),
        ("i32", "<<", "(int)((unsigned int)t0 << (t1 & 31u))"),
        ("i32", ">>", "t0 >> (t1 & 31u)"),
    ] {
        let lines = body(&format!("var a: {ty}; var b: u32; let x = a {operator} b;"));
        let line = &lines[lines.len() - 2];
        assert!(line.ends_with(&format!(" t2 = {expected};")), "{line}");
    }
    assert_eq!(
        body("let x = 1 << u;")[1],
        "const int t1 = (int)((unsigned int)(int)1u << (t0 & 31u));"
    );
}

#[test]
fn vector_division_and_shifts_work_on_each_component() {
    let head = "var a = vec2u(); let x = a;";
    for (expression, expected) in [
        (
            "x / x",
            "{v1.m0 == 0u ? v1.m0 : v1.m0 / v1.m0, v1.m1 == 0u ? v1.m1 : v1.m1 / v1.m1}",
        ),
        (
            "x % 2u",
            "{2u == 0u ? 0u : v1.m0 % 2u, 2u == 0u ? 0u : v1.m1 % 2u}",
        ),
        (
            "x % x",
            "{v1.m0 == 0u ? 0u : v1.m0 % v1.m0, v1.m1 == 0u ? 0u : v1.m1 % v1.m1}",
        ),
        (
            "x << vec2u(1u)",
            "{v1.m0 << (t2.m0 & 31u), v1.m1 << (t2.m1 & 31u)}",
        ),
    ] {
        let lines = body(&format!("{head} let y = {expression};"));
        let line = &lines[lines.len() - 2];
        assert!(line.ends_with(&format!(" = {expected};")), "{line}");
    }
    let lines = body("var a = vec2i(); let x = a >> vec2u(33u);");
    let line = &lines[lines.len() - 2];
    assert!(
        line.ends_with(" = {t1.m0 >> (t2.m0 & 31u), t1.m1 >> (t2.m1 & 31u)};"),
        "{line}"
    );
}

#[test]
fn compound_divisions_shifts_and_steps() {
    for (statement, expected) in [
        ("u /= 2u;", "2u == 0u ? t0 : t0 / 2u"),
        ("u %= 2u;", "2u == 0u ? 0u : t0 % 2u"),
        ("u <<= 33u;", "t0 << (33u & 31u)"),
        ("u >>= 1u;", "t0 >> (1u & 31u)"),
        ("u++;", "t0 + 1u"),
        ("u--;", "t0 - 1u"),
    ] {
        assert_eq!(
            body(statement),
            [
                "const unsigned int t0 = *(const unsigned int*)(b2 + 0ull);".to_string(),
                format!("const unsigned int t1 = {expected};"),
                "*(unsigned int*)(b2 + 0ull) = t1;".to_string(),
            ]
        );
    }
    for (statement, symbol) in [("i++;", "+"), ("i--;", "-")] {
        assert_eq!(
            body(statement)[1],
            format!("const int t1 = (int)((unsigned int)t0 {symbol} (unsigned int)(int)1u);")
        );
    }
    assert_eq!(
        body("i <<= 1u;")[1],
        "const int t1 = (int)((unsigned int)t0 << (1u & 31u));"
    );
}

#[test]
fn compound_division_of_a_vector() {
    let lines = body("var v: vec2u; v /= 2u;");
    assert_eq!(
        lines[lines.len() - 2..],
        [
            "const T0 t1 = {2u == 0u ? t0.m0 : t0.m0 / 2u, 2u == 0u ? t0.m1 : t0.m1 / 2u};",
            "v0 = t1;",
        ]
    );
}

#[test]
fn float_to_integer_conversions_clamp() {
    let signed = "t0 >= __uint_as_float(0x4effffffu) ? (int)2147483520u : \
        t0 > __uint_as_float(0xcf000000u) ? (int)t0 : \
        t0 == t0 ? (int)2147483648u : (int)0u";
    let unsigned = "t0 >= __uint_as_float(0x4f7fffffu) ? 4294967040u : \
        t0 > __uint_as_float(0x00000000u) ? (unsigned int)t0 : 0u";
    assert_eq!(body("i = i32(f);")[1], format!("const int t1 = {signed};"));
    assert_eq!(
        body("u = u32(f);")[1],
        format!("const unsigned int t1 = {unsigned};")
    );
    let source = "alias U = u32;\n@group(0) @binding(0) var<storage, read_write> f: f32;\n\
        @compute @workgroup_size(1) fn e() { _ = U(f); }";
    assert_eq!(
        lines_of(&translated(source, "e"))[1],
        format!("const unsigned int t1 = {unsigned};")
    );
}

/// 出力の字句と同じ式。定数は字句の中の値。
fn to_i32(x: f32) -> i32 {
    if x >= f32::from_bits(0x4eff_ffff) {
        2_147_483_520
    } else if x > f32::from_bits(0xcf00_0000) {
        x as i32
    } else if !x.is_nan() {
        i32::MIN
    } else {
        0
    }
}

fn to_u32(x: f32) -> u32 {
    if x >= f32::from_bits(0x4f7f_ffff) {
        4_294_967_040
    } else if x > f32::from_bits(0) {
        x as u32
    } else {
        0
    }
}

#[test]
fn conversion_edge_values() {
    for (x, signed, unsigned) in [
        (f32::NAN, 0, 0),
        (f32::INFINITY, 2_147_483_520, 4_294_967_040),
        (f32::NEG_INFINITY, i32::MIN, 0),
        (2_147_483_648.0, 2_147_483_520, 2_147_483_648),
        (2_147_483_520.0, 2_147_483_520, 2_147_483_520),
        (-2_147_483_648.0, i32::MIN, 0),
        (-2_147_483_904.0, i32::MIN, 0),
        (4_294_967_296.0, 2_147_483_520, 4_294_967_040),
        (4_294_967_040.0, 2_147_483_520, 4_294_967_040),
        (-1.5, -1, 0),
        (-0.5, 0, 0),
        (0.5, 0, 0),
        (2.9, 2, 2),
    ] {
        assert_eq!((to_i32(x), to_u32(x)), (signed, unsigned), "{x}");
    }
}

/// 出力の割り算・余り・ずらしと同じ式。
fn divided(a: i32, b: i32) -> (i32, i32) {
    if b == 0 || (a == i32::MIN && b == -1) {
        (a, 0)
    } else {
        (a / b, a % b)
    }
}

fn shifted(a: i32, b: u32) -> (i32, i32) {
    (((a as u32) << (b & 31)) as i32, a >> (b & 31))
}

#[test]
fn division_and_shift_edge_values() {
    assert_eq!(divided(7, 0), (7, 0));
    assert_eq!(divided(i32::MIN, -1), (i32::MIN, 0));
    assert_eq!(divided(i32::MIN, 1), (i32::MIN, 0));
    assert_eq!(divided(-7, 2), (-3, -1));
    assert_eq!(shifted(-3, 31), (i32::MIN, -1));
    assert_eq!(shifted(-3, 32), (-3, -3));
    assert_eq!(shifted(-3, 33), (-6, -2));
}

#[test]
fn run_time_indices_of_a_fixed_buffer_array() {
    let types = ["array<u32, 4>", "u32"];
    let read = with_buffers("", &types, "let k = b1x; _ = b0x[k];");
    let write = with_buffers("", &types, "let k = b1x; b0x[k] = 7u;");
    let head = [
        "const unsigned int t0 = *(const unsigned int*)(b1 + 0ull);",
        "const unsigned int v0 = t0;",
        "const unsigned long long t1 = (unsigned long long)v0;",
    ];
    let clamp = "const unsigned long long t2 = t1 < 4ull ? t1 : 3ull;";
    for (source, bounds_checks, tail) in [
        (
            &read,
            true,
            &[
                "unsigned int t2 = 0u;",
                "if (t1 < 4ull) {",
                "t2 = *(const unsigned int*)(b0 + 0ull + t1 * 4ull);",
                "}",
            ][..],
        ),
        (
            &read,
            false,
            &[
                clamp,
                "const unsigned int t3 = *(const unsigned int*)(b0 + 0ull + t2 * 4ull);",
            ][..],
        ),
        (
            &write,
            true,
            &[
                "if (t1 < 4ull) {",
                "*(unsigned int*)(b0 + 0ull + t1 * 4ull) = 7u;",
                "}",
            ][..],
        ),
        (
            &write,
            false,
            &[clamp, "*(unsigned int*)(b0 + 0ull + t2 * 4ull) = 7u;"][..],
        ),
    ] {
        let lines = lines_of(&translated_with(source, "e", bounds_checks));
        assert_eq!(lines, [&head[..], tail].concat(), "{bounds_checks}");
    }
}

const TAIL: &str = "struct S { a: vec4u, r: array<vec2u> }";

#[test]
fn a_runtime_length_array_counts_elements_from_the_passed_length() {
    let source = with_buffers(TAIL, &["S"], "b0x.r[1].y = 5u;");
    let count = "const unsigned long long t0 = n0 < 16ull ? 0ull : (n0 - 16ull) / 8ull;";
    assert_eq!(
        lines_of(&translated(&source, "e")),
        [
            count,
            "if (1ull < t0) {",
            "*(unsigned int*)(b0 + 20ull + 1ull * 8ull) = 5u;",
            "}",
        ]
    );
    assert_eq!(
        lines_of(&translated_with(&source, "e", false)),
        [
            count,
            "const unsigned long long t1 = 1ull < t0 ? 1ull : t0 - 1ull;",
            "if (t0 != 0ull) {",
            "*(unsigned int*)(b0 + 20ull + t1 * 8ull) = 5u;",
            "}",
        ]
    );
}

/// 出力の個数の式と同じ式。
fn elements(length: u64, start: u64, stride: u64) -> u64 {
    if length < start {
        0
    } else {
        (length - start) / stride
    }
}

/// 出力の添字の扱いと同じ式。触る要素の番号。
fn element(index: u32, count: u64, bounds_checks: bool) -> Option<u64> {
    let index = u64::from(index);
    if bounds_checks {
        (index < count).then_some(index)
    } else {
        (count != 0).then(|| if index < count { index } else { count - 1 })
    }
}

#[test]
fn runtime_length_accesses_stay_inside_the_length() {
    let (start, stride) = (16u64, 8u64);
    for length in [0, start - 1, start, start + stride - 1, start + stride] {
        let count = elements(length, start, stride);
        assert_eq!(count, u64::from(length == start + stride), "{length}");
        for index in [0, 1, u32::MAX] {
            for bounds_checks in [true, false] {
                if let Some(at) = element(index, count, bounds_checks) {
                    assert!(start + (at + 1) * stride <= length, "{length} {index}");
                }
            }
        }
    }
}

#[test]
fn run_time_indices_of_named_places() {
    let head = "var k: u32; var a: array<u32, 2>; var v: vec3u; var m: mat2x2f;";
    for (statement, index, count, path) in [
        ("a[k] = 1u;", "t1", 2, "v1.e[t1]"),
        (
            "v[k] = 1u;",
            "t1",
            3,
            "(t1 == 0ull ? v2.m0 : t1 == 1ull ? v2.m1 : v2.m2)",
        ),
        ("m[k] = vec2f();", "t1", 2, "(t1 == 0ull ? v3.m0 : v3.m1)"),
    ] {
        let lines = body(&format!("{head} {statement}"));
        let at = lines
            .iter()
            .position(|l| l == &format!("if ({index} < {count}ull) {{"))
            .unwrap();
        assert!(
            lines[at + 1].starts_with(&format!("{path} = ")),
            "{lines:?}"
        );
        assert_eq!(lines[at + 2], "}");
    }
    assert_eq!(
        body(&format!("{head} let x = v[k];"))[5..],
        [
            "const unsigned long long t1 = (unsigned long long)t0;",
            "unsigned int t2 = 0u;",
            "if (t1 < 3ull) {",
            "t2 = (t1 == 0ull ? v2.m0 : t1 == 1ull ? v2.m1 : v2.m2);",
            "}",
            "const unsigned int v4 = t2;",
        ]
    );
}

#[test]
fn an_i32_index_keeps_its_sign() {
    let lines = body("var a: array<u32, 2>; var k = -1; _ = a[k];");
    assert_eq!(
        lines[3..5],
        [
            "const unsigned long long t1 = (unsigned long long)(long long)t0;",
            "unsigned int t2 = 0u;",
        ]
    );
}

#[test]
fn a_negative_i32_index_stays_above_counts_beyond_u32() {
    // 出力の `(unsigned long long)(long long)` と同じ式。
    let widened = |index: i32| i64::from(index) as u64;
    for index in [-1, i32::MIN] {
        assert!(widened(index) > 1u64 << 32, "{index}");
    }
}

/// 行の中の、実行時の位置に使う添字の字句。
fn used_indices(line: &str) -> Vec<String> {
    let mut used = Vec::new();
    let is_index = |t: &str| {
        let digits = t.strip_prefix('t').or_else(|| t.strip_suffix("ull"));
        digits.is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
    };
    if line.contains("*)(b") {
        for part in line.split(" + ").skip(1) {
            if let Some((index, _)) = part.split_once(" * ") {
                used.push(index.to_string());
            }
        }
    }
    for part in line.split(".e[").skip(1) {
        used.push(part.split(']').next().unwrap().to_string());
    }
    let chain: Vec<&str> = line.split(" == 0ull ?").collect();
    for part in &chain[..chain.len() - 1] {
        used.push(part.rsplit(['(', ' ']).next().unwrap().to_string());
    }
    used.retain(|t| is_index(t));
    used
}

/// 実行時の位置を使う行を見て、数を返す。
///
/// 照らすときはその添字の条件の中にあること、寄せるときは寄せた値だけを使い、個数が一時の
/// 変数なら 0 個でない条件の中にあること。
fn guarded_accesses(out: &CudaCSource, bounds_checks: bool) -> usize {
    let mut conditions: Vec<String> = Vec::new();
    // (寄せた値の名前, 0 個を照らす条件)
    let mut clamped: Vec<(String, Option<String>)> = Vec::new();
    let mut accesses = 0;
    for line in out.source.lines().map(str::trim) {
        // `{` で終わる行は 1 段積み（`if` 以外は空の条件）、`}` で始まる行は 1 段降ろす。
        if line.starts_with('}') {
            assert!(conditions.pop().is_some(), "{}", out.source);
        }
        if line.ends_with('{') {
            let condition = line
                .strip_prefix("if (")
                .and_then(|l| l.strip_suffix(") {"));
            conditions.push(condition.unwrap_or("").to_string());
            continue;
        }
        if line.starts_with('}') {
            continue;
        }
        if let Some((name, value)) = line
            .strip_prefix("const unsigned long long ")
            .and_then(|l| l.split_once(" = "))
            && let Some((index, rest)) = value.split_once(" < ")
            && let Some((count, choice)) = rest.split_once(" ? ")
            && choice.starts_with(&format!("{index} : "))
        {
            let last = choice.split_once(" : ").unwrap().1.trim_end_matches(';');
            let below = count
                .strip_suffix("ull")
                .map(|n| format!("{}ull", n.parse::<u64>().unwrap() - 1));
            let nonzero = below.is_none().then(|| format!("{count} != 0ull"));
            assert_eq!(last, below.unwrap_or(format!("{count} - 1ull")), "{line}");
            clamped.push((name.to_string(), nonzero));
        }
        for index in used_indices(line) {
            accesses += 1;
            if bounds_checks {
                let needle = format!("{index} < ");
                assert!(
                    conditions
                        .iter()
                        .any(|c| c.split(" && ").any(|p| p.starts_with(&needle))),
                    "{line}\n{}",
                    out.source
                );
            } else {
                let (_, nonzero) = clamped
                    .iter()
                    .find(|(name, _)| *name == index)
                    .unwrap_or_else(|| panic!("{line}\n{}", out.source));
                if let Some(nonzero) = nonzero {
                    assert!(
                        conditions
                            .iter()
                            .any(|c| c.split(" && ").any(|p| p == nonzero)),
                        "{line}\n{}",
                        out.source
                    );
                }
            }
        }
    }
    assert!(conditions.is_empty(), "{}", out.source);
    accesses
}

#[test]
fn every_run_time_access_is_guarded() {
    let shapes = [
        ("array<u32, 4>", "b0x[k]", "1u"),
        ("array<u32>", "b0x[k]", "1u"),
        ("array<u32>", "b0x[2]", "1u"),
        ("vec3u", "b0x[k]", "1u"),
        ("mat2x3f", "b0x[k]", "vec3f()"),
        ("array<vec3u>", "b0x[k][k]", "1u"),
    ];
    let mut inputs = Vec::new();
    for (ty, place, value) in shapes {
        for body in [
            format!("var k: u32; _ = {place};"),
            format!("var k: u32; {place} = {value};"),
        ] {
            inputs.push(with_buffers("", &[ty], &body));
        }
    }
    for ty in ["array<u32, 4>", "vec3u", "mat2x2f"] {
        for (head, name, inside) in [
            (format!("var<private> g: {ty};"), "g", String::new()),
            (String::new(), "a", format!("var a: {ty}; ")),
        ] {
            let value = if ty == "mat2x2f" { "vec2f()" } else { "1u" };
            for body in [
                format!("{inside}var k: u32; _ = {name}[k];"),
                format!("{inside}var k: u32; {name}[k] = {value};"),
            ] {
                inputs.push(with_buffers(&head, &[], &body));
            }
        }
    }
    let nested = "struct I { m: array<mat2x2f, 2> }\nstruct S { items: array<I> }";
    for body in [
        "_ = b0x.items[i].m[j][k];",
        "b0x.items[i].m[j][k] = vec2f(1.0);",
        "b0x.items[i].m[j][k][i] += 1.0;",
    ] {
        let body = format!("var i: u32; var j: u32; var k: u32; {body}");
        inputs.push(with_buffers(nested, &["S"], &body));
    }
    for body in [
        "var k: u32; let p = &b0x[k]; *p = 1u; *p += 2u; _ = *p;",
        "var k: u32; let p = &b0x; (*p)[k] = p[k] + 1u;",
        "var k: u32; var a: array<u32, 4>; let p = &a[k]; *p = 1u; _ = *p;",
        "var k: u32; var a: vec3u; let p = &a; p[k] = 1u; _ = (*p)[k];",
    ] {
        inputs.push(with_buffers("", &["array<u32>"], body));
    }
    for source in &inputs {
        for bounds_checks in [true, false] {
            let out = translated_with(source, "e", bounds_checks);
            assert!(guarded_accesses(&out, bounds_checks) > 0, "{source}");
        }
    }
}

#[test]
fn successive_indices_share_one_condition() {
    let head = "struct I { m: array<mat2x2f, 2> }\nstruct S { items: array<I> }";
    let source = with_buffers(
        head,
        &["S"],
        "var i: u32; var j: u32; var k: u32; _ = b0x.items[i].m[j][k];",
    );
    let lines = lines_of(&translated(&source, "e"));
    let condition = lines.iter().find(|l| l.starts_with("if (")).unwrap();
    assert_eq!(condition, "if (t1 < t2 && t4 < 2ull && t6 < 2ull) {");
    assert_eq!(lines.iter().filter(|l| l.starts_with("if (")).count(), 1);
}

#[test]
fn indices_and_right_sides_are_evaluated_once_outside_the_condition() {
    let source = "@group(0) @binding(0) var<storage, read_write> a: array<u32>;\n\
        fn f() -> u32 { return 0u; }\nfn g() -> u32 { return 1u; }\n\
        @compute @workgroup_size(1) fn e() { STATEMENT }";
    for (statement, calls, conditions) in [
        ("a[f()] = g();", vec![" = f1();", " = f2();"], 1),
        ("a[f()] += g();", vec![" = f1();", " = f2();"], 2),
        ("a[f()]++;", vec![" = f1();"], 2),
    ] {
        let lines = lines_of(&translated(&source.replace("STATEMENT", statement), "e"));
        let first = lines.iter().position(|l| l.starts_with("if (")).unwrap();
        for call in calls {
            let at: Vec<usize> = (0..lines.len())
                .filter(|&n| lines[n].ends_with(call))
                .collect();
            assert_eq!(at.len(), 1, "{statement} {call}");
            // 複合の代入の右辺は、左辺の読み出しの後、書き込みの条件の前に出る。
            let store = lines.iter().rposition(|l| l.starts_with("if (")).unwrap();
            assert!(at[0] < store, "{statement}");
            assert!(call == " = f2();" || at[0] < first, "{statement}");
        }
        assert_eq!(
            lines.iter().filter(|l| l.starts_with("if (")).count(),
            conditions
        );
    }
}

#[test]
fn run_time_indices_of_values_and_built_ins() {
    for (source, path) in [
        (
            "@compute @workgroup_size(1) fn e() { var k: u32; let a = array(1u, 2u); _ = a[k]; }",
            "v1.e[t2]",
        ),
        (
            "const table = array(1u, 2u);\n\
            @compute @workgroup_size(1) fn e() { var k: u32; _ = table[k]; }",
            "t0.e[t2]",
        ),
        (
            "fn h() -> array<u32, 2> { return array(1u, 2u); }\n\
            @compute @workgroup_size(1) fn e() { var k: u32; _ = h()[k]; }",
            "t1.e[t3]",
        ),
    ] {
        let lines = lines_of(&translated(source, "e"));
        assert!(
            lines.iter().any(|l| l.ends_with(&format!(" = {path};"))),
            "{lines:?}"
        );
    }
    let source = "@compute @workgroup_size(1) fn e(@builtin(global_invocation_id) id: vec3u) {\n\
        var k: u32; _ = id[k]; }";
    let out = translated(source, "e");
    assert!(guarded_accesses(&out, true) > 0);
    assert!(out.source.contains("t0.m0 : t2 == 1ull"), "{}", out.source);
}

#[test]
fn deep_run_time_indices_do_not_overflow() {
    let depth = MAX_NESTING_DEPTH - 8;
    let body = format!("_ = {}0u{};", "b0x[".repeat(depth), "]".repeat(depth));
    let source = with_buffers("", &["array<u32>"], &body);
    let out = translated(&source, "e");
    assert_eq!(guarded_accesses(&out, true), depth);
    let v = validated(&source, "e", &[]);
    assert_eq!(
        translate_with_limits(&v, true, 100, 1 << 20).err(),
        Some(STEPS)
    );
    assert_eq!(
        translate_with_limits(&v, true, 1 << 20, 1000).err(),
        Some(LARGE)
    );
    assert_eq!(translate(&v, true).unwrap().source, out.source);
}

/// 繰り返し 1 つの頭。残りの回数の宣言と、0 なら抜けて 1 減らす行。
fn head(counter: &str) -> [String; 6] {
    [
        format!("unsigned long long {counter} = 18446744073709551615ull;"),
        "while (true) {".to_string(),
        format!("if ({counter} == 0ull) {{"),
        "break;".to_string(),
        "}".to_string(),
        format!("{counter} = {counter} - 1ull;"),
    ]
}

/// `lines` の中に `expected` が連続して現れる先頭の位置。
fn position(lines: &[String], expected: &[&str]) -> usize {
    lines
        .windows(expected.len())
        .position(|w| w.iter().zip(expected).all(|(a, b)| a == b))
        .unwrap_or_else(|| panic!("{expected:?}\n{lines:#?}"))
}

/// 全部の繰り返しに残りの回数の上限があることを見て、繰り返しの数を返す。
/// `while` を含む行は、上限つきの繰り返しの頭と、1 回で抜ける `do` の末尾だけを許す。
fn bounded_loops(out: &CudaCSource) -> usize {
    let lines: Vec<&str> = out.source.lines().map(str::trim).collect();
    let mut loops = 0;
    for (at, line) in lines.iter().enumerate() {
        assert!(
            !line.starts_with("for ") && !line.contains("goto"),
            "{line}"
        );
        assert!(!line.contains("continue"), "{line}");
        if !line.contains("while") || *line == "} while (false);" {
            continue;
        }
        assert_eq!(*line, "while (true) {", "{}", out.source);
        loops += 1;
        let counter = lines[at - 1]
            .strip_prefix("unsigned long long ")
            .and_then(|l| l.strip_suffix(" = 18446744073709551615ull;"))
            .unwrap_or_else(|| panic!("{}", out.source));
        assert_eq!(lines[at - 1..at + 5], head(counter), "{}", out.source);
    }
    loops
}

/// 行の波括弧の深さの最大。
fn brace_depth(out: &CudaCSource) -> usize {
    let (mut depth, mut deepest) = (0usize, 0usize);
    for line in out.source.lines().map(str::trim) {
        if line.starts_with('}') {
            depth -= 1;
        }
        if line.ends_with('{') {
            depth += 1;
            deepest = deepest.max(depth);
        }
    }
    assert_eq!(depth, 0, "{}", out.source);
    deepest
}

#[test]
fn if_and_else() {
    assert_eq!(
        body("if true { u = 1u; } else { u = 2u; }"),
        [
            "if (true) {",
            "*(unsigned int*)(b2 + 0ull) = 1u;",
            "} else {",
            "*(unsigned int*)(b2 + 0ull) = 2u;",
            "}",
        ]
    );
    assert_eq!(
        body("let c = false; if c { let x = 1u; u = x; }"),
        [
            "const bool v0 = false;",
            "if (v0) {",
            "const unsigned int v1 = 1u;",
            "*(unsigned int*)(b2 + 0ull) = v1;",
            "}",
        ]
    );
}

#[test]
fn else_if_conditions_are_evaluated_only_after_the_earlier_ones() {
    assert_eq!(
        body(
            "let c = false; if c { u = 1u; } else if u == 0u { u = 2u; } \
            else if c { } else { u = 3u; }"
        ),
        [
            "const bool v0 = false;",
            "bool t0 = !v0;",
            "if (v0) {",
            "*(unsigned int*)(b2 + 0ull) = 1u;",
            "}",
            "if (t0) {",
            "const unsigned int t1 = *(const unsigned int*)(b2 + 0ull);",
            "const bool t2 = t1 == 0u;",
            "t0 = !t2;",
            "if (t2) {",
            "*(unsigned int*)(b2 + 0ull) = 2u;",
            "}",
            "}",
            "if (t0) {",
            "t0 = !v0;",
            "if (v0) {",
            "}",
            "}",
            "if (t0) {",
            "*(unsigned int*)(b2 + 0ull) = 3u;",
            "}",
        ]
    );
}

#[test]
fn a_long_else_if_chain_does_not_nest() {
    let chain = |count: usize| {
        let arms = " else if u == 1u { u = 2u; }".repeat(count);
        translated(&module(&format!("if u == 0u {{ }}{arms}")), "e")
    };
    assert_eq!(brace_depth(&chain(300)), brace_depth(&chain(2)));
}

#[test]
fn a_for_loop_runs_its_update_after_continue() {
    let mut expected = vec!["unsigned int v0 = 0u;".to_string()];
    expected.extend(head("t0"));
    expected.extend(
        [
            "const unsigned int t1 = v0;",
            "const bool t2 = t1 < 4u;",
            "if (!t2) {",
            "break;",
            "}",
            "unsigned int t3 = 0u;",
            "do {",
            "const unsigned int t4 = v0;",
            "const bool t5 = t4 == 1u;",
            "if (t5) {",
            "break;",
            "}",
            "const unsigned int t6 = v0;",
            "*(unsigned int*)(b2 + 0ull) = t6;",
            "} while (false);",
            "if (t3 == 1u) {",
            "break;",
            "}",
            "const unsigned int t7 = v0;",
            "const unsigned int t8 = t7 + 1u;",
            "v0 = t8;",
            "}",
        ]
        .map(str::to_string),
    );
    assert_eq!(
        body("for (var i = 0u; i < 4u; i++) { if i == 1u { continue; } u = i; }"),
        expected
    );
}

#[test]
fn a_while_condition_is_read_on_every_iteration() {
    let mut expected: Vec<String> = head("t0").to_vec();
    expected.extend(
        [
            "const unsigned int t1 = *(const unsigned int*)(b2 + 0ull);",
            "const bool t2 = t1 < 4u;",
            "if (!t2) {",
            "break;",
            "}",
            "unsigned int t3 = 0u;",
            "do {",
            "t3 = 1u;",
            "break;",
            "} while (false);",
            "if (t3 == 1u) {",
            "break;",
            "}",
            "}",
        ]
        .map(str::to_string),
    );
    assert_eq!(body("while u < 4u { break; }"), expected);
}

#[test]
fn continuing_reads_the_declarations_of_the_loop_body() {
    let mut expected: Vec<String> = head("t0").to_vec();
    expected.extend(
        [
            "unsigned int t1 = 0u;",
            "unsigned int v0 = 0u;",
            "unsigned int v1 = 0u;",
            "do {",
            "v0 = 1u;",
            "v1 = 0u;",
            "} while (false);",
            "if (t1 == 1u) {",
            "break;",
            "}",
            "const unsigned int t2 = v1;",
            "const unsigned int t3 = v0 + t2;",
            "*(unsigned int*)(b2 + 0ull) = t3;",
            "const unsigned int t4 = v1;",
            "const bool t5 = t4 == v0;",
            "if (t5) {",
            "break;",
            "}",
            "}",
        ]
        .map(str::to_string),
    );
    assert_eq!(
        body("loop { let a = 1u; var b: u32; continuing { u = a + b; break if b == a; } }"),
        expected
    );
}

#[test]
fn a_continue_over_a_declaration_leaves_zero_for_continuing() {
    let lines = body(
        "loop { if u == 0u { continue; } let a = 7u; const k = 2u; \
        if true { let inner = k; u = inner; } continuing { u = a; break if true; } }",
    );
    let zero = position(&lines, &["unsigned int v0 = 0u;", "do {"]);
    let assigned = position(&lines, &["v0 = 7u;"]);
    assert!(zero < assigned);
    // 入れ子のブロックの宣言は、元の位置で宣言する。
    position(&lines, &["const unsigned int v2 = 2u;"]);
    position(
        &lines,
        &["} while (false);", "if (t1 == 1u) {", "break;", "}"],
    );
}

#[test]
fn composite_declarations_of_a_continuing_loop_are_reset_each_iteration() {
    let source = "struct S { a: u32 }\n\
        @group(0) @binding(0) var<storage, read_write> u: u32;\n\
        @compute @workgroup_size(1) fn e() {\n\
        loop { var s: S; let t = s; continuing { u = s.a + t.a; break if true; } } }";
    let lines = lines_of(&translated(source, "e"));
    position(
        &lines,
        &["T0 v0 = {};", "T0 v1 = {};", "do {", "v0 = T0{};"],
    );
    position(&lines, &["v1 = t2;"]);
}

#[test]
fn switch_clauses_do_not_fall_through() {
    assert_eq!(
        body(
            "var s = 0i; switch s { case 1, 2: { u = 1u; } default: { } \
            case -1: { u = 2u; } }"
        ),
        [
            "int v0 = (int)0u;",
            "const int t0 = v0;",
            "switch (t0) {",
            "case (int)1u:",
            "case (int)2u:",
            "{",
            "*(unsigned int*)(b2 + 0ull) = 1u;",
            "break;",
            "}",
            "default:",
            "{",
            "break;",
            "}",
            "case (int)4294967295u:",
            "{",
            "*(unsigned int*)(b2 + 0ull) = 2u;",
            "break;",
            "}",
            "}",
        ]
    );
    // `default` の位置は WGSL のまま。抽象の選択子は `case` の型に合わせる。
    assert_eq!(
        body("switch 1 { default: { break; } case 3u: { } }"),
        [
            "switch (1u) {",
            "default:",
            "{",
            "break;",
            "break;",
            "}",
            "case 3u:",
            "{",
            "break;",
            "}",
            "}",
        ]
    );
    assert_eq!(
        body("switch u { case 1, default: { } }"),
        [
            "const unsigned int t0 = *(const unsigned int*)(b2 + 0ull);",
            "switch (t0) {",
            "case 1u:",
            "default:",
            "{",
            "break;",
            "}",
            "}",
        ]
    );
}

#[test]
fn break_and_continue_inside_a_switch() {
    let lines =
        body("loop { switch u { case 0u: { continue; } default: { break; } } u = 1u; break; }");
    position(
        &lines,
        &["case 0u:", "{", "t1 = 2u;", "break;", "break;", "}"],
    );
    position(&lines, &["default:", "{", "break;", "break;", "}"]);
    position(
        &lines,
        &[
            "}",
            "if (t1 == 2u) {",
            "break;",
            "}",
            "*(unsigned int*)(b2 + 0ull) = 1u;",
            "t1 = 1u;",
            "break;",
            "} while (false);",
        ],
    );
    let lines = body("loop { switch u { default: { break; } } }");
    assert!(!lines.iter().any(|l| l.contains("== 2u")), "{lines:?}");
}

#[test]
fn a_continue_in_nested_switches_leaves_every_switch() {
    let lines = body("loop { switch u { default: { switch u { default: { continue; } } } } }");
    let checks = ["}", "if (t1 == 2u) {", "break;", "}"];
    position(
        &lines,
        &[
            "}",
            "if (t1 == 2u) {",
            "break;",
            "}",
            "break;",
            "}",
            "}",
            "if (t1 == 2u) {",
            "break;",
            "}",
            "} while (false);",
        ],
    );
    assert_eq!(lines.windows(4).filter(|w| *w == checks).count(), 2);
}

#[test]
fn a_continue_stays_within_its_own_loop() {
    // 内側の繰り返しの `continue` は、外側の `switch` の後に照らしを作らない。
    let lines = body(
        "loop { switch u { default: { loop { switch u { default: { continue; } } } } } break; }",
    );
    assert_eq!(lines.iter().filter(|l| l.ends_with("== 2u) {")).count(), 1);
    // `switch` の中の繰り返しの `break` は、内側の印を使う。
    let lines = body("loop { switch u { default: { loop { break; } } } break; }");
    let marks: Vec<&String> = lines
        .iter()
        .filter(|l| l.starts_with("unsigned int t"))
        .collect();
    assert_eq!(marks.len(), 2);
    let inner = marks[1]
        .strip_prefix("unsigned int ")
        .and_then(|l| l.strip_suffix(" = 0u;"))
        .unwrap();
    position(&lines, &["do {", &format!("{inner} = 1u;"), "break;"]);
}

#[test]
fn loops_and_switches_inside_continuing() {
    let lines = body(
        "loop { continuing { loop { break; } switch u { default: { break; } } break if true; } }",
    );
    position(&lines, &["default:", "{", "break;", "break;", "}", "}"]);
    position(&lines, &["if (true) {", "break;", "}", "}"]);
    assert_eq!(
        bounded_loops(&translated(
            &module("loop { continuing { loop { break; } break if true; } }"),
            "e"
        )),
        2
    );
}

#[test]
fn returns_end_the_function() {
    let lines = body("loop { return; }");
    position(&lines, &["do {", "return;", "} while (false);"]);
    assert_eq!(body("return;"), ["return;"]);

    let source = "struct S { a: u32 }\n\
        fn f() -> u32 { loop { return 1u; } }\n\
        fn g() -> S { switch 1 { default: { return S(1u); } } }\n\
        fn h() -> vec2f { if true { return vec2f(); } else { return vec2f(); } }\n\
        fn k() -> u32 { return 2u; }\n\
        fn n() { return; }\n\
        @compute @workgroup_size(1) fn e() { _ = f(); _ = g(); _ = h(); _ = k(); n(); }";
    let out = translated(source, "e");
    let lines: Vec<String> = out.source.lines().map(|l| l.trim().to_string()).collect();
    position(&lines, &["}", "return 0u;", "}"]);
    position(&lines, &["}", "return {};", "}"]);
    assert_eq!(lines.iter().filter(|l| *l == "return {};").count(), 2);
    position(&lines, &["return 2u;", "}"]);
    assert_eq!(lines.iter().filter(|l| *l == "return 0u;").count(), 1);
    position(&lines, &["return;", "}"]);
    // 入口の本体には、末尾を含めて `return` の行が出ない。
    assert!(!lines_of(&out).iter().any(|l| l.starts_with("return")));
}

#[test]
fn every_loop_is_bounded() {
    let nested = "for (var i = 0u; i < 2u; i++) { while u < 2u { loop { break; } } }";
    for bounds_checks in [true, false] {
        for (statements, loops) in [(nested, 3), ("while true { }", 1), ("for (;;) { }", 1)] {
            let out = translated_with(&module(statements), "e", bounds_checks);
            assert_eq!(bounded_loops(&out), loops, "{bounds_checks}: {statements}");
        }
    }
}

#[test]
fn run_time_accesses_in_control_flow_are_guarded() {
    for (statements, accesses) in [
        (
            "if b0x[k] == 0u { } else if b0x[k] == 1u { b0x[k] = 1u; }",
            3,
        ),
        ("if true { b0x[k] = 1u; } else { b0x[k] = 2u; }", 2),
        (
            "switch b0x[k] { case 1u: { b0x[k] = 1u; } default: { } }",
            2,
        ),
        ("while b0x[k] < 4u { b0x[k] += 1u; }", 3),
        ("for (var i = 0u; i < 4u; b0x[i]++) { }", 2),
        (
            "loop { continuing { b0x[k] = 1u; break if b0x[k] == 1u; } }",
            2,
        ),
    ] {
        let source = with_buffers("", &["array<u32>"], &format!("var k: u32; {statements}"));
        for bounds_checks in [true, false] {
            let out = translated_with(&source, "e", bounds_checks);
            assert_eq!(
                guarded_accesses(&out, bounds_checks),
                accesses,
                "{}",
                out.source
            );
        }
    }
}

#[test]
fn deep_control_flow_does_not_overflow() {
    let depth = MAX_NESTING_DEPTH - 8;
    for (open, close, count) in [
        ("if true { ", "}", depth),
        ("loop { ", "break; }", depth),
        ("for (;false;) { ", "}", depth),
        ("while false { ", "}", depth),
        ("switch 1 { default: { ", "} }", depth / 2),
    ] {
        let statements = format!("{}{}", open.repeat(count), close.repeat(count));
        let out = translated(&module(&statements), "e");
        assert!(brace_depth(&out) > count, "{open}");
        bounded_loops(&out);
    }
}

#[test]
fn limits_stop_loops_and_the_bytes_repeat() {
    let source = module("for (var i = 0u; i < 4u; i++) { switch u { default: { } } }");
    let v = validated(&source, "e", &[]);
    let full = full_source(&v);
    assert_eq!(full_source(&v), full);
    assert_eq!(
        translate_with_limits(&v, true, 8, full.len()).err(),
        Some(STEPS)
    );
    assert_eq!(
        translate_with_limits(&v, true, 1 << 20, full.len() - 1).err(),
        Some(LARGE)
    );
}

/// `ty` の `let` の `x`・`y`・`z`（`v1`・`v3`・`v5`）を使う式の、結果を受ける行の右辺。
fn word(ty: &str, expression: &str) -> String {
    let lines = body(&format!(
        "var a: {ty}; let x = a; var b: {ty}; let y = b; var c: {ty}; let z = c; \
        let r = {expression};"
    ));
    let line = &lines[lines.len() - 2];
    let (_, right) = line.split_once(" = ").unwrap();
    right.trim_end_matches(';').to_string()
}

#[test]
fn float_words() {
    for (expression, expected) in [
        ("abs(x)", "fabsf(v1)"),
        ("min(x, y)", "fminf(v1, v3)"),
        ("max(x, y)", "fmaxf(v1, v3)"),
        ("clamp(x, y, z)", "fminf(fmaxf(v1, v3), v5)"),
        (
            "sign(x)",
            "v1 > __uint_as_float(0x00000000u) ? __uint_as_float(0x3f800000u) : \
            v1 < __uint_as_float(0x00000000u) ? __uint_as_float(0xbf800000u) : \
            __uint_as_float(0x00000000u)",
        ),
        (
            "saturate(x)",
            "fminf(fmaxf(v1, __uint_as_float(0x00000000u)), __uint_as_float(0x3f800000u))",
        ),
        (
            "step(x, y)",
            "v1 <= v3 ? __uint_as_float(0x3f800000u) : __uint_as_float(0x00000000u)",
        ),
        ("floor(x)", "floorf(v1)"),
        ("ceil(x)", "ceilf(v1)"),
        ("trunc(x)", "truncf(v1)"),
        ("round(x)", "rintf(v1)"),
        ("fract(x)", "v1 - floorf(v1)"),
        ("sqrt(x)", "sqrtf(v1)"),
        ("inverseSqrt(x)", "rsqrtf(v1)"),
        ("exp(x)", "expf(v1)"),
        ("exp2(x)", "exp2f(v1)"),
        ("log(x)", "logf(v1)"),
        ("log2(x)", "log2f(v1)"),
        ("pow(x, y)", "powf(v1, v3)"),
        ("sin(x)", "sinf(v1)"),
        ("cos(x)", "cosf(v1)"),
        ("tan(x)", "tanf(v1)"),
        ("tanh(x)", "tanhf(v1)"),
        ("fma(x, y, z)", "fmaf(v1, v3, v5)"),
        (
            "mix(x, y, z)",
            "v1 * (__uint_as_float(0x3f800000u) - v5) + v3 * v5",
        ),
        ("select(x, y, true)", "true ? v3 : v1"),
    ] {
        assert_eq!(word("f32", expression), expected, "{expression}");
    }
}

#[test]
fn integer_and_bool_words() {
    for (ty, expression, expected) in [
        (
            "i32",
            "abs(x)",
            "v1 < (int)0u ? (int)(0u - (unsigned int)v1) : v1",
        ),
        ("u32", "abs(x)", "v1"),
        ("i32", "min(x, y)", "v1 < v3 ? v1 : v3"),
        ("u32", "min(x, y)", "v1 < v3 ? v1 : v3"),
        ("i32", "max(x, y)", "v1 > v3 ? v1 : v3"),
        ("u32", "max(x, y)", "v1 > v3 ? v1 : v3"),
        (
            "i32",
            "clamp(x, y, z)",
            "v1 < v3 ? (v3 < v5 ? v3 : v5) : (v1 < v5 ? v1 : v5)",
        ),
        (
            "u32",
            "clamp(x, y, z)",
            "v1 < v3 ? (v3 < v5 ? v3 : v5) : (v1 < v5 ? v1 : v5)",
        ),
        (
            "i32",
            "sign(x)",
            "v1 > (int)0u ? (int)1u : v1 < (int)0u ? (int)4294967295u : (int)0u",
        ),
        ("i32", "select(x, y, true)", "true ? v3 : v1"),
        ("u32", "select(x, y, true)", "true ? v3 : v1"),
        ("bool", "select(x, y, z)", "v5 ? v3 : v1"),
        ("bool", "all(x)", "v1"),
        ("bool", "any(x)", "v1"),
    ] {
        assert_eq!(word(ty, expression), expected, "{ty} {expression}");
    }
}

#[test]
fn vector_words_work_on_each_component() {
    for (ty, expression, expected) in [
        ("vec2f", "sqrt(x)", "{sqrtf(v1.m0), sqrtf(v1.m1)}"),
        (
            "vec3i",
            "min(x, y)",
            "{v1.m0 < v3.m0 ? v1.m0 : v3.m0, v1.m1 < v3.m1 ? v1.m1 : v3.m1, \
            v1.m2 < v3.m2 ? v1.m2 : v3.m2}",
        ),
        ("vec4u", "abs(x)", "{v1.m0, v1.m1, v1.m2, v1.m3}"),
        (
            "vec2f",
            "mix(x, y, 0.5)",
            "{v1.m0 * (__uint_as_float(0x3f800000u) - __uint_as_float(0x3f000000u)) + \
            v3.m0 * __uint_as_float(0x3f000000u), \
            v1.m1 * (__uint_as_float(0x3f800000u) - __uint_as_float(0x3f000000u)) + \
            v3.m1 * __uint_as_float(0x3f000000u)}",
        ),
        (
            "vec2u",
            "select(x, y, true)",
            "{true ? v3.m0 : v1.m0, true ? v3.m1 : v1.m1}",
        ),
        (
            "vec3f",
            "dot(x, y)",
            "v1.m0 * v3.m0 + v1.m1 * v3.m1 + v1.m2 * v3.m2",
        ),
        ("vec2u", "dot(x, y)", "v1.m0 * v3.m0 + v1.m1 * v3.m1"),
        (
            "vec2i",
            "dot(x, y)",
            "(int)((unsigned int)v1.m0 * (unsigned int)v3.m0 + \
            (unsigned int)v1.m1 * (unsigned int)v3.m1)",
        ),
        ("vec3<bool>", "all(x)", "v1.m0 && v1.m1 && v1.m2"),
        ("vec4<bool>", "any(x)", "v1.m0 || v1.m1 || v1.m2 || v1.m3"),
        (
            "vec2<bool>",
            "select(x, y, z)",
            "{v5.m0 ? v3.m0 : v1.m0, v5.m1 ? v3.m1 : v1.m1}",
        ),
    ] {
        assert_eq!(word(ty, expression), expected, "{ty} {expression}");
    }
}

#[test]
fn bit_reinterpretations() {
    for (ty, expression, expected) in [
        ("f32", "bitcast<u32>(x)", "__float_as_uint(v1)"),
        ("f32", "bitcast<i32>(x)", "(int)__float_as_uint(v1)"),
        ("f32", "bitcast<f32>(x)", "v1"),
        ("u32", "bitcast<f32>(x)", "__uint_as_float(v1)"),
        ("u32", "bitcast<i32>(x)", "(int)v1"),
        ("u32", "bitcast<u32>(x)", "v1"),
        (
            "i32",
            "bitcast<f32>(x)",
            "__uint_as_float((unsigned int)v1)",
        ),
        ("i32", "bitcast<u32>(x)", "(unsigned int)v1"),
        ("i32", "bitcast<i32>(x)", "v1"),
        (
            "vec2f",
            "bitcast<vec2u>(x)",
            "{__float_as_uint(v1.m0), __float_as_uint(v1.m1)}",
        ),
    ] {
        assert_eq!(word(ty, expression), expected, "{ty} {expression}");
    }
}

#[test]
fn conversions_and_splats() {
    for (ty, expression, expected) in [
        ("i32", "f32(x)", "(float)v1"),
        ("u32", "f32(x)", "(float)v1"),
        ("f32", "f32(x)", "v1"),
        ("u32", "i32(x)", "(int)v1"),
        ("i32", "u32(x)", "(unsigned int)v1"),
        ("i32", "i32(x)", "v1"),
        (
            "bool",
            "f32(x)",
            "v1 ? __uint_as_float(0x3f800000u) : __uint_as_float(0x00000000u)",
        ),
        ("bool", "i32(x)", "v1 ? (int)1u : (int)0u"),
        ("bool", "u32(x)", "v1 ? 1u : 0u"),
        ("bool", "bool(x)", "v1"),
        ("f32", "bool(x)", "v1 != __uint_as_float(0x00000000u)"),
        ("i32", "bool(x)", "v1 != (int)0u"),
        ("u32", "bool(x)", "v1 != 0u"),
        ("vec2i", "vec2f(x)", "{(float)v1.m0, (float)v1.m1}"),
        (
            "vec2f",
            "vec2i(x)",
            "{v1.m0 >= __uint_as_float(0x4effffffu) ? (int)2147483520u : v1.m0 > __uint_as_float(0xcf000000u) ? (int)v1.m0 : v1.m0 == v1.m0 ? (int)2147483648u : (int)0u, v1.m1 >= __uint_as_float(0x4effffffu) ? (int)2147483520u : v1.m1 > __uint_as_float(0xcf000000u) ? (int)v1.m1 : v1.m1 == v1.m1 ? (int)2147483648u : (int)0u}",
        ),
        ("vec3f", "vec3f(x)", "{v1.m0, v1.m1, v1.m2}"),
        (
            "vec4u",
            "vec4<bool>(x)",
            "{v1.m0 != 0u, v1.m1 != 0u, v1.m2 != 0u, v1.m3 != 0u}",
        ),
        ("u32", "vec3u(x)", "{v1, v1, v1}"),
        ("u32", "vec2(x)", "{v1, v1}"),
        ("u32", "vec2i(vec2(x))", "{(int)t1.m0, (int)t1.m1}"),
    ] {
        let lines = body(&format!("var a: {ty}; let x = a; let r = {expression};"));
        let line = &lines[lines.len() - 2];
        let (_, right) = line.split_once(" = ").unwrap();
        assert_eq!(right.trim_end_matches(';'), expected, "{ty} {expression}");
    }
    // 同じ行列の型は、値をそのまま使う。
    assert_eq!(
        body("var a: mat2x2f; let x = a; let r = mat2x2f(x);")
            .last()
            .unwrap(),
        "const T1 v2 = v1;"
    );
}

#[test]
fn constructors_from_a_list_of_arguments() {
    let head = "struct S { a: u32, b: vec2u }\nalias V = vec3u;\n";
    for (expression, expected) in [
        ("vec2u(k, k)", "{v1, v1}"),
        ("vec3u(k, w)", "{v1, v3.m0, v3.m1}"),
        ("vec4(w, k, k)", "{v3.m0, v3.m1, v1, v1}"),
        ("V(k, 1u, k)", "{v1, 1u, v1}"),
        ("array(k, k)", "{{v1, v1}}"),
        ("array<vec2u, 2>(w, w)", "{{v3, v3}}"),
        ("S(k, w)", "{v1, v3}"),
    ] {
        let source = format!(
            "{head}{}",
            module(&format!(
                "var a: u32; let k = a; var b: vec2u; let w = b; let r = {expression};"
            ))
        );
        let lines = lines_of(&translated(&source, "e"));
        let line = &lines[lines.len() - 2];
        let (_, right) = line.split_once(" = ").unwrap();
        assert_eq!(right.trim_end_matches(';'), expected, "{expression}");
    }
    for (expression, expected) in [
        (
            "mat2x2f(k, k, k, 1.0)",
            "{{v1, v1}, {v1, __uint_as_float(0x3f800000u)}}",
        ),
        ("mat2x2(w, w)", "{{v3.m0, v3.m1}, {v3.m0, v3.m1}}"),
        (
            "mat3x2f(w, w, w)",
            "{{v3.m0, v3.m1}, {v3.m0, v3.m1}, {v3.m0, v3.m1}}",
        ),
    ] {
        let lines = body(&format!(
            "var a: f32; let k = a; var b: vec2f; let w = b; let r = {expression};"
        ));
        let line = &lines[lines.len() - 2];
        let (_, right) = line.split_once(" = ").unwrap();
        assert_eq!(right.trim_end_matches(';'), expected, "{expression}");
    }
}

#[test]
fn unevaluated_constant_reinterpretations_are_written_as_calls() {
    assert_eq!(
        body("f = bitcast<f32>(0x3f800000u);"),
        [
            "const float t0 = __uint_as_float(1065353216u);",
            "*(float*)(b0 + 0ull) = t0;",
        ]
    );
    assert_eq!(
        body("f = f32(bitcast<i32>(1u));"),
        [
            "const int t0 = (int)1u;",
            "const float t1 = (float)t0;",
            "*(float*)(b0 + 0ull) = t1;",
        ]
    );
    let source = format!("override o: u32 = 7;\n{}", module("f = (bitcast<f32>(o));"));
    assert_eq!(
        lines_of(&translated(&source, "e"))[0],
        "const float t0 = __uint_as_float(7u);"
    );
    rejected_body("f = -bitcast<f32>(1u);", EXPRESSION);
    rejected_body("f = 1.0 + bitcast<f32>(1u) + f;", EXPRESSION);
    assert_eq!(
        body("f = bitcast<f32>(1u) + f;"),
        [
            "const float t0 = __uint_as_float(1u);",
            "const float t1 = *(const float*)(b0 + 0ull);",
            "const float t2 = t0 + t1;",
            "*(float*)(b0 + 0ull) = t2;",
        ]
    );
}

/// 実行時に断る語も、定数の引数なら評価した値になる。
#[test]
fn a_refused_word_of_constants_becomes_its_value() {
    assert_eq!(
        body("f = asin(0.0);"),
        ["*(float*)(b0 + 0ull) = __uint_as_float(0x00000000u);"]
    );
}

#[test]
fn deep_unevaluated_constants_do_not_overflow() {
    let depth = MAX_NESTING_DEPTH - 8;
    let pairs = depth / 2;
    let nested = format!(
        "f = {}1u{};",
        "bitcast<f32>(bitcast<u32>(".repeat(pairs),
        "))".repeat(pairs)
    );
    // 一番内側は `u32` を受ける `bitcast<u32>`。行は呼び出しごとに 1 行と、書き込み。
    assert_eq!(body(&nested).len(), 2 * pairs + 1);
    let wrapped = format!(
        "f = {}bitcast<f32>(1u){};",
        "(".repeat(depth),
        ")".repeat(depth)
    );
    assert_eq!(body(&wrapped).len(), 2);
}

#[test]
fn i32_abs_and_dot_go_through_unsigned() {
    let abs = |x: i32| {
        if x < 0 {
            0u32.wrapping_sub(x as u32) as i32
        } else {
            x
        }
    };
    assert_eq!(abs(i32::MIN), i32::MIN);
    assert_eq!(abs(-3), 3);
    assert!(word("i32", "abs(x)").contains("(int)(0u - (unsigned int)v1)"));
    assert!(word("vec2i", "dot(x, y)").starts_with("(int)((unsigned int)"));
}

#[test]
fn edge_values_of_the_written_expressions() {
    let clamp = |x: i32, low: i32, high: i32| {
        if x < low {
            if low < high { low } else { high }
        } else if x < high {
            x
        } else {
            high
        }
    };
    for (x, low, high) in [(0, 5, 3), (4, 5, 3), (9, 5, 3), (1, 0, 2), (-1, 0, 2)] {
        assert_eq!(
            clamp(x, low, high),
            x.max(low).min(high),
            "{x} {low} {high}"
        );
    }
    let sign = |x: f32| {
        if x > 0.0 {
            1.0f32
        } else if x < 0.0 {
            -1.0
        } else {
            0.0
        }
    };
    for (x, expected) in [(0.0, 0.0), (-0.0, 0.0), (f32::NAN, 0.0), (-2.0, -1.0)] {
        assert_eq!(sign(x).to_bits(), f32::to_bits(expected), "{x}");
    }
}

#[test]
fn a_user_function_hides_the_word() {
    let source = "fn min(a: f32) -> f32 { return a; }\n\
        @compute @workgroup_size(1) fn e() { let x = min(1.0); }";
    let out = translated(source, "e").source;
    assert!(out.contains(" = f0(t0);"), "{out}");
    assert!(!out.contains("fminf"), "{out}");
}

#[test]
fn entry_names_of_written_functions_are_replaced() {
    for name in [
        "fabsf", "fminf", "fmaxf", "floorf", "ceilf", "truncf", "rintf", "sqrtf", "rsqrtf", "expf",
        "exp2f", "logf", "log2f", "powf", "sinf", "cosf", "tanf", "tanhf", "fmaf",
    ] {
        let source = format!("@compute @workgroup_size(1) fn {name}() {{}}");
        assert_eq!(
            translated(&source, name).entry_point,
            "wgsl_entry",
            "{name}"
        );
    }
}

#[test]
fn arguments_are_read_once_from_left_to_right() {
    assert_eq!(
        body("f = max(f, sqrt(f));"),
        [
            "const float t0 = *(const float*)(b0 + 0ull);",
            "const float t1 = *(const float*)(b0 + 0ull);",
            "const float t2 = sqrtf(t1);",
            "const float t3 = fmaxf(t0, t2);",
            "*(float*)(b0 + 0ull) = t3;",
        ]
    );
}

#[test]
fn words_outside_the_list_are_rejected() {
    for statements in [
        "_ = asin(f);",
        "_ = sinh(f);",
        "_ = atan2(f, f);",
        "_ = radians(f);",
        "_ = ldexp(f, i);",
        "_ = smoothstep(f, f, f);",
        "_ = quantizeToF16(f);",
        "var v: vec3f; _ = length(v);",
        "var v: vec3f; _ = cross(v, v);",
        "var v: vec3f; _ = normalize(v);",
        "var m: mat2x2f; _ = transpose(m);",
        "var m: mat2x2f; _ = determinant(m);",
        "_ = countOneBits(u);",
        "_ = extractBits(u, 0u, 1u);",
        "var v: vec4f; _ = pack4x8unorm(v);",
        "_ = unpack2x16float(u);",
        "_ = dot4U8Packed(u, u);",
        "_ = modf(f).fract;",
        "_ = frexp(f).exp;",
    ] {
        rejected_body(statements, EXPRESSION);
    }
}

#[test]
fn deep_words_and_conversions_stay_within_limits() {
    let depth = MAX_NESTING_DEPTH - 8;
    for open in ["abs(", "f32("] {
        let source = module(&format!(
            "f = {}f{};",
            open.repeat(depth),
            ")".repeat(depth)
        ));
        let v = validated(&source, "e", &[]);
        let full = full_source(&v);
        assert_eq!(full_source(&v), full);
        assert_eq!(
            translate_with_limits(&v, true, 16, full.len()).err(),
            Some(STEPS)
        );
        assert_eq!(
            translate_with_limits(&v, true, 1 << 20, full.len() - 1).err(),
            Some(LARGE)
        );
    }
}

pub(super) const MATRIX_PRODUCT: &str = "
@group(0) @binding(0) var<storage, read> a: array<f32>;
@group(0) @binding(1) var<storage, read> b: array<f32>;
@group(0) @binding(2) var<storage, read_write> c: array<f32>;
@group(0) @binding(3) var<storage, read> size: vec3<u32>;
@compute @workgroup_size(4, 4, 1)
fn matrix_product(@builtin(global_invocation_id) id: vec3<u32>) {
    let row = id.y;
    let column = id.x;
    if (row >= size.x || column >= size.z) { return; }
    var sum = 0.0;
    for (var k = 0u; k < size.y; k++) {
        sum = fma(a[row * size.y + k], b[k * size.z + column], sum);
    }
    c[row * size.z + column] = sum;
}
";

pub(super) const ELEMENTWISE: &str = "
@group(0) @binding(0) var<storage, read> x: array<f32>;
@group(0) @binding(1) var<storage, read> y: array<f32>;
@group(0) @binding(2) var<storage, read_write> z: array<f32>;
@group(0) @binding(3) var<storage, read> count: u32;
@compute @workgroup_size(8)
fn elementwise(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if (i >= count) { return; }
    let p = x[i];
    let q = y[i];
    z[i] = select(fma(p, q, 1.0), tanh(p) + sqrt(abs(q)), p < q);
}
";

/// 1 スレッドが 1 行を持つ。
pub(super) const TOP_K: &str = "
const MAX_K = 8u;
@group(0) @binding(0) var<storage, read> values: array<f32>;
@group(0) @binding(1) var<storage, read_write> top_values: array<f32>;
@group(0) @binding(2) var<storage, read_write> top_indices: array<u32>;
@group(0) @binding(3) var<storage, read> size: vec3<u32>;
@compute @workgroup_size(1)
fn top_k(@builtin(global_invocation_id) id: vec3<u32>) {
    let row = id.x;
    if (row >= size.x) { return; }
    let k = min(size.z, MAX_K);
    var best: array<f32, MAX_K>;
    var place: array<u32, MAX_K>;
    var count = 0u;
    for (var column = 0u; column < size.y; column++) {
        let value = values[row * size.y + column];
        var slot = count;
        while (slot > 0u && best[slot - 1u] < value) {
            if (slot < k) {
                best[slot] = best[slot - 1u];
                place[slot] = place[slot - 1u];
            }
            slot--;
        }
        if (slot < k) {
            best[slot] = value;
            place[slot] = column;
            count = min(count + 1u, k);
        }
    }
    for (var rank = 0u; rank < count; rank++) {
        top_values[row * size.z + rank] = best[rank];
        top_indices[row * size.z + rank] = place[rank];
    }
}
";

#[test]
fn three_computations_are_translated_with_every_access_guarded() {
    for (source, entry, accesses, loops) in [
        (MATRIX_PRODUCT, "matrix_product", 3, 1),
        (ELEMENTWISE, "elementwise", 3, 0),
        (TOP_K, "top_k", 12, 3),
    ] {
        for bounds_checks in [true, false] {
            let out = translated_with(source, entry, bounds_checks);
            assert_eq!(out.entry_point, entry);
            assert_eq!(
                guarded_accesses(&out, bounds_checks),
                accesses,
                "{entry} {bounds_checks}"
            );
            assert_eq!(bounded_loops(&out), loops, "{entry} {bounds_checks}");
        }
    }
}

/// 入れ子の実行時の添字は、手前の道の全体を各枝に持つ 3 項の鎖になる。
#[test]
fn nested_run_time_indices_select_members_through_the_whole_path() {
    let lines =
        body("var i: u32; var j: u32; var m: mat2x2f; m[i][j] = 1.0; let x = m[i][j]; f = x;");
    for line in [
        "(t3 == 0ull ? (t1 == 0ull ? v2.m0 : v2.m1).m0 : (t1 == 0ull ? v2.m0 : v2.m1).m1) \
        = __uint_as_float(0x3f800000u);",
        "t8 = (t7 == 0ull ? (t5 == 0ull ? v2.m0 : v2.m1).m0 : (t5 == 0ull ? v2.m0 : v2.m1).m1);",
    ] {
        assert!(lines.iter().any(|l| l == line), "{line}\n{lines:#?}");
    }
}

/// `let p = &a[k];` の添字は `let` の所で 1 回だけ求め、後で `k` を書き換えても同じ所を指す。
#[test]
fn the_index_of_a_pointer_is_evaluated_once_at_the_let() {
    let source = "fn g() -> u32 { return 1u; }\n\
        @compute @workgroup_size(1) fn e() { var a: array<u32, 4>; var k = 1u; let p = &a[k]; \
        let q = &a[g()]; k = 9u; *p = 1u; *p += 2u; *q = *p; *q += 1u; }";
    for bounds_checks in [true, false] {
        let lines = lines_of(&translated_with(source, "e", bounds_checks));
        let at = |line: &str| {
            let found: Vec<usize> = (0..lines.len()).filter(|i| lines[*i] == line).collect();
            assert_eq!(found.len(), 1, "{line}\n{lines:#?}");
            found[0]
        };
        let index = at("const unsigned int t0 = v1;");
        assert!(index < at("v1 = 9u;"), "{lines:#?}");
        let calls: Vec<usize> = (0..lines.len())
            .filter(|i| lines[*i].contains("f0()"))
            .collect();
        assert!(
            matches!(calls[..], [call] if call < at("v1 = 9u;")),
            "{lines:#?}"
        );
        // 書き換えた後は `k` を読み直さない。
        let after = &lines[at("v1 = 9u;") + 1..];
        assert!(!after.iter().any(|l| l.contains("v1")), "{lines:#?}");
    }
}

/// ポインタを通す読み書きの出力は、直に書いた形と同じ（添字の照らしも同じ）。
#[test]
fn a_pointer_writes_the_same_cuda_c_as_the_direct_form() {
    let slots: Vec<u32> = (0..100).collect();
    let checked_source = |source: String| {
        validate_compute_for_slots(&source, "e", &slots, &[], &Caps, BackendKind::Cuda).unwrap()
    };
    let checked = |body: &str| checked_source(pointer_module(body));
    let (pointer, direct) = FUNCTION_POINTER_PAIR;
    let in_function = (
        checked_source(module_with_function(pointer)),
        checked_source(module_with_function(direct)),
    );
    let in_entry = POINTER_PAIRS.iter().map(|(p, d)| (checked(p), checked(d)));
    for (pointer, direct) in in_entry.chain([in_function]) {
        for bounds_checks in [true, false] {
            assert_eq!(
                translate(&pointer, bounds_checks).unwrap().source,
                translate(&direct, bounds_checks).unwrap().source
            );
        }
    }
}

/// `continuing` を持つ繰り返しの後では、ポインタの `let` をまた受ける。
#[test]
fn a_pointer_is_accepted_again_after_a_continuing_loop() {
    let lines = body("loop { continuing { break if true; } } let p = &u; *p = 1u;");
    let written = "*(unsigned int*)(b2 + 0ull) = 1u;";
    assert!(lines.iter().any(|l| l == written), "{lines:#?}");
}

fn bounded(source: &str, entry: &str, bounds_checks: bool) -> __BackendThreadBoundedCudaC {
    let v = validated(source, entry, &[]);
    __backend_translate_cuda_c_with_thread_bounds(&v, bounds_checks).unwrap()
}

/// 総数の仮引数も戻る文も足さない組み立て。返すのはソースと入口の名前。
fn without_totals(
    v: &ValidatedCompute,
    bounds_checks: bool,
) -> Result<(String, String), &'static str> {
    translate_limited(Dialect::CudaC, &[], v, bounds_checks, 1 << 20, 1 << 20)
}

/// 入口の最初の行。
const RETURN_OUTSIDE: &str = "  if ((unsigned long long)blockIdx.x * blockDim.x + threadIdx.x >= g0 \
    || (unsigned long long)blockIdx.y * blockDim.y + threadIdx.y >= g1 \
    || (unsigned long long)blockIdx.z * blockDim.z + threadIdx.z >= g2) return;\n";
const TOTALS: &str = "unsigned long long g0, unsigned long long g1, unsigned long long g2";

/// 入口の全文。空の入口と、バッファ 2 つと `var<private>` のある入口。
#[test]
fn threads_outside_the_totals_return_first() {
    let empty = bounded(
        "@compute @workgroup_size(1) fn add_one() {}",
        "add_one",
        true,
    );
    assert_eq!(
        empty,
        __BackendThreadBoundedCudaC {
            source: format!(
                "extern \"C\" __global__ void add_one({TOTALS}) {{\n{RETURN_OUTSIDE}}}\n"
            ),
            entry_point: "add_one".to_string(),
            skips_threads_outside: true,
        }
    );
    let source = "@group(0) @binding(3) var<storage, read_write> c: u32;\n\
        @group(0) @binding(0) var<storage, read> a: u32;\n\
        var<private> p: u32 = 7u;\n\
        fn add() { p += a; }\n\
        @compute @workgroup_size(1) fn main() { add(); c = p; }";
    let out = bounded(source, "main", true);
    assert_eq!(out.entry_point, "wgsl_entry");
    assert!(out.skips_threads_outside);
    assert_eq!(
        out.source,
        format!(
            "static __device__ void f3(unsigned char* b0, unsigned long long n0, \
            unsigned int& p2) {{\n\
            \x20 const unsigned int t0 = p2;\n\
            \x20 const unsigned int t1 = *(const unsigned int*)(b0 + 0ull);\n\
            \x20 const unsigned int t2 = t0 + t1;\n\
            \x20 p2 = t2;\n\
            }}\n\
            extern \"C\" __global__ void wgsl_entry(unsigned char* b0, unsigned char* b3, \
            unsigned long long n0, unsigned long long n3, {TOTALS}) {{\n\
            {RETURN_OUTSIDE}\
            \x20 unsigned int p2 = 7u;\n\
            \x20 f3(b0, n0, p2);\n\
            \x20 const unsigned int t3 = p2;\n\
            \x20 *(unsigned int*)(b3 + 0ull) = t3;\n\
            }}\n"
        )
    );
}

/// 総数と同じ綴りの入口は、`b0`・`t1` と同じく仮引数に隠れる形で残る。
#[test]
fn an_entry_named_like_a_total_is_kept() {
    let out = bounded("@compute @workgroup_size(1) fn g0() {}", "g0", true);
    assert_eq!(out.entry_point, "g0");
    assert_eq!(
        out.source,
        format!("extern \"C\" __global__ void g0({TOTALS}) {{\n{RETURN_OUTSIDE}}}\n")
    );
}

/// 総数の仮引数と戻る文を除くと、どちらも足さない組み立ての出力と 1 バイトも違わない。
#[test]
fn only_the_totals_and_the_return_are_added() {
    let sources = [
        "@compute @workgroup_size(1) fn e() {}".to_string(),
        module("u = u32(f) + 1u; if u > 3u { return; } i = -i;"),
        with_buffers(
            "struct S { v: vec3f, r: array<u32> }\nvar<private> q: vec4f;",
            &["S", "array<f32>"],
            "let n = u32(b1x[0]); b0x.r[n] = 1u; q.x = b1x[n]; b0x.v = q.xyz;",
        ),
    ];
    for source in sources {
        for bounds_checks in [true, false] {
            let v = validated(&source, "e", &[]);
            let plain = without_totals(&v, bounds_checks).unwrap();
            let out = bounded(&source, "e", bounds_checks);
            assert_eq!(out.source.matches(TOTALS).count(), 1, "{source}");
            assert_eq!(out.source.matches(RETURN_OUTSIDE).count(), 1, "{source}");
            let stripped = out
                .source
                .replace(&format!(", {TOTALS}"), "")
                .replace(TOTALS, "")
                .replace(RETURN_OUTSIDE, "");
            assert_eq!((stripped, out.entry_point), plain, "{source}");
        }
    }
}

/// `skips_threads_outside` が真の出力を作らない入口と、断る句が総数を足さない組み立てと同じこと。
#[test]
fn kernels_that_depend_on_other_threads_are_not_marked() {
    let shared = "enable subgroups;\n\
        var<workgroup> w: u32;\n\
        var<workgroup> wa: atomic<u32>;\n\
        @group(0) @binding(0) var<storage, read_write> sa: atomic<u32>;\n\
        @group(0) @binding(1) var<storage, read_write> u: u32;\n";
    let plain = "@compute @workgroup_size(1) fn e";
    let bodies = [
        "workgroupBarrier();",
        "storageBarrier();",
        "textureBarrier();",
        "subgroupBarrier();",
        "u = workgroupUniformLoad(&w);",
        "w = 1u;",
        "u = w;",
        "u = atomicLoad(&wa);",
        "u = atomicLoad(&sa);",
        "atomicStore(&sa, 1u);",
        "atomicAdd(&sa, 1u);",
        "atomicSub(&sa, 1u);",
        "atomicMax(&sa, 1u);",
        "atomicMin(&sa, 1u);",
        "atomicAnd(&sa, 1u);",
        "atomicOr(&sa, 1u);",
        "atomicXor(&sa, 1u);",
        "u = atomicExchange(&sa, 1u);",
        "u = atomicCompareExchangeWeak(&sa, 1u, 2u).old_value;",
        "u = u32(subgroupAll(true));",
        "u = u32(subgroupAny(true));",
        "u = subgroupAdd(1u);",
        "u = subgroupMul(1u);",
        "u = subgroupMin(1u);",
        "u = subgroupMax(1u);",
        "u = subgroupAnd(1u);",
        "u = subgroupOr(1u);",
        "u = subgroupXor(1u);",
        "u = subgroupInclusiveAdd(1u);",
        "u = subgroupInclusiveMul(1u);",
        "u = subgroupExclusiveAdd(1u);",
        "u = subgroupExclusiveMul(1u);",
        "u = subgroupBallot(true).x;",
        "u = subgroupBroadcast(1u, 0u);",
        "u = subgroupBroadcastFirst(1u);",
        "u = subgroupShuffle(1u, 0u);",
        "u = subgroupShuffleXor(1u, 0u);",
        "u = subgroupShuffleUp(1u, 0u);",
        "u = subgroupShuffleDown(1u, 0u);",
        "u = quadBroadcast(1u, 0u);",
        "u = quadSwapX(1u);",
        "u = quadSwapY(1u);",
        "u = quadSwapDiagonal(1u);",
    ];
    let inputs = [
        "subgroup_size",
        "subgroup_invocation_id",
        "num_subgroups",
        "subgroup_id",
    ]
    .map(|b| format!("{shared}{plain}(@builtin({b}) s: u32) {{ u = s; }}"));
    let sources = bodies
        .iter()
        .flat_map(|b| {
            [
                format!("{shared}{plain}() {{ {b} }}"),
                format!("{shared}fn h() {{ {b} }}\n{plain}() {{ h(); }}"),
            ]
        })
        .chain(inputs);
    for source in sources {
        let v = validated(&source, "e", &[]);
        for bounds_checks in [true, false] {
            let out = __backend_translate_cuda_c_with_thread_bounds(&v, bounds_checks);
            let plain = without_totals(&v, bounds_checks);
            assert_eq!(out.as_ref().err(), plain.as_ref().err(), "{source}");
            assert!(!out.is_ok_and(|c| c.skips_threads_outside), "{source}");
        }
    }
    let alone = format!("{shared}{plain}() {{ u = 1u; }}");
    assert!(bounded(&alone, "e", true).skips_threads_outside);
}
