//! MSL への変換の試験（TASK-1627）。期待は手で書いた字句、CUDA C の出力、出力のハッシュと照らす。

use super::cuda_c;
use super::cuda_c_tests::{Caps, ELEMENTWISE, MATRIX_PRODUCT, TOP_K};
use super::msl::{__BACKEND_MSL_TRANSLATOR_VERSION, MslSource, translate};
use super::{ValidatedCompute, validate_compute_for_slots};
use crate::capability::BackendKind;
use crate::hash::sha256_bytes;

/// 番号 0〜99 を配置に持つ検証を通した入口点。検証が拒む入力は試験を失敗させる。
fn validated(source: &str, entry: &str) -> ValidatedCompute {
    let slots: Vec<u32> = (0..100).collect();
    validate_compute_for_slots(source, entry, &slots, &[], &Caps, BackendKind::Metal).unwrap()
}

fn translated(source: &str, entry: &str) -> MslSource {
    translate(&validated(source, entry), true).unwrap()
}

/// `f32`・`i32`・`u32` と、実行時の長さの配列のバッファを持ち、組み込み値を全部受ける入口 `e`。
pub(super) fn module(body: &str) -> String {
    format!(
        "struct Pair {{ x: vec2f, y: i32 }}\n\
        struct Tail {{ head: vec4u, rest: array<vec3f> }}\n\
        @group(0) @binding(0) var<storage, read_write> f: f32;\n\
        @group(0) @binding(1) var<storage, read_write> i: i32;\n\
        @group(0) @binding(2) var<storage, read_write> u: u32;\n\
        @group(0) @binding(3) var<storage, read_write> pairs: array<Pair>;\n\
        @group(0) @binding(4) var<storage, read_write> tail: Tail;\n\
        var<private> kept: vec3f = vec3f(1.0, 2.0, 3.0);\n\
        fn mixed(a: f32, n: i32) -> vec3f {{ kept.x += a; pairs[n].y = n; return kept * a; }}\n\
        @compute @workgroup_size(2, 3, 4)\n\
        fn e(@builtin(global_invocation_id) id: vec3u, @builtin(workgroup_id) at: vec3u,\n\
        @builtin(num_workgroups) all_groups: vec3u, @builtin(local_invocation_id) inner: vec3u,\n\
        @builtin(local_invocation_index) flat: u32) {{ {body} }}"
    )
}

/// 2 つの言語で同じ組み立てを通す本体。
pub(super) const BODIES: &[&str] = &[
    "u = id.x + at.y * all_groups.z + inner[1] + flat;",
    "let all = id.zyx + inner; u = all[u];",
    "f = mixed(f, i).y; tail.rest[u] = kept; tail.head = vec4u(u, 1u, 2u, 3u);",
    "f = tail.rest[i].z; pairs[u].x[i] = f; pairs[2].y += i;",
    "i = i / 3 + i % i - (i << u) + (i >> 2u); u = u / u + u % 7u; i = -i;",
    "i = i32(f); u = u32(f); f = f32(i) + f32(u) + select(0.0, 1.0, f < 2.0);",
    "u = bitcast<u32>(f); i = bitcast<i32>(f); f = bitcast<f32>(u) + bitcast<f32>(i);",
    "f = min(f, 1.0) + max(f, 2.0) + clamp(f, 0.0, 1.0) + saturate(f) + sign(f) + step(1.0, f);",
    "f = abs(f) + floor(f) + ceil(f) + trunc(f) + round(f) + fract(f) + fma(f, f, f) + mix(f, 2.0, f);",
    "f = sqrt(f) + inverseSqrt(f) + exp(f) + exp2(f) + log(f) + log2(f) + pow(f, f);",
    "f = sin(f) + cos(f) + tan(f) + tanh(f);",
    "let m = mat2x3f(f, 1.0, 2.0, 3.0, 4.0, 5.0); let v = m * vec2f(f, 1.0); f = dot(v, kept) + m[u].x;",
    "var a: array<vec2i, 3>; a[u].y = i; var b = a; b[1][u] = 4; i = b[i].x + a[0].y;",
    "for (var n = 0u; n < u; n++) { if (n == 3u) { continue; } else if (n > 9u) { break; } f += 1.0; }",
    "var n = 0; loop { if (n > 4) { break; } continuing { n++; break if n < -1; } }",
    "switch (i) { case 1, 2: { f = 1.0; } case 3: { return; } default: { f = 2.0; } }",
    "while ((f < 3.0 && u != 0u) || i == 1) { f = f * 2.0; }",
];

/// 関数の中のポインタを通して読み書きする本体。
pub(super) const POINTER_BODIES: &[&str] = &[
    "let p = &f; *p = 1.0; *p += f; f = *p + -*p;",
    "let p: ptr<storage, i32, read_write> = (&i); (*p)++; (*p)--; *(p) = *p * 2;",
    "let p = &pairs[u]; (*p).y = 3; p.x[1] += p.x[0]; p.y++; i = p.y; f = (*p).x.y;",
    "let p = &tail.rest; p[u] = kept; f = p[i].z + (*p)[0].x; (p)[2].x = f;",
    "let h = &tail.head; h.x = u; u = (*h)[u]; h[u] += 1u; u = h.zy.x;",
    "let p = &kept; *p = vec3f(f); p.x += 1.0; f = p[u] + (*p).y;",
    "var a: array<vec2i, 3>; let e = &a[u]; let w = &a; e.y = 4; w[i][1] += 2; i = (*e).x;",
    "var v = vec4u(u); let p = &v; p[u] = 1u; u = p.x + (*p)[u];",
    "var m: mat2x3f; let c = &m[u]; *c = kept; c.y = f; f = c[i];",
    "for (let p = &u; *p < 4u; *p += 1u) { f += 1.0; }",
    "var n = 0; let p = &i; loop { if (n > *p) { break; } *p -= 1; continuing { n++; } }",
    "let p = &i; while (*p < 3) { *p += 1; if (u == 0u) { let q = &u; *q = 1u; } }",
];

/// ポインタを通す形と直に書いた形の、同じ意味の本体の組。
/// `var` は先に並べ、ポインタの `let` は最後に置く（後の局所の番号がずれない）。
pub(super) const POINTER_PAIRS: &[(&str, &str)] = &[
    ("let p = &tail.head; p[u] = 1u;", "tail.head[u] = 1u;"),
    (
        "var k = i; let p = &tail.head; u = p[k];",
        "var k = i; u = tail.head[k];",
    ),
    (
        "var k = u; let p = &pairs[k]; (*p).y = 1;",
        "var k = u; pairs[k].y = 1;",
    ),
    (
        "var k = u; let p = &pairs[k]; (*p).y += 2;",
        "var k = u; pairs[k].y += 2;",
    ),
    (
        "var k = u; let p = &pairs[k]; u = u32((*p).y);",
        "var k = u; u = u32(pairs[k].y);",
    ),
    (
        "var k = i; let p = &tail.rest[k]; *p = kept;",
        "var k = i; tail.rest[k] = kept;",
    ),
    (
        "var k = u; let p = &tail.rest[k]; f = (*p).x;",
        "var k = u; f = tail.rest[k].x;",
    ),
    ("let p = &tail.rest[7]; *p = kept;", "tail.rest[7] = kept;"),
    ("let p = &tail.rest; p[u] = kept;", "tail.rest[u] = kept;"),
    ("let p = &tail.rest; f = p[i].x;", "f = tail.rest[i].x;"),
    (
        "var a: array<u32, 4>; var k = u; let p = &a[k]; *p = 1u;",
        "var a: array<u32, 4>; var k = u; a[k] = 1u;",
    ),
    (
        "var a: array<u32, 4>; var k = i; let p = &a[k]; u = *p;",
        "var a: array<u32, 4>; var k = i; u = a[k];",
    ),
    ("let p = &kept; p[u] = 1.0;", "kept[u] = 1.0;"),
    ("let p = &kept; f = (*p)[i];", "f = kept[i];"),
    (
        "var m: mat2x3f; var k = u; let p = &m[k]; f = (*p).y;",
        "var m: mat2x3f; var k = u; f = m[k].y;",
    ),
    (
        "var m: mat2x3f; var k = u; let p = &m[k]; p.z = 1.0;",
        "var m: mat2x3f; var k = u; m[k].z = 1.0;",
    ),
];

/// 利用者の関数（入口でない関数）の中の、ポインタを通す形と直に書いた形の組。
/// `var<private>`・storage のバッファ・局所の `var` を指す。
pub(super) const FUNCTION_POINTER_PAIR: (&str, &str) = (
    "var a: array<u32, 4>; var k = n; let p = &kept; (*p).x += 1.0; let q = &tail.rest[k]; \
    *q = *p; let r = &pairs[n]; r.y += n; let s = &a[k]; *s = u; let t = &a[k]; u = *t;",
    "var a: array<u32, 4>; var k = n; kept.x += 1.0; \
    tail.rest[k] = kept; pairs[n].y += n; a[k] = u; u = a[k];",
);

/// [`module`] に、本体が `body` の利用者の関数を足して入口 `e` から呼ぶ。
pub(super) fn module_with_function(body: &str) -> String {
    format!(
        "{}\nfn pointed(n: i32) {{ {body} }}",
        module("pointed(i); pointed(0);")
    )
}

/// どちらの言語でも断る本体。
pub(super) const REFUSED: &[&str] = &[
    "f = atan(f);",
    "f = f % 2.0;",
    "let p = &f; let q = p;",
    "let p = &f; let q = &*p;",
    "let p = &pairs[0]; let q = &p.y;",
    "let p = &pairs[0]; let q = &(*p).y;",
    "let p = &tail.rest; let q = &(p)[u];",
    "let p = &f; _ = p;",
    "loop { let p = &f; continuing { break if true; } }",
    "loop { if (u == 0u) { let p = &f; } continuing { break if true; } }",
    "loop { continuing { let p = &f; break if true; } }",
    "loop { for (;;) { let p = &f; break; } continuing { break if true; } }",
    "{ f = 1.0; }",
];

/// MSL の出力の言語で違う綴りだけを CUDA C の綴りに直し、宣言の行と用意の行を除いた行。
fn respelled(source: &str) -> Vec<String> {
    let mut text = source.to_string();
    for (msl, cuda) in [
        ("device ", ""),
        ("thread ", ""),
        ("static ", "static __device__ "),
        ("unsigned long", "unsigned long long"),
        ("(long)", "(long long)"),
        ("as_type<float>", "__uint_as_float"),
        ("as_type<unsigned int>", "__float_as_uint"),
        ("metal::precise::min(", "fminf("),
        ("metal::precise::max(", "fmaxf("),
    ] {
        text = text.replace(msl, cuda);
    }
    for digit in 0..10 {
        text = text.replace(&format!("{digit}ul"), &format!("{digit}ull"));
    }
    for name in ["fabs", "floor", "ceil", "trunc", "rint", "fma"] {
        text = text.replace(&format!("metal::{name}("), &format!("{name}f("));
    }
    for name in [
        "sqrt", "rsqrt", "exp", "exp2", "log", "log2", "pow", "sin", "cos", "tan", "tanh",
    ] {
        text = text.replace(&format!("metal::precise::{name}("), &format!("{name}f("));
    }
    for axis in ["x", "y", "z"] {
        for (msl, cuda) in [
            (
                "global.A",
                "blockIdx.A * blockDim.A + threadIdx.A".to_string(),
            ),
            ("group.A", "blockIdx.A".to_string()),
            ("groups.A", "gridDim.A".to_string()),
            ("local.A", "threadIdx.A".to_string()),
        ] {
            text = text.replace(&msl.replace('A', axis), &cuda.replace('A', axis));
        }
    }
    text = text.replace(
        " = index;",
        " = threadIdx.x + blockDim.x * (threadIdx.y + blockDim.y * threadIdx.z);",
    );
    text.lines()
        .filter(|l| {
            !(l.starts_with("#include ")
                || l.starts_with("kernel void ")
                || l.starts_with("  unsigned char* b")
                || (l.starts_with("  const ") && l.contains(" = lengths[")))
        })
        .map(str::to_string)
        .collect()
}

/// 変換を照らす WGSL のソースと入口の名前の組。
fn sources() -> Vec<(String, &'static str)> {
    let mut sources = vec![
        (MATRIX_PRODUCT.to_string(), "matrix_product"),
        (ELEMENTWISE.to_string(), "elementwise"),
        (TOP_K.to_string(), "top_k"),
    ];
    sources.extend(BODIES.iter().map(|b| (module(b), "e")));
    sources
}

/// [`POINTER_BODIES`] のソースと入口の名前の組。
fn pointer_sources() -> Vec<(String, &'static str)> {
    POINTER_BODIES.iter().map(|b| (module(b), "e")).collect()
}

/// 宣言と用意の行のほかは、CUDA C の出力と同じ行が同じ順に並ぶ。添字の照らしと繰り返しの上限も含む。
#[test]
fn the_body_is_the_same_as_the_cuda_c_output() {
    for (source, entry) in sources().iter().chain(&pointer_sources()) {
        let v = validated(source, entry);
        for bounds_checks in [true, false] {
            let msl = translate(&v, bounds_checks).unwrap();
            let cuda = cuda_c::translate(&v, bounds_checks).unwrap();
            assert_eq!(msl.entry_point, cuda.entry_point);
            let expected: Vec<&str> = cuda
                .source
                .lines()
                .filter(|l| !l.starts_with("extern \"C\" "))
                .collect();
            assert_eq!(respelled(&msl.source), expected, "{source}");
            for word in [
                "long long",
                "ull",
                "__",
                "blockIdx",
                "threadIdx",
                "extern",
                "f(metal",
            ] {
                assert!(!msl.source.contains(word), "{word}: {}", msl.source);
            }
        }
    }
}

/// `sources` の出力（`bounds_checks` の真偽の両方）のハッシュ。
fn digest_of(sources: &[(String, &str)]) -> String {
    let mut bytes = Vec::new();
    let push = |bytes: &mut Vec<u8>, text: &str| {
        bytes.extend_from_slice(&(text.len() as u64).to_le_bytes());
        bytes.extend_from_slice(text.as_bytes());
    };
    for (source, entry) in sources {
        let v = validated(source, entry);
        for bounds_checks in [true, false] {
            let msl = translate(&v, bounds_checks).unwrap();
            push(&mut bytes, &msl.source);
            push(&mut bytes, &msl.entry_point);
            match msl.lengths {
                None => bytes.push(0),
                Some(n) => {
                    bytes.push(1);
                    bytes.extend_from_slice(&n.to_le_bytes());
                }
            }
        }
    }
    sha256_bytes(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// [`digest_of`] と、変換の版の組。ポインタのソースは別の組にする。
#[test]
fn the_output_and_the_translator_version_change_together() {
    let digest = digest_of(&sources());
    let pointers = digest_of(&pointer_sources());
    assert_eq!(
        (__BACKEND_MSL_TRANSLATOR_VERSION, digest.as_str()),
        (
            1,
            "d25264278f8cee6aa391461f1604e78e639a404bfbcb6867f21b47acb9bb55a0"
        ),
        "if the MSL output changed, raise __BACKEND_MSL_TRANSLATOR_VERSION and record the new pair; \
        if only the inputs changed, update the digest alone"
    );
    assert_eq!(
        (__BACKEND_MSL_TRANSLATOR_VERSION, pointers.as_str()),
        (
            1,
            "c0344d9be7dfe535bea1745039eb7e09216721abd83597908ffb0a45e5f062ea"
        ),
        "if the MSL output changed, raise __BACKEND_MSL_TRANSLATOR_VERSION and record the new pair; \
        if only the inputs changed, update the digest alone"
    );
}

/// ポインタを通す読み書きの出力は、直に書いた形と同じ（添字の照らしも同じ）。
#[test]
fn a_pointer_writes_the_same_lines_as_the_direct_form() {
    for (pointer, direct) in POINTER_PAIRS {
        let pointer = validated(&module(pointer), "e");
        let direct = validated(&module(direct), "e");
        for bounds_checks in [true, false] {
            assert_eq!(
                translate(&pointer, bounds_checks).unwrap().source,
                translate(&direct, bounds_checks).unwrap().source
            );
        }
    }
}

/// 利用者の関数の中のポインタも、直に書いた形と同じ出力になる。
#[test]
fn a_pointer_in_a_function_writes_the_same_lines_as_the_direct_form() {
    let (pointer, direct) = FUNCTION_POINTER_PAIR;
    let pointer = validated(&module_with_function(pointer), "e");
    let direct = validated(&module_with_function(direct), "e");
    for bounds_checks in [true, false] {
        assert_eq!(
            translate(&pointer, bounds_checks).unwrap().source,
            translate(&direct, bounds_checks).unwrap().source
        );
    }
}

/// `requires pointer_composite_access;` の有無で、出力は変わらない。
#[test]
fn the_pointer_access_directive_does_not_change_the_output() {
    for body in POINTER_BODIES {
        let without = module(body);
        let with = format!("requires pointer_composite_access;\n{without}");
        assert_eq!(
            translated(&with, "e").source,
            translated(&without, "e").source,
            "{body}"
        );
    }
}

#[test]
fn the_same_forms_are_refused_with_the_same_phrase() {
    for body in REFUSED {
        let v = validated(&module(body), "e");
        let phrase = translate(&v, true).err();
        assert!(phrase.is_some(), "{body}");
        assert_eq!(phrase, cuda_c::translate(&v, true).err(), "{body}");
    }
    for variable in [
        "var<workgroup> w: u32;",
        "@group(0) @binding(0) var<storage, read_write> w: atomic<u32>;",
    ] {
        let source = format!("{variable}\n@compute @workgroup_size(1) fn e() {{ let p = &w; }}");
        assert_eq!(
            translate(&validated(&source, "e"), true).err(),
            Some("module variable is not supported"),
            "{variable}"
        );
    }
}

#[test]
fn buffers_lengths_and_builtins_are_kernel_arguments() {
    let source = "@group(0) @binding(3) var<storage, read_write> c: array<u32>;\n\
        @group(0) @binding(0) var<storage, read> a: array<f32>;\n\
        @compute @workgroup_size(4) fn add_one(@builtin(local_invocation_index) n: u32,\n\
        @builtin(global_invocation_id) id: vec3u) { c[id.x] = n; _ = a[0]; }";
    let out = translated(source, "add_one");
    assert_eq!(
        (out.entry_point.as_str(), out.lengths),
        ("add_one", Some(30))
    );
    assert_eq!(
        out.source,
        "#include <metal_stdlib>\n\
        kernel void add_one(device float* a0 [[buffer(0)]], device unsigned int* a3 [[buffer(3)]], \
        constant unsigned long* lengths [[buffer(30)]], \
        metal::uint3 global [[thread_position_in_grid]], \
        unsigned int index [[thread_index_in_threadgroup]]) {\n\
        \x20 device unsigned char* b0 = (device unsigned char*)a0;\n\
        \x20 device unsigned char* b3 = (device unsigned char*)a3;\n\
        \x20 const unsigned long n0 = lengths[0];\n\
        \x20 const unsigned long n3 = lengths[1];\n\
        \x20 const unsigned int t0 = global.x;\n\
        \x20 const unsigned long t1 = (unsigned long)t0;\n\
        \x20 const unsigned long t2 = n3 < 0ul ? 0ul : (n3 - 0ul) / 4ul;\n\
        \x20 const unsigned int t3 = index;\n\
        \x20 if (t1 < t2) {\n\
        \x20 *(device unsigned int*)(b3 + 0ul + t1 * 4ul) = t3;\n\
        \x20 }\n\
        \x20 const unsigned long t4 = n0 < 0ul ? 0ul : (n0 - 0ul) / 4ul;\n\
        \x20 float t5 = as_type<float>(0x00000000u);\n\
        \x20 if (0ul < t4) {\n\
        \x20 t5 = *(const device float*)(b0 + 0ul + 0ul * 4ul);\n\
        \x20 }\n\
        }\n"
    );
}

/// `var<private>` は `thread`、バッファは `device` の指定を付けて利用者の関数へ渡す。
#[test]
fn functions_receive_address_spaces() {
    let out = translated(&module("f = mixed(f, i).y;"), "e").source;
    let position = |line: &str| {
        out.lines()
            .position(|l| l == line)
            .unwrap_or_else(|| panic!("{line}\n{out}"))
    };
    let declared = position(
        "static T2 f8(device unsigned char* b3, unsigned long n3, thread T2& p7, \
        const float v0, const int v1) {",
    );
    let called = position("  const T2 t11 = f8(b3, n3, p7, t8, t10);");
    assert!(declared < called);
}

/// 組み込み値は、宣言した物だけを決まった順の仮引数で受け、その成分を読む。
#[test]
fn each_builtin_value_has_its_own_attribute() {
    let body = "u = id.x; u = at.y; u = all_groups.z; u = inner.x; u = flat;";
    let out = translated(&module(body), "e").source;
    for line in [
        "metal::uint3 group [[threadgroup_position_in_grid]], \
        metal::uint3 local [[thread_position_in_threadgroup]], \
        metal::uint3 groups [[threadgroups_per_grid]], \
        metal::uint3 global [[thread_position_in_grid]], \
        unsigned int index [[thread_index_in_threadgroup]]) {",
        "t0 = global.x;",
        "t1 = group.y;",
        "t2 = groups.z;",
        "t3 = local.x;",
        "t4 = index;",
    ] {
        assert_eq!(out.matches(line).count(), 1, "{line}\n{out}");
    }
}

#[test]
fn words_with_a_fast_variant_use_the_precise_one() {
    let out = translated(&module("f = tanh(f) + min(f, f) + floor(f);"), "e").source;
    for call in [
        "metal::precise::tanh(t0)",
        "metal::precise::min(t2, t3)",
        "metal::floor(t6)",
    ] {
        assert_eq!(out.matches(call).count(), 1, "{call}\n{out}");
    }
}

#[test]
fn a_buffer_argument_points_to_its_scalar_type() {
    for (declared, read, expected) in [
        ("array<vec3f>", "b[0].x", "float"),
        ("mat2x2f", "b[0].x", "float"),
        ("array<array<i32, 2>, 3>", "b[0][1]", "int"),
        ("Same", "b.n[0].m", "unsigned int"),
        ("Tail", "b.r[0].y", "float"),
        ("Mixed", "b.y", "unsigned int"),
        ("array<Mixed>", "b[0].y", "unsigned int"),
        ("array<Outer, 2>", "b[0].k", "unsigned int"),
    ] {
        let source = format!(
            "struct Leaf {{ m: vec2u }}\n\
            struct Same {{ k: u32, n: array<Leaf, 2> }}\n\
            struct Tail {{ k: vec4f, r: array<vec2f> }}\n\
            struct Mixed {{ x: vec2f, y: i32 }}\n\
            struct Outer {{ k: f32, o: Mixed }}\n\
            @group(0) @binding(0) var<storage, read> b: {declared};\n\
            @compute @workgroup_size(1) fn e() {{ let v = {read}; }}"
        );
        let out = translated(&source, "e").source;
        assert!(
            out.contains(&format!(
                "kernel void e(device {expected}* a0 [[buffer(0)]], "
            )),
            "{declared}: {out}"
        );
    }
}

/// 番号 `numbers` の `u32` のバッファを全部読む入口 `e`。
fn with_buffers(numbers: &[u32]) -> String {
    let declared: String = numbers
        .iter()
        .map(|n| format!("@group(0) @binding({n}) var<storage, read> x{n}: u32;\n"))
        .collect();
    let read: String = numbers.iter().map(|n| format!("_ = x{n}; ")).collect();
    format!("{declared}@compute @workgroup_size(1) fn e() {{ {read} }}")
}

/// 長さの列は、WGSL が使わない最も大きい番号に置く。置けなければ断る。
#[test]
fn the_lengths_take_the_highest_unused_index() {
    let all: Vec<u32> = (0..=30).collect();
    for (numbers, expected) in [
        (vec![], None),
        (vec![0], Some(30)),
        (vec![30], Some(29)),
        (vec![28, 30, 29, 0], Some(27)),
        (all[1..].to_vec(), Some(0)),
    ] {
        let out = translated(&with_buffers(&numbers), "e");
        assert_eq!(out.lengths, expected, "{numbers:?}");
        let argument = expected.map_or(String::new(), |k| {
            format!("constant unsigned long* lengths [[buffer({k})]]")
        });
        assert_eq!(
            out.source.matches("lengths [[").count(),
            out.lengths.iter().count()
        );
        assert!(out.source.contains(&argument), "{}", out.source);
    }
    for numbers in [all, vec![31], vec![0, 99]] {
        assert_eq!(
            translate(&validated(&with_buffers(&numbers), "e"), true).err(),
            Some("buffer binding numbers are not supported"),
            "{numbers:?}"
        );
    }
}

#[test]
fn entry_names_are_kept_or_replaced() {
    for (name, kept) in [
        ("add_one", true),
        ("b0", true),
        ("lengths", true),
        ("kernelize", true),
        ("main", false),
        ("kernel", false),
        ("half", false),
        ("half3x3", false),
        ("packed_float3", false),
        ("uint3", false),
        ("metal", false),
        ("thread", false),
        ("f12", false),
        ("T0", false),
        ("FLT_MAX", false),
        ("a__b", false),
        ("_e", false),
        ("équipe", false),
    ] {
        let source = format!("@compute @workgroup_size(1) fn {name}() {{}}");
        let out = translated(&source, name);
        let expected = if kept { name } else { "wgsl_entry" };
        assert_eq!(out.entry_point, expected);
        assert_eq!(
            out.source,
            format!("#include <metal_stdlib>\nkernel void {expected}() {{\n}}\n")
        );
    }
}

#[test]
fn nested_run_time_indices_select_members_through_the_whole_path() {
    let body = "var i: u32; var j: u32; var m: mat2x2f; m[i][j] = 1.0; let x = m[i][j]; f = x;";
    let out = translated(&module(body), "e").source;
    for line in [
        "(t3 == 0ul ? (t1 == 0ul ? v9.m0 : v9.m1).m0 : (t1 == 0ul ? v9.m0 : v9.m1).m1) \
        = as_type<float>(0x3f800000u);",
        "t8 = (t7 == 0ul ? (t5 == 0ul ? v9.m0 : v9.m1).m0 : (t5 == 0ul ? v9.m0 : v9.m1).m1);",
    ] {
        assert!(out.lines().any(|l| l.trim() == line), "{line}\n{out}");
    }
}
