//! 一様性の解析を検証へつなぐ（TASK-1619）。crate の中だけにある。
//!
//! 一様な制御流を要する語の受理は、この解析が必ず走る検証の経路だけで開く。
//! 失敗は固定の英語の句と呼び出しの位置で、入力の断片を載せない。

use super::ast::TranslationUnit;
use super::resolve::{Resolution, SemanticError};
use super::typecheck::Checker;
use super::uniformity_coop::check_coop;
use super::uniformity_flow::{BuiltinRequirement, analyze_module};
use super::validate::Budget;

const SITE: BuiltinRequirement = BuiltinRequirement {
    site: true,
    args: &[],
};
const LOAD: BuiltinRequirement = BuiltinRequirement {
    site: true,
    args: &[0],
};

/// 組み込み関数の語ごとの一様性の要件。表に無い語は要件なし。
pub(super) fn requirement(word: &str) -> BuiltinRequirement {
    match word {
        "workgroupBarrier" | "storageBarrier" | "textureBarrier" | "subgroupBarrier"
        | "coopMultiplyAdd" => SITE,
        "workgroupUniformLoad" => LOAD,
        _ => BuiltinRequirement::NONE,
    }
}

/// 解析が要件を照らす語か。受理を開いてよいのは、この表で呼び出しの場所に要件のある語だけ。
pub(super) fn covered(word: &str) -> bool {
    requirement(word).site
}

/// モジュール全体の一様性を照らす。違反があれば最初の 1 件で拒否する。
pub(super) fn check_uniformity<'c, 'a>(
    checker: &'c Checker<'a>,
    parts: (&'a TranslationUnit, &'a str, &'a Resolution),
    budget: &'c Budget,
) -> Result<(), SemanticError> {
    analyze_module(checker, parts, budget, &requirement)?;
    check_coop(checker, parts, budget)
}

#[cfg(test)]
mod tests {
    use super::super::acceptance::{AddressSpace, EnabledExtensions};
    use super::super::builtin_function::{
        BuiltinAcceptance, BuiltinCall, BuiltinOperand, check_builtin_function,
    };
    use super::super::check::check_source;
    use super::super::parser::MAX_NESTING_DEPTH;
    use super::super::validate::{Budget, RulesOnly, validate, validate_with};
    use super::covered;
    use crate::binding::ShaderStageSet;
    use crate::error::ContractError;

    const DECLS: &str = "enable wgpu_cooperative_matrix;\n\
        enable subgroups;\n\
        @group(0) @binding(0) var<uniform> u: u32;\n\
        @group(0) @binding(1) var<storage, read_write> s: u32;\n\
        var<workgroup> w: u32;\n\
        var<workgroup> arr: array<u32, 4>;\n\
        var<workgroup> at: atomic<u32>;\n\
        var<workgroup> a: coop_mat8x8<f32, A>;\n\
        var<workgroup> b: coop_mat8x8<f32, B>;\n\
        var<workgroup> c: coop_mat8x8<f32, C>;\n";
    const MAIN: &str = "@compute @workgroup_size(1) fn main(@builtin(local_invocation_index) lid: u32, @builtin(workgroup_id) wgid: vec3u)";
    const COOP: &str = "coopMultiplyAdd(a, b, c);";

    fn program(extra: &str, body: &str) -> String {
        format!("{DECLS}{extra}\n{MAIN} {{\n{body}\n}}")
    }

    fn reason_of(source: &str) -> Option<String> {
        let m = check_source(source).unwrap_or_else(|e| panic!("{source}: {e:?}"));
        match validate(&m) {
            Ok(_) => None,
            Err(f) => match f.to_contract_error() {
                ContractError::ArtifactRejected { kind, reason } => {
                    assert_eq!(kind, "wgsl");
                    assert!(!reason.contains("secret_name"), "{reason}");
                    Some(reason)
                }
                other => panic!("unexpected {other:?}"),
            },
        }
    }

    fn accepts_in(extra: &str, body: &str) {
        let source = program(extra, body);
        if let Some(r) = reason_of(&source) {
            panic!("rejected: {extra} {body}\n{r}");
        }
    }

    fn rejects_in(extra: &str, body: &str) -> String {
        let source = program(extra, body);
        reason_of(&source).unwrap_or_else(|| panic!("accepted: {extra} {body}"))
    }

    fn accepts(body: &str) {
        accepts_in("", body);
    }

    fn rejects(body: &str) {
        let r = rejects_in("", body);
        let (head, _) = r.split_once(": ").unwrap_or(("", ""));
        assert!(head.contains(':'), "no position: {r}");
    }

    // TASK-1619: 一様な流れの barrier と `workgroupUniformLoad` は受理し、一様でない分岐の中は拒否する。
    #[test]
    fn barriers_and_loads() {
        for word in [
            "workgroupBarrier",
            "storageBarrier",
            "textureBarrier",
            "subgroupBarrier",
        ] {
            accepts(&format!("{word}();"));
            accepts(&format!("if u > 0 {{ {word}(); }}"));
            rejects(&format!("if lid > 0 {{ {word}(); }}"));
            rejects(&format!("if w > 0 {{ {word}(); }}"));
        }
        accepts("let v = workgroupUniformLoad(&w); if v > 0 { workgroupBarrier(); }");
        accepts("let v = workgroupUniformLoad(&arr[1]);");
        rejects("let v = workgroupUniformLoad(&arr[lid]);");
        rejects("if lid > 0 { let v = workgroupUniformLoad(&w); }");
    }

    // TASK-1619: 診断の指定は拒否を弱めない。
    #[test]
    fn diagnostics_do_not_weaken() {
        let source = format!(
            "diagnostic(off, derivative_uniformity);\n{}",
            program("", "if lid > 0 { workgroupBarrier(); }")
        );
        assert!(reason_of(&source).is_some());
    }

    // TASK-1619: 位置は要件のある呼び出しの場所で、句に入力の綴りを載せない。
    #[test]
    fn position_and_message() {
        let source = "@compute @workgroup_size(1) fn secret_name(@builtin(local_invocation_index) lid: u32) { if lid > 0 { workgroupBarrier(); } }";
        let reason = reason_of(source).unwrap_or_default();
        let column = source.find("workgroupBarrier").map_or(0, |i| i + 1);
        assert_eq!(
            reason,
            format!("1:{column}: uniformity requirement is not met")
        );
        let helper = "@compute @workgroup_size(1) fn main(@builtin(local_invocation_index) lid: u32) { if lid > 0 { secret_name(); } }\nfn secret_name() { workgroupBarrier(); }";
        let reason = reason_of(helper).unwrap_or_default();
        assert!(
            reason.ends_with(": uniformity requirement is not met"),
            "{reason}"
        );
        assert!(reason.starts_with("2:20:"), "{reason}");
    }

    // TASK-1619: 入口点から届かない関数の中の違反も拒否する。
    #[test]
    fn unreachable_function_is_checked() {
        let decl = "@group(0) @binding(0) var<storage, read_write> s: u32;\n";
        let bad = format!("{decl}fn h() {{ if s > 0 {{ workgroupBarrier(); }} }}");
        assert!(reason_of(&bad).is_some());
        let good = format!("{decl}fn h() {{ workgroupBarrier(); }}");
        assert!(reason_of(&good).is_none());
    }

    // TASK-1619: subgroup の値の語には要件を当てない。
    #[test]
    fn subgroup_values() {
        rejects("if subgroupAdd(lid) > 0 { workgroupBarrier(); }");
        accepts("if lid > 0 { s = subgroupAdd(1u); }");
    }

    // TASK-1619: `coopMultiplyAdd` は解析と 2 つ目の判定の両方を通ったときだけ受理する。
    #[test]
    fn cooperative_multiply_add() {
        accepts(COOP);
        accepts(&format!("if u > 0 {{ {COOP} }}"));
        accepts(&format!(
            "let v = workgroupUniformLoad(&w); if v > 0 {{ {COOP} }}"
        ));
        // 解析の側の拒否。
        rejects(&format!("if lid > 0 {{ {COOP} }}"));
        rejects(&format!("loop {{ if lid > 3 {{ break; }} {COOP} }}"));
        // 2 つ目の判定の側の拒否（同じ形の barrier は受理）。
        accepts("var x = u; if x > 0 { workgroupBarrier(); }");
        rejects(&format!("var x = u; if x > 0 {{ {COOP} }}"));
        rejects(&format!("var x = u; if x > 0 {{ }} else {{ {COOP} }}"));
        rejects(&format!(
            "var x = u; if u > 5 {{ }} else if x > 0 {{ {COOP} }}"
        ));
        rejects(&format!(
            "var x = u; switch x {{ case 1: {{ {COOP} }} default: {{ }} }}"
        ));
        accepts(&format!(
            "switch u {{ case 1: {{ {COOP} }} default: {{ {COOP} }} }}"
        ));
        // 一様でない値の種類。
        rejects(&format!("if s > 0 {{ {COOP} }}"));
        rejects(&format!("if atomicLoad(&at) > 0 {{ {COOP} }}"));
        accepts(&format!("if wgid.x > 0 {{ {COOP} }}"));
        // `let` は初期値のとおり。
        accepts(&format!("let t = u + 1; if t > 0 {{ {COOP} }}"));
        rejects(&format!("var x = u; let t = x + 1; if t > 0 {{ {COOP} }}"));
    }

    // TASK-1619: 途切れの中の `return` の後と、短絡する演算の右辺は途切れになる。
    #[test]
    fn cut_by_return_and_short_circuit() {
        accepts("var x = u; if x > 0 { return; } workgroupBarrier();");
        rejects(&format!("var x = u; if x > 0 {{ return; }} {COOP}"));
        accepts(&format!("if u > 0 {{ return; }} {COOP}"));
        rejects(&format!(
            "var x = u; if x > 0 {{ if u > 0 {{ return; }} {COOP} }}"
        ));
        rejects(&format!(
            "var x = u; for (var i = 0u; i < 2u; i++) {{ if x > 0 {{ return; }} {COOP} }}"
        ));
        rejects(&format!(
            "var x = u; loop {{ if x > 0 {{ return; }} continuing {{ {COOP} break if u > 3; }} }}"
        ));
        // 同じ分岐の別の枝は、互いの `return` の影響を受けない。
        accepts(&format!(
            "if u > 0 {{ var x = u; if x > 0 {{ return; }} }} else {{ {COOP} }}"
        ));
        rejects(&format!(
            "var x = u; if x > 0 {{ }} else {{ return; }} {COOP}"
        ));
        let helper = format!("fn k() -> bool {{ {COOP} return true; }}");
        rejects_in(&helper, "var x = u; let t = x > 0 && k();");
        accepts_in(&helper, "let t = u > 0 && k();");
        rejects_in(&helper, "var x = u; let t = x > 0 || k();");
    }

    // TASK-1619: 利用者の関数の結果、途切れの中からの呼び出し、`discard` を持つ関数の呼び出し。
    #[test]
    fn user_functions() {
        let value = "fn g() -> u32 { var y = 1u; return y; }\nfn p() -> u32 { return u; }";
        accepts_in(value, "if p() > 0 { workgroupBarrier(); }");
        accepts_in(value, &format!("if p() > 0 {{ {COOP} }}"));
        accepts_in(value, "if g() > 0 { workgroupBarrier(); }");
        rejects_in(value, &format!("if g() > 0 {{ {COOP} }}"));
        let indirect = "fn g() -> u32 { var y = 1u; return y; }\nfn q() -> u32 { return g(); }";
        rejects_in(indirect, &format!("if q() > 0 {{ {COOP} }}"));
        let inner = format!("fn k() {{ {COOP} }}\nfn m() {{ k(); }}");
        accepts_in(&inner, "k(); m();");
        rejects_in(&inner, "var x = u; if x > 0 { k(); }");
        rejects_in(&inner, "var x = u; if x > 0 { m(); }");
        // 途切れの中の `discard` を持つ関数の後は、途切れになる。
        let source = format!(
            "fn d() {{ var x = u; if x > 0 {{ discard; }} }}\nfn e() {{ d(); {COOP} }}\nfn f() {{ if u > 0 {{ discard; }} {COOP} }}"
        );
        let source = format!("{DECLS}{source}");
        let reason = reason_of(&source).unwrap_or_default();
        assert!(
            reason.ends_with(": uniformity requirement is not met"),
            "{reason}"
        );
        let ok = format!("{DECLS}fn f() {{ if u > 0 {{ discard; }} {COOP} }}");
        assert!(reason_of(&ok).is_none());
    }

    // TASK-1619: ループの条件・後半の途切れ・途切れ内の return と discard の伝搬。
    #[test]
    fn loops_and_propagation() {
        rejects(&format!("var x = u; while x > 0u {{ {COOP} x = 0u; }}"));
        rejects(&format!(
            "var x = u; for (var i = x; i < 2u; i++) {{ {COOP} }}"
        ));
        accepts(&format!("var i = 0u; while u > i {{ i++; }} {COOP}"));
        rejects(&format!(
            "var x = u; loop {{ {COOP} if x > 0 {{ return; }} }}"
        ));
        rejects(&format!(
            "var x = u; loop {{ {COOP} if x > 0 {{ break; }} }}"
        ));
        rejects(&format!(
            "var x = u; loop {{ {COOP} continuing {{ break if x > 3u; }} }}"
        ));
        let ret = "fn r() -> u32 { var x = u; if x > 0 { return 1u; } return 2u; }";
        rejects_in(ret, &format!("if r() > 0 {{ {COOP} }}"));
        let head = format!("{DECLS}fn d() {{ discard; }}\n");
        let bad = format!("{head}fn f() {{ var x = u; if x > 0 {{ d(); }} {COOP} }}");
        assert!(reason_of(&bad).is_some());
        let good = format!("{head}fn f() {{ if u > 0 {{ d(); }} {COOP} }}");
        assert!(reason_of(&good).is_none());
    }

    // TASK-1619: 入口点の仮引数に直に付いた `workgroup_id` だけが一様。
    #[test]
    fn entry_parameters() {
        accepts("if wgid.x == 0 { workgroupBarrier(); }");
        let direct = format!(
            "{DECLS}@compute @workgroup_size(1) fn main(@builtin(num_workgroups) n: vec3u) {{ if n.x > 0 {{ {COOP} }} }}"
        );
        assert!(reason_of(&direct).is_none());
        let structured = format!(
            "{DECLS}struct In {{ @builtin(num_workgroups) n: vec3u }}\n@compute @workgroup_size(1) fn main(i: In) {{ if i.n.x > 0 {{ {COOP} }} }}"
        );
        assert!(reason_of(&structured).is_some());
        let local = format!(
            "{DECLS}@compute @workgroup_size(1) fn main(@builtin(num_subgroups) n: u32) {{ if n > 0 {{ {COOP} }} }}"
        );
        assert!(reason_of(&local).is_some());
    }

    // TASK-1619: 組み込み関数の語は、受理を開く表の語だけが解析に覆われる。
    #[test]
    fn open_words_are_covered() {
        let words = [
            "workgroupBarrier",
            "storageBarrier",
            "textureBarrier",
            "subgroupBarrier",
            "workgroupUniformLoad",
            "coopMultiplyAdd",
            "coopLoadT",
            "coopStoreT",
            "arrayLength",
            "dpdx",
            "fwidth",
            "textureSample",
            "textureSampleBias",
            "textureSampleCompare",
            "textureLoad",
            "textureStore",
            "atomicAdd",
            "atomicLoad",
            "subgroupAdd",
            "subgroupAll",
            "subgroupBallot",
            "subgroupShuffle",
            "quadBroadcast",
            "quadSwapX",
            "rayQueryInitialize",
            "rayQueryProceed",
            "traceRay",
            "getCommittedHitVertexPositions",
            "sin",
            "select",
        ];
        let stages = [
            ShaderStageSet::NONE,
            ShaderStageSet::VERTEX,
            ShaderStageSet::FRAGMENT,
            ShaderStageSet::COMPUTE,
            ShaderStageSet::TASK,
            ShaderStageSet::MESH,
            ShaderStageSet::MISS,
            ShaderStageSet::COMPUTE | ShaderStageSet::MESH,
        ];
        let source = "enable wgpu_cooperative_matrix, wgpu_ray_query, wgpu_ray_query_vertex_return, wgpu_ray_tracing_pipeline, subgroups;";
        let unit = crate::wgsl::parse_source(source).unwrap_or_else(|e| panic!("{e:?}"));
        let enabled = EnabledExtensions::from_unit(&unit, source);
        let mut open = 0;
        for word in words {
            for stage in stages {
                for operand in [
                    None,
                    Some(BuiltinOperand::Pointer {
                        space: AddressSpace::Workgroup,
                    }),
                ] {
                    let mut call = BuiltinCall::new(word, stage);
                    if let Some(kind) = operand {
                        call = call.with_operand(kind);
                    }
                    if check_builtin_function(&call, &enabled, &RulesOnly)
                        == Ok(BuiltinAcceptance::RequiresUniformControlFlow)
                    {
                        open += 1;
                        assert!(covered(word), "{word}");
                    }
                }
            }
        }
        assert!(open > 0);
        assert!(!covered("coopLoadT") && !covered("coopStoreT"));
        assert!(!covered("subgroupAdd") && !covered("dpdx") && !covered("textureSample"));
    }

    fn on_stack(source: String, size: Option<usize>) -> (bool, bool) {
        let run = move || {
            let accepted = check_source(&source).map(|m| validate(&m).is_ok());
            accepted.unwrap_or(false)
        };
        match size {
            Some(bytes) => {
                let ok = std::thread::Builder::new()
                    .stack_size(bytes)
                    .spawn(run)
                    .map(|h| h.join().unwrap_or(false))
                    .unwrap_or(false);
                (ok, true)
            }
            None => (run(), false),
        }
    }

    // TASK-1619: 入れ子の上限に近い入力でも溢れず、小さいスタックでも同じ結果になる。
    #[test]
    fn deep_nesting() {
        let depth = MAX_NESTING_DEPTH - 8;
        for condition in ["u", "lid"] {
            for site in ["workgroupBarrier();", COOP] {
                let body = format!(
                    "{}{site}{}",
                    format!("if {condition} > 0 {{ ").repeat(depth),
                    " }".repeat(depth)
                );
                let source = program("", &body);
                for size in [None, Some(1280 * 1024)] {
                    let (ok, _) = on_stack(source.clone(), size);
                    assert_eq!(ok, condition == "u", "{condition} {site} {size:?}");
                }
            }
        }
    }

    // TASK-1619: 手数の上限を超えたら拒否し、ちょうど足りる手数では通る。
    #[test]
    fn step_limit() {
        let source = program("", &format!("workgroupBarrier(); {COOP}"));
        let m = check_source(&source).unwrap_or_else(|e| panic!("{e:?}"));
        let passes = |limit: u64| validate_with(&m, &Budget::with_limit(limit)).is_ok();
        assert!(passes(1 << 20));
        assert!(!passes(0));
        let (mut low, mut high) = (0u64, 1u64 << 20);
        while low + 1 < high {
            let mid = low + (high - low) / 2;
            if passes(mid) {
                high = mid;
            } else {
                low = mid;
            }
        }
        let Err(failure) = validate_with(&m, &Budget::with_limit(low)) else {
            panic!("passes at {low}");
        };
        match failure.to_contract_error() {
            ContractError::ArtifactRejected { reason, .. } => {
                assert!(reason.ends_with("too many validation steps"), "{reason}");
            }
            other => panic!("unexpected {other:?}"),
        }
    }
}
