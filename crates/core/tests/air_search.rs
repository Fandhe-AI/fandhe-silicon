//! `fandhe_silicon_core::air_search` の外の crate からの試験。
//!
//! 公開のパスだけを使い、入力は試験の中に組んだ最小の中間表現のテキスト。device には触れない。
//! 手順の頁: `docs/metal-air-search.md`。ポインタ: `docs/spec/05-tasks.md` の TASK-937。

use fandhe_silicon_core::air_search::{
    AirExpectation, AirPattern, AirRoute, AirSearchError, OP_PATTERNS, judge_routes, route_line,
    search,
};

const HEADER: &str = "declare half @air.fma.f16(half, half, half)\n\
declare i32 @air.simd_sum.u.i32(i32)\n\
declare float @air.atomic.global.add.f32(ptr, float)\n";

fn with_header(body: &str) -> String {
    format!("{HEADER}{body}")
}

#[test]
fn counts_n_and_g_per_function() {
    let ir = with_header(
        "define void @k_n(ptr %a) local_unnamed_addr #0 {\n\
    %1 = call half @air.fma.f16(half %x, half %y, half %z)\n\
    %2 = call i32 @air.simd_sum.u.i32(i32 %v)\n\
    %3 = call float @air.atomic.global.add.f32(ptr %p, float %f)\n\
    ret void\n\
}\n\
define void @k_g(ptr %a) #0 {\n\
    %1 = fadd float %x, %y\n\
    ret void\n\
}\n",
    );
    let r = search(&ir, &OP_PATTERNS).unwrap();
    assert_eq!(r.functions().collect::<Vec<_>>(), ["k_n", "k_g"]);
    assert_eq!(r.count("k_n", "f16-fma"), Some(1));
    assert_eq!(r.count("k_n", "subgroup-sum-u32"), Some(1));
    assert_eq!(r.count("k_n", "atomic-add"), Some(1));
    for p in OP_PATTERNS {
        assert_eq!(r.count("k_g", p.id), Some(0));
    }
    assert_eq!(r.count("nope", "f16-fma"), None);
    assert_eq!(r.count("k_n", "nope"), None);
}

#[test]
fn declare_only_is_not_counted() {
    let ir = with_header("define void @k() {\n  ret void\n}\n");
    let r = search(&ir, &OP_PATTERNS).unwrap();
    assert_eq!(r.count("k", "f16-fma"), Some(0));
    assert_eq!(r.count("k", "atomic-add"), Some(0));
}

#[test]
fn calls_in_other_functions_are_not_counted() {
    let ir = "define void @a() {\n  %1 = call half @air.fma.f16(half %x)\n  ret void\n}\n\
define void @b() {\n  ret void\n}\n";
    let r = search(ir, &OP_PATTERNS).unwrap();
    assert_eq!(r.count("a", "f16-fma"), Some(1));
    assert_eq!(r.count("b", "f16-fma"), Some(0));
}

#[test]
fn typed_suffix_is_counted() {
    let ir = "define void @k() {\n  %1 = call i32 @air.simd_sum.u.i32(i32 %v)\n  %2 = call float @air.simd_sum.f32(float %w)\n  ret void\n}\n";
    let r = search(ir, &OP_PATTERNS).unwrap();
    assert_eq!(r.count("k", "subgroup-sum-u32"), Some(1));
    assert_eq!(r.count("k", "subgroup-sum-f32"), Some(1));
}

#[test]
fn prefix_only_name_is_not_counted() {
    let ir = "define void @k() {\n  %1 = call half @air.fma.f16x(half %x)\n  %2 = call half @air.fma.f16_extra(half %x)\n  ret void\n}\n";
    let r = search(ir, &OP_PATTERNS).unwrap();
    assert_eq!(r.count("k", "f16-fma"), Some(0));
}

#[test]
fn comments_are_not_counted() {
    let ir =
        "define void @k() {\n  ; call half @air.fma.f16(half %x)\n  ret void ; @air.fma.f16\n}\n";
    let r = search(ir, &OP_PATTERNS).unwrap();
    assert_eq!(r.count("k", "f16-fma"), Some(0));
}

#[test]
fn malformed_inputs_are_errors() {
    let p = &OP_PATTERNS;
    assert_eq!(search("", p).unwrap_err(), AirSearchError::EmptyInput);
    assert_eq!(
        search("  \n\t\n", p).unwrap_err(),
        AirSearchError::EmptyInput
    );
    assert_eq!(
        search("declare void @f()\n", p).unwrap_err(),
        AirSearchError::NoDefine
    );
    assert_eq!(
        search("define void @k()\n", p).unwrap_err(),
        AirSearchError::DefineNotOpened
    );
    assert_eq!(
        search("define void @k() {\n  ret void\n", p).unwrap_err(),
        AirSearchError::UnterminatedFunction
    );
    assert_eq!(
        search("define void @a() {\n  ret void\ndefine void @b() {\n}\n", p).unwrap_err(),
        AirSearchError::UnterminatedFunction
    );
    assert_eq!(
        search("define void () {\n}\n", p).unwrap_err(),
        AirSearchError::MissingFunctionName
    );
    assert_eq!(
        search("define void @k() {\n}\ndefine void @k() {\n}\n", p).unwrap_err(),
        AirSearchError::DuplicateFunctionName
    );
    let ok = "define void @k() {\n}\n";
    assert_eq!(search(ok, &[]).unwrap_err(), AirSearchError::EmptyPatterns);
    let dup = [OP_PATTERNS[0], OP_PATTERNS[0]];
    assert_eq!(
        search(ok, &dup).unwrap_err(),
        AirSearchError::DuplicatePatternId
    );
}

fn judge_input(g_call: bool) -> String {
    let mut s = String::new();
    for op in ["f16", "su32", "sf32", "add"] {
        let (n_call, g_body) = match op {
            "f16" => ("@air.fma.f16(half %x)", "@air.fma.f16(half %x)"),
            "su32" => ("@air.simd_sum.u.i32(i32 %x)", "@air.simd_sum.u.i32(i32 %x)"),
            "sf32" => ("@air.simd_sum.f32(float %x)", "@air.simd_sum.f32(float %x)"),
            _ => (
                "@air.atomic.global.add.f32(ptr %p)",
                "@air.atomic.global.add.f32(ptr %p)",
            ),
        };
        s.push_str(&format!(
            "define void @n_{op}() {{\n  call void {n_call}\n}}\n"
        ));
        let body = if g_call && op == "add" {
            g_body
        } else {
            "@other()"
        };
        s.push_str(&format!(
            "define void @g_{op}() {{\n  call void {body}\n}}\n"
        ));
    }
    s
}

fn ops() -> Vec<(&'static str, String, String)> {
    let names = ["f16", "su32", "sf32", "add"];
    OP_PATTERNS
        .iter()
        .zip(names)
        .map(|(p, n)| (p.id, format!("n_{n}"), format!("g_{n}")))
        .collect()
}

#[test]
fn judge_rows_ok_and_ng() {
    let r = search(&judge_input(true), &OP_PATTERNS).unwrap();
    let owned = ops();
    let ops: Vec<(&str, &str, &str)> = owned
        .iter()
        .map(|(a, b, c)| (*a, b.as_str(), c.as_str()))
        .collect();
    let rows = judge_routes(&r, &ops).unwrap();
    assert_eq!(rows.len(), 8);
    for (i, row) in rows.iter().enumerate() {
        let (route, exp) = if i % 2 == 0 {
            (AirRoute::N, AirExpectation::AtLeastOne)
        } else {
            (AirRoute::G, AirExpectation::Zero)
        };
        assert_eq!(row.route, route);
        assert_eq!(row.expected, exp);
    }
    assert!(rows.iter().any(|r| r.ok));
    assert!(rows.iter().any(|r| !r.ok));
    assert_eq!(
        route_line(&rows[0]),
        "op=f16-fma route=N function=n_f16 count=1 expected=at-least-1 ok=true"
    );
    assert_eq!(
        route_line(&rows[7]),
        "op=atomic-add route=G function=g_add count=1 expected=zero ok=false"
    );
}

#[test]
fn judge_missing_function_is_error() {
    let r = search(&judge_input(false), &OP_PATTERNS).unwrap();
    assert_eq!(
        judge_routes(&r, &[("f16-fma", "n_missing", "g_f16")]).unwrap_err(),
        AirSearchError::FunctionNotFound
    );
}

#[test]
fn judge_unknown_op_is_error() {
    let r = search(&judge_input(false), &OP_PATTERNS).unwrap();
    assert_eq!(
        judge_routes(&r, &[("other", "n_f16", "g_f16")]).unwrap_err(),
        AirSearchError::UnknownPatternId
    );
}

#[test]
fn op_patterns_are_the_four() {
    let got: Vec<(&str, &str)> = OP_PATTERNS.iter().map(|p| (p.id, p.symbol)).collect();
    assert_eq!(
        got,
        [
            ("f16-fma", "air.fma.f16"),
            ("subgroup-sum-u32", "air.simd_sum.u.i32"),
            ("subgroup-sum-f32", "air.simd_sum.f32"),
            ("atomic-add", "air.atomic.global.add.f32"),
        ]
    );
    let _: AirPattern = OP_PATTERNS[0];
}

#[test]
fn error_text_is_fixed() {
    use AirSearchError::*;
    for e in [
        EmptyInput,
        NoDefine,
        DefineNotOpened,
        MissingFunctionName,
        UnterminatedFunction,
        DuplicateFunctionName,
        EmptyPatterns,
        DuplicatePatternId,
        EmptyPatternKey,
        QuotedIdentifier,
        UnparsedCall,
        FunctionNotFound,
        UnknownPatternId,
    ] {
        assert_eq!(e.to_string(), e.as_str());
    }
}

#[test]
fn quoted_name_is_error() {
    let text = with_header(
        "define void @k(ptr %a) #0 {\n  %1 = call half @\"air.fma.f16\"(half %a)\n  ret void\n}\n",
    );
    assert_eq!(
        search(&text, &OP_PATTERNS[..1]).unwrap_err(),
        AirSearchError::QuotedIdentifier
    );
}

#[test]
fn empty_pattern_key_is_error() {
    let ir = "define void @k() {\n  %1 = load ptr, ptr @.str\n  ret void\n}\n";
    let empty_symbol = [AirPattern {
        id: "e",
        symbol: "",
    }];
    assert_eq!(
        search(ir, &empty_symbol).unwrap_err(),
        AirSearchError::EmptyPatternKey
    );
    let empty_id = [AirPattern {
        id: "",
        symbol: "air.fma.f16",
    }];
    assert_eq!(
        search(ir, &empty_id).unwrap_err(),
        AirSearchError::EmptyPatternKey
    );
}

#[test]
fn dotted_suffix_is_counted() {
    let ir =
        "define void @k() {\n  %1 = call float @air.simd_sum.f32.v2(float %w)\n  ret void\n}\n";
    let r = search(ir, &OP_PATTERNS).unwrap();
    assert_eq!(r.count("k", "subgroup-sum-f32"), Some(1));
}

#[test]
fn identifier_inside_string_literal_is_not_counted() {
    let ir = "define void @k() {\n  call void asm sideeffect \"// @air.fma.f16\", \"\"()\n  call void asm sideeffect \"a;b\", \"\"()\n  ret void\n}\n";
    let r = search(ir, &OP_PATTERNS).unwrap();
    assert_eq!(r.count("k", "f16-fma"), Some(0));
}

#[test]
fn call_after_string_literal_is_counted() {
    let ir = "define void @k() {\n  call void asm \"x\", \"\"()\n  %1 = call half @air.fma.f16(half %a)\n  ret void\n}\n";
    let r = search(ir, &OP_PATTERNS).unwrap();
    assert_eq!(r.count("k", "f16-fma"), Some(1));
}

#[test]
fn function_address_reference_is_not_counted() {
    let ir = "define void @k() {\n  %p = ptrtoint ptr @air.fma.f16 to i64\n  call void %f(ptr @air.fma.f16)\n  ret void\n}\n";
    let r = search(ir, &OP_PATTERNS).unwrap();
    assert_eq!(r.count("k", "f16-fma"), Some(0));
}

#[test]
fn tail_call_is_counted() {
    let ir = "define void @k() {\n  %1 = tail call half @air.fma.f16(half %a)\n  ret void\n}\n";
    let r = search(ir, &OP_PATTERNS).unwrap();
    assert_eq!(r.count("k", "f16-fma"), Some(1));
}

fn count_f16(body: &str) -> u64 {
    let ir = format!("define void @k() {{\n{body}  ret void\n}}\n");
    search(&ir, &OP_PATTERNS)
        .unwrap()
        .count("k", "f16-fma")
        .unwrap()
}

#[test]
fn callee_metadata_reference_is_not_counted() {
    let n = count_f16("  %1 = call half %f(half %x), !callees !{ptr @air.fma.f16}\n");
    assert_eq!(n, 0);
}

#[test]
fn call_inside_identifier_is_not_a_call() {
    let n = count_f16(
        "  %my-call = ptrtoint ptr @air.fma.f16 to i64\n  %a$invoke = ptrtoint ptr @air.fma.f16 to i64\n",
    );
    assert_eq!(n, 0);
}

#[test]
fn invoke_is_counted() {
    let n = count_f16("  %1 = invoke half @air.fma.f16(half %x) to label %ok unwind label %bad\n");
    assert_eq!(n, 1);
}

#[test]
fn explicit_function_type_call_is_counted() {
    let n =
        count_f16("  %1 = call half (half, half, half) @air.fma.f16(half %x, half %y, half %z)\n");
    assert_eq!(n, 1);
}

#[test]
fn parenthesized_attributes_before_callee_are_counted() {
    assert_eq!(
        count_f16("  %1 = call ptr align(4) noundef @air.fma.f16(half %x)\n"),
        1
    );
    assert_eq!(
        count_f16("  %1 = call float addrspace(1)* @air.fma.f16(half %x)\n"),
        1
    );
    assert_eq!(
        count_f16("  %1 = call %struct.T @air.fma.f16(half %x)\n"),
        1
    );
}

#[test]
fn multiline_call_is_rejected() {
    let ir = "define void @k() {\n  %1 = call half\n    @air.fma.f16(half %x)\n  ret void\n}\n";
    assert_eq!(
        search(ir, &OP_PATTERNS).unwrap_err(),
        AirSearchError::UnparsedCall
    );
    let ir =
        "define void @k() {\n  %1 = call half align(4)\n    @air.fma.f16(half %x)\n  ret void\n}\n";
    assert_eq!(
        search(ir, &OP_PATTERNS).unwrap_err(),
        AirSearchError::UnparsedCall
    );
}

#[test]
fn inline_asm_and_indirect_calls_are_not_rejected() {
    let n = count_f16("  call void asm sideeffect \"nop\", \"\"()\n  call void %f(half %x)\n");
    assert_eq!(n, 0);
}

#[test]
fn named_return_type_with_direct_callee_is_counted() {
    assert_eq!(count_f16("  %1 = call %T () @air.fma.f16()\n"), 1);
    assert_eq!(
        count_f16("  %1 = call %struct.T (half) @air.fma.f16(half %x)\n"),
        1
    );
    assert_eq!(count_f16("  %1 = call %asm @air.fma.f16(half %x)\n"), 1);
    assert_eq!(
        count_f16("  %1 = call %asm (half) @air.fma.f16(half %x)\n"),
        1
    );
}

#[test]
fn named_type_with_other_target_is_not_counted() {
    assert_eq!(count_f16("  %1 = call %T () @target()\n"), 0);
}

#[test]
fn real_indirect_call_and_inline_asm_are_not_counted() {
    assert_eq!(count_f16("  call void %fp()\n"), 0);
    assert_eq!(
        count_f16("  call void %fp(ptr @air.fma.f16), !callees !{ptr @air.fma.f16}\n"),
        0
    );
    assert_eq!(count_f16("  call void asm sideeffect \"nop\", \"\"()\n"), 0);
}

#[test]
fn named_type_call_with_target_on_next_line_is_rejected() {
    let ir = "define void @k() {\n  %1 = call %T ()\n    @air.fma.f16()\n  ret void\n}\n";
    assert_eq!(
        search(ir, &OP_PATTERNS).unwrap_err(),
        AirSearchError::UnparsedCall
    );
}

#[test]
fn spaced_indirect_call_is_not_rejected() {
    assert_eq!(count_f16("  call void %fp ()\n"), 0);
    assert_eq!(count_f16("  call void %fp (half %x)\n"), 0);
}

#[test]
fn named_type_without_target_on_the_line_is_rejected() {
    for body in [
        "  %1 = call noundef %T()\n    @air.fma.f16()\n",
        "  %1 = call noundef %T ()\n    @air.fma.f16()\n",
    ] {
        let ir = format!("define void @k() {{\n{body}  ret void\n}}\n");
        assert_eq!(
            search(&ir, &OP_PATTERNS).unwrap_err(),
            AirSearchError::UnparsedCall
        );
    }
}

#[test]
fn grammar_forms_are_counted() {
    assert_eq!(count_f16("  %1 = call %T @air.fma.f16()\n"), 1);
    assert_eq!(
        count_f16("  %1 = call void (i32, ...) @air.fma.f16(i32 1)\n"),
        1
    );
    assert_eq!(
        count_f16("  %1 = tail call fast noundef half @air.fma.f16(half %x)\n"),
        1
    );
    assert_eq!(
        count_f16("  %1 = call fastcc <4 x half> @air.fma.f16(half %x)\n"),
        1
    );
    assert_eq!(
        count_f16("  %1 = call i32 (ptr, ...) @air.fma.f16 (ptr %p)\n"),
        1
    );
}

#[test]
fn unknown_token_in_call_is_rejected() {
    let ir =
        "define void @k() {\n  %1 = call frobnicate half @air.fma.f16(half %x)\n  ret void\n}\n";
    assert_eq!(
        search(ir, &OP_PATTERNS).unwrap_err(),
        AirSearchError::UnparsedCall
    );
}
// 実行時に書き出した archive の件数と判定。
use fandhe_silicon_core::air_search::{AirArchiveVerdict, count_bytes, judge_archive};

#[test]
fn count_bytes_boundaries() {
    assert_eq!(count_bytes(b"abc", ""), 0);
    assert_eq!(count_bytes(b"", "a"), 0);
    assert_eq!(count_bytes(b"ab", "abc"), 0);
    assert_eq!(count_bytes(b"aaaa", "aa"), 2);
    assert_eq!(count_bytes(b"aaa", "aa"), 1);
    assert_eq!(count_bytes(b"xair.fma.f16\0yair.fma.f16", "air.fma.f16"), 2);
    assert_eq!(count_bytes(b"air.fma.f16x", "air.fma.f16"), 1);
}

fn archive_counts(n: [u64; 4], g: [u64; 4]) -> Vec<(&'static str, AirRoute, u64)> {
    let mut v = Vec::new();
    for (i, p) in OP_PATTERNS.iter().enumerate() {
        v.push((p.id, AirRoute::N, n[i]));
        v.push((p.id, AirRoute::G, g[i]));
    }
    v
}

#[test]
fn archive_verdict_consistent() {
    let v = judge_archive(&archive_counts([1, 2, 3, 4], [0; 4]));
    assert_eq!(v, Ok(AirArchiveVerdict::Consistent));
}

#[test]
fn archive_verdict_contradicts_on_any_g() {
    for i in 0..4 {
        let mut g = [0; 4];
        g[i] = 1;
        assert_eq!(
            judge_archive(&archive_counts([1; 4], g)),
            Ok(AirArchiveVerdict::Contradicts)
        );
    }
}

#[test]
fn archive_verdict_not_observable_on_any_n_zero() {
    for i in 0..4 {
        let mut n = [1; 4];
        n[i] = 0;
        assert_eq!(
            judge_archive(&archive_counts(n, [0; 4])),
            Ok(AirArchiveVerdict::NotObservable)
        );
    }
}

#[test]
fn archive_verdict_contradicts_before_not_observable() {
    assert_eq!(
        judge_archive(&archive_counts([0; 4], [1, 0, 0, 0])),
        Ok(AirArchiveVerdict::Contradicts)
    );
}

#[test]
fn archive_verdict_ignores_input_order() {
    let mut v = archive_counts([1, 2, 3, 4], [0; 4]);
    v.reverse();
    assert_eq!(judge_archive(&v), Ok(AirArchiveVerdict::Consistent));
}

#[test]
fn archive_counts_must_be_complete() {
    let full = archive_counts([1; 4], [0; 4]);
    assert_eq!(
        judge_archive(&[]),
        Err(AirSearchError::ArchiveCountsIncomplete)
    );
    assert_eq!(
        judge_archive(&full[..7]),
        Err(AirSearchError::ArchiveCountsIncomplete)
    );
    let mut dup = full.clone();
    dup.push(full[0]);
    assert_eq!(
        judge_archive(&dup),
        Err(AirSearchError::ArchiveCountsIncomplete)
    );
    let mut swapped = full[..7].to_vec();
    swapped.push(full[0]);
    assert_eq!(
        judge_archive(&swapped),
        Err(AirSearchError::ArchiveCountsIncomplete)
    );
    let mut unknown = full.clone();
    unknown[0].0 = "no-such-op";
    assert_eq!(
        judge_archive(&unknown),
        Err(AirSearchError::UnknownPatternId)
    );
}

#[test]
fn archive_texts_are_fixed() {
    assert_eq!(AirArchiveVerdict::Consistent.as_str(), "consistent");
    assert_eq!(AirArchiveVerdict::NotObservable.as_str(), "not-observable");
    assert_eq!(AirArchiveVerdict::Contradicts.as_str(), "contradicts");
    let e = AirSearchError::ArchiveCountsIncomplete;
    assert_eq!(e.to_string(), e.as_str());
    assert_eq!(e.as_str(), "archive counts are incomplete");
}
