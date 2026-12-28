//! CUDA の背後実装の、利用者のカーネルを走らせる門（spec TASK-805 のポインタ）と、WGSL の入力の照らしへ要求を渡すことを守る。
//!
//! 対象はソースの文字列なので feature・target ではゲートしない（どの組でも同じ結果になる）。

/// 照らす CUDA の背後実装のソース。
const SOURCE: &str = include_str!("../src/backend_cuda.rs");

/// `line` と前後の空白を除いて同じ行の数。コメントの行と、ほかの字句に埋まった行は数えない。
fn exact_lines(line: &str) -> usize {
    SOURCE.lines().filter(|l| l.trim() == line).count()
}

/// 製品のビルドで dispatch を含む投入を拒む門が残っていることを、ソースの行の完全一致で守る。
#[test]
fn backend_cuda_dispatch_execution_gate_stays_closed_outside_unit_tests() {
    assert_eq!(
        exact_lines("const DISPATCH_EXECUTION_ENABLED: bool = cfg!(test);"),
        1,
        "dispatch execution must stay disabled in non-test builds"
    );
    assert_eq!(
        exact_lines("check_dispatch_gate(&jobs, DISPATCH_EXECUTION_ENABLED)?;"),
        1,
        "plan must reject recorded dispatches while the gate is closed"
    );
}

/// 製品のビルドで走らせてよい出どころの一覧が空で、投入の照らしがそれを使うことを、ソースの行の完全一致で守る。
#[test]
fn backend_cuda_no_pipeline_origin_runs_in_product_builds() {
    assert_eq!(
        exact_lines("const PRODUCT_RUNNABLE_ORIGINS: &[PipelineOrigin] = &[];"),
        1,
        "no pipeline origin may run in non-test builds"
    );
    assert_eq!(
        exact_lines("|id| pipelines.map.get(&id).map(|entry| entry.origin),"),
        1,
        "plan must look up the origin of every recorded pipeline"
    );
}

/// `Wgsl` の入力の照らしへ、作る操作が受けた能力の要求をそのまま渡し、照らし終えた列を本体へ渡すことを、空白を除いたソースで守る。
#[test]
fn backend_cuda_wgsl_requirements_are_passed_to_the_translation() {
    let code: String = SOURCE.split_whitespace().collect();
    let expected = concat!(
        "let(translated,merged)=translate_wgsl(self.wgsl_translator(),source,entry_point,layout,requirements,self,)?;",
        "self.build_pipeline(translated.as_accepted(),layout,merged,",
    );
    assert_eq!(code.matches(expected).count(), 1);
}

/// 変換の口と、core の変換への呼び出しを、空白を除いたソースで守る。
///
/// - 変換の口は製品のビルドに無い
/// - `translate_to_cuda_c` は範囲の検査つきを渡す
/// - 検査なしを渡すのは、`#[cfg(test)]` の付いた `translate_without_checks` の 1 箇所だけ
/// - 呼び出しは全部で 2 つ
#[test]
fn backend_cuda_wgsl_translator_is_absent_outside_unit_tests() {
    let code: String = SOURCE.split_whitespace().collect();
    for expected in [
        "fnwgsl_translator(&self)->Option<WgslToCudaC>{#[cfg(test)]{self.wgsl_translator}#[cfg(not(test))]{None}}",
        concat!(
            "#[cfg(test)]fntranslate_to_cuda_c(validated:&ValidatedCompute)->Result<(String,String),&'staticstr>",
            "{fandhe_silicon_core::wgsl::__backend_translate_cuda_c(validated,true)}",
        ),
        // 範囲の検査なしを渡す口は、`#[cfg(test)]` の付いた device の試験の関数だけ。
        concat!(
            "#[cfg(test)]fntranslate_without_checks(validated:&ValidatedCompute,)->Result<(String,String),&'staticstr>",
            "{fandhe_silicon_core::wgsl::__backend_translate_cuda_c(validated,false)}",
        ),
    ] {
        assert_eq!(code.matches(expected).count(), 1, "{expected}");
    }
    // 呼び出しは上の 2 つだけ。
    assert_eq!(code.matches("__backend_translate_cuda_c").count(), 2);
    assert_eq!(
        code.matches("__backend_translate_cuda_c(validated,false)")
            .count(),
        1
    );
}
