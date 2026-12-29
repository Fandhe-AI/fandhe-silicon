//! GLSL への変換の試験（TASK-2657）。期待は手で書いた字句と照らす。GLSL のコンパイラは通さない。

use super::cuda_c_tests::{Caps, ELEMENTWISE, MATRIX_PRODUCT, TOP_K};
use super::glsl::HELPERS;
use super::msl_tests::{BODIES, REFUSED, module};
use super::{__backend_translate_glsl, ValidatedCompute, validate_compute_for_slots};
use crate::capability::BackendKind;

/// 番号 0〜99 を配置に持つ検証を通した入口点。検証が拒む入力は試験を失敗させる。
fn validated(source: &str, entry: &str) -> ValidatedCompute {
    let slots: Vec<u32> = (0..100).collect();
    validate_compute_for_slots(source, entry, &slots, &[], &Caps, BackendKind::Gl).unwrap()
}

/// 番号 0〜99 の `@binding` を同じ番号へ写す表。
fn same_numbers() -> Vec<(u32, u32)> {
    (0..100).map(|n| (n, n)).collect()
}

fn desktop(source: &str, entry: &str) -> String {
    let v = validated(source, entry);
    __backend_translate_glsl(&v, 430, false, &[]).unwrap().0
}

/// 入口 `e` の本体 `body` と、番号 0 から順のバッファ `b<番号>x`。
fn with_buffers(head: &str, types: &[&str], body: &str) -> String {
    let buffers: String = types
        .iter()
        .enumerate()
        .map(|(n, ty)| format!("@group(0) @binding({n}) var<storage, read_write> b{n}x: {ty};\n"))
        .collect();
    format!("{head}\n{buffers}@compute @workgroup_size(1) fn e() {{ {body} }}")
}

/// 一時の変数かリテラルの添字の字句。
fn is_index(text: &str) -> bool {
    let digits = text.strip_prefix('t').or_else(|| text.strip_suffix('u'));
    digits.is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
}

/// 行が使う実行時の位置。`branch` は、行が成分を選んで書く `if` の条件。
fn used_indices(line: &str, branch: bool) -> Vec<&str> {
    let mut used = Vec::new();
    // バッファの語の番号 `b<番号>[<位置>u + <添字> * <間隔>u]` の添字。
    for part in line.split('b').skip(1) {
        let rest = part.trim_start_matches(|c: char| c.is_ascii_digit());
        if rest.len() < part.len()
            && let Some(inside) = rest.strip_prefix('[')
            && let Some((inside, _)) = inside.split_once(']')
        {
            let terms = inside.split(" + ").skip(1);
            used.extend(terms.filter_map(|t| t.split_once(" * ").map(|(i, _)| i)));
        }
    }
    for part in line.split(".e[").skip(1) {
        used.extend(part.split(']').next());
    }
    // 3 項の鎖と、分けた書き込みの条件。
    let pieces: Vec<&str> = line.split(" == ").collect();
    for pair in pieces.windows(2) {
        if branch || (pair[1].starts_with("0u ? ") && pair[1].contains(".m0 : ")) {
            used.extend(pair[0].rsplit(['(', ' ']).next());
        }
    }
    used.retain(|t| is_index(t));
    used
}

/// 実行時の位置を使う行が、全部その添字を個数に照らす `if` の中にあることを見て、数を返す。
fn guarded(source: &str) -> Result<usize, String> {
    let lines: Vec<&str> = source.lines().map(str::trim).collect();
    let mut conditions: Vec<&str> = Vec::new();
    let mut accesses = 0;
    for (at, line) in lines.iter().enumerate() {
        if line.starts_with('}') && conditions.pop().is_none() {
            return Err(format!("unbalanced: {line}"));
        }
        let condition = line
            .strip_prefix("if (")
            .or_else(|| line.strip_prefix("} else if ("))
            .and_then(|l| l.strip_suffix(") {"));
        let branch = condition.is_some()
            && lines
                .get(at + 1)
                .is_some_and(|next| next.contains(".m") && next.contains(" = "));
        for index in used_indices(line, branch) {
            accesses += 1;
            let needle = format!("{index} < ");
            if !conditions
                .iter()
                .any(|c| c.split(" && ").any(|p| p.starts_with(&needle)))
            {
                return Err(format!("unguarded {index}: {line}"));
            }
        }
        if line.ends_with('{') {
            conditions.push(condition.unwrap_or(""));
        }
    }
    Ok(accesses)
}

#[test]
fn every_run_time_index_is_guarded() {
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
            format!("var k: i32; {place} = {value};"),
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
                format!("{inside}var k: i32; {name}[k] = {value};"),
            ] {
                inputs.push(with_buffers(&head, &[], &body));
            }
        }
    }
    inputs.push(with_buffers(
        "",
        &[],
        "var m: mat4x4f; var i: i32; var j: u32; m[i][j] = 1.0; _ = m[i][j];",
    ));
    let nested = "struct I { m: array<mat2x2f, 2> }\nstruct S { items: array<I> }";
    for body in [
        "_ = b0x.items[i].m[j][k];",
        "b0x.items[i].m[j][k] = vec2f(1.0);",
        "b0x.items[i].m[j][k][i] += 1.0;",
    ] {
        let body = format!("var i: u32; var j: i32; var k: u32; {body}");
        inputs.push(with_buffers(nested, &["S"], &body));
    }
    let mut sources: Vec<(&str, &str)> = inputs.iter().map(|s| (s.as_str(), "e")).collect();
    sources.extend([
        (MATRIX_PRODUCT, "matrix_product"),
        (ELEMENTWISE, "elementwise"),
        (TOP_K, "top_k"),
    ]);
    for (source, entry) in sources {
        let out = desktop(source, entry);
        let count = guarded(&out).unwrap_or_else(|e| panic!("{e}\n{out}"));
        assert!(count > 0, "{source}\n{out}");
    }
}

/// 照らしを 1 つ外した出力は、検査が拒む。
#[test]
fn the_guard_check_rejects_a_missing_condition() {
    for body in [
        "var k: u32; b0x[k] = 1u;",
        "var k: u32; var a: array<u32, 4>; a[k] = 1u;",
        "var k: u32; var a: vec3u; a[k] = 1u;",
        "var k: u32; var a: vec3u; _ = a[k];",
    ] {
        let out = desktop(&with_buffers("", &["array<u32>"], body), "e");
        assert!(guarded(&out).unwrap() > 0, "{out}");
        let condition = out
            .lines()
            .find(|l| l.starts_with("  if (t") && l.contains(" < "))
            .unwrap();
        let broken = out.replacen(condition, "  if (true) {", 1);
        assert!(guarded(&broken).is_err(), "{broken}");
    }
}

const ADD_ONE: &str = "@group(0) @binding(3) var<storage, read_write> c: array<u32>;
@group(0) @binding(0) var<storage, read> a: array<f32>;
@compute @workgroup_size(4) fn add_one(@builtin(local_invocation_index) n: u32,
@builtin(global_invocation_id) id: vec3u) { c[id.x] = n; _ = a[0]; }";

/// [`ADD_ONE`] の、補助の関数より後。
const ADD_ONE_MAIN: &str = "void main() {\n\
    \x20 uint t0 = gl_GlobalInvocationID.x;\n\
    \x20 uint t1 = t0;\n\
    \x20 uint t2 = n3 < 0u ? 0u : (n3 - 0u) / 4u;\n\
    \x20 uint t3 = gl_LocalInvocationIndex;\n\
    \x20 if (t1 < t2) {\n\
    \x20 b3[0u + t1 * 1u] = t3;\n\
    \x20 }\n\
    \x20 uint t4 = n0 < 0u ? 0u : (n0 - 0u) / 4u;\n\
    \x20 float t5 = uintBitsToFloat(0x00000000u);\n\
    \x20 if (0u < t4) {\n\
    \x20 t5 = uintBitsToFloat(b0[0u + 0u * 1u]);\n\
    \x20 }\n\
    }\n\
    ";

#[test]
fn the_whole_source_of_a_small_entry() {
    let v = validated(ADD_ONE, "add_one");
    let table = vec![
        (0, "B0".to_string(), "n0".to_string(), 4, 4),
        (3, "B3".to_string(), "n3".to_string(), 4, 4),
    ];
    for (version, es, head) in [
        (
            430,
            false,
            "#version 430\n\
            layout(local_size_x = 4, local_size_y = 1, local_size_z = 1) in;\n\
            layout(std430) buffer B0 { uint b0[]; };\n\
            uniform uint n0;\n\
            layout(std430) buffer B3 { uint b3[]; };\n\
            uniform uint n3;\n",
        ),
        (
            310,
            true,
            "#version 310 es\n\
            precision highp float;\n\
            precision highp int;\n\
            layout(local_size_x = 4, local_size_y = 1, local_size_z = 1) in;\n\
            layout(std430, binding = 7) buffer B0 { uint b0[]; };\n\
            uniform uint n0;\n\
            layout(std430, binding = 2) buffer B3 { uint b3[]; };\n\
            uniform uint n3;\n",
        ),
    ] {
        // デスクトップは番号の表を使わない。
        let (source, listed) =
            __backend_translate_glsl(&v, version, es, &[(3, 2), (0, 7)]).unwrap();
        let expected = format!("{head}{}\n{ADD_ONE_MAIN}", HELPERS.join("\n"));
        assert_eq!(source, expected);
        assert_eq!(listed, table);
    }
}

#[test]
fn no_word_of_the_other_languages_or_of_the_input_is_written() {
    for body in BODIES {
        let v = validated(&module(body), "e");
        for (version, es) in [(430, false), (320, true)] {
            let (source, _) = __backend_translate_glsl(&v, version, es, &same_numbers()).unwrap();
            for word in [
                "unsigned",
                "long",
                "ull",
                "*)(",
                "static",
                "const ",
                "= {",
                "pairs",
                "tail",
                "rest",
                "kept",
                "mixed",
                "Pair",
                "all_groups",
            ] {
                assert!(!source.contains(word), "{word}: {source}");
            }
            guarded(&source).unwrap_or_else(|e| panic!("{e}\n{source}"));
        }
    }
}

#[test]
fn versions_numbers_and_words_are_refused_with_fixed_phrases() {
    let v = validated(ADD_ONE, "add_one");
    let refused = |version, es, numbers: &[(u32, u32)]| {
        __backend_translate_glsl(&v, version, es, numbers).err()
    };
    for (version, es) in [(420, false), (300, true), (0, false)] {
        assert_eq!(
            refused(version, es, &[(0, 0), (3, 1)]),
            Some("shader language version is not supported")
        );
    }
    for numbers in [
        &[][..],
        &[(0, 0)],
        &[(0, 1), (3, 1)],
        &[(0, 1), (0, 2), (3, 3)],
    ] {
        assert_eq!(
            refused(310, true, numbers),
            Some("buffer binding numbers are not supported"),
            "{numbers:?}"
        );
    }
    let fused = validated(&module("f = fma(f, f, f);"), "e");
    assert_eq!(
        __backend_translate_glsl(&fused, 310, true, &same_numbers()).err(),
        Some("expression is not supported")
    );
    for body in REFUSED {
        let v = validated(&module(body), "e");
        let phrase = __backend_translate_glsl(&v, 430, false, &[]).err().unwrap();
        assert!(phrase.ends_with("is not supported"), "{body}: {phrase}");
    }
    let shared = "var<workgroup> w: u32;\n@compute @workgroup_size(1) fn e() { let p = &w; }";
    assert_eq!(
        __backend_translate_glsl(&validated(shared, "e"), 430, false, &[]).err(),
        Some("module variable is not supported")
    );
}

/// `source` に `lines` の各行がある。
fn assert_lines(source: &str, lines: &[&str]) {
    for line in lines {
        assert!(
            source.lines().any(|l| l.trim() == *line),
            "{line}\n{source}"
        );
    }
}

#[test]
fn integer_division_minimum_and_boolean_operators() {
    let out = desktop(&module("i = i / 3; i = i % 5; u = u / 7u;"), "e");
    assert!(out.contains(" ? t0 : quotient(t0, int(3u));"), "{out}");
    assert!(
        out.contains(" ? int(0u) : remainder(t2, int(5u));"),
        "{out}"
    );
    assert!(out.contains(" ? t4 : t4 / 7u;"), "{out}");

    let out = desktop(&module("f = min(f, 1.0) + max(f, 2.0);"), "e");
    assert!(out.contains("= lesser(t0, "), "{out}");
    assert!(out.contains("= greater(t2, "), "{out}");

    let out = desktop(
        &module("let a = u < 1u; let b = u > 2u; let c = (a & b) | a;"),
        "e",
    );
    assert!(out.contains("= v7 && v8;"), "{out}");
    assert!(out.contains(" || v7;"), "{out}");
}

/// 符号つきの添字は、負の値を個数より小さくならない値にする。
#[test]
fn a_negative_index_is_out_of_range() {
    let out = desktop(&module("var k: i32; var a: array<u32, 4>; a[k] = 1u;"), "e");
    assert!(out.contains(" < 0 ? 4294967295u : uint("), "{out}");
}

#[test]
fn a_component_of_a_matrix_is_written_by_branches() {
    let body = "var k: u32; var j: u32; var m: mat2x2f; m[k][j] = 1.0; f = m[k][j];";
    let out = desktop(&module(body), "e");
    assert_lines(
        &out,
        &[
            "if (t1 < 2u && t3 < 2u) {",
            "if (t1 == 0u && t3 == 0u) {",
            "v9.m0.m0 = uintBitsToFloat(0x3f800000u);",
            "} else if (t1 == 0u && t3 == 1u) {",
            "} else if (t1 == 1u && t3 == 0u) {",
            "} else if (t1 == 1u && t3 == 1u) {",
            "v9.m1.m1 = uintBitsToFloat(0x3f800000u);",
            "t8 = (t7 == 0u ? (t5 == 0u ? v9.m0 : v9.m1).m0 : (t5 == 0u ? v9.m0 : v9.m1).m1);",
        ],
    );
}

#[test]
fn composite_constants_and_zeros_are_built_without_initializer_lists() {
    let body = "var a = array<vec2i, 2>(vec2i(1, 2), vec2i(3, 4)); var b: array<vec2i, 2>; \
        b = a; i = b[1].y;";
    let out = desktop(&module(body), "e");
    assert!(!out.contains("= {") && !out.contains("{}"), "{out}");
    for line in [".e[0].m0 = int(1u);", ".e[1].m1 = int(4u);"] {
        assert!(out.contains(line), "{line}\n{out}");
    }
    assert!(out.contains(" z1() {\n"), "{out}");
    assert!(out.contains("    r.e[i] = z0();\n"), "{out}");
    assert!(out.contains(" v8 = z1();\n"), "{out}");
}

#[test]
fn a_loop_counts_with_two_words() {
    let out = desktop(&module("loop { }"), "e");
    assert_lines(
        &out,
        &[
            "uint t0 = 4294967295u;",
            "uint t0h = 4294967295u;",
            "if (t0 == 0u && t0h == 0u) {",
            "t0h = t0h - uint(t0 == 0u);",
            "t0 = t0 - 1u;",
        ],
    );
}
