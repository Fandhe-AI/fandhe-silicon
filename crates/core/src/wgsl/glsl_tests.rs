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

/// 版 `version` への変換。番号の表は [`same_numbers`]。
fn translated(source: &str, entry: &str, version: u16, es: bool) -> String {
    let v = validated(source, entry);
    __backend_translate_glsl(&v, version, es, &same_numbers())
        .unwrap()
        .0
}

fn desktop(source: &str, entry: &str) -> String {
    translated(source, entry, 430, false)
}

/// `void main() {` より後の行。前後の空白は除く。
fn main_lines(source: &str) -> Vec<&str> {
    let mut lines = source.lines().map(str::trim);
    assert!(lines.any(|l| l == "void main() {"), "{source}");
    lines.collect()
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
///
/// バッファの語の番号と `.e[…]` が知らない形なら `Err`。
fn used_indices(line: &str, branch: bool) -> Result<Vec<&str>, String> {
    let mut used = Vec::new();
    // バッファの語の番号 `b<番号>[<位置>u + <添字> * <間隔>u]` の添字。
    for part in line.split('b').skip(1) {
        let rest = part.trim_start_matches(|c: char| c.is_ascii_digit());
        if rest.len() < part.len()
            && let Some(inside) = rest.strip_prefix('[')
            && let Some((inside, _)) = inside.split_once(']')
            // 宣言の `uint b<番号>[];` は位置を持たない。
            && !(inside.is_empty() && line.starts_with("layout("))
        {
            let mut terms = inside.split(" + ");
            let offset = terms.next().and_then(|t| t.strip_suffix('u'));
            if !offset.is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit())) {
                return Err(format!("unknown offset {inside}: {line}"));
            }
            for term in terms {
                match term.split_once(" * ") {
                    Some((index, _)) if is_index(index) => used.push(index),
                    _ => return Err(format!("unknown term {term}: {line}")),
                }
            }
        }
    }
    for part in line.split(".e[").skip(1) {
        let index = part.split(']').next().unwrap_or_default();
        let constant = !index.is_empty() && index.bytes().all(|b| b.is_ascii_digit());
        // `i` は型の 0 の関数の繰り返しの変数だけ。
        if is_index(index) {
            used.push(index);
        } else if !(constant || index == "i" && line.starts_with("r.e[i] = ")) {
            return Err(format!("unknown element {index}: {line}"));
        }
    }
    // 3 項の鎖と、分けた書き込みの条件。
    let pieces: Vec<&str> = line.split(" == ").collect();
    for pair in pieces.windows(2) {
        // 入れ子の鎖の外側の添字は、後ろの片が内側の鎖の開きと添字だけになる。
        let chain = pair[1].strip_prefix("0u ? ").is_some_and(|rest| {
            rest.contains(".m0 : ") || rest.strip_prefix('(').is_some_and(is_index)
        });
        if branch || chain {
            used.extend(pair[0].rsplit(['(', ' ']).next());
        }
    }
    used.retain(|t| is_index(t));
    Ok(used)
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
        for index in used_indices(line, branch)? {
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
    let mut sources: Vec<(&str, &str, Option<usize>)> =
        inputs.iter().map(|s| (s.as_str(), "e", None)).collect();
    sources.extend([
        (MATRIX_PRODUCT, "matrix_product", Some(3)),
        (ELEMENTWISE, "elementwise", Some(3)),
        (TOP_K, "top_k", Some(12)),
    ]);
    for (source, entry, expected) in sources {
        for (version, es) in [(430, false), (320, true)] {
            let out = translated(source, entry, version, es);
            let count = guarded(&out).unwrap_or_else(|e| panic!("{e}\n{out}"));
            match expected {
                Some(expected) => assert_eq!(count, expected, "{out}"),
                None => assert!(count > 0, "{source}\n{out}"),
            }
        }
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
    // 知らない形の位置は、数から落とさずに拒む。
    for line in [
        "b0[0u + k * 1u] = 1u;",
        "b0[t1 * 1u] = 1u;",
        "b0[k] = 1u;",
        "b0[t1] = 1u;",
        "b0[0u+t1*1u] = 1u;",
        "v0.e[k] = 1u;",
    ] {
        assert!(guarded(line).is_err(), "{line}");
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

/// 続く添字の条件の片方を外した出力は、読みでも書きでも検査が拒む。
#[test]
fn the_guard_check_rejects_one_of_two_successive_conditions() {
    let body = "var k: u32; var j: u32; var m: mat2x2f; m[k][j] = 1.0; f = m[k][j];";
    let out = desktop(&module(body), "e");
    assert!(guarded(&out).unwrap() > 0, "{out}");
    let joined: Vec<&str> = out
        .lines()
        .filter(|l| l.starts_with("  if (t") && l.contains(" < 2u && "))
        .collect();
    assert_eq!(joined.len(), 2, "{out}");
    for line in joined {
        let condition = line.strip_prefix("  if (").unwrap();
        for kept in condition.strip_suffix(") {").unwrap().split(" && ") {
            let broken = out.replacen(line, &format!("  if ({kept}) {{"), 1);
            assert!(guarded(&broken).is_err(), "{broken}");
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
        let body = format!("var k: u32; {statements}");
        let out = desktop(&with_buffers("", &["array<u32>"], &body), "e");
        assert_eq!(guarded(&out), Ok(accesses), "{out}");
    }
}

/// `source` の `main` に `block` が続けて現れる。
fn assert_block(source: &str, block: &[&str]) {
    assert!(
        main_lines(source).windows(block.len()).any(|w| w == block),
        "{block:?}\n{source}"
    );
}

#[test]
fn an_access_to_a_buffer_is_inside_its_condition() {
    let fixed = |body: &str| {
        let body = format!("var k: u32; {body}");
        desktop(&with_buffers("", &["array<u32, 4>"], &body), "e")
    };
    assert_block(
        &fixed("_ = b0x[k];"),
        &[
            "uint t2 = 0u;",
            "if (t1 < 4u) {",
            "t2 = b0[0u + t1 * 1u];",
            "}",
        ],
    );
    assert_block(
        &fixed("b0x[k] = 7u;"),
        &["if (t1 < 4u) {", "b0[0u + t1 * 1u] = 7u;", "}"],
    );

    // 位置が 0 でない、末尾の実行時の長さの配列。
    let head = "struct S { a: vec4u, r: array<vec2u> }";
    let out = desktop(&with_buffers(head, &["S"], "b0x.r[1].y = 5u;"), "e");
    assert_block(
        &out,
        &[
            "uint t0 = n0 < 16u ? 0u : (n0 - 16u) / 8u;",
            "if (1u < t0) {",
            "b0[5u + 1u * 2u] = 5u;",
            "}",
        ],
    );
}

/// まとまりの読みは、0 の値で始めた変数に、条件の中でだけ葉を入れる。
#[test]
fn a_composite_read_starts_from_zero() {
    let head = "struct P { a: u32, b: vec2f }";
    let body = "var k: u32; let p = b0x[k]; _ = p;";
    let out = desktop(&with_buffers(head, &["array<P>"], body), "e");
    let lines = main_lines(&out);
    let at = lines.iter().position(|l| l.starts_with("if (")).unwrap();
    let (name, zero) = lines[at - 1]
        .split_once(' ')
        .and_then(|(_, l)| l.strip_suffix("();")?.split_once(" = "))
        .unwrap_or_else(|| panic!("{out}"));
    assert!(zero.starts_with('z'), "{out}");
    let leaves = [
        format!("{name}.m0 = b0[0u + t1 * 4u];"),
        format!("{name}.m1.m0 = uintBitsToFloat(b0[2u + t1 * 4u]);"),
        format!("{name}.m1.m1 = uintBitsToFloat(b0[3u + t1 * 4u]);"),
        "}".to_string(),
    ];
    assert_eq!(lines[at + 1..at + 5], leaves, "{out}");
    let reads = lines.iter().filter(|l| l.contains("b0[")).count();
    assert_eq!(reads, 3, "{out}");
}

#[test]
fn a_named_place_is_checked_against_its_own_count() {
    for (ty, count, value) in [
        ("array<u32, 2>", 2, "1u"),
        ("vec3u", 3, "1u"),
        ("mat2x2f", 2, "vec2f(1.0)"),
    ] {
        for body in ["_ = a[k];".to_string(), format!("a[k] = {value};")] {
            let write = !body.starts_with('_');
            let body = format!("var a: {ty}; var k: u32; {body}");
            let out = desktop(&with_buffers("", &[], &body), "e");
            let lines = main_lines(&out);
            let index = lines
                .iter()
                .find_map(|l| {
                    l.strip_prefix("if (")?
                        .strip_suffix(&format!(" < {count}u) {{"))
                })
                .unwrap_or_else(|| panic!("{out}"));
            if ty.starts_with("array") {
                assert!(out.contains(&format!(".e[{index}]")), "{out}");
                continue;
            }
            // 分けた書きは成分ごとの条件と代入の組を、鎖は 1 行に全部の成分を持つ。
            let chain = lines
                .iter()
                .find(|l| l.contains(&format!("({index} == 0u ? ")));
            for n in 0..count {
                let member = if write {
                    let condition = format!("if ({index} == {n}u) {{");
                    let target = format!(".m{n} = ");
                    lines
                        .windows(2)
                        .any(|w| w[0].ends_with(&condition) && w[1].contains(&target))
                } else {
                    chain.is_some_and(|l| l.contains(&format!(".m{n}")))
                };
                assert!(member, "{n}\n{out}");
            }
        }
    }
}

#[test]
fn successive_indices_share_one_condition() {
    let head = "struct I { m: array<mat2x2f, 2> }\nstruct S { items: array<I> }";
    let body = "var i: u32; var j: u32; var k: u32; _ = b0x.items[i].m[j][k];";
    let out = desktop(&with_buffers(head, &["S"], body), "e");
    let conditions: Vec<&str> = main_lines(&out)
        .into_iter()
        .filter(|l| l.starts_with("if ("))
        .collect();
    assert_eq!(
        conditions,
        ["if (t1 < t2 && t4 < 2u && t6 < 2u) {"],
        "{out}"
    );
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
        let out = desktop(&source.replace("STATEMENT", statement), "e");
        let lines = main_lines(&out);
        let ifs: Vec<usize> = (0..lines.len())
            .filter(|&n| lines[n].starts_with("if ("))
            .collect();
        assert_eq!(ifs.len(), conditions, "{out}");
        for call in &calls {
            let at: Vec<usize> = (0..lines.len())
                .filter(|&n| lines[n].ends_with(call))
                .collect();
            assert_eq!(at.len(), 1, "{statement} {call}\n{out}");
            // 呼び出しは、どのまとまりの中にも無い。
            let before = &lines[..at[0]];
            let opened = before.iter().filter(|l| l.ends_with('{')).count();
            let closed = before.iter().filter(|l| l.starts_with('}')).count();
            assert_eq!(opened, closed, "{statement} {call}\n{out}");
            // 複合の代入の右辺は、左辺の読み出しの後、書き込みの条件の前に出る。
            assert!(at[0] < ifs[ifs.len() - 1], "{statement}\n{out}");
            let after_read = *call == " = f2();" && conditions == 2;
            assert_eq!(at[0] > ifs[0], after_read, "{statement} {call}\n{out}");
        }
    }
}

#[test]
fn run_time_indices_of_values_and_built_ins() {
    for source in [
        "@compute @workgroup_size(1) fn e() { var k: u32; let a = array(1u, 2u); _ = a[k]; }",
        "const table = array(1u, 2u);\n\
        @compute @workgroup_size(1) fn e() { var k: u32; _ = table[k]; }",
        "fn h() -> array<u32, 2> { return array(1u, 2u); }\n\
        @compute @workgroup_size(1) fn e() { var k: u32; _ = h()[k]; }",
        "@compute @workgroup_size(1) fn e(@builtin(global_invocation_id) id: vec3u) {\n\
        var k: u32; _ = id[k]; }",
    ] {
        let out = desktop(source, "e");
        assert!(guarded(&out).unwrap() > 0, "{out}");
    }
}

#[test]
fn a_signed_index_is_widened_before_the_comparison_and_the_word_number() {
    let body = "var k: i32; b0x[k] = 1u;";
    let out = desktop(&with_buffers("", &["array<u32>"], body), "e");
    let index = main_lines(&out)
        .into_iter()
        .find_map(|l| l.strip_prefix("if (")?.split_once(" < ").map(|p| p.0))
        .unwrap_or_else(|| panic!("{out}"));
    let declared = format!("uint {index} = ");
    assert!(
        main_lines(&out)
            .iter()
            .any(|l| l.starts_with(&declared) && l.contains(" < 0 ? 4294967295u : uint(")),
        "{out}"
    );
    let access = format!("b0[0u + {index} * 1u] = ");
    assert!(out.contains(&access), "{out}");
}

/// 出力の行 `b<番号>[<位置>u + <添字> * <間隔>u …]` と、それを囲む `if` の個数から、長さ `length` で
/// 触る最後のバイトの次の位置を求める。どの添字も条件を満たさなければ `None`。読めない形は panic する。
fn farthest(source: &str, length: u32) -> Option<u64> {
    let number = |text: &str| -> u32 { text.strip_suffix('u').unwrap().parse().unwrap() };
    let lines = main_lines(source);
    // 一時の変数の個数。`n<番号> < S ? 0u : (n<番号> - S) / D` の形。
    let counted = |name: &str| -> u32 {
        let head = format!("uint {name} = n");
        let value = lines
            .iter()
            .find_map(|l| l.strip_prefix(&head))
            .unwrap_or_else(|| panic!("no count {name}\n{source}"));
        let (start, rest) = value
            .split_once(" < ")
            .unwrap()
            .1
            .split_once(" ? 0u : ")
            .unwrap();
        let (subtracted, divisor) = rest.split_once(") / ").unwrap();
        assert!(subtracted.ends_with(&format!(" - {start}")), "{value}");
        let divisor = number(divisor.strip_suffix(';').unwrap());
        length
            .checked_sub(number(start))
            .map_or(0, |rest| rest / divisor)
    };
    let mut conditions: Vec<&str> = Vec::new();
    let mut end = None;
    let mut accesses = 0;
    for line in &lines {
        if line.starts_with('}') {
            conditions.pop();
        }
        for part in line.split('b').skip(1) {
            let rest = part.trim_start_matches(|c: char| c.is_ascii_digit());
            if rest.len() == part.len() || !rest.starts_with('[') {
                continue;
            }
            accesses += 1;
            let inside = rest[1..].split_once(']').unwrap().0;
            let mut terms = inside.split(" + ");
            let mut word = number(terms.next().unwrap());
            let mut reached = true;
            for term in terms {
                let (index, stride) = term.split_once(" * ").unwrap();
                let needle = format!("{index} < ");
                let bound = conditions
                    .iter()
                    .flat_map(|c| c.split(" && "))
                    .find_map(|c| c.strip_prefix(&needle))
                    .unwrap_or_else(|| panic!("no bound {index}\n{source}"));
                let count = if bound.starts_with('t') {
                    counted(bound)
                } else {
                    number(bound)
                };
                let largest = if index.starts_with('t') {
                    count.checked_sub(1)
                } else {
                    Some(number(index)).filter(|&i| i < count)
                };
                match largest {
                    Some(i) => {
                        word = i
                            .checked_mul(number(stride))
                            .and_then(|offset| word.checked_add(offset))
                            .expect("word number wraps");
                    }
                    None => reached = false,
                }
            }
            if reached {
                end = end.max(Some((u64::from(word) + 1) * 4));
            }
        }
        if line.ends_with('{') {
            let condition = line
                .strip_prefix("if (")
                .and_then(|l| l.strip_suffix(") {"));
            conditions.push(condition.unwrap_or(""));
        }
    }
    assert!(accesses > 0, "{source}");
    end
}

/// 長さと、触る最後の位置の次。
type Edges = &'static [(u32, Option<u64>)];

#[test]
fn run_time_lengths_stay_inside_the_bound_range() {
    let tail = "struct S { a: vec4u, r: array<vec2u> }";
    let nested = "struct I { m: array<mat2x2f, 2> }\nstruct S { items: array<I> }";
    let rows: [(&str, &str, &str, Edges); 5] = [
        (
            "",
            "array<u32>",
            "var k: u32; b0x[k] = 1u;",
            &[
                (0, None),
                (3, None),
                (4, Some(4)),
                (7, Some(4)),
                (8, Some(8)),
                (u32::MAX, Some(4_294_967_292)),
            ],
        ),
        (
            "",
            "array<u32>",
            "b0x[2] = 1u;",
            &[(11, None), (12, Some(12))],
        ),
        (
            tail,
            "S",
            "var k: i32; b0x.r[k].y = 1u;",
            &[
                (0, None),
                (15, None),
                (16, None),
                (23, None),
                (24, Some(24)),
                (31, Some(24)),
                (32, Some(32)),
                (0x7fff_ffff, Some(2_147_483_640)),
            ],
        ),
        (
            "",
            "array<vec3u>",
            "var k: u32; b0x[k][k] = 1u;",
            &[(12, None), (15, None), (16, Some(12)), (32, Some(28))],
        ),
        (
            nested,
            "S",
            "var i: u32; var j: i32; var k: u32; _ = b0x.items[i].m[j][k];",
            &[(31, None), (32, Some(32)), (63, Some(32)), (64, Some(64))],
        ),
    ];
    for (head, ty, body, edges) in rows {
        let out = desktop(&with_buffers(head, &[ty], body), "e");
        for &(length, expected) in edges {
            let end = farthest(&out, length);
            assert_eq!(end, expected, "{length}\n{out}");
            assert!(end.is_none_or(|end| end <= u64::from(length)), "{out}");
        }
    }
}

#[test]
fn fixed_places_stay_inside_the_minimum_size() {
    for (ty, body, expected) in [
        ("array<u32, 4>", "var k: u32; b0x[k] = 1u;", 16),
        ("vec3u", "var k: u32; b0x[k] = 1u;", 12),
        ("mat2x3f", "var k: u32; b0x[k] = vec3f();", 28),
        (
            "array<mat2x2f, 2>",
            "var j: u32; var k: u32; _ = b0x[j][k];",
            32,
        ),
    ] {
        let v = validated(&with_buffers("", &[ty], body), "e");
        let (out, table) = __backend_translate_glsl(&v, 430, false, &[]).unwrap();
        let end = farthest(&out, 0);
        assert_eq!(end, Some(expected), "{out}");
        assert!(expected <= table[0].3, "{ty}: {table:?}");
    }
}

/// 出力の条件の個数と、負の添字の置き換え先の値を見る。
#[test]
fn the_count_and_the_replacement_of_a_negative_index_are_read_from_the_output() {
    let body = "var k: i32; b0x[k] = 1u;";
    let out = desktop(&with_buffers("", &["array<u32, 4>"], body), "e");
    let lines = main_lines(&out);
    let count: u32 = lines
        .iter()
        .find_map(|l| {
            l.strip_prefix("if (t")?
                .split_once(" < ")?
                .1
                .strip_suffix("u) {")
        })
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("{out}"));
    let replaced: u32 = lines
        .iter()
        .find_map(|l| l.split_once(" < 0 ? ")?.1.split_once("u : uint("))
        .and_then(|p| p.0.parse().ok())
        .unwrap_or_else(|| panic!("{out}"));
    assert_eq!(count, 4);
    // 個数が最大でも範囲の外になる値。
    assert_eq!(replaced, u32::MAX);
}

/// 個数か間隔を書き換えた出力は、境目の計算が範囲の外になる。
#[test]
fn the_edge_check_sees_a_wrong_count() {
    let body = "var k: u32; b0x[k] = 1u;";
    let out = desktop(&with_buffers("", &["array<u32, 4>"], body), "e");
    let broken = out.replacen("if (t1 < 4u) {", "if (t1 < 5u) {", 1);
    assert_ne!(broken, out);
    assert!(farthest(&broken, 16) > Some(16), "{broken}");

    let out = desktop(&with_buffers("", &["array<u32>"], body), "e");
    let broken = out.replacen(") / 4u;", ") / 2u;", 1);
    assert_ne!(broken, out);
    assert!(farthest(&broken, 16) > Some(16), "{broken}");
}
